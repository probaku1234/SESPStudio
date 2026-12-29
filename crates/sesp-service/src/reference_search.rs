//! Bounded EditorID, name and FormID suggestions for existing outfit reference targets.
use crate::{
    RelativeReference,
    draft::{DraftSource, reference_targets},
    editor_id_preview, open_plugin, read_plugin, resolve_relative_reference,
    string_files::StringKind,
};
use std::{
    io::{self, BufReader, Seek, SeekFrom},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Records of the target type examined in one search, across all plugins.
const MAX_SEARCHED: usize = 100_000;
const MAX_SUGGESTIONS: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferenceSuggestion {
    pub plugin: String,
    /// Empty when the record has no EditorID.
    pub editor_id: String,
    /// The in-game name, when the plugin stores it as readable text.
    pub name: Option<String>,
    pub raw: u32,
}

#[derive(Debug)]
pub struct ReferenceSuggestions {
    pub matches: Vec<ReferenceSuggestion>,
    pub incomplete: bool,
    pub failed_plugins: Vec<(String, String)>,
    pub skipped_records: usize,
    /// Names held in a localized plugin's string files are not searched.
    pub localized_names_skipped: bool,
}

/// A record that can be offered, with the texts it is found by.
#[derive(Debug)]
struct Target {
    /// Position in `ReferenceTargets::plugins`.
    plugin: usize,
    editor_id: String,
    name: Option<String>,
    /// Lowercase copies, so that typing does not convert every text again.
    editor_id_key: String,
    name_key: Option<String>,
    /// `None` when the record's own FormID cannot be resolved.
    raw: Option<u32>,
}

/// Every record a reference field may point to, read once so that a search while
/// typing needs no file access.
#[derive(Debug)]
pub struct ReferenceTargets {
    plugins: Vec<String>,
    targets: Vec<Target>,
    incomplete: bool,
    failed_plugins: Vec<(String, String)>,
    skipped_records: usize,
    localized_names_skipped: bool,
}

/// Search the source and its existing masters. Overrides are not proposed as origins.
pub fn search_reference_suggestions(
    root: &Path,
    source: &DraftSource,
    subrecord: [u8; 4],
    query: &str,
    cancel: &AtomicBool,
) -> io::Result<ReferenceSuggestions> {
    let needle = query.trim();
    if needle.is_empty() || needle.len() > 128 || needle.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "reference search requires 1–128 bytes of text",
        ));
    }
    Ok(load_reference_targets(root, source, subrecord, cancel)?.find(needle))
}

