//! Records that use a given record, searched in a chosen set of plugins.
//! Only the fields listed here are read, so an empty result never proves a record is unused.
use crate::{
    OverrideMatch, Plugin, RecordLocation, ReferenceTarget, RelativeReference, editor_id_preview,
    inspect_file, inspect_plugin_with_context, inspect_record_with_context, open_plugin,
    read_plugin, resolve_relative_reference, session::PluginFile,
};
use std::{
    io::{self, BufReader, Seek, SeekFrom},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_REFERRERS: usize = 200;
const MAX_SEARCHED: usize = 200_000;
const DELETED: u32 = 0x20;

/// Record types whose references are read.
pub const REFERRER_TYPES: [[u8; 4]; 11] = [
    *b"ARMO", *b"ARMA", *b"OTFT", *b"LVLI", *b"COBJ", *b"FLST", *b"CONT", *b"NPC_", *b"RACE",
    *b"WEAP", *b"HDPT",
];

/// The record being looked for, as the plugin it was opened from stores it.
#[derive(Clone, Debug)]
pub struct ReferrerRequest {
    pub target: Plugin,
    pub location: RecordLocation,
    /// The selected plugins and their masters. Nothing else is read.
    pub plugins: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Referrer {
    pub record: OverrideMatch,
    /// Empty when the record has no EditorID.
    pub editor_id: String,
    /// Subrecords that hold the reference, without repeats.
    pub fields: Vec<[u8; 4]>,
}

#[derive(Debug, Default)]
pub struct Referrers {
    pub matches: Vec<Referrer>,
    /// A limit was reached, or something could not be read.
    pub incomplete: bool,
    pub failed_plugins: Vec<(String, String)>,
    pub skipped_records: usize,
}

/// The references one subrecord is known to hold, as the definitions describe them.
pub(crate) fn used_references(record: [u8; 4], subrecord: [u8; 4], bytes: &[u8]) -> Vec<u32> {
    sesp_schema::known_link_offsets(record, subrecord, bytes)
        .into_iter()
        .filter_map(|offset| {
            bytes
                .get(offset..offset.checked_add(4)?)
                .and_then(|slice| slice.try_into().ok())
                .map(u32::from_le_bytes)
        })
        .collect()
}

/// Find records in the selected plugins that refer to the target record. Saved files
/// are read; unsaved session changes are not considered.
pub fn find_referrers(
    root: &Path,
    request: &ReferrerRequest,
    cancel: &AtomicBool,
) -> io::Result<Referrers> {
    let _timer = crate::logs::timer("find references", "");
    find_referrers_in(&|name| open_plugin(root, name), request, cancel)
}

/// The same in plugins that `open` provides, such as ones with their unsaved edits.
pub(crate) fn find_referrers_in(
    open: &dyn Fn(&str) -> io::Result<PluginFile>,
    request: &ReferrerRequest,
    cancel: &AtomicBool,
) -> io::Result<Referrers> {
    let (owner, object) =
        match resolve_relative_reference(&request.target, request.location.raw_form_id) {
            RelativeReference::Slot { plugin, object_id } if object_id != 0 => (plugin, object_id),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "this record's FormID cannot be resolved",
                ));
            }
        };
    let cancelled = || io::Error::new(io::ErrorKind::Interrupted, "search cancelled");
    let mut found = Referrers::default();
    let mut searched = 0;
    'plugins: for name in &request.plugins {
        if cancel.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        let result = (|| -> io::Result<bool> {
            // Only the owner and plugins that list it as a master can refer to it.
            let (_, header) = read_plugin(name.clone(), open(name)?)?;
            if !name.eq_ignore_ascii_case(owner)
                && !header
                    .masters
                    .iter()
                    .any(|master| master.eq_ignore_ascii_case(owner))
            {
                return Ok(true);
            }
            let (summary, context) = inspect_file(open(name)?, name, cancel)?;
            let mut file = BufReader::new(open(name)?);
            for kind in &summary.types {
                if !REFERRER_TYPES.contains(&kind.signature) {
                    continue;
                }
                for location in &kind.records {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(cancelled());
                    }
                    if location.flags & DELETED != 0 {
                        continue;
                    }
                    if searched == MAX_SEARCHED || found.matches.len() == MAX_REFERRERS {
                        found.incomplete = true;
                        return Ok(false);
                    }
                    searched += 1;
                    file.seek(SeekFrom::Start(location.offset))?;
                    let node = sesp_format::read_node_header(&mut file)?;
                    let Ok(details) = sesp_format::read_record_details(&mut file, &node) else {
                        found.skipped_records += 1;
                        found.incomplete = true;
                        continue;
                    };
                    let mut fields = Vec::new();
                    for (index, item) in details.subrecords.iter().enumerate() {
                        let bytes = details.subrecord_bytes(index).unwrap_or_default();
                        let uses = used_references(kind.signature, item.signature, bytes)
                            .into_iter()
                            .any(|raw| {
                                matches!(
                                    resolve_relative_reference(&context, raw),
                                    RelativeReference::Slot { plugin, object_id }
                                        if object_id == object && plugin.eq_ignore_ascii_case(owner)
                                )
                            });
                        if uses && !fields.contains(&item.signature) {
                            fields.push(item.signature);
                        }
                    }
                    if !fields.is_empty() {
                        found.matches.push(Referrer {
                            record: OverrideMatch {
                                plugin: name.clone(),
                                signature: kind.signature,
                                location: location.clone(),
                            },
                            editor_id: details
                                .editor_id
                                .as_deref()
                                .map(editor_id_preview)
                                .unwrap_or_default(),
                            fields,
                        });
                    }
                }
            }
            Ok(true)
        })();
        match result {
            Ok(true) => {}
            Ok(false) => break 'plugins,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            Err(error) => {
                found.incomplete = true;
                found.failed_plugins.push((name.clone(), error.to_string()));
            }
        }
    }
    Ok(found)
}

