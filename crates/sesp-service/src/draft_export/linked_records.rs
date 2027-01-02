//! Find the records that a copy of some armor would share with the original.
use super::{
    Current, SessionEdits, bad, check,
    copy_records::{MAX_COPIED_RECORDS, identity, index, pick, relocate},
    read_u32,
};
use crate::{RecordLocation, draft::DraftSource, read_plugin};
use sesp_format::NodeHeader;
use std::{
    collections::HashMap,
    io::{self, Cursor},
    path::Path,
    sync::atomic::AtomicBool,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedRecord {
    pub source: DraftSource,
    pub editor_id: String,
    /// The records that point to it, as positions in the given records followed by the
    /// found ones.
    pub from: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkedRecords {
    pub records: Vec<LinkedRecord>,
    /// Linked records that cannot be copied, with the reason.
    pub skipped: Vec<String>,
}

/// Armor addons and texture sets that these records of one plugin use, directly or
/// through each other, and that the plugin itself adds. Records of its masters are
/// left out, also when the plugin overrides them: a copy keeps pointing to those.
pub fn find_linked_records(
    root: &Path,
    sources: &[DraftSource],
    edits: &SessionEdits,
    cancel: &AtomicBool,
) -> io::Result<LinkedRecords> {
    let plugin = match sources.first() {
        Some(first) if sources.len() <= MAX_COPIED_RECORDS => &first.plugin,
        _ => return Err(bad("select 1–128 records to copy")),
    };
    if sources.iter().any(|source| source.plugin != *plugin) {
        return Err(bad("select records of one plugin"));
    }
    let current = Current::read(root, &plugin.name, edits, cancel)?;
    let bytes = current.bytes();
    let (_, context) = read_plugin(plugin.name.clone(), Cursor::new(bytes))?;
    if context != *plugin {
        return Err(bad("source plugin header changed; inspect it again"));
    }
    let nodes = index(bytes, cancel)?;
    let stored = match current.edited {
        Some(_) => Some(index(&current.stored, cancel)?),
        None => None,
    };
    let own = context.name.to_lowercase();
    let mut candidates: HashMap<u32, Vec<DraftSource>> = HashMap::new();
    for node in &nodes {
        if let NodeHeader::Record {
            signature,
            flags,
            form_id,
            ..
        } = node.header
            && matches!(&signature, b"ARMA" | b"TXST")
            && let Some((owner, object_id)) = identity(&context, form_id)
            && owner == own
        {
            candidates.entry(object_id).or_default().push(DraftSource {
                plugin: context.clone(),
                signature,
                location: RecordLocation {
                    raw_form_id: form_id,
                    offset: node.offset,
                    flags,
                },
            });
        }
    }

    let mut queue = match &stored {
        Some(stored) => relocate(sources, stored, &nodes)?,
        None => sources.to_vec(),
    };
    let mut places: HashMap<u64, usize> = queue
        .iter()
        .enumerate()
        .map(|(at, source)| (source.location.offset, at))
        .collect();
    let mut result = LinkedRecords::default();
    let mut at = 0;
    while let Some(source) = queue.get(at).cloned() {
        check(cancel)?;
        let record = pick(bytes, &nodes, &context, &source)?;
        for (row, item) in record.details.subrecords.iter().enumerate() {
            let field = record.details.subrecord_bytes(row).unwrap_or_default();
            // A field without a verified layout is reported by the copy itself.
            let offsets = sesp_schema::reference_offsets(source.signature, item.signature, field);
            for offset in offsets.unwrap_or_default() {
                let raw = read_u32(field, offset)?;
                let Some(found) = identity(&context, raw)
                    .filter(|(owner, _)| *owner == own)
                    .and_then(|(_, object_id)| candidates.get(&object_id))
                else {
                    continue;
                };
                let mut skip = |reason: String| {
                    let message = format!("{raw:08X}: {reason}");
                    if !result.skipped.contains(&message) {
                        result.skipped.push(message);
                    }
                };
                let [target] = found.as_slice() else {
                    skip("several records have this FormID".into());
                    continue;
                };
                if let Some(&place) = places.get(&target.location.offset) {
                    if let Some(known) = place.checked_sub(sources.len()) {
                        let from = &mut result.records[known].from;
                        if !from.contains(&at) {
                            from.push(at);
                        }
                    }
                    continue;
                }
                let editor_id = match pick(bytes, &nodes, &context, target) {
                    Ok(picked) => picked.editor_id,
                    Err(error) => {
                        skip(error.to_string());
                        continue;
                    }
                };
                if queue.len() == MAX_COPIED_RECORDS {
                    return Err(bad(
                        "with the linked records there are more than 128; select fewer records",
                    ));
                }
                places.insert(target.location.offset, queue.len());
                queue.push(target.clone());
                result.records.push(LinkedRecord {
                    source: target.clone(),
                    editor_id,
                    from: vec![at],
                });
            }
        }
        at += 1;
    }
    if let Some(stored) = &stored {
        // The caller knows the records by their stored places.
        let found: Vec<_> = result.records.iter().map(|it| it.source.clone()).collect();
        let found = relocate(&found, &nodes, stored)?;
        for (record, source) in result.records.iter_mut().zip(found) {
            record.source = source;
        }
    }
    Ok(result)
}