/// Read the records of the field's target type from the source and its masters.
pub fn load_reference_targets(
    root: &Path,
    source: &DraftSource,
    subrecord: [u8; 4],
    cancel: &AtomicBool,
) -> io::Result<ReferenceTargets> {
    let _timer = crate::logs::timer("list records to link", "");
    let expected = reference_targets(source.signature, subrecord);
    if expected.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsupported reference field",
        ));
    }
    if matches!(
        resolve_relative_reference(&source.plugin, 1),
        RelativeReference::InvalidMasters
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid source master list",
        ));
    }
    let (_, current) = read_plugin(
        source.plugin.name.clone(),
        open_plugin(root, &source.plugin.name)?,
    )?;
    if current != source.plugin {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "source master list changed",
        ));
    }
    let mut plugins = vec![source.plugin.name.clone()];
    plugins.extend(source.plugin.masters.iter().cloned());
    let mut found = ReferenceTargets {
        plugins: Vec::new(),
        targets: Vec::new(),
        incomplete: false,
        failed_plugins: Vec::new(),
        skipped_records: 0,
        localized_names_skipped: false,
    };
    let mut searched = 0;
    // Items are looked for by their in-game name as much as by their EditorID.
    let named = expected.len() > 1 || matches!(&expected[0], b"ARMO" | b"RACE" | b"WEAP");
    for (position, name) in plugins.iter().enumerate() {
        let slot = if position == 0 {
            source.plugin.masters.len()
        } else {
            position - 1
        };
        let mut texts = None;
        let visit = visit_type(
            root,
            name,
            expected,
            cancel,
            |raw, flags, context, details| {
                if searched == MAX_SEARCHED {
                    found.incomplete = true;
                    return false;
                }
                searched += 1;
                let Some(details) = details else {
                    found.skipped_records += 1;
                    found.incomplete = true;
                    return true;
                };
                if flags & 0x20 != 0 {
                    return true;
                }
                let full = if !named {
                    None
                } else if context.localized {
                    let texts = texts.get_or_insert_with(|| {
                        crate::string_files::texts(root, name, StringKind::Strings)
                    });
                    if texts.is_none() {
                        found.localized_names_skipped = true;
                    }
                    texts.as_ref().and_then(|texts| {
                        let id = string_id(&details)?;
                        texts.get(&id).filter(|text| shown(text)).cloned()
                    })
                } else {
                    display_name(&details)
                };
                // Overrides belong to an earlier master and are not proposed as origins.
                let raw = match resolve_relative_reference(context, raw) {
                    RelativeReference::Slot { plugin, object_id }
                        if object_id != 0 && plugin.eq_ignore_ascii_case(name) =>
                    {
                        Some(((slot as u32) << 24) | object_id)
                    }
                    RelativeReference::Slot { object_id, .. } if object_id != 0 => return true,
                    _ => None,
                };
                let editor_id = details
                    .editor_id
                    .as_deref()
                    .map(editor_id_preview)
                    .unwrap_or_default();
                found.targets.push(Target {
                    plugin: position,
                    editor_id_key: editor_id.to_lowercase(),
                    name_key: full.as_ref().map(|full| full.to_lowercase()),
                    editor_id,
                    name: full,
                    raw,
                });
                true
            },
        );
        match visit {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            Err(error) => {
                found.incomplete = true;
                found.failed_plugins.push((name.clone(), error.to_string()));
            }
        }
    }
    found.plugins = plugins;
    Ok(found)
}

/// The ID that stands for the name of a record of a localized plugin.
fn string_id(details: &sesp_format::RecordDetails) -> Option<u32> {
    let index = details
        .subrecords
        .iter()
        .position(|item| item.signature == *b"FULL")?;
    let bytes = details.subrecord_bytes(index)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

impl ReferenceTargets {
    /// Best matches first: the FormID, then a whole EditorID or name, then texts that
    /// start with the query, then the rest. Empty text lists everything up to the cap.
    pub fn find(&self, query: &str) -> ReferenceSuggestions {
        let needle = query.trim().to_lowercase();
        let form_id = FormIdQuery::parse(&needle);
        let mut incomplete = self.incomplete;
        let mut hits = Vec::new();
        for target in &self.targets {
            let texts = [Some(&target.editor_id_key), target.name_key.as_ref()];
            let texts = texts.into_iter().flatten();
            let rank = texts
                .filter_map(|text| {
                    if !needle.is_empty() && *text == needle {
                        Some(1)
                    } else if text.starts_with(&needle) {
                        Some(2)
                    } else {
                        text.contains(&needle).then_some(3)
                    }
                })
                .min();
            let Some(raw) = target.raw else {
                incomplete |= rank.is_some();
                continue;
            };
            let rank = if form_id.is_some_and(|wanted| wanted.matches(raw)) {
                Some(0)
            } else {
                rank
            };
            if let Some(rank) = rank {
                hits.push((rank, raw, target));
            }
        }
        hits.sort_by_key(|(rank, ..)| *rank);
        incomplete |= hits.len() > MAX_SUGGESTIONS;
        hits.truncate(MAX_SUGGESTIONS);
        let hits = hits.into_iter().map(|(_, raw, target)| (raw, target));
        self.suggestions(hits, incomplete)
    }

    /// Every record the field may point to, in EditorID order as SSEEdit lists them.
    /// Records without an EditorID come last, by FormID.
    pub fn all(&self) -> ReferenceSuggestions {
        let mut hits: Vec<_> = self
            .targets
            .iter()
            .filter_map(|target| Some((target.raw?, target)))
            .collect();
        hits.sort_by_key(|(raw, target)| {
            let key = &target.editor_id_key;
            (key.is_empty(), key.clone(), *raw)
        });
        let unresolved = hits.len() < self.targets.len();
        self.suggestions(hits.into_iter(), self.incomplete || unresolved)
    }

    fn suggestions<'a>(
        &self,
        hits: impl Iterator<Item = (u32, &'a Target)>,
        incomplete: bool,
    ) -> ReferenceSuggestions {
        ReferenceSuggestions {
            matches: hits
                .map(|(raw, target)| ReferenceSuggestion {
                    plugin: self.plugins[target.plugin].clone(),
                    editor_id: target.editor_id.clone(),
                    name: target.name.clone(),
                    raw,
                })
                .collect(),
            incomplete,
            failed_plugins: self.failed_plugins.clone(),
            skipped_records: self.skipped_records,
            localized_names_skipped: self.localized_names_skipped,
        }
    }
}

/// A query that can be read as a FormID: up to six hexadecimal digits name an object
/// ID in any plugin, seven or eight the file-relative FormID the editor displays.
#[derive(Clone, Copy)]
enum FormIdQuery {
    Object(u32),
    Raw(u32),
}

impl FormIdQuery {
    fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix("0x").unwrap_or(text);
        if digits.is_empty() || digits.len() > 8 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        Some(if digits.len() > 6 {
            Self::Raw(value)
        } else {
            Self::Object(value)
        })
    }

    fn matches(self, raw: u32) -> bool {
        match self {
            Self::Object(object) => raw & 0x00FF_FFFF == object,
            Self::Raw(wanted) => raw == wanted,
        }
    }
}