/// Open a record that a search listed, checking that it is still where it was.
pub fn open_listed_record(
    root: &Path,
    record: &OverrideMatch,
    cancel: &AtomicBool,
) -> io::Result<ReferenceTarget> {
    let changed = || io::Error::new(io::ErrorKind::InvalidData, "record changed; search again");
    let (summary, context) = inspect_plugin_with_context(root, &record.plugin, cancel)?;
    let type_index = summary
        .types
        .iter()
        .position(|kind| kind.signature == record.signature)
        .ok_or_else(changed)?;
    let record_index = summary.types[type_index]
        .records
        .iter()
        .position(|location| *location == record.location)
        .ok_or_else(changed)?;
    let (details, current) =
        inspect_record_with_context(root, &record.plugin, record.signature, &record.location)?;
    if current != context {
        return Err(changed());
    }
    Ok(ReferenceTarget {
        name: record.plugin.clone(),
        summary,
        type_index,
        record_index,
        details,
        context,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_record_type_with_links_is_searched() {
        use sesp_schema::definitions::{Data, Kind, RECORDS, subrecords};
        let mut linked: Vec<_> = RECORDS
            .iter()
            .filter(|record| {
                subrecords(record.members).iter().any(|one| match one.data {
                    Data::Link(_) | Data::Links | Data::AlternateTextures => true,
                    Data::Struct { fields, .. } => fields
                        .iter()
                        .any(|field| matches!(field.kind, Kind::FormId)),
                    _ => false,
                })
            })
            .map(|record| record.signature)
            .collect();
        let mut searched = REFERRER_TYPES.to_vec();
        linked.sort_unstable();
        searched.sort_unstable();
        assert_eq!(linked, searched);
    }

    fn sub(signature: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
        let mut out = signature.to_vec();
        out.extend((bytes.len() as u16).to_le_bytes());
        out.extend(bytes);
        out
    }
    fn record(signature: &[u8; 4], id: u32, flags: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0; 24];
        out[..4].copy_from_slice(signature);
        out[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        out[8..12].copy_from_slice(&flags.to_le_bytes());
        out[12..16].copy_from_slice(&id.to_le_bytes());
        out.extend(payload);
        out
    }
    fn group(label: &[u8; 4], records: &[Vec<u8>]) -> Vec<u8> {
        let body = records.concat();
        let mut out = vec![0; 24];
        out[..4].copy_from_slice(b"GRUP");
        out[4..8].copy_from_slice(&((body.len() + 24) as u32).to_le_bytes());
        out[8..12].copy_from_slice(label);
        out.extend(body);
        out
    }

    #[test]
    fn reads_only_the_listed_fields() {
        let two = [1_u32.to_le_bytes(), 2_u32.to_le_bytes()].concat();
        assert_eq!(used_references(*b"OTFT", *b"INAM", &two), [1, 2]);
        assert_eq!(used_references(*b"LVLI", *b"LVLO", &two), [2]);
        assert_eq!(used_references(*b"COBJ", *b"CNTO", &two), [1]);
        assert_eq!(used_references(*b"ARMO", *b"KWDA", &two), [1, 2]);
        assert!(used_references(*b"NPC_", *b"DATA", &two).is_empty());
        assert!(used_references(*b"LVLI", *b"LVLO", &two[..4]).is_empty());
    }

    #[test]
    fn finds_users_across_master_slots_and_reports_problems() {
        let dir = tempfile::tempdir().unwrap();
        let tes4 = |masters: &[&str]| {
            let mut body = Vec::new();
            for master in masters {
                body.extend(sub(b"MAST", format!("{master}\0").as_bytes()));
                body.extend(sub(b"DATA", &[0; 8]));
            }
            record(b"TES4", 0, 0, &body)
        };
        // The master owns the armor; its own outfit uses it with slot 0.
        let mut master = tes4(&[]);
        master.extend(group(
            b"OTFT",
            &[record(
                b"OTFT",
                0x801,
                0,
                &[
                    sub(b"EDID", b"MasterOutfit\0"),
                    sub(b"INAM", &0x800_u32.to_le_bytes()),
                ]
                .concat(),
            )],
        ));
        std::fs::write(dir.path().join("master.esm"), master).unwrap();
        // A dependent sees the same armor through its first master slot.
        let mut patch = tes4(&["master.esm"]);
        let outfit = |id: u32, flags: u32, raw: u32| {
            record(b"OTFT", id, flags, &sub(b"INAM", &raw.to_le_bytes()))
        };
        patch.extend(group(
            b"OTFT",
            &[
                outfit(0x01000900, 0, 0x800),
                outfit(0x01000901, DELETED, 0x800),
                // The same object number in the patch's own slot is another record.
                outfit(0x01000902, 0, 0x01000800),
            ],
        ));
        std::fs::write(dir.path().join("patch.esp"), patch).unwrap();
        // Not a dependent, so its identical raw value means something else.
        let mut other = tes4(&[]);
        other.extend(group(b"OTFT", &[outfit(0x900, 0, 0x800)]));
        std::fs::write(dir.path().join("other.esp"), other).unwrap();

        let request = ReferrerRequest {
            target: Plugin {
                name: "master.esm".into(),
                masters: vec![],
                localized: false,
            },
            location: RecordLocation {
                raw_form_id: 0x800,
                offset: 0,
                flags: 0,
            },
            plugins: ["master.esm", "patch.esp", "other.esp", "missing.esp"]
                .map(String::from)
                .to_vec(),
        };
        let found = find_referrers(dir.path(), &request, &AtomicBool::new(false)).unwrap();
        let users: Vec<_> = found
            .matches
            .iter()
            .map(|item| {
                (
                    item.record.plugin.as_str(),
                    item.record.location.raw_form_id,
                )
            })
            .collect();
        assert_eq!(users, [("master.esm", 0x801), ("patch.esp", 0x01000900)]);
        assert_eq!(found.matches[0].editor_id, "MasterOutfit");
        assert_eq!(found.matches[0].fields, [*b"INAM"]);
        assert!(found.incomplete);
        assert_eq!(found.failed_plugins[0].0, "missing.esp");

        let listed = &found.matches[1].record;
        let opened = open_listed_record(dir.path(), listed, &AtomicBool::new(false)).unwrap();
        assert_eq!(opened.name, "patch.esp");
        assert_eq!(opened.summary.types[opened.type_index].signature, *b"OTFT");
        let mut moved = listed.clone();
        moved.location.offset += 1;
        assert!(open_listed_record(dir.path(), &moved, &AtomicBool::new(false)).is_err());

        let cancelled = find_referrers(dir.path(), &request, &AtomicBool::new(true));
        assert_eq!(cancelled.unwrap_err().kind(), io::ErrorKind::Interrupted);
        let mut unresolved = request;
        unresolved.location.raw_form_id = 0x05000800;
        assert!(find_referrers(dir.path(), &unresolved, &AtomicBool::new(false)).is_err());
    }
}