/// The non-localized FULL text, if it is non-empty UTF-8.
fn display_name(details: &sesp_format::RecordDetails) -> Option<String> {
    let index = details
        .subrecords
        .iter()
        .position(|item| item.signature == *b"FULL")?;
    let bytes = details.subrecord_bytes(index)?.strip_suffix(&[0])?;
    let text = std::str::from_utf8(bytes).ok()?;
    shown(text).then(|| text.to_owned())
}

/// Whether a text fits a list of names.
fn shown(text: &str) -> bool {
    !text.is_empty() && text.len() <= 512 && !text.chars().any(char::is_control)
}

/// Visit every record of one type. An unreadable record is `None` to the visitor.
/// Other top-level groups are skipped by their size, so a large master does not have
/// to be indexed; damage inside those groups is therefore not noticed here.
/// Returns `false` when the visitor asked to stop.
fn visit_type(
    root: &Path,
    name: &str,
    signatures: &[[u8; 4]],
    cancel: &AtomicBool,
    mut visit: impl FnMut(u32, u32, &crate::Plugin, Option<sesp_format::RecordDetails>) -> bool,
) -> io::Result<bool> {
    const HEADER: u64 = sesp_format::RECORD_HEADER_SIZE as u64;
    let mut file = BufReader::new(open_plugin(root, name)?);
    let length = file.get_ref().metadata()?.len();
    let (header, context) = read_plugin(name.to_owned(), &mut file)?;
    let mut position = HEADER + u64::from(header.payload_size);
    file.seek(SeekFrom::Start(position))?;
    while position < length {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "search cancelled",
            ));
        }
        let node = sesp_format::read_node_header(&mut file)?;
        let next = match &node {
            // Enter the wanted group; its records follow directly.
            sesp_format::NodeHeader::Group {
                label,
                group_type: 0,
                ..
            } if signatures.contains(label) => position + HEADER,
            sesp_format::NodeHeader::Group { total_size, .. } => position + u64::from(*total_size),
            sesp_format::NodeHeader::Record { payload_size, .. } => {
                position + HEADER + u64::from(*payload_size)
            }
        };
        if next > length || next < position + HEADER {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "record exceeds the plugin file",
            ));
        }
        if let sesp_format::NodeHeader::Record {
            signature: actual,
            form_id,
            flags,
            ..
        } = &node
            && signatures.contains(actual)
        {
            let details = sesp_format::read_record_details(&mut file, &node).ok();
            if !visit(*form_id, *flags, &context, details) {
                return Ok(false);
            }
        }
        let here = file.stream_position()?;
        file.seek_relative(next as i64 - here as i64)?;
        position = next;
    }
    Ok(true)
}

/// Look up a few records of one type by object ID. Other top-level groups are
/// skipped by their size, so a large master does not have to be indexed.
fn find_labels(
    root: &Path,
    plugin: &str,
    signature: [u8; 4],
    targets: &[(u32, u32)],
    cancel: &AtomicBool,
    names: &mut std::collections::HashMap<u32, String>,
) -> io::Result<()> {
    const HEADER: u64 = sesp_format::RECORD_HEADER_SIZE as u64;
    let mut file = BufReader::new(open_plugin(root, plugin)?);
    let length = file.get_ref().metadata()?.len();
    let (header, context) = read_plugin(plugin.to_owned(), &mut file)?;
    let mut position = HEADER + u64::from(header.payload_size);
    file.seek(SeekFrom::Start(position))?;
    let mut left: Vec<_> = targets.to_vec();
    while position < length && !left.is_empty() {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "search cancelled",
            ));
        }
        let node = sesp_format::read_node_header(&mut file)?;
        let next = match &node {
            // Enter the wanted group; its records follow directly.
            sesp_format::NodeHeader::Group {
                label,
                group_type: 0,
                ..
            } if *label == signature => position + HEADER,
            sesp_format::NodeHeader::Group { total_size, .. } => position + u64::from(*total_size),
            sesp_format::NodeHeader::Record {
                signature: actual,
                payload_size,
                form_id,
                ..
            } => {
                let next = position + HEADER + u64::from(*payload_size);
                if *actual == signature
                    && let RelativeReference::Slot {
                        plugin: owner,
                        object_id,
                    } = resolve_relative_reference(&context, *form_id)
                    && owner.eq_ignore_ascii_case(plugin)
                    && left.iter().any(|(_, object)| *object == object_id)
                {
                    let id = sesp_format::record_editor_id(&mut file, &node)
                        .ok()
                        .flatten();
                    left.retain(|(raw, object)| {
                        if *object == object_id
                            && let Some(id) = &id
                        {
                            names.insert(*raw, editor_id_preview(id));
                        }
                        *object != object_id
                    });
                    file.seek(SeekFrom::Start(position + HEADER))?;
                }
                next
            }
        };
        if next > length {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "record exceeds the plugin file",
            ));
        }
        file.seek_relative((next - position - HEADER) as i64)?;
        position = next;
    }
    Ok(())
}

/// EditorIDs of existing references, for showing names next to raw FormIDs. A target
/// that cannot be resolved or read is returned with no name.
pub fn reference_labels(
    root: &Path,
    source: &DraftSource,
    signature: [u8; 4],
    raws: &[u32],
    cancel: &AtomicBool,
) -> io::Result<Vec<(u32, Option<String>)>> {
    use std::collections::{BTreeMap, HashMap};
    let mut wanted: BTreeMap<&str, Vec<(u32, u32)>> = BTreeMap::new();
    for raw in raws {
        if let RelativeReference::Slot { plugin, object_id } =
            resolve_relative_reference(&source.plugin, *raw)
        {
            wanted.entry(plugin).or_default().push((*raw, object_id));
        }
    }
    let mut names = HashMap::new();
    for (plugin, targets) in wanted {
        if let Err(error) = find_labels(root, plugin, signature, &targets, cancel, &mut names)
            && error.kind() == io::ErrorKind::Interrupted
        {
            return Err(error);
        }
    }
    Ok(raws
        .iter()
        .map(|raw| (*raw, names.get(raw).cloned()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Plugin, RecordLocation};

    fn record(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
        let mut b = vec![0; 24];
        b[..4].copy_from_slice(sig);
        b[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        b[12..16].copy_from_slice(&id.to_le_bytes());
        b.extend_from_slice(payload);
        b
    }
    fn edid(text: &str) -> Vec<u8> {
        let mut b = b"EDID".to_vec();
        b.extend_from_slice(&((text.len() + 1) as u16).to_le_bytes());
        b.extend_from_slice(text.as_bytes());
        b.push(0);
        b
    }
    fn fixture() -> (tempfile::TempDir, DraftSource) {
        let dir = tempfile::tempdir().unwrap();
        let mut master = record(b"TES4", 0, &[]);
        master.extend(record(b"ARMA", 0x800, &edid("BootsMaster")));
        master.extend(record(b"MISC", 0x801, &edid("BootsMisc")));
        std::fs::write(dir.path().join("master.esm"), master).unwrap();
        let mut source = record(
            b"TES4",
            0,
            b"MAST\x0b\x00master.esm\0DATA\x08\x00\0\0\0\0\0\0\0\0",
        );
        source.extend(record(b"ARMA", 0x01000810, &edid("BootsOwn")));
        source.extend(record(b"ARMA", 0x00000800, &edid("BootsOverride")));
        std::fs::write(dir.path().join("source.esp"), source).unwrap();
        let draft = DraftSource {
            plugin: Plugin {
                name: "source.esp".into(),
                masters: vec!["master.esm".into()],
                localized: false,
            },
            signature: *b"ARMO",
            location: RecordLocation {
                raw_form_id: 0x01000800,
                offset: 0,
                flags: 0,
            },
        };
        (dir, draft)
    }

    #[test]
    fn matches_only_typed_origins_and_maps_master_slots() {
        let (dir, source) = fixture();
        let result = search_reference_suggestions(
            dir.path(),
            &source,
            *b"MODL",
            "boots",
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(!result.incomplete);
        assert_eq!(
            result.matches,
            [
                ReferenceSuggestion {
                    plugin: "source.esp".into(),
                    editor_id: "BootsOwn".into(),
                    name: None,
                    raw: 0x01000810
                },
                ReferenceSuggestion {
                    plugin: "master.esm".into(),
                    editor_id: "BootsMaster".into(),
                    name: None,
                    raw: 0x800
                },
            ]
        );
        assert!(
            search_reference_suggestions(
                dir.path(),
                &source,
                *b"BAD!",
                "x",
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert!(
            search_reference_suggestions(
                dir.path(),
                &source,
                *b"MODL",
                "",
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert!(
            search_reference_suggestions(
                dir.path(),
                &source,
                *b"MODL",
                "x",
                &AtomicBool::new(true)
            )
            .is_err()
        );
        let mut changed = source.clone();
        changed.plugin.masters.clear();
        assert!(
            search_reference_suggestions(
                dir.path(),
                &changed,
                *b"MODL",
                "x",
                &AtomicBool::new(false)
            )
            .is_err()
        );
        std::fs::remove_file(dir.path().join("master.esm")).unwrap();
        let partial = search_reference_suggestions(
            dir.path(),
            &source,
            *b"MODL",
            "boots",
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(partial.incomplete);
        assert!(!partial.failed_plugins.is_empty());
    }

    #[test]
    fn malformed_record_origin_marks_results_incomplete() {
        let (dir, source) = fixture();
        let path = dir.path().join("source.esp");
        let mut data = std::fs::read(&path).unwrap();
        data.extend(record(b"ARMA", 0x04000800, &edid("BootsInvalid")));
        std::fs::write(path, data).unwrap();
        let found = search_reference_suggestions(
            dir.path(),
            &source,
            *b"MODL",
            "boots",
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(found.incomplete);
        assert!(
            !found
                .matches
                .iter()
                .any(|hit| hit.editor_id == "BootsInvalid")
        );
    }

    #[test]
    fn caps_results_and_omits_deleted_targets() {
        let (dir, source) = fixture();
        let mut data = std::fs::read(dir.path().join("master.esm")).unwrap();
        data[32] = 0x20;
        for id in 0x1000..0x1040 {
            data.extend(record(b"ARMA", id, &edid("BootsMany")));
        }
        std::fs::write(dir.path().join("master.esm"), data).unwrap();
        let result = search_reference_suggestions(
            dir.path(),
            &source,
            *b"MODL",
            "boots",
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result.matches.len(), 50);
        assert!(result.incomplete);
        assert!(
            !result
                .matches
                .iter()
                .any(|hit| hit.editor_id == "BootsMaster")
        );
    }

    fn full(text: &[u8]) -> Vec<u8> {
        let mut b = b"FULL".to_vec();
        b.extend_from_slice(&((text.len() + 1) as u16).to_le_bytes());
        b.extend_from_slice(text);
        b.push(0);
        b
    }
    fn search(
        dir: &Path,
        source: &DraftSource,
        field: &[u8; 4],
        query: &str,
    ) -> ReferenceSuggestions {
        search_reference_suggestions(dir, source, *field, query, &AtomicBool::new(false)).unwrap()
    }
    fn raws(found: &ReferenceSuggestions) -> Vec<u32> {
        found.matches.iter().map(|hit| hit.raw).collect()
    }

    #[test]
    fn finds_by_form_id_including_records_without_editor_id() {
        let (dir, source) = fixture();
        let path = dir.path().join("source.esp");
        let mut data = std::fs::read(&path).unwrap();
        data.extend(record(b"ARMA", 0x01000ABC, &[]));
        std::fs::write(path, data).unwrap();
        for query in ["abc", "000ABC", "0x1000abc", "01000ABC"] {
            let found = search(dir.path(), &source, b"MODL", query);
            assert_eq!(raws(&found), [0x01000ABC], "{query}");
            assert_eq!(found.matches[0].editor_id, "");
        }
        assert_eq!(
            raws(&search(dir.path(), &source, b"MODL", "00000800")),
            [0x800]
        );
        assert!(
            search(dir.path(), &source, b"MODL", "02000800")
                .matches
                .is_empty()
        );
        assert!(
            search(dir.path(), &source, b"MODL", "0x")
                .matches
                .is_empty()
        );
        assert!(
            search(dir.path(), &source, b"MODL", "123456789")
                .matches
                .is_empty()
        );
    }

    #[test]
    fn form_id_hit_survives_the_suggestion_cap() {
        let (dir, source) = fixture();
        let path = dir.path().join("master.esm");
        let mut data = std::fs::read(&path).unwrap();
        for id in 0x1000..0x1040 {
            data.extend(record(b"ARMA", id, &edid("Add")));
        }
        data.extend(record(b"ARMA", 0xADD, &edid("Other")));
        std::fs::write(path, data).unwrap();
        let found = search(dir.path(), &source, b"MODL", "add");
        assert_eq!(found.matches.len(), 50);
        assert_eq!(found.matches[0].raw, 0xADD);
        assert!(found.incomplete);
    }

    #[test]
    fn finds_by_name_and_reports_names_it_cannot_search() {
        let (dir, source) = fixture();
        let path = dir.path().join("source.esp");
        let mut data = std::fs::read(&path).unwrap();
        let mut named = edid("RaceA");
        named.extend(full("Nord 노르드".as_bytes()));
        data.extend(record(b"RACE", 0x01000900, &named));
        data.extend(record(b"RACE", 0x01000901, &full(&[0xff, 0xfe])));
        data.extend(record(b"RACE", 0x01000902, &full(b"Nordic only")));
        std::fs::write(&path, data).unwrap();
        let found = search(dir.path(), &source, b"RNAM", "nord");
        assert_eq!(raws(&found), [0x01000900, 0x01000902]);
        assert_eq!(found.matches[0].name.as_deref(), Some("Nord 노르드"));
        assert!(!found.localized_names_skipped);
        assert_eq!(
            raws(&search(dir.path(), &source, b"RNAM", "노르")),
            [0x01000900]
        );
        assert!(
            search_reference_suggestions(
                dir.path(),
                &source,
                *b"RNAM",
                "a\u{7}",
                &AtomicBool::new(false)
            )
            .is_err()
        );

        // A localized master stores string IDs in FULL; only its EditorIDs match.
        let mut master = record(b"TES4", 0, &[]);
        master[8] = 0x80;
        let mut localized = edid("RaceLocalized");
        localized.extend(full(b"Nord"));
        master.extend(record(b"RACE", 0x950, &localized));
        std::fs::write(dir.path().join("master.esm"), master).unwrap();
        let found = search(dir.path(), &source, b"RNAM", "racelocalized");
        assert_eq!(raws(&found), [0x950]);
        assert_eq!(found.matches[0].name, None);
        assert!(found.localized_names_skipped);
    }

    #[test]
    fn localized_names_are_searched_when_their_string_file_is_there() {
        let (dir, source) = fixture();
        let mut master = record(b"TES4", 0, &[]);
        master[8] = 0x80;
        for (id, string) in [(0x950, 1u32), (0x951, 2)] {
            let mut race = edid(&format!("Race{id:X}"));
            race.extend([b"FULL".as_slice(), &[4, 0], &string.to_le_bytes()].concat());
            master.extend(record(b"RACE", id, &race));
        }
        std::fs::write(dir.path().join("master.esm"), master).unwrap();
        // String 1 is a name; string 2 is not in the file.
        let table = [
            &1u32.to_le_bytes()[..],
            &5u32.to_le_bytes(),
            &1u32.to_le_bytes(),
            &0u32.to_le_bytes(),
            b"Nord\0",
        ]
        .concat();
        std::fs::create_dir(dir.path().join("Strings")).unwrap();
        std::fs::write(dir.path().join("Strings/master_english.strings"), table).unwrap();
        let found = search(dir.path(), &source, b"RNAM", "nord");
        assert_eq!(raws(&found), [0x950]);
        assert_eq!(found.matches[0].name.as_deref(), Some("Nord"));
        assert!(!found.localized_names_skipped);
    }

    #[test]
    fn loaded_targets_are_ranked_and_searched_without_the_files() {
        let (dir, source) = fixture();
        let path = dir.path().join("source.esp");
        let mut data = std::fs::read(&path).unwrap();
        for (id, name) in [(0x900, "MyBoots"), (0x901, "Boots"), (0x902, "Gloves")] {
            data.extend(record(b"ARMA", 0x0100_0000 | id, &edid(name)));
        }
        std::fs::write(&path, data).unwrap();
        let load = |cancel| {
            load_reference_targets(dir.path(), &source, *b"MODL", &AtomicBool::new(cancel))
        };
        assert_eq!(load(true).unwrap_err().kind(), io::ErrorKind::Interrupted);
        let targets = load(false).unwrap();
        std::fs::remove_file(&path).unwrap();
        let names = |query: &str| -> Vec<String> {
            let found = targets.find(query);
            assert!(!found.incomplete);
            found.matches.into_iter().map(|hit| hit.editor_id).collect()
        };
        assert_eq!(
            names(" BOOTS "),
            ["Boots", "BootsOwn", "BootsMaster", "MyBoots"]
        );
        assert_eq!(names("902"), ["Gloves"]);
        assert_eq!(names("").len(), 5);
        assert!(names("nothing").is_empty());
    }

    #[test]
    fn other_groups_are_skipped_by_size() {
        let (dir, source) = fixture();
        let group = |label: &[u8; 4], size: u32, content: &[u8]| {
            let mut out = b"GRUP".to_vec();
            out.extend(size.wrapping_add(24).to_le_bytes());
            out.extend(label);
            out.extend([0; 12]);
            out.extend(content);
            out
        };
        let addon = record(b"ARMA", 0x850, &edid("BootsGrouped"));
        let mut master = record(b"TES4", 0, &[]);
        // Not a readable record, which only an index of everything would notice.
        master.extend(group(b"CELL", 30, &[0xFF; 30]));
        master.extend(group(b"ARMA", addon.len() as u32, &addon));
        let path = dir.path().join("master.esm");
        std::fs::write(&path, &master).unwrap();
        let found = search(dir.path(), &source, b"MODL", "grouped");
        assert_eq!(raws(&found), [0x850]);
        assert!(!found.incomplete);
        // A group that claims more than the file, or less than its header, is refused.
        for size in [u32::MAX - 24, u32::MAX - 23] {
            let mut damaged = master.clone();
            damaged.extend(group(b"ZZZZ", size, &[]));
            std::fs::write(&path, damaged).unwrap();
            let found = search(dir.path(), &source, b"MODL", "grouped");
            assert!(found.incomplete);
            assert_eq!(found.failed_plugins.len(), 1);
        }
    }

    #[test]
    fn labels_skip_other_groups_and_survive_damage() {
        let group = |label: &[u8; 4], content: Vec<u8>| {
            let mut out = b"GRUP".to_vec();
            out.extend((content.len() as u32 + 24).to_le_bytes());
            out.extend(label);
            out.extend([0; 12]);
            out.extend(content);
            out
        };
        let named = |sig: &[u8; 4], id: u32, name: &[u8]| {
            let mut payload = b"EDID".to_vec();
            payload.extend((name.len() as u16).to_le_bytes());
            payload.extend(name);
            record(sig, id, &payload)
        };
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = record(b"TES4", 0, &[]);
        // Same object ID in another group must not be mistaken for the target.
        bytes.extend(group(b"ARMO", named(b"ARMO", 0x801, b"Wrong\0")));
        let mut keywords = named(b"KYWD", 0x801, b"First\0");
        keywords.extend(named(b"KYWD", 0x802, b"Second\0"));
        bytes.extend(group(b"KYWD", keywords));
        let path = dir.path().join("a.esp");
        std::fs::write(&path, &bytes).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                name: "a.esp".into(),
                masters: Vec::new(),
                localized: false,
            },
            location: RecordLocation {
                raw_form_id: 1,
                offset: 0,
                flags: 0,
            },
            signature: *b"ARMO",
        };
        let read = |cancel: bool| {
            reference_labels(
                dir.path(),
                &source,
                *b"KYWD",
                &[0x801, 0x802, 0x803],
                &AtomicBool::new(cancel),
            )
        };
        let expected = vec![
            (0x801, Some("First".to_owned())),
            (0x802, Some("Second".to_owned())),
            (0x803, None),
        ];
        assert_eq!(read(false).unwrap(), expected);
        assert_eq!(read(true).unwrap_err().kind(), io::ErrorKind::Interrupted);
        // A truncated last record keeps the names found before it.
        bytes.truncate(bytes.len() - 3);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(read(false).unwrap()[0], expected[0]);
    }

    #[test]
    fn record_header_is_read_and_its_identity_checked() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = record(b"ARMO", 0x800, &[1, 2, 3]);
        bytes[16..24].copy_from_slice(&[1, 2, 3, 4, 44, 0, 5, 6]);
        std::fs::write(dir.path().join("a.esp"), &bytes).unwrap();
        let mut location = RecordLocation {
            raw_form_id: 0x800,
            offset: 0,
            flags: 0,
        };
        let info = crate::record_header_info(dir.path(), "a.esp", *b"ARMO", &location).unwrap();
        assert_eq!((info.data_size, info.version.form_version), (3, 44));
        assert_eq!(info.version.version_control, [1, 2, 3, 4]);
        assert_eq!(info.version.version_control_2, [5, 6]);
        location.raw_form_id = 0x801;
        assert!(crate::record_header_info(dir.path(), "a.esp", *b"ARMO", &location).is_err());
    }
}
