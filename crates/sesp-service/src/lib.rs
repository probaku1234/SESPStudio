//! Application-level selection validation, independent of the UI.

pub mod assets;
pub mod draft;
pub mod draft_export;
mod game_files;
mod hierarchy;
pub mod labels;
pub mod logs;
mod places;
mod string_files;
pub use string_files::{localized_text, refused_string_file, set_string_language};
pub mod query;
pub mod reference_search;
pub mod referrers;
pub use hierarchy::{Folder, Hierarchy, TreeItem, TreeNode};
pub use places::{Place, group_labels, row_labels};
mod session;
pub mod settings;

pub use game_files::is_game_file;
pub use sesp_format::{RecordDetails, SubrecordInfo};
pub use sesp_schema::definitions::{Condition, ConditionValue, condition};
pub use sesp_schema::link_list;

/// The choices of a field that is set by picking them, not by typing a number.
pub struct Choices {
    pub field: &'static str,
    pub names: &'static [(u32, &'static str)],
    /// Each name is a bit that is set or clear on its own.
    pub flags: bool,
    /// Where the value is in the subrecord, and how many bytes it takes.
    pub offset: usize,
    pub width: usize,
}

/// The fields of a subrecord that are set by picking. Only head parts and NPCs so far.
pub fn field_choices(record: [u8; 4], subrecord: [u8; 4]) -> Vec<Choices> {
    use sesp_schema::definitions::{Data, Edit, Kind, subrecord as described};
    if !matches!(&record, b"HDPT" | b"NPC_") && (&record, &subrecord) != (b"TXST", b"DODT") {
        return Vec::new();
    }
    let Some(Data::Struct { fields, .. }) = described(record, subrecord).map(|found| found.data)
    else {
        return Vec::new();
    };
    let chosen = |field: &sesp_schema::definitions::Field| {
        let (names, flags, width) = match field.kind {
            Kind::Flags8(names) => (names, true, 1),
            Kind::Flags16(names) => (names, true, 2),
            Kind::Flags32(names) => (names, true, 4),
            Kind::Enum8(names) => (names, false, 1),
            Kind::Enum32(names) => (names, false, 4),
            _ => return None,
        };
        (field.edit != Edit::Locked).then_some(Choices {
            field: field.name,
            names,
            flags,
            offset: field.offset,
            width,
        })
    };
    fields.iter().filter_map(chosen).collect()
}
pub use sesp_schema::{
    Decoded, DecodedField, Value as SchemaValue, by_player_level, editable_numeric_fields,
    editable_text_field, is_editable_text_layout,
};
pub use session::{
    SessionPlugin, SessionState, discard_session, discard_session_plugin, missing_masters,
    session_marks, session_plugins, session_state, session_versions,
};

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// One visible plugin and its required masters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub name: String,
    pub masters: Vec<String>,
    /// Whether FULL fields use external string IDs.
    pub localized: bool,
}

/// A raw file-relative reference, interpreted using the source header only.
#[derive(Debug, PartialEq, Eq)]
pub enum RelativeReference<'a> {
    Null,
    Slot { plugin: &'a str, object_id: u32 },
    InvalidIndex(u8),
    InvalidMasters,
}

/// Interpret master slot and local object ID without claiming the record exists,
/// resolving overrides, or assigning a runtime load-order FormID.
pub fn resolve_relative_reference(plugin: &Plugin, raw: u32) -> RelativeReference<'_> {
    if raw == 0 {
        return RelativeReference::Null;
    }
    if plugin.name.is_empty() || plugin.masters.len() >= 255 {
        return RelativeReference::InvalidMasters;
    }
    let mut seen = HashSet::new();
    if plugin.masters.iter().any(|master| {
        master.is_empty()
            || master.eq_ignore_ascii_case(&plugin.name)
            || !seen.insert(master.to_lowercase())
    }) {
        return RelativeReference::InvalidMasters;
    }
    let index = (raw >> 24) as u8;
    if index == 0xff {
        return RelativeReference::InvalidIndex(index);
    }
    let index_usize = usize::from(index);
    let target = if index_usize == plugin.masters.len() {
        Some(plugin.name.as_str())
    } else {
        plugin.masters.get(index_usize).map(String::as_str)
    };
    match target {
        Some(plugin) => RelativeReference::Slot {
            plugin,
            object_id: raw & 0x00ff_ffff,
        },
        None => RelativeReference::InvalidIndex(index),
    }
}

/// Validates registry installation candidates without opening plugin files.
/// Multiple distinct valid installations are ambiguous and are not selected.
pub fn game_data_candidate(roots: &[PathBuf]) -> io::Result<Option<PathBuf>> {
    let mut chosen: Option<PathBuf> = None;
    for root in roots {
        let data = root.join("Data");
        if !root.join("SkyrimSE.exe").is_file() || !data.is_dir() {
            continue;
        }
        if let Some(existing) = &chosen {
            if !existing
                .to_string_lossy()
                .eq_ignore_ascii_case(&data.to_string_lossy())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "multiple game installations found",
                ));
            }
        } else {
            chosen = Some(data);
        }
    }
    Ok(chosen)
}

/// Discovery result for a visible plugin. A failed header remains visible but
/// cannot participate in dependency selection.
#[derive(Debug)]
pub struct ScannedPlugin {
    pub name: String,
    pub metadata: io::Result<(sesp_format::PluginHeader, Plugin)>,
}

/// Counts from a structural scan; record contents are not decoded.
#[derive(Debug, PartialEq, Eq)]
pub struct InspectionSummary {
    pub records: usize,
    pub groups: usize,
    pub types: Vec<RecordTypeIndex>,
    /// Cells and worlds with what they hold.
    pub tree: hierarchy::Hierarchy,
    /// The parts of the file that hold what is in a cell, in file order.
    pub(crate) cells: Vec<CellGroup>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CellGroup {
    start: u64,
    end: u64,
    cell: u32,
}

impl InspectionSummary {
    /// The FormID of the cell that holds what is at this file offset.
    fn cell_of(&self, offset: u64) -> Option<u32> {
        let after = self.cells.partition_point(|group| group.start < offset);
        let group = self.cells.get(after.checked_sub(1)?)?;
        (offset < group.end).then_some(group.cell)
    }
}

/// Raw file-relative identity and location. No load-order resolution is implied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordLocation {
    pub raw_form_id: u32,
    pub offset: u64,
    pub flags: u32,
}

/// One signature and its records in file order.
#[derive(Debug, PartialEq, Eq)]
pub struct RecordTypeIndex {
    pub signature: [u8; 4],
    pub records: Vec<RecordLocation>,
    by_form_id: Vec<(u32, usize)>,
}

impl RecordTypeIndex {
    fn new(signature: [u8; 4], records: Vec<RecordLocation>) -> Self {
        let mut by_form_id: Vec<_> = records
            .iter()
            .enumerate()
            .map(|(i, item)| (item.raw_form_id, i))
            .collect();
        by_form_id.sort_unstable();
        Self {
            signature,
            records,
            by_form_id,
        }
    }

    /// Matching indices in file order, including duplicates, in logarithmic lookup time.
    pub fn matching_raw_id(&self, raw_id: u32) -> &[(u32, usize)] {
        let start = self.by_form_id.partition_point(|item| item.0 < raw_id);
        let end = self.by_form_id.partition_point(|item| item.0 <= raw_id);
        &self.by_form_id[start..end]
    }
}

/// Parse a raw hexadecimal file-relative ID. An empty search means no filter.
pub fn parse_raw_form_id(query: &str) -> Result<Option<u32>, &'static str> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(None);
    }
    let digits = query
        .strip_prefix("0x")
        .or_else(|| query.strip_prefix("0X"))
        .unwrap_or(query);
    if digits.is_empty() || digits.len() > 8 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("Enter 1–8 hexadecimal digits, optionally prefixed with 0x");
    }
    u32::from_str_radix(digits, 16)
        .map(Some)
        .map_err(|_| "Invalid raw FormID")
}

/// One exact raw FormID match in a plugin index.
#[derive(Debug, PartialEq, Eq)]
pub struct PluginFormMatch {
    pub type_index: usize,
    pub record_index: usize,
}

/// Results of a bounded, plugin-wide raw FormID lookup.
#[derive(Debug, PartialEq, Eq)]
pub struct PluginFormSearch {
    pub matches: Vec<PluginFormMatch>,
    pub types_searched: usize,
    pub total_types: usize,
    pub limited: bool,
}

/// Find exact file-relative IDs across the already built record-type index.
/// Duplicate IDs remain separate and do not imply target-record validity.
pub fn search_plugin_form_id(index: &InspectionSummary, raw: u32) -> PluginFormSearch {
    const MAX_TYPES: usize = 512;
    const MAX_MATCHES: usize = 10_000;
    let mut result = PluginFormSearch {
        matches: Vec::new(),
        types_searched: 0,
        total_types: index.types.len(),
        limited: false,
    };
    for (type_index, kind) in index.types.iter().take(MAX_TYPES).enumerate() {
        result.types_searched += 1;
        for &(_, record_index) in kind.matching_raw_id(raw) {
            if result.matches.len() == MAX_MATCHES {
                result.limited = true;
                return result;
            }
            result.matches.push(PluginFormMatch {
                type_index,
                record_index,
            });
        }
    }
    result.limited = result.types_searched < result.total_types;
    result
}

/// Inspects a single directly named file under an explicitly selected directory.
/// Symbolic links and path-like names are rejected. No file is modified.
pub fn inspect_plugin(
    root: &Path,
    name: &str,
    cancelled: &AtomicBool,
) -> io::Result<InspectionSummary> {
    let _timer = logs::timer("read plugin", name);
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "inspection cancelled",
        ));
    }
    let file = open_plugin(root, name)?;
    let index = sesp_format::index_plugin_cancellable(BufReader::new(file), 1_000_000, || {
        cancelled.load(Ordering::Relaxed)
    })?;
    summarize_index(index, cancelled)
}

fn summarize_index(
    index: Vec<sesp_format::IndexedNode>,
    cancelled: &AtomicBool,
) -> io::Result<InspectionSummary> {
    let mut cells = Vec::new();
    let mut groups = 0;
    let mut records = 0;
    let mut types: BTreeMap<[u8; 4], Vec<RecordLocation>> = BTreeMap::new();
    for node in &index {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "inspection cancelled",
            ));
        }
        match node.header {
            sesp_format::NodeHeader::Group {
                total_size,
                label,
                group_type,
            } => {
                groups += 1;
                // Group type 6 holds the children of the cell named by its label.
                if group_type == 6 {
                    cells.push(CellGroup {
                        start: node.offset,
                        end: node.offset + u64::from(total_size),
                        cell: u32::from_le_bytes(label),
                    });
                }
            }
            sesp_format::NodeHeader::Record {
                signature,
                form_id,
                flags,
                ..
            } => {
                records += 1;
                types.entry(signature).or_default().push(RecordLocation {
                    raw_form_id: form_id,
                    offset: node.offset,
                    flags,
                });
            }
        }
    }
    let mut indexed_types = Vec::with_capacity(types.len());
    for (signature, records) in types {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "inspection cancelled",
            ));
        }
        indexed_types.push(RecordTypeIndex::new(signature, records));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "inspection cancelled",
        ));
    }
    let kinds: Vec<_> = indexed_types.iter().map(|kind| kind.signature).collect();
    Ok(InspectionSummary {
        tree: hierarchy::build(&index, &kinds),
        groups,
        records,
        types: indexed_types,
        cells,
    })
}

/// Index and read a plugin header from the same opened file.
fn inspect_plugin_with_context(
    root: &Path,
    name: &str,
    cancelled: &AtomicBool,
) -> io::Result<(InspectionSummary, Plugin)> {
    inspect_file(open_plugin(root, name)?, name, cancelled)
}

fn inspect_file(
    file: session::PluginFile,
    name: &str,
    cancelled: &AtomicBool,
) -> io::Result<(InspectionSummary, Plugin)> {
    let mut file = BufReader::new(file);
    let before = file.get_ref().metadata()?;
    let (_, plugin) = read_plugin(name.to_owned(), &mut file)?;
    let nodes = sesp_format::index_plugin_cancellable(&mut file, 1_000_000, || {
        cancelled.load(Ordering::Relaxed)
    })?;
    let summary = summarize_index(nodes, cancelled)?;
    let after = file.get_ref().metadata()?;
    if before.len() != after.len() || before.modified()? != after.modified()? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "plugin changed while indexing",
        ));
    }
    Ok((summary, plugin))
}

/// Open a plugin of this directory: its unsaved content if there is any, else the file.
fn open_plugin(root: &Path, name: &str) -> io::Result<session::PluginFile> {
    match session::content(root, name) {
        Some(content) => Ok(content.into()),
        None => open_plugin_file(root, name),
    }
}

/// Open the file itself, also when the session has other content.
fn open_plugin_file(root: &Path, name: &str) -> io::Result<session::PluginFile> {
    if name.is_empty() || name.contains(['/', '\\', ':']) || name == "." || name == ".." {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a plugin filename",
        ));
    }
    let path = root.join(name);
    let info = fs::symlink_metadata(&path)?;
    if !info.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "plugin is not a regular file",
        ));
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Open the reparse point itself rather than following a substituted link.
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "plugin is not a regular file",
        ));
    }
    Ok(session::PluginFile::Disk(file))
}

/// Reads one previously indexed record, checking its identity again before decoding.
pub fn inspect_record(
    root: &Path,
    name: &str,
    signature: [u8; 4],
    location: &RecordLocation,
) -> io::Result<sesp_format::RecordDetails> {
    let mut file = BufReader::new(open_plugin(root, name)?);
    file.seek(SeekFrom::Start(location.offset))?;
    let header = sesp_format::read_node_header(&mut file)?;
    match &header {
        sesp_format::NodeHeader::Record {
            signature: actual,
            form_id,
            flags,
            ..
        } if *actual == signature
            && *form_id == location.raw_form_id
            && *flags == location.flags => {}
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "record changed; inspect the plugin again",
            ));
        }
    }
    sesp_format::read_record_details(file, &header)
}

/// Read the master list and selected record through the same open file.
/// This is a read-only snapshot; it does not prove that a target record exists.
pub fn inspect_record_with_context(
    root: &Path,
    name: &str,
    signature: [u8; 4],
    location: &RecordLocation,
) -> io::Result<(sesp_format::RecordDetails, Plugin)> {
    let _timer = logs::timer("open record", name);
    let mut file = BufReader::new(open_plugin(root, name)?);
    let before = file.get_ref().metadata()?;
    let (_, plugin) = read_plugin(name.to_owned(), &mut file)?;
    file.seek(SeekFrom::Start(location.offset))?;
    let header = sesp_format::read_node_header(&mut file)?;
    match &header {
        sesp_format::NodeHeader::Record {
            signature: actual,
            form_id,
            flags,
            ..
        } if *actual == signature
            && *form_id == location.raw_form_id
            && *flags == location.flags => {}
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "record changed; inspect the plugin again",
            ));
        }
    }
    let details = sesp_format::read_record_details(&mut file, &header)?;
    let after = file.get_ref().metadata()?;
    if before.len() != after.len() || before.modified()? != after.modified()? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "plugin changed while reading; inspect it again",
        ));
    }
    Ok((details, plugin))
}

fn editor_id_preview(id: &[u8]) -> String {
    let mut preview = id[..id.len().min(128)]
        .iter()
        .flat_map(|byte| std::ascii::escape_default(*byte))
        .map(char::from)
        .collect::<String>();
    if id.len() > 128 {
        preview.push_str("… (truncated)");
    }
    preview
}

/// What a record list shows for one record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordLabel {
    pub editor_id: Option<String>,
    pub name: RecordName,
    /// Said of cells and placed records, which often have no name of their own.
    pub place: Option<Place>,
}

/// The in-game name of a record, taken from its first FULL subrecord.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RecordName {
    #[default]
    None,
    /// Display text. Bytes that are not UTF-8 are shown as replacement characters.
    Text(String),
    /// A localized plugin keeps the text in its string files under this ID.
    Localized(u32),
}

fn record_name(details: &sesp_format::RecordDetails, localized: bool) -> RecordName {
    let bytes = details
        .subrecords
        .iter()
        .position(|item| item.signature == *b"FULL")
        .and_then(|index| details.subrecord_bytes(index));
    let Some(bytes) = bytes else {
        return RecordName::None;
    };
    if localized {
        return match <[u8; 4]>::try_from(bytes).map(u32::from_le_bytes) {
            Ok(id) if id != 0 => RecordName::Localized(id),
            _ => RecordName::None,
        };
    }
    let text = bytes.split(|byte| *byte == 0).next().unwrap_or_default();
    let text: String = String::from_utf8_lossy(&text[..text.len().min(512)])
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if text.is_empty() {
        RecordName::None
    } else {
        RecordName::Text(text)
    }
}

/// Read bounded EditorIDs and names for a record list, in list order, one for each
/// record. A record that cannot be decoded has neither.
pub fn record_labels(
    root: &Path,
    name: &str,
    signature: [u8; 4],
    records: &[RecordLocation],
    cancelled: &AtomicBool,
) -> io::Result<Vec<RecordLabel>> {
    let _timer = logs::timer("read names", name);
    let mut file = BufReader::new(open_plugin(root, name)?);
    let localized = read_plugin(name.to_owned(), &mut file)?.1.localized;
    let mut labels = read_labels(&mut file, localized, signature, records, cancelled)?;
    name_labels(root, name, &mut labels);
    Ok(labels)
}

/// Put the text where a label has only the ID of a string.
fn name_labels(root: &Path, plugin: &str, labels: &mut [RecordLabel]) {
    let mut table = None;
    for label in labels {
        let RecordName::Localized(id) = label.name else {
            continue;
        };
        let table = table.get_or_insert_with(|| {
            string_files::texts(root, plugin, string_files::StringKind::Strings)
        });
        if let Some(text) = table.as_ref().and_then(|table| table.get(&id))
            && !text.is_empty()
        {
            label.name = RecordName::Text(text.clone());
        }
    }
}

fn read_labels(
    mut file: impl Read + Seek,
    localized: bool,
    signature: [u8; 4],
    records: &[RecordLocation],
    cancelled: &AtomicBool,
) -> io::Result<Vec<RecordLabel>> {
    let mut labels = Vec::new();
    for location in records {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "label read cancelled",
            ));
        }
        file.seek(SeekFrom::Start(location.offset))?;
        let header = sesp_format::read_node_header(&mut file)?;
        match &header {
            sesp_format::NodeHeader::Record {
                signature: actual,
                form_id,
                ..
            } if *actual == signature && *form_id == location.raw_form_id => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "record changed; inspect the plugin again",
                ));
            }
        }
        labels.push(
            sesp_format::read_record_details(&mut file, &header)
                .map(|details| RecordLabel {
                    editor_id: details.editor_id.as_deref().map(editor_id_preview),
                    name: record_name(&details, localized),
                    place: places::own_place(signature, &details),
                })
                .unwrap_or_default(),
        );
    }
    Ok(labels)
}

/// How a plugin loads, derived from its filename and TES4 header flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginKind {
    Master,
    Light,
    Regular,
}

/// Classify a plugin. `.esl` files and the 0x200 flag are light; otherwise
/// `.esm` files and the 0x1 flag are masters.
pub fn plugin_kind(name: &str, header_flags: u32) -> PluginKind {
    let extension = name
        .rsplit_once('.')
        .map(|(_, end)| end.to_ascii_lowercase());
    if header_flags & 0x200 != 0 || extension.as_deref() == Some("esl") {
        PluginKind::Light
    } else if header_flags & 0x1 != 0 || extension.as_deref() == Some("esm") {
        PluginKind::Master
    } else {
        PluginKind::Regular
    }
}

/// One search hit and a bounded, escaped preview of its EditorID.
#[derive(Debug, PartialEq, Eq)]
pub struct EditorMatch {
    pub index: usize,
    pub preview: String,
    pub drafted: bool,
}

/// A bounded EditorID scan; skipped records and limits are always reported.
#[derive(Debug, PartialEq, Eq)]
pub struct EditorSearch {
    pub matches: Vec<EditorMatch>,
    pub scanned: usize,
    pub skipped: usize,
    pub total: usize,
    pub limited: bool,
}

type EditorOverlayKey = ([u8; 4], u64, u32, u32);
type EditorOverlays = HashMap<EditorOverlayKey, draft::DraftEdit>;
fn editor_overlay_key(signature: [u8; 4], location: &RecordLocation) -> EditorOverlayKey {
    (
        signature,
        location.offset,
        location.raw_form_id,
        location.flags,
    )
}
/// Validate all drafts for one plugin before including them in search results.
fn validated_editor_overlays(
    root: &Path,
    name: &str,
    drafts: &draft::EditorDraftSnapshot,
    cancelled: &AtomicBool,
) -> io::Result<EditorOverlays> {
    let mut overlays = HashMap::new();
    for edit in drafts
        .edits
        .iter()
        .filter(|edit| edit.snapshot.source.plugin.name.eq_ignore_ascii_case(name))
    {
        let fresh = draft::read_editor_id(root, &edit.snapshot.source, cancelled)?;
        if fresh != edit.snapshot {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "EditorID draft source changed; discard or refresh the draft",
            ));
        }
        let key = editor_overlay_key(
            edit.snapshot.source.signature,
            &edit.snapshot.source.location,
        );
        if overlays.insert(key, edit.clone()).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate EditorID drafts for one record",
            ));
        }
    }
    Ok(overlays)
}
struct EditorScanOptions<'a> {
    limits: (usize, usize),
    overlays: &'a EditorOverlays,
}

/// Search one indexed record type, without writing or assuming unsupported encodings.
/// Results are a partial set whenever `skipped` is nonzero or `limited` is true.
pub fn search_editor_ids(
    root: &Path,
    name: &str,
    signature: [u8; 4],
    records: &[RecordLocation],
    query: &str,
    cancelled: &AtomicBool,
) -> io::Result<EditorSearch> {
    search_editor_ids_with_drafts(
        root,
        name,
        signature,
        records,
        query,
        cancelled,
        &draft::EditorDraftSnapshot::default(),
    )
}
/// Search a record type using validated session EditorID drafts.
pub fn search_editor_ids_with_drafts(
    root: &Path,
    name: &str,
    signature: [u8; 4],
    records: &[RecordLocation],
    query: &str,
    cancelled: &AtomicBool,
    drafts: &draft::EditorDraftSnapshot,
) -> io::Result<EditorSearch> {
    let overlays = validated_editor_overlays(root, name, drafts, cancelled)?;
    search_editor_ids_bounded(
        root,
        name,
        signature,
        records,
        query,
        cancelled,
        EditorScanOptions {
            limits: (100_000, 10_000),
            overlays: &overlays,
        },
    )
}

fn search_editor_ids_bounded(
    root: &Path,
    name: &str,
    signature: [u8; 4],
    records: &[RecordLocation],
    query: &str,
    cancelled: &AtomicBool,
    options: EditorScanOptions<'_>,
) -> io::Result<EditorSearch> {
    let (max_scan, max_matches) = options.limits;
    let needle = query.trim();
    if needle.is_empty()
        || needle.len() > 128
        || !needle.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "EditorID search requires 1–128 printable ASCII characters",
        ));
    }
    let needle = needle.to_ascii_lowercase().into_bytes();
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "search cancelled",
        ));
    }
    let mut file = BufReader::new(open_plugin(root, name)?);
    let before = file.get_ref().metadata()?;
    let mut result = EditorSearch {
        matches: Vec::new(),
        scanned: 0,
        skipped: 0,
        total: records.len(),
        limited: false,
    };
    for (index, location) in records.iter().take(max_scan).enumerate() {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "search cancelled",
            ));
        }
        file.seek(SeekFrom::Start(location.offset))?;
        let header = sesp_format::read_node_header(&mut file)?;
        match &header {
            sesp_format::NodeHeader::Record {
                signature: actual,
                form_id,
                flags,
                ..
            } if *actual == signature
                && *form_id == location.raw_form_id
                && *flags == location.flags => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "record changed; inspect the plugin again",
                ));
            }
        }
        result.scanned += 1;
        match sesp_format::record_editor_id(&mut file, &header) {
            Ok(Some(id)) if id.is_ascii() => {
                let overlay = options
                    .overlays
                    .get(&editor_overlay_key(signature, location));
                if overlay.is_some_and(|edit| edit.snapshot.value.as_bytes() != id) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "EditorID draft source changed; discard or refresh the draft",
                    ));
                }
                let effective = overlay.map_or(id.as_slice(), |edit| edit.value.as_bytes());
                if effective
                    .windows(needle.len())
                    .any(|window| window.eq_ignore_ascii_case(&needle))
                {
                    result.matches.push(EditorMatch {
                        index,
                        preview: editor_id_preview(effective),
                        drafted: overlay.is_some(),
                    });
                    if result.matches.len() == max_matches && result.scanned < result.total {
                        result.limited = true;
                        break;
                    }
                }
            }
            Ok(Some(_)) | Err(_) | Ok(None)
                if options
                    .overlays
                    .contains_key(&editor_overlay_key(signature, location)) =>
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "EditorID draft source changed; discard or refresh the draft",
                ));
            }
            Ok(Some(_)) | Err(_) => result.skipped += 1,
            Ok(None) => {}
        }
    }
    if result.scanned < result.total {
        result.limited = true;
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "search cancelled",
        ));
    }
    let after = file.get_ref().metadata()?;
    if before.len() != after.len() || before.modified()? != after.modified()? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "plugin changed during search; inspect it again",
        ));
    }
    Ok(result)
}

/// One match across the inspected plugin's record types.
#[derive(Debug, PartialEq, Eq)]
pub struct PluginEditorMatch {
    pub type_index: usize,
    pub record_index: usize,
    pub preview: String,
    pub drafted: bool,
}

/// A reference target found in the selected plugin scope.
pub struct ReferenceTarget {
    pub name: String,
    pub summary: InspectionSummary,
    pub type_index: usize,
    pub record_index: usize,
    pub details: sesp_format::RecordDetails,
    pub context: Plugin,
}

/// Source identity and field snapshot required to safely recheck a navigation request.
pub struct ReferenceRequest {
    pub source: Plugin,
    pub source_signature: [u8; 4],
    pub source_location: RecordLocation,
    pub subrecord_index: usize,
    pub subrecord_signature: [u8; 4],
    pub raw: u32,
    pub allowed_plugins: Vec<String>,
}

/// A record's header as stored on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordHeaderInfo {
    /// Stored size of the record data, compressed when the record is.
    pub data_size: u32,
    pub version: sesp_format::RecordVersion,
}

/// Read the header of one previously indexed record, checking its identity again.
pub fn record_header_info(
    root: &Path,
    name: &str,
    signature: [u8; 4],
    location: &RecordLocation,
) -> io::Result<RecordHeaderInfo> {
    let mut file = open_plugin(root, name)?;
    file.seek(SeekFrom::Start(location.offset))?;
    let mut bytes = [0; sesp_format::RECORD_HEADER_SIZE];
    file.read_exact(&mut bytes)?;
    match sesp_format::read_node_header(bytes.as_slice())? {
        sesp_format::NodeHeader::Record {
            signature: actual,
            payload_size,
            flags,
            form_id,
        } if actual == signature && form_id == location.raw_form_id && flags == location.flags => {
            Ok(RecordHeaderInfo {
                data_size: payload_size,
                version: sesp_format::decode_record_version(&bytes),
            })
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "record changed; inspect the plugin again",
        )),
    }
}

/// What identifies a plugin file on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PluginFileInfo {
    pub size: u64,
    /// The checksum that SSEEdit and LOOT show.
    pub crc32: u32,
}

/// Read a whole plugin file for its size and checksum.
pub fn plugin_file_info(
    root: &Path,
    name: &str,
    cancel: &AtomicBool,
) -> io::Result<PluginFileInfo> {
    let (size, crc32) =
        sesp_format::crc32(open_plugin(root, name)?, || cancel.load(Ordering::Relaxed))?;
    Ok(PluginFileInfo { size, crc32 })
}

/// The raw references a subrecord is known to hold, including list entries.
/// Unsupported or malformed layouts hold none; this never implies full coverage.
pub fn known_references(record: [u8; 4], subrecord: [u8; 4], bytes: &[u8]) -> Vec<u32> {
    if draft::list_field(record) == Some(subrecord) {
        return draft::list_entries(bytes).unwrap_or_default();
    }
    if sesp_schema::is_alternate_texture_layout(record, subrecord) {
        return alternate_textures(bytes)
            .map(|entries| entries.iter().map(|entry| entry.texture).collect())
            .unwrap_or_default();
    }
    decode_schema_fields(record, subrecord, bytes)
        .ok()
        .flatten()
        .map(|decoded| {
            decoded
                .fields
                .iter()
                .filter_map(|field| match field.value {
                    SchemaValue::FormId(raw) => Some(raw),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Follow one recognized reference to a unique record in its originating plugin.
/// This is not load-order/override resolution and never searches unselected plugins.
pub fn follow_reference(
    root: &Path,
    request: &ReferenceRequest,
    cancelled: &AtomicBool,
) -> io::Result<ReferenceTarget> {
    let fail = |message| io::Error::new(io::ErrorKind::InvalidData, message);
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "navigation cancelled",
        ));
    }
    let (source_details, current_source) = inspect_record_with_context(
        root,
        &request.source.name,
        request.source_signature,
        &request.source_location,
    )?;
    if current_source != request.source {
        return Err(fail("source master list changed; inspect it again"));
    }
    let sub = source_details
        .subrecords
        .get(request.subrecord_index)
        .ok_or_else(|| fail("source subrecord changed"))?;
    if sub.signature != request.subrecord_signature {
        return Err(fail("source subrecord changed"));
    }
    let bytes = source_details
        .subrecord_bytes(request.subrecord_index)
        .ok_or_else(|| fail("source subrecord unavailable"))?;
    if !known_references(request.source_signature, sub.signature, bytes).contains(&request.raw) {
        return Err(fail(
            "reference changed or is unsupported; inspect it again",
        ));
    }
    let (slot_name, object_id) = match resolve_relative_reference(&current_source, request.raw) {
        RelativeReference::Slot { plugin, object_id } => (plugin, object_id),
        RelativeReference::Null => return Err(fail("reference is null")),
        RelativeReference::InvalidIndex(_) | RelativeReference::InvalidMasters => {
            return Err(fail("reference master slot cannot be resolved"));
        }
    };
    let target_name = request
        .allowed_plugins
        .iter()
        .find(|name| name.eq_ignore_ascii_case(slot_name))
        .ok_or_else(|| fail("target plugin is not selected or required"))?
        .clone();
    let (summary, target_context) = inspect_plugin_with_context(root, &target_name, cancelled)?;
    if matches!(
        resolve_relative_reference(&target_context, 1),
        RelativeReference::InvalidMasters
    ) {
        return Err(fail("target master list is invalid"));
    }
    let target_raw = ((target_context.masters.len() as u32) << 24) | object_id;
    let found = search_plugin_form_id(&summary, target_raw);
    if found.limited {
        return Err(fail("target search was incomplete"));
    }
    if found.matches.len() != 1 {
        return Err(fail(if found.matches.is_empty() {
            "target record not found in originating plugin"
        } else {
            "target record is ambiguous"
        }));
    }
    let matched = &found.matches[0];
    let kind = &summary.types[matched.type_index];
    let expected_signature = match (&request.source_signature, &request.subrecord_signature) {
        (b"ARMO", b"MODL") => Some(*b"ARMA"),
        (b"ARMO", b"RNAM") | (b"ARMA", b"MODL") => Some(*b"RACE"),
        (b"ARMO", b"TNAM") => Some(*b"ARMO"),
        _ => None,
    };
    if expected_signature.is_some_and(|signature| signature != kind.signature) {
        return Err(fail("target record type does not match the reference"));
    }
    let (details, current_target) = inspect_record_with_context(
        root,
        &target_name,
        kind.signature,
        &kind.records[matched.record_index],
    )?;
    if current_target != target_context {
        return Err(fail("target master list changed; try again"));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "navigation cancelled",
        ));
    }
    Ok(ReferenceTarget {
        name: target_name,
        type_index: matched.type_index,
        record_index: matched.record_index,
        summary,
        details,
        context: current_target,
    })
}

/// A record identity and the selected scope for a read-only override search.
#[derive(Clone, Debug)]
pub struct OverrideRequest {
    pub source: Plugin,
    pub signature: [u8; 4],
    pub location: RecordLocation,
    pub allowed_plugins: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverrideMatch {
    pub plugin: String,
    pub signature: [u8; 4],
    pub location: RecordLocation,
}

#[derive(Debug)]
pub struct OverrideSearch {
    pub origin: String,
    pub object_id: u32,
    pub matches: Vec<OverrideMatch>,
    pub searched: usize,
    pub total: usize,
    pub failures: Vec<(String, String)>,
    pub limited: bool,
}

fn override_origin(request: &OverrideRequest) -> io::Result<(String, u32)> {
    match resolve_relative_reference(&request.source, request.location.raw_form_id) {
        RelativeReference::Slot { plugin, object_id } if object_id != 0 => {
            Ok((plugin.to_owned(), object_id))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "record has no resolvable plugin identity",
        )),
    }
}

/// Finds records with the same file-relative origin and object ID in the supplied scope.
/// The order is the supplied approximate plugin order, not a winning override calculation.
pub fn find_overrides(
    root: &Path,
    request: &OverrideRequest,
    cancelled: &AtomicBool,
) -> io::Result<OverrideSearch> {
    const MAX_PLUGINS: usize = 2048;
    const MAX_MATCHES: usize = 10_000;
    let fail = |message| io::Error::new(io::ErrorKind::InvalidData, message);
    let mut seen = HashSet::new();
    if request.allowed_plugins.is_empty()
        || request
            .allowed_plugins
            .iter()
            .any(|n| !seen.insert(n.to_lowercase()))
    {
        return Err(fail("invalid selected plugin scope"));
    }
    if !request
        .allowed_plugins
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&request.source.name))
    {
        return Err(fail("source plugin is not selected or required"));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "override search cancelled",
        ));
    }
    let (_, current_source) = inspect_record_with_context(
        root,
        &request.source.name,
        request.signature,
        &request.location,
    )?;
    if current_source != request.source {
        return Err(fail("source master list changed; inspect it again"));
    }
    let (origin, object_id) = override_origin(request)?;
    if !request
        .allowed_plugins
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&origin))
    {
        return Err(fail("origin plugin is not selected or required"));
    }
    let mut out = OverrideSearch {
        origin: origin.clone(),
        object_id,
        matches: vec![],
        searched: 0,
        total: request.allowed_plugins.len(),
        failures: vec![],
        limited: false,
    };
    for name in request.allowed_plugins.iter().take(MAX_PLUGINS) {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "override search cancelled",
            ));
        }
        let (index, context) = match inspect_plugin_with_context(root, name, cancelled) {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            Err(error) => {
                out.failures.push((name.clone(), error.to_string()));
                continue;
            }
        };
        if matches!(
            resolve_relative_reference(&context, 1),
            RelativeReference::InvalidMasters
        ) {
            out.failures
                .push((name.clone(), "invalid master list".into()));
            continue;
        }
        let slot = if context.name.eq_ignore_ascii_case(&origin) {
            Some(context.masters.len())
        } else {
            context
                .masters
                .iter()
                .position(|master| master.eq_ignore_ascii_case(&origin))
        };
        out.searched += 1;
        let Some(slot) = slot else {
            continue;
        };
        let raw = ((slot as u32) << 24) | object_id;
        for kind in &index.types {
            for &(_, record_index) in kind.matching_raw_id(raw) {
                if out.matches.len() == MAX_MATCHES {
                    out.limited = true;
                    break;
                }
                out.matches.push(OverrideMatch {
                    plugin: name.clone(),
                    signature: kind.signature,
                    location: kind.records[record_index].clone(),
                });
            }
            if out.limited {
                break;
            }
        }
        if out.limited {
            break;
        }
    }
    if out.searched + out.failures.len() < out.total {
        out.limited = true;
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DifferenceKind {
    Same,
    Changed,
    SourceOnly,
    TargetOnly,
}
#[derive(Debug, PartialEq, Eq)]
pub struct SubrecordDifference {
    pub signature: [u8; 4],
    pub occurrence: usize,
    pub kind: DifferenceKind,
    pub source: Option<ByteSummary>,
    pub target: Option<ByteSummary>,
    pub source_drafted: bool,
    pub target_drafted: bool,
    source_index: Option<usize>,
    target_index: Option<usize>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct ByteSummary {
    pub len: usize,
    pub preview: Vec<u8>,
}
fn byte_summary(bytes: &[u8]) -> ByteSummary {
    ByteSummary {
        len: bytes.len(),
        preview: bytes[..bytes.len().min(16)].to_vec(),
    }
}
#[derive(Debug)]
pub struct RecordComparison {
    pub differences: Vec<SubrecordDifference>,
    pub limited: bool,
    pub source_flags: u32,
    pub target_flags: u32,
    pub source_drafts: usize,
    pub target_drafts: usize,
    source_details: Option<RecordDetails>,
    source_overlays: RecordOverlays,
    target_overlays: RecordOverlays,
    signatures: ([u8; 4], [u8; 4]),
}

type RecordOverlays = HashMap<usize, Vec<u8>>;

/// Compare raw decoded subrecord bytes by signature and occurrence, with bounded output.
fn compare_record_bytes(
    source: &RecordDetails,
    target: &RecordDetails,
    source_flags: u32,
    target_flags: u32,
    overlays: (&RecordOverlays, &RecordOverlays),
) -> RecordComparison {
    let (source_overlays, target_overlays) = overlays;
    let source_bytes = |index| {
        source_overlays
            .get(&index)
            .map(Vec::as_slice)
            .or_else(|| source.subrecord_bytes(index))
    };
    let target_bytes = |index| {
        target_overlays
            .get(&index)
            .map(Vec::as_slice)
            .or_else(|| target.subrecord_bytes(index))
    };
    const MAX_DIFFERENCES: usize = 4096;
    let mut target_by_signature: HashMap<[u8; 4], Vec<usize>> = HashMap::new();
    for (i, item) in target.subrecords.iter().enumerate() {
        target_by_signature
            .entry(item.signature)
            .or_default()
            .push(i);
    }
    let mut counts: HashMap<[u8; 4], usize> = HashMap::new();
    let mut differences = Vec::new();
    let mut limited = false;
    for (i, item) in source.subrecords.iter().enumerate() {
        let occurrence = counts.entry(item.signature).or_default();
        let matching = target_by_signature
            .get(&item.signature)
            .and_then(|items| items.get(*occurrence))
            .copied();
        let kind = match matching {
            Some(other) if source_bytes(i) == target_bytes(other) => DifferenceKind::Same,
            Some(_) => DifferenceKind::Changed,
            None => DifferenceKind::SourceOnly,
        };
        if differences.len() == MAX_DIFFERENCES {
            limited = true;
            break;
        }
        differences.push(SubrecordDifference {
            signature: item.signature,
            occurrence: *occurrence + 1,
            kind,
            source: source_bytes(i).map(byte_summary),
            target: matching.and_then(target_bytes).map(byte_summary),
            source_drafted: source_overlays.contains_key(&i),
            target_drafted: matching.is_some_and(|other| target_overlays.contains_key(&other)),
            source_index: Some(i),
            target_index: matching,
        });
        *occurrence += 1;
    }
    if !limited {
        let mut target_counts: HashMap<[u8; 4], usize> = HashMap::new();
        for (i, item) in target.subrecords.iter().enumerate() {
            let occurrence = target_counts.entry(item.signature).or_default();
            *occurrence += 1;
            if *occurrence > counts.get(&item.signature).copied().unwrap_or(0) {
                if differences.len() == MAX_DIFFERENCES {
                    limited = true;
                    break;
                }
                differences.push(SubrecordDifference {
                    signature: item.signature,
                    occurrence: *occurrence,
                    kind: DifferenceKind::TargetOnly,
                    source: None,
                    target: target_bytes(i).map(byte_summary),
                    source_drafted: false,
                    target_drafted: target_overlays.contains_key(&i),
                    source_index: None,
                    target_index: Some(i),
                });
            }
        }
    }
    RecordComparison {
        differences,
        limited,
        source_flags,
        target_flags,
        source_drafts: source_overlays.len(),
        target_drafts: target_overlays.len(),
        source_details: None,
        source_overlays: HashMap::new(),
        target_overlays: HashMap::new(),
        signatures: ([0; 4], [0; 4]),
    }
}

/// A field-side result; unsupported or invalid layouts are never treated as equality.
#[derive(Debug)]
pub enum FieldSide {
    Missing,
    Unsupported,
    Invalid,
    Decoded(Decoded),
}

/// Lazily decoded fields for a single compared subrecord.
#[derive(Debug)]
pub struct FieldComparison {
    pub signature: [u8; 4],
    pub occurrence: usize,
    pub source: FieldSide,
    pub target: FieldSide,
    pub signatures_match: bool,
}

impl RecordComparison {
    /// Decode just the selected subrecord from the same validated snapshots used for byte comparison.
    pub fn field_comparison(
        &self,
        target: &RecordDetails,
        index: usize,
    ) -> io::Result<FieldComparison> {
        let difference = self.differences.get(index).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "comparison row is out of bounds",
            )
        })?;
        let source = self.source_details.as_ref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "comparison source unavailable")
        })?;
        fn side(
            record: [u8; 4],
            signature: [u8; 4],
            details: &RecordDetails,
            index: Option<usize>,
            overlays: &RecordOverlays,
        ) -> FieldSide {
            let Some(index) = index else {
                return FieldSide::Missing;
            };
            let Some(bytes) = overlays
                .get(&index)
                .map(Vec::as_slice)
                .or_else(|| details.subrecord_bytes(index))
            else {
                return FieldSide::Invalid;
            };
            match decode_schema_fields(record, signature, bytes) {
                Ok(Some(decoded)) => FieldSide::Decoded(decoded),
                Ok(None) => FieldSide::Unsupported,
                Err(_) => FieldSide::Invalid,
            }
        }
        Ok(FieldComparison {
            signature: difference.signature,
            occurrence: difference.occurrence,
            source: side(
                self.signatures.0,
                difference.signature,
                source,
                difference.source_index,
                &self.source_overlays,
            ),
            target: side(
                self.signatures.1,
                difference.signature,
                target,
                difference.target_index,
                &self.target_overlays,
            ),
            signatures_match: self.signatures.0 == self.signatures.1,
        })
    }
}

/// Revalidate a search hit and compare it to the source without changing either plugin.
pub fn open_override_comparison(
    root: &Path,
    request: &OverrideRequest,
    hit: &OverrideMatch,
    cancelled: &AtomicBool,
) -> io::Result<(ReferenceTarget, RecordComparison)> {
    open_override_comparison_with_drafts(
        root,
        request,
        hit,
        cancelled,
        &draft::DraftSnapshot::default(),
    )
}
pub fn open_override_comparison_with_drafts(
    root: &Path,
    request: &OverrideRequest,
    hit: &OverrideMatch,
    cancelled: &AtomicBool,
    drafts: &draft::DraftSnapshot,
) -> io::Result<(ReferenceTarget, RecordComparison)> {
    let fail = |message| io::Error::new(io::ErrorKind::InvalidData, message);
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "comparison cancelled",
        ));
    }
    if !request
        .allowed_plugins
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&request.source.name))
    {
        return Err(fail("source plugin is not selected or required"));
    }
    if !request
        .allowed_plugins
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&hit.plugin))
    {
        return Err(fail("plugin is no longer selected or required"));
    }
    let (source_details, source_context) = inspect_record_with_context(
        root,
        &request.source.name,
        request.signature,
        &request.location,
    )?;
    if source_context != request.source {
        return Err(fail("source master list changed; inspect it again"));
    }
    let (origin, object_id) = override_origin(request)?;
    if !request
        .allowed_plugins
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&origin))
    {
        return Err(fail("origin plugin is not selected or required"));
    }
    let (summary, context) = inspect_plugin_with_context(root, &hit.plugin, cancelled)?;
    match resolve_relative_reference(&context, hit.location.raw_form_id) {
        RelativeReference::Slot {
            plugin,
            object_id: id,
        } if plugin.eq_ignore_ascii_case(&origin) && id == object_id => {}
        _ => return Err(fail("target record identity changed; search again")),
    }
    let type_index = summary
        .types
        .iter()
        .position(|kind| kind.signature == hit.signature)
        .ok_or_else(|| fail("target record changed; search again"))?;
    let record_index = summary.types[type_index]
        .records
        .iter()
        .position(|location| location == &hit.location)
        .ok_or_else(|| fail("target record changed; search again"))?;
    let (details, current_context) =
        inspect_record_with_context(root, &hit.plugin, hit.signature, &hit.location)?;
    if context != current_context {
        return Err(fail("target master list changed; search again"));
    }
    let source = draft::DraftSource {
        plugin: source_context,
        signature: request.signature,
        location: request.location.clone(),
    };
    let target = draft::DraftSource {
        plugin: current_context,
        signature: hit.signature,
        location: hit.location.clone(),
    };
    let source_overlays = draft::overlays_for_record(drafts, &source, &source_details)?;
    let target_overlays = draft::overlays_for_record(drafts, &target, &details)?;
    let mut comparison = compare_record_bytes(
        &source_details,
        &details,
        request.location.flags,
        hit.location.flags,
        (&source_overlays, &target_overlays),
    );
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "comparison cancelled",
        ));
    }
    comparison.source_details = Some(source_details);
    comparison.source_overlays = source_overlays;
    comparison.target_overlays = target_overlays;
    comparison.signatures = (request.signature, hit.signature);
    Ok((
        ReferenceTarget {
            name: hit.plugin.clone(),
            summary,
            type_index,
            record_index,
            details,
            context,
        },
        comparison,
    ))
}

/// A plugin-wide search; incomplete results are reported via skipped/limited.
#[derive(Debug, PartialEq, Eq)]
pub struct PluginEditorSearch {
    pub matches: Vec<PluginEditorMatch>,
    pub scanned: usize,
    pub skipped: usize,
    pub total: usize,
    pub limited: bool,
}

/// Searches types in index order using global caps, without scanning other plugins.
pub fn search_plugin_editor_ids(
    root: &Path,
    name: &str,
    index: &InspectionSummary,
    query: &str,
    cancelled: &AtomicBool,
) -> io::Result<PluginEditorSearch> {
    search_plugin_editor_ids_with_drafts(
        root,
        name,
        index,
        query,
        cancelled,
        &draft::EditorDraftSnapshot::default(),
    )
}
pub fn search_plugin_editor_ids_with_drafts(
    root: &Path,
    name: &str,
    index: &InspectionSummary,
    query: &str,
    cancelled: &AtomicBool,
    drafts: &draft::EditorDraftSnapshot,
) -> io::Result<PluginEditorSearch> {
    let overlays = validated_editor_overlays(root, name, drafts, cancelled)?;
    search_plugin_editor_ids_bounded(
        root,
        name,
        index,
        query,
        cancelled,
        SearchBudget {
            records: 100_000,
            matches: 10_000,
            types: 512,
        },
        &overlays,
    )
}

#[derive(Clone, Copy)]
struct SearchBudget {
    records: usize,
    matches: usize,
    types: usize,
}

fn search_plugin_editor_ids_bounded(
    root: &Path,
    name: &str,
    index: &InspectionSummary,
    query: &str,
    cancelled: &AtomicBool,
    budget: SearchBudget,
    overlays: &EditorOverlays,
) -> io::Result<PluginEditorSearch> {
    // Validate the query, selected path and initial cancellation even for an empty index.
    let initial = search_editor_ids_bounded(
        root,
        name,
        *b"TES4",
        &[],
        query,
        cancelled,
        EditorScanOptions {
            limits: (100_000, 10_000),
            overlays,
        },
    )?;
    let guard = open_plugin(root, name)?;
    let before = guard.metadata()?;
    let mut all = PluginEditorSearch {
        matches: Vec::new(),
        scanned: 0,
        skipped: 0,
        total: index.types.iter().map(|kind| kind.records.len()).sum(),
        limited: initial.limited,
    };
    for (type_index, kind) in index.types.iter().take(budget.types).enumerate() {
        if all.scanned >= budget.records || all.matches.len() >= budget.matches {
            break;
        }
        let remaining = budget.records - all.scanned;
        let records = &kind.records[..kind.records.len().min(remaining)];
        let found = search_editor_ids_bounded(
            root,
            name,
            kind.signature,
            records,
            query,
            cancelled,
            EditorScanOptions {
                limits: (remaining, budget.matches - all.matches.len()),
                overlays,
            },
        )?;
        all.scanned += found.scanned;
        all.skipped += found.skipped;
        let room = budget.matches - all.matches.len();
        if found.matches.len() > room {
            all.limited = true;
        }
        all.matches.extend(
            found
                .matches
                .into_iter()
                .take(room)
                .map(|item| PluginEditorMatch {
                    type_index,
                    record_index: item.index,
                    preview: item.preview,
                    drafted: item.drafted,
                }),
        );
        if found.limited {
            all.limited = true;
            break;
        }
    }
    if all.scanned < all.total {
        all.limited = true;
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "search cancelled",
        ));
    }
    let after = guard.metadata()?;
    if before.len() != after.len() || before.modified()? != after.modified()? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "plugin changed during search; inspect it again",
        ));
    }
    Ok(all)
}

/// A match found in one selected plugin or required master.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedEditorMatch {
    pub plugin: String,
    pub signature: [u8; 4],
    pub location: RecordLocation,
    pub preview: String,
    pub drafted: bool,
}

/// Bounded multi-plugin search outcome. Failures and limits imply incomplete results.
#[derive(Debug, PartialEq, Eq)]
pub struct SelectedEditorSearch {
    pub matches: Vec<SelectedEditorMatch>,
    pub plugins_searched: usize,
    pub plugins_total: usize,
    pub records_scanned: usize,
    pub skipped_records: usize,
    pub failed_plugins: Vec<(String, String)>,
    pub partial_plugin: Option<String>,
    pub limited: bool,
    pub next: Option<SelectedSearchCursor>,
}

/// Position of the next unsearched record. Bound to the query and plugin metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedSearchCursor {
    pub plugin_index: usize,
    plugin: String,
    query: String,
    draft_revision: u64,
    type_index: usize,
    record_index: usize,
    snapshot: Option<(u64, std::time::SystemTime)>,
}

/// Search only the caller-provided selection, in that order, with global limits.
pub fn search_selected_editor_ids(
    root: &Path,
    names: &[String],
    query: &str,
    cancelled: &AtomicBool,
) -> io::Result<SelectedEditorSearch> {
    search_selected_editor_ids_page(root, names, query, cancelled, None)
}

/// Search a bounded page, resuming exactly where the previous page stopped.
pub fn search_selected_editor_ids_page(
    root: &Path,
    names: &[String],
    query: &str,
    cancelled: &AtomicBool,
    cursor: Option<SelectedSearchCursor>,
) -> io::Result<SelectedEditorSearch> {
    search_selected_editor_ids_page_with_drafts(
        root,
        names,
        query,
        cancelled,
        cursor,
        &draft::EditorDraftSnapshot::default(),
    )
}
pub fn search_selected_editor_ids_page_with_drafts(
    root: &Path,
    names: &[String],
    query: &str,
    cancelled: &AtomicBool,
    cursor: Option<SelectedSearchCursor>,
    drafts: &draft::EditorDraftSnapshot,
) -> io::Result<SelectedEditorSearch> {
    let _timer = logs::timer("search records", "");
    const MAX_PLUGINS: usize = 32;
    const MAX_RECORDS: usize = 100_000;
    const MAX_MATCHES: usize = 10_000;
    if names.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "select at least one plugin",
        ));
    }
    let needle = query.trim();
    if needle.is_empty()
        || needle.len() > 128
        || !needle.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "EditorID search requires 1–128 printable ASCII characters",
        ));
    }
    let mut seen = HashSet::new();
    if names.iter().any(|name| !seen.insert(name.to_lowercase())) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "duplicate plugin in search selection",
        ));
    }
    let start = cursor.as_ref().map_or(0, |cursor| cursor.plugin_index);
    if let Some(cursor) = &cursor
        && (names.get(start) != Some(&cursor.plugin)
            || cursor.query != query
            || cursor.draft_revision != drafts.revision)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "search continuation is stale; start again",
        ));
    }
    let mut result = SelectedEditorSearch {
        matches: Vec::new(),
        plugins_searched: 0,
        plugins_total: names.len(),
        records_scanned: 0,
        skipped_records: 0,
        failed_plugins: Vec::new(),
        partial_plugin: None,
        limited: false,
        next: None,
    };
    let mut next_index = start;
    for (plugin_index, name) in names.iter().enumerate().skip(start).take(MAX_PLUGINS) {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "search cancelled",
            ));
        }
        if result.records_scanned >= MAX_RECORDS || result.matches.len() >= MAX_MATCHES {
            break;
        }
        let resume = cursor.as_ref().filter(|c| c.plugin_index == plugin_index);
        let work = (|| -> io::Result<_> {
            let guard = open_plugin(root, name)?;
            let metadata = guard.metadata()?;
            let snapshot = (metadata.len(), metadata.modified()?);
            if resume
                .and_then(|c| c.snapshot)
                .is_some_and(|old| old != snapshot)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "plugin changed between search pages; start again",
                ));
            }
            let overlays = validated_editor_overlays(root, name, drafts, cancelled)?;
            let index = inspect_plugin(root, name, cancelled)?;
            let mut type_index = resume.map_or(0, |c| c.type_index);
            let mut record_index = resume.map_or(0, |c| c.record_index);
            if type_index > index.types.len()
                || (type_index == index.types.len() && record_index != 0)
                || (type_index < index.types.len()
                    && record_index > index.types[type_index].records.len())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "search continuation is stale; start again",
                ));
            }
            let mut matches = Vec::new();
            let mut scanned = 0;
            let mut skipped = 0;
            let mut types = 0;
            while type_index < index.types.len()
                && types < 512
                && result.records_scanned + scanned < MAX_RECORDS
                && result.matches.len() + matches.len() < MAX_MATCHES
            {
                let kind = &index.types[type_index];
                let remaining = MAX_RECORDS - result.records_scanned - scanned;
                let room = MAX_MATCHES - result.matches.len() - matches.len();
                let found = search_editor_ids_bounded(
                    root,
                    name,
                    kind.signature,
                    &kind.records[record_index..],
                    query,
                    cancelled,
                    EditorScanOptions {
                        limits: (remaining, room),
                        overlays: &overlays,
                    },
                )?;
                for hit in found.matches {
                    matches.push(SelectedEditorMatch {
                        plugin: name.clone(),
                        signature: kind.signature,
                        location: kind.records[record_index + hit.index].clone(),
                        preview: hit.preview,
                        drafted: hit.drafted,
                    });
                }
                scanned += found.scanned;
                skipped += found.skipped;
                record_index += found.scanned;
                if record_index == kind.records.len() {
                    type_index += 1;
                    record_index = 0;
                    types += 1;
                } else {
                    break;
                }
            }
            let after = guard.metadata()?;
            if (after.len(), after.modified()?) != snapshot {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "plugin changed during search; start again",
                ));
            }
            let remaining =
                (type_index < index.types.len()).then_some((type_index, record_index, snapshot));
            Ok((matches, scanned, skipped, remaining))
        })();
        match work {
            Ok((matches, scanned, skipped, remaining)) => {
                result.plugins_searched += 1;
                result.records_scanned += scanned;
                result.skipped_records += skipped;
                result.matches.extend(matches);
                if let Some((type_index, record_index, snapshot)) = remaining {
                    result.partial_plugin = Some(name.clone());
                    result.next = Some(SelectedSearchCursor {
                        plugin_index,
                        plugin: name.clone(),
                        query: query.to_owned(),
                        draft_revision: drafts.revision,
                        type_index,
                        record_index,
                        snapshot: Some(snapshot),
                    });
                    break;
                }
                next_index = plugin_index + 1;
            }
            Err(error)
                if error.kind() == io::ErrorKind::Interrupted
                    || resume.is_some_and(|c| c.snapshot.is_some()) =>
            {
                return Err(error);
            }
            Err(error) => {
                result
                    .failed_plugins
                    .push((name.clone(), error.to_string()));
                next_index = plugin_index + 1;
            }
        }
    }
    if result.next.is_none() && next_index < names.len() {
        result.next = Some(SelectedSearchCursor {
            plugin_index: next_index,
            plugin: names[next_index].clone(),
            query: query.to_owned(),
            draft_revision: drafts.revision,
            type_index: 0,
            record_index: 0,
            snapshot: None,
        });
    }
    result.limited = result.next.is_some();
    Ok(result)
}

/// Reopen a selected search hit, rechecking its identity and EditorID preview.
pub fn open_selected_editor_match(
    root: &Path,
    hit: &SelectedEditorMatch,
    allowed_plugins: &[String],
    cancelled: &AtomicBool,
) -> io::Result<ReferenceTarget> {
    open_selected_editor_match_with_drafts(
        root,
        hit,
        allowed_plugins,
        cancelled,
        &draft::EditorDraftSnapshot::default(),
    )
}
pub fn open_selected_editor_match_with_drafts(
    root: &Path,
    hit: &SelectedEditorMatch,
    allowed_plugins: &[String],
    cancelled: &AtomicBool,
    drafts: &draft::EditorDraftSnapshot,
) -> io::Result<ReferenceTarget> {
    if !allowed_plugins
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&hit.plugin))
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "plugin is no longer selected or required",
        ));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "open cancelled"));
    }
    let overlays = validated_editor_overlays(root, &hit.plugin, drafts, cancelled)?;
    let (summary, context) = inspect_plugin_with_context(root, &hit.plugin, cancelled)?;
    let type_index = summary
        .types
        .iter()
        .position(|kind| kind.signature == hit.signature)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "search result is stale; search again",
            )
        })?;
    let record_index = summary.types[type_index]
        .records
        .iter()
        .position(|location| *location == hit.location)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "search result is stale; search again",
            )
        })?;
    let (details, current_context) =
        inspect_record_with_context(root, &hit.plugin, hit.signature, &hit.location)?;
    let current_id = details
        .editor_id
        .as_ref()
        .filter(|id| id.is_ascii())
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "EditorID changed; search again")
        })?;
    let overlay = overlays.get(&editor_overlay_key(hit.signature, &hit.location));
    if context != current_context
        || overlay.is_some_and(|edit| {
            edit.snapshot.source.plugin != current_context
                || edit.snapshot.value.as_bytes() != current_id
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "search result changed; search again",
        ));
    }
    let effective = overlay.map_or(current_id.as_slice(), |edit| edit.value.as_bytes());
    if hit.drafted != overlay.is_some() || editor_id_preview(effective) != hit.preview {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "search result changed; search again",
        ));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "open cancelled"));
    }
    Ok(ReferenceTarget {
        name: hit.plugin.clone(),
        summary,
        type_index,
        record_index,
        details,
        context: current_context,
    })
}

/// Decode HEDR only in the TES4 record. Other subrecords remain uninterpreted.
pub fn decode_header_subrecord(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
) -> io::Result<Option<sesp_format::HedrFields>> {
    if &record == b"TES4" && &subrecord == b"HEDR" {
        sesp_format::decode_hedr(bytes).map(Some)
    } else {
        Ok(None)
    }
}

/// ASCII text in a recognized TES4 header field. Non-ASCII encodings are not guessed.
#[derive(Debug, PartialEq, Eq)]
pub struct HeaderText<'a> {
    pub label: &'static str,
    pub text: &'a str,
}

/// Decode bounded TES4 author, description, or master text without guessing encoding.
pub fn decode_header_text(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
) -> io::Result<Option<HeaderText<'_>>> {
    if &record != b"TES4" {
        return Ok(None);
    }
    let label = match &subrecord {
        b"CNAM" => "Author",
        b"SNAM" => "Description",
        b"MAST" => "Master",
        _ => return Ok(None),
    };
    if bytes.len() > 4096 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "text exceeds 4096-byte display limit",
        ));
    }
    let text = bytes
        .strip_suffix(&[0])
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "text is not NUL-terminated"))?;
    if text
        .iter()
        .any(|b| !matches!(*b, b' '..=b'~' | b'\r' | b'\n' | b'\t'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "text contains unsupported bytes or encoding",
        ));
    }
    Ok(Some(HeaderText {
        label,
        text: std::str::from_utf8(text).expect("ASCII is UTF-8"),
    }))
}

/// Read-only fields decoded from a known Skyrim armor subrecord.
#[derive(Debug, PartialEq)]
pub enum ArmorFields {
    Data { value: i32, weight: f32 },
    Rating { rating: f64 },
}

/// Interpret DATA and DNAM only when they belong to an ARMO record.
pub fn decode_armor_subrecord(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
) -> io::Result<Option<ArmorFields>> {
    if &record != b"ARMO" {
        return Ok(None);
    }
    match &subrecord {
        b"DATA" => {
            let data = sesp_format::decode_armor_data(bytes)?;
            Ok(Some(ArmorFields::Data {
                value: data.value,
                weight: data.weight,
            }))
        }
        b"DNAM" => Ok(Some(ArmorFields::Rating {
            rating: f64::from(sesp_format::decode_armor_rating(bytes)?) / 100.0,
        })),
        _ => Ok(None),
    }
}

/// Interpret DATA only when it belongs to a Skyrim WEAP record.
pub fn decode_weapon_subrecord(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
) -> io::Result<Option<sesp_format::WeaponData>> {
    if &record == b"WEAP" && &subrecord == b"DATA" {
        sesp_format::decode_weapon_data(bytes).map(Some)
    } else {
        Ok(None)
    }
}

/// Read the speed and reach prefix only for WEAP DNAM.
pub fn decode_weapon_handling(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
) -> io::Result<Option<sesp_format::WeaponHandling>> {
    if &record == b"WEAP" && &subrecord == b"DNAM" {
        sesp_format::decode_weapon_handling(bytes).map(Some)
    } else {
        Ok(None)
    }
}

/// Decode a known numeric subrecord using the shared read-only schema registry.
pub fn decode_schema_fields(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
) -> io::Result<Option<Decoded>> {
    sesp_schema::decode(record, subrecord, bytes)
}

/// Scans only the explicitly supplied Data directory, without modifying it.
/// Cancellation returns no partial result. Checks occur between file reads.
pub fn scan_plugins(path: &Path, cancelled: &AtomicBool) -> io::Result<Vec<ScannedPlugin>> {
    let check = || {
        if cancelled.load(Ordering::Relaxed) {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Discovery cancelled",
            ))
        } else {
            Ok(())
        }
    };
    check()?;
    let mut results = Vec::new();
    for entry in fs::read_dir(path)? {
        check()?;
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                ["esp", "esm", "esl"]
                    .iter()
                    .any(|candidate| extension.eq_ignore_ascii_case(candidate))
            })
        {
            continue;
        }
        let raw_name = entry.file_name();
        let name = raw_name.to_string_lossy().into_owned();
        let metadata = if raw_name.to_str().is_none() {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported plugin filename encoding",
            ))
        } else {
            fs::File::open(path).and_then(|file| read_plugin(name.clone(), file))
        };
        results.push(ScannedPlugin { name, metadata });
    }
    check()?;
    Ok(results)
}

/// A marker from the Skyrim SE `plugins.txt` list, not a complete activation decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileMarker {
    Active,
    Unmarked,
    Unlisted,
}

/// Profile file order and explicit markers. This is an approximate order: game
/// master grouping, Creation Club rules, and runtime slot assignment are separate.
pub struct ProfileOrder {
    positions: HashMap<String, usize>,
    markers: HashMap<String, bool>,
}

impl ProfileOrder {
    /// Reads either Skyrim SE `plugins.txt` or an explicit plain load-order list.
    pub fn parse(text: &str, plugins_txt: bool) -> Self {
        let mut positions = HashMap::new();
        let mut markers = HashMap::new();
        if plugins_txt {
            for name in [
                "skyrim.esm",
                "update.esm",
                "dawnguard.esm",
                "hearthfires.esm",
                "dragonborn.esm",
            ] {
                positions.insert(name.to_owned(), positions.len());
            }
        }
        for line in text.trim_start_matches('\u{feff}').lines() {
            let item = line.split('#').next().unwrap_or_default().trim();
            let active = item.starts_with('*');
            let name = if plugins_txt {
                item.strip_prefix('*').unwrap_or(item).trim()
            } else {
                item
            };
            if !name.is_empty() {
                let key = name.to_lowercase();
                let next = positions.len();
                positions.entry(key.clone()).or_insert(next);
                if plugins_txt {
                    markers.entry(key).or_insert(active);
                }
            }
        }
        Self { positions, markers }
    }

    pub fn position(&self, name: &str) -> Option<usize> {
        self.positions.get(&name.to_lowercase()).copied()
    }

    pub fn marker(&self, name: &str) -> ProfileMarker {
        match self.markers.get(&name.to_lowercase()) {
            Some(true) => ProfileMarker::Active,
            Some(false) => ProfileMarker::Unmarked,
            None => ProfileMarker::Unlisted,
        }
    }
}

/// Reads bounded plugin metadata, refusing master names not representable as UTF-8.
/// Other game encodings require a verified decoding policy before selection.
pub fn read_plugin(
    name: String,
    input: impl Read,
) -> io::Result<(sesp_format::PluginHeader, Plugin)> {
    let (header, names) = sesp_format::read_plugin_masters(input)?;
    let masters = names
        .into_iter()
        .map(|bytes| {
            String::from_utf8(bytes).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unsupported master name encoding",
                )
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    let localized = header.flags & 0x80 != 0;
    Ok((
        header,
        Plugin {
            name,
            masters,
            localized,
        },
    ))
}

/// A selection cannot be loaded safely.
#[derive(Debug, PartialEq, Eq)]
pub enum SelectionError {
    Duplicate(String),
    Missing(String),
    Cycle(String),
}

/// Why a plugin is included in a valid selection.
#[derive(Debug, PartialEq, Eq)]
pub enum Inclusion {
    Explicit,
    Required,
    Unselected,
}

/// Classifies each plugin without changing the supplied selection or profile.
pub fn selection_states(
    plugins: &[Plugin],
    targets: &[String],
) -> Result<Vec<Inclusion>, SelectionError> {
    let closure: HashSet<_> = selection_closure(plugins, targets)?.into_iter().collect();
    let explicit: HashSet<_> = targets.iter().map(|name| name.to_lowercase()).collect();
    Ok(plugins
        .iter()
        .enumerate()
        .map(|(index, plugin)| {
            if explicit.contains(&plugin.name.to_lowercase()) {
                Inclusion::Explicit
            } else if closure.contains(&index) {
                Inclusion::Required
            } else {
                Inclusion::Unselected
            }
        })
        .collect())
}

/// Lists selected plugins that directly require each plugin, in input order.
/// Transitive relationships are shown through each direct link in the closure.
pub fn required_by(
    plugins: &[Plugin],
    targets: &[String],
) -> Result<Vec<Vec<String>>, SelectionError> {
    let closure = selection_closure(plugins, targets)?;
    let indices: HashMap<_, _> = plugins
        .iter()
        .enumerate()
        .map(|(index, plugin)| (plugin.name.to_lowercase(), index))
        .collect();
    let mut result = vec![Vec::new(); plugins.len()];
    for index in closure {
        let plugin = &plugins[index];
        let mut seen = HashSet::new();
        for master in &plugin.masters {
            let master_index = indices[&master.to_lowercase()];
            if seen.insert(master_index) {
                result[master_index].push(plugin.name.clone());
            }
        }
    }
    Ok(result)
}

/// Proposes a change to explicit targets and validates its full master closure.
/// The caller's original list is never modified when validation fails.
pub fn propose_target_change(
    plugins: &[Plugin],
    targets: &[String],
    name: &str,
    selected: bool,
) -> Result<Vec<String>, SelectionError> {
    let mut next = targets.to_vec();
    let key = name.to_lowercase();
    if selected {
        if !next.iter().any(|entry| entry.to_lowercase() == key) {
            next.push(name.to_owned());
        }
    } else {
        next.retain(|entry| entry.to_lowercase() != key);
    }
    selection_closure(plugins, &next)?;
    Ok(next)
}

/// Returns selected plugin indices in input order, including required masters.
/// Plugin names are matched case-insensitively. No selection mutates the profile.
pub fn selection_closure(
    plugins: &[Plugin],
    targets: &[String],
) -> Result<Vec<usize>, SelectionError> {
    let mut by_name = HashMap::new();
    for (index, plugin) in plugins.iter().enumerate() {
        if by_name.insert(plugin.name.to_lowercase(), index).is_some() {
            return Err(SelectionError::Duplicate(plugin.name.clone()));
        }
    }
    let mut complete = HashSet::new();
    let mut visiting = HashSet::new();
    for target in targets {
        let index = *by_name
            .get(&target.to_lowercase())
            .ok_or_else(|| SelectionError::Missing(target.clone()))?;
        let mut stack = vec![(index, false)];
        while let Some((current, exit)) = stack.pop() {
            if exit {
                visiting.remove(&current);
                complete.insert(current);
            } else if complete.contains(&current) {
                continue;
            } else if !visiting.insert(current) {
                return Err(SelectionError::Cycle(plugins[current].name.clone()));
            } else {
                stack.push((current, true));
                for master in plugins[current].masters.iter().rev() {
                    let dependency = *by_name
                        .get(&master.to_lowercase())
                        .ok_or_else(|| SelectionError::Missing(master.clone()))?;
                    stack.push((dependency, false));
                }
            }
        }
    }
    Ok((0..plugins.len())
        .filter(|index| complete.contains(index))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn selection_includes_every_linked_node_in_a_chain(depth in 1usize..100) {
            let plugins: Vec<_> = (0..depth).map(|index| Plugin { localized: false,
                name: format!("{index}.esp"),
                masters: if index == 0 { vec![] } else { vec![format!("{}.esp", index - 1)] },
            }).collect();
            let targets = vec![format!("{}.esp", depth - 1)];
            prop_assert_eq!(selection_closure(&plugins, &targets).unwrap(), (0..depth).collect::<Vec<_>>());
        }
    }
    fn plugin(name: &str, masters: &[&str]) -> Plugin {
        Plugin {
            localized: false,
            name: name.into(),
            masters: masters.iter().map(|name| (*name).into()).collect(),
        }
    }

    #[test]
    fn scan_preserves_unreadable_entries_and_ignores_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut header = [0; 24];
        header[..4].copy_from_slice(b"TES4");
        fs::write(dir.path().join("good.ESP"), header).unwrap();
        fs::write(dir.path().join("bad.esm"), b"bad").unwrap();
        fs::write(dir.path().join("notes.txt"), b"ignored").unwrap();
        fs::create_dir(dir.path().join("directory.esl")).unwrap();
        let results = scan_plugins(dir.path(), &AtomicBool::new(false)).unwrap();
        assert_eq!(results.len(), 2);
        assert!(
            results
                .iter()
                .any(|entry| entry.name == "good.ESP" && entry.metadata.is_ok())
        );
        assert!(
            results
                .iter()
                .any(|entry| entry.name == "bad.esm" && entry.metadata.is_err())
        );
        assert_eq!(
            scan_plugins(dir.path(), &AtomicBool::new(true))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(
            scan_plugins(&dir.path().join("missing"), &AtomicBool::new(false))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn inspects_only_bounded_synthetic_files_inside_the_chosen_directory() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = [0; 48];
        file[..4].copy_from_slice(b"TES4");
        file[24..28].copy_from_slice(b"GRUP");
        file[28..32].copy_from_slice(&24_u32.to_le_bytes());
        fs::write(dir.path().join("fixture.esp"), file).unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap(),
            InspectionSummary {
                tree: Default::default(),
                records: 1,
                groups: 1,
                types: vec![RecordTypeIndex {
                    signature: *b"TES4",
                    records: vec![RecordLocation {
                        raw_form_id: 0,
                        offset: 0,
                        flags: 0
                    }],
                    by_form_id: vec![(0, 0)],
                }],
                cells: Vec::new(),
            }
        );
        for invalid in ["", ".", "..", "../fixture.esp", "a\\b.esp", "C:bad.esp"] {
            assert_eq!(
                inspect_plugin(dir.path(), invalid, &cancel)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
        }
        assert_eq!(
            inspect_plugin(dir.path(), "missing.esp", &cancel)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        fs::create_dir(dir.path().join("folder.esp")).unwrap();
        assert_eq!(
            inspect_plugin(dir.path(), "folder.esp", &cancel)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            inspect_plugin(dir.path(), "fixture.esp", &AtomicBool::new(true))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        fs::write(dir.path().join("broken.esp"), b"bad").unwrap();
        assert_eq!(
            inspect_plugin(dir.path(), "broken.esp", &cancel)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn groups_raw_record_locations_by_signature_in_file_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = [0; 96];
        file[..4].copy_from_slice(b"TES4");
        file[24..28].copy_from_slice(b"GRUP");
        file[28..32].copy_from_slice(&72_u32.to_le_bytes());
        file[48..52].copy_from_slice(b"ARMO");
        file[60..64].copy_from_slice(&0x0100_0800_u32.to_le_bytes());
        file[72..76].copy_from_slice(b"ARMO");
        file[80..84].copy_from_slice(&0x40000_u32.to_le_bytes());
        file[84..88].copy_from_slice(&0x0200_0801_u32.to_le_bytes());
        fs::write(dir.path().join("fixture.esp"), file).unwrap();
        let result = inspect_plugin(dir.path(), "fixture.esp", &AtomicBool::new(false)).unwrap();
        assert_eq!((result.records, result.groups), (3, 1));
        assert_eq!(
            result.types[0],
            RecordTypeIndex {
                signature: *b"ARMO",
                records: vec![
                    RecordLocation {
                        raw_form_id: 0x0100_0800,
                        offset: 48,
                        flags: 0
                    },
                    RecordLocation {
                        raw_form_id: 0x0200_0801,
                        offset: 72,
                        flags: 0x40000
                    }
                ],
                by_form_id: vec![(0x0100_0800, 0), (0x0200_0801, 1)],
            }
        );
        assert_eq!(result.types[1].signature, *b"TES4");
    }

    #[test]
    fn inspection_rejects_malformed_nested_boundaries_and_resumes_after_groups() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let path = dir.path().join("fixture.esp");
        let mut file = vec![0; 96];
        file[..4].copy_from_slice(b"TES4");
        file[24..28].copy_from_slice(b"GRUP");
        file[28..32].copy_from_slice(&48_u32.to_le_bytes());
        file[48..52].copy_from_slice(b"ARMO");
        file[72..76].copy_from_slice(b"WEAP");
        fs::write(&path, &file).unwrap();
        let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
        assert_eq!((index.records, index.groups), (3, 1));
        file[52..56].copy_from_slice(&100_u32.to_le_bytes());
        fs::write(&path, &file).unwrap();
        assert_eq!(
            inspect_plugin(dir.path(), "fixture.esp", &cancel)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        file[..4].copy_from_slice(b"WRNG");
        fs::write(&path, &file).unwrap();
        assert_eq!(
            inspect_plugin(dir.path(), "fixture.esp", &cancel)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        fs::write(&path, &file[..10]).unwrap();
        assert_eq!(
            inspect_plugin(dir.path(), "fixture.esp", &cancel)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn game_candidate_requires_executable_and_data_and_refuses_ambiguity() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        assert_eq!(game_data_candidate(&[first.path().into()]).unwrap(), None);
        fs::write(first.path().join("SkyrimSE.exe"), []).unwrap();
        fs::create_dir(first.path().join("Data")).unwrap();
        let path = first.path().join("Data");
        assert_eq!(
            game_data_candidate(&[first.path().into(), first.path().into()]).unwrap(),
            Some(path)
        );
        fs::write(second.path().join("SkyrimSE.exe"), []).unwrap();
        fs::create_dir(second.path().join("Data")).unwrap();
        assert_eq!(
            game_data_candidate(&[first.path().into(), second.path().into()])
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn profile_order_distinguishes_explicit_markers_and_official_masters() {
        let order = ProfileOrder::parse(
            "\u{feff}# comment\n*Alpha.esp\nbeta.esm # note\nalpha.esp\n",
            true,
        );
        assert_eq!(order.position("Skyrim.esm"), Some(0));
        assert!(order.position("ALPHA.ESP") < order.position("beta.ESM"));
        assert_eq!(order.marker("alpha.esp"), ProfileMarker::Active);
        assert_eq!(order.marker("BETA.esm"), ProfileMarker::Unmarked);
        assert_eq!(order.marker("Skyrim.esm"), ProfileMarker::Unlisted);
        assert_eq!(order.position("missing.esp"), None);
    }

    #[test]
    fn plain_order_does_not_invent_markers_or_official_prefix() {
        let order = ProfileOrder::parse("b.esp\na.esm\n", false);
        assert_eq!(order.position("b.esp"), Some(0));
        assert_eq!(order.position("a.esm"), Some(1));
        assert_eq!(order.position("Skyrim.esm"), None);
        assert_eq!(order.marker("b.esp"), ProfileMarker::Unlisted);
    }
    #[test]
    fn includes_transitive_and_shared_masters_without_changing_order() {
        let plugins = [
            plugin("base.esm", &[]),
            plugin("mid.esm", &["BASE.esm"]),
            plugin("a.esp", &["mid.esm", "base.esm"]),
            plugin("b.esp", &["mid.esm"]),
        ];
        assert_eq!(
            selection_closure(&plugins, &["A.ESP".into(), "b.esp".into()]).unwrap(),
            vec![0, 1, 2, 3]
        );
        assert!(selection_closure(&plugins, &[]).unwrap().is_empty());
    }

    #[test]
    fn distinguishes_explicit_required_and_unselected() {
        let plugins = [
            plugin("base", &[]),
            plugin("child", &["base"]),
            plugin("other", &[]),
        ];
        assert_eq!(
            selection_states(&plugins, &["CHILD".into()]).unwrap(),
            [
                Inclusion::Required,
                Inclusion::Explicit,
                Inclusion::Unselected
            ]
        );
        assert_eq!(
            selection_states(&plugins, &["missing".into()]),
            Err(SelectionError::Missing("missing".into()))
        );
    }

    #[test]
    fn explains_direct_selected_dependents_and_propagates_invalid_selection() {
        let plugins = [
            plugin("base", &[]),
            plugin("middle", &["base"]),
            plugin("child", &["middle", "base", "BASE"]),
            plugin("unselected", &["base"]),
        ];
        assert_eq!(
            required_by(&plugins, &["child".into()]).unwrap(),
            [
                vec!["middle".to_string(), "child".to_string()],
                vec!["child".to_string()],
                vec![],
                vec![]
            ]
        );
        assert_eq!(
            required_by(&plugins, &["missing".into()]),
            Err(SelectionError::Missing("missing".into()))
        );
    }

    #[test]
    fn target_proposals_validate_before_returning_and_keep_required_masters() {
        let plugins = [
            plugin("base", &[]),
            plugin("child", &["base"]),
            plugin("bad", &["missing"]),
        ];
        let initial = vec!["child".to_string(), "base".to_string()];
        let changed = propose_target_change(&plugins, &initial, "BASE", false).unwrap();
        assert_eq!(changed, ["child"]);
        assert_eq!(
            selection_states(&plugins, &changed).unwrap(),
            [
                Inclusion::Required,
                Inclusion::Explicit,
                Inclusion::Unselected
            ]
        );
        assert_eq!(
            propose_target_change(&plugins, &initial, "bad", true),
            Err(SelectionError::Missing("missing".into()))
        );
        assert_eq!(initial, ["child", "base"]);
        assert_eq!(
            propose_target_change(&plugins, &initial, "CHILD", true).unwrap(),
            initial
        );
    }
    #[test]
    fn refuses_missing_and_duplicate_names() {
        assert_eq!(
            selection_closure(&[plugin("a", &["missing"])], &["a".into()]),
            Err(SelectionError::Missing("missing".into()))
        );
        assert_eq!(
            selection_closure(&[], &["target".into()]),
            Err(SelectionError::Missing("target".into()))
        );
        assert_eq!(
            selection_closure(&[plugin("a", &[]), plugin("A", &[])], &[]),
            Err(SelectionError::Duplicate("A".into()))
        );
    }
    #[test]
    fn refuses_cycles() {
        let plugins = [plugin("a", &["b"]), plugin("b", &["a"])];
        assert_eq!(
            selection_closure(&plugins, &["a".into()]),
            Err(SelectionError::Cycle("a".into()))
        );
        assert_eq!(
            selection_closure(&[plugin("a", &["a"])], &["a".into()]),
            Err(SelectionError::Cycle("a".into()))
        );
    }

    #[test]
    fn reads_master_metadata_and_refuses_invalid_input() {
        let mut file = [0; 24].to_vec();
        file[..4].copy_from_slice(b"TES4");
        file[4..8].copy_from_slice(&12_u32.to_le_bytes());
        file.extend_from_slice(b"MAST\x06\0A.esm\0");
        let (_, plugin) = read_plugin("child.esp".into(), &file[..]).unwrap();
        assert_eq!(plugin.masters, ["A.esm"]);
        file[30] = 0xff;
        assert_eq!(
            read_plugin("child.esp".into(), &file[..])
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            read_plugin("child.esp".into(), &b"short"[..])
                .unwrap_err()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    #[test]
    fn selects_dependencies_from_synthetic_plugin_headers() {
        fn file_with_master(master: Option<&str>) -> Vec<u8> {
            let mut payload = Vec::new();
            if let Some(master) = master {
                payload.extend_from_slice(b"MAST");
                payload.extend_from_slice(&((master.len() + 1) as u16).to_le_bytes());
                payload.extend_from_slice(master.as_bytes());
                payload.push(0);
            }
            let mut file = [0; 24].to_vec();
            file[..4].copy_from_slice(b"TES4");
            file[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            file.extend(payload);
            file
        }
        let (_, base) = read_plugin("base.esm".into(), &file_with_master(None)[..]).unwrap();
        let (_, child) =
            read_plugin("child.esp".into(), &file_with_master(Some("base.esm"))[..]).unwrap();
        assert_eq!(
            selection_closure(&[base, child], &["child.esp".into()]).unwrap(),
            [0, 1]
        );
    }
}

#[cfg(test)]
mod record_detail_service_tests {
    use super::*;
    #[test]
    fn decodes_only_hedr_inside_tes4() {
        let mut bytes = [0; 12];
        bytes[..4].copy_from_slice(&1.7f32.to_le_bytes());
        assert!(
            decode_header_subrecord(*b"TES4", *b"HEDR", &bytes)
                .unwrap()
                .is_some()
        );
        assert!(
            decode_header_subrecord(*b"ARMO", *b"HEDR", &bytes)
                .unwrap()
                .is_none()
        );
        assert!(
            decode_header_subrecord(*b"TES4", *b"UNKN", &bytes)
                .unwrap()
                .is_none()
        );
        assert!(decode_header_subrecord(*b"TES4", *b"HEDR", &bytes[..11]).is_err());
    }
    #[test]
    fn recognizes_only_bounded_ascii_tes4_text() {
        for (sig, label) in [
            (b"CNAM", "Author"),
            (b"SNAM", "Description"),
            (b"MAST", "Master"),
        ] {
            assert_eq!(
                decode_header_text(*b"TES4", *sig, b"Test\0").unwrap(),
                Some(HeaderText {
                    label,
                    text: "Test"
                })
            );
            assert!(
                decode_header_text(*b"ARMO", *sig, b"Test\0")
                    .unwrap()
                    .is_none()
            );
            for invalid in [
                &b"test"[..],
                &b"a\0b\0"[..],
                &b"\x80\0"[..],
                &b"\x01\0"[..],
                &[][..],
            ] {
                assert!(decode_header_text(*b"TES4", *sig, invalid).is_err());
            }
        }
        assert_eq!(
            decode_header_text(*b"TES4", *b"CNAM", b"\0")
                .unwrap()
                .unwrap()
                .text,
            ""
        );
        assert_eq!(
            decode_header_text(*b"TES4", *b"SNAM", b"a\r\nb\t\0")
                .unwrap()
                .unwrap()
                .text,
            "a\r\nb\t"
        );
        assert!(decode_header_text(*b"TES4", *b"SNAM", &vec![0; 4097]).is_err());
        assert!(
            decode_header_text(*b"TES4", *b"UNKN", &[])
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn armor_fields_are_context_sensitive_and_rating_is_scaled() {
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&250i32.to_le_bytes());
        bytes[4..].copy_from_slice(&2.5f32.to_le_bytes());
        assert_eq!(
            decode_armor_subrecord(*b"ARMO", *b"DATA", &bytes).unwrap(),
            Some(ArmorFields::Data {
                value: 250,
                weight: 2.5
            })
        );
        assert_eq!(
            decode_armor_subrecord(*b"ARMO", *b"DNAM", &1250i32.to_le_bytes()).unwrap(),
            Some(ArmorFields::Rating { rating: 12.5 })
        );
        assert!(
            decode_armor_subrecord(*b"TES4", *b"DATA", &bytes)
                .unwrap()
                .is_none()
        );
        assert!(
            decode_armor_subrecord(*b"ARMO", *b"UNKN", &bytes)
                .unwrap()
                .is_none()
        );
        assert!(decode_armor_subrecord(*b"ARMO", *b"DATA", &bytes[..7]).is_err());
        assert!(decode_armor_subrecord(*b"ARMO", *b"DNAM", &bytes).is_err());
    }
    #[test]
    fn weapon_data_is_only_decoded_for_the_correct_record_and_subrecord() {
        let mut bytes = [0; 10];
        bytes[..4].copy_from_slice(&450u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&8.5f32.to_le_bytes());
        bytes[8..].copy_from_slice(&12u16.to_le_bytes());
        let fields = decode_weapon_subrecord(*b"WEAP", *b"DATA", &bytes)
            .unwrap()
            .unwrap();
        assert_eq!((fields.value, fields.weight, fields.damage), (450, 8.5, 12));
        assert!(
            decode_weapon_subrecord(*b"ARMO", *b"DATA", &bytes)
                .unwrap()
                .is_none()
        );
        assert!(
            decode_weapon_subrecord(*b"WEAP", *b"DNAM", &bytes)
                .unwrap()
                .is_none()
        );
        assert!(decode_weapon_subrecord(*b"WEAP", *b"DATA", &bytes[..9]).is_err());
    }
    #[test]
    fn weapon_handling_is_context_sensitive() {
        let mut bytes = [0; 12];
        bytes[4..8].copy_from_slice(&1.25f32.to_le_bytes());
        bytes[8..12].copy_from_slice(&0.75f32.to_le_bytes());
        let result = decode_weapon_handling(*b"WEAP", *b"DNAM", &bytes)
            .unwrap()
            .unwrap();
        assert_eq!((result.speed, result.reach), (1.25, 0.75));
        assert!(
            decode_weapon_handling(*b"ARMO", *b"DNAM", &bytes)
                .unwrap()
                .is_none()
        );
        assert!(
            decode_weapon_handling(*b"WEAP", *b"DATA", &bytes)
                .unwrap()
                .is_none()
        );
        assert!(decode_weapon_handling(*b"WEAP", *b"DNAM", &bytes[..11]).is_err());
    }
    #[test]
    fn synthetic_plugin_flows_from_index_to_schema_fields() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut record = [0u8; 24];
        record[..4].copy_from_slice(b"MISC");
        record[4..8].copy_from_slice(&14u32.to_le_bytes());
        record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
        bytes.extend_from_slice(&record);
        bytes.extend_from_slice(b"DATA\x08\x00");
        bytes.extend_from_slice(&23i32.to_le_bytes());
        bytes.extend_from_slice(&1.25f32.to_le_bytes());
        fs::write(dir.path().join("fixture.esp"), &bytes).unwrap();
        let index = inspect_plugin(dir.path(), "fixture.esp", &AtomicBool::new(false)).unwrap();
        let kind = index
            .types
            .iter()
            .find(|kind| kind.signature == *b"MISC")
            .unwrap();
        let detail =
            inspect_record(dir.path(), "fixture.esp", kind.signature, &kind.records[0]).unwrap();
        let (same_detail, context) = inspect_record_with_context(
            dir.path(),
            "fixture.esp",
            kind.signature,
            &kind.records[0],
        )
        .unwrap();
        assert_eq!(same_detail, detail);
        assert_eq!(context.name, "fixture.esp");
        assert!(context.masters.is_empty());
        let fields = decode_schema_fields(
            kind.signature,
            detail.subrecords[0].signature,
            detail.subrecord_bytes(0).unwrap(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(fields.fields[0].value, SchemaValue::Signed(23));
        assert_eq!(fields.fields[1].value, SchemaValue::Float(1.25));
        assert_eq!(fs::read(dir.path().join("fixture.esp")).unwrap(), bytes);
    }
    #[test]
    fn record_context_reads_the_current_header_from_the_open_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        bytes[4..8].copy_from_slice(&12u32.to_le_bytes());
        bytes.extend_from_slice(b"MAST\x06\x00a.esm\x00");
        let offset = bytes.len() as u64;
        let mut record = [0u8; 24];
        record[..4].copy_from_slice(b"COBJ");
        record[4..8].copy_from_slice(&10u32.to_le_bytes());
        record[12..16].copy_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&record);
        bytes.extend_from_slice(b"CNAM\x04\x00");
        bytes.extend_from_slice(&0x00000800u32.to_le_bytes());
        fs::write(dir.path().join("fixture.esp"), &bytes).unwrap();
        let location = RecordLocation {
            raw_form_id: 1,
            offset,
            flags: 0,
        };
        let (details, plugin) =
            inspect_record_with_context(dir.path(), "fixture.esp", *b"COBJ", &location).unwrap();
        assert_eq!(plugin.masters, vec!["a.esm"]);
        assert_eq!(
            resolve_relative_reference(&plugin, 0x800),
            RelativeReference::Slot {
                plugin: "a.esm",
                object_id: 0x800
            }
        );
        assert_eq!(
            details.subrecord_bytes(0),
            Some(&0x800u32.to_le_bytes()[..])
        );
        assert!(
            inspect_record_with_context(dir.path(), "fixture.esp", *b"ARMO", &location).is_err()
        );
        assert!(
            inspect_record_with_context(dir.path(), "../fixture.esp", *b"COBJ", &location).is_err()
        );
        assert_eq!(fs::read(dir.path().join("fixture.esp")).unwrap(), bytes);
    }
    #[test]
    fn resolves_only_valid_master_slots_and_nulls() {
        let plugin = Plugin {
            localized: false,
            name: "Patch.esp".into(),
            masters: vec!["Skyrim.esm".into(), "Other.esm".into()],
        };
        assert_eq!(
            resolve_relative_reference(&plugin, 0),
            RelativeReference::Null
        );
        assert_eq!(
            resolve_relative_reference(&plugin, 0x00000800),
            RelativeReference::Slot {
                plugin: "Skyrim.esm",
                object_id: 0x800
            }
        );
        assert_eq!(
            resolve_relative_reference(&plugin, 0x01abcdef),
            RelativeReference::Slot {
                plugin: "Other.esm",
                object_id: 0xabcdef
            }
        );
        assert_eq!(
            resolve_relative_reference(&plugin, 0x02000800),
            RelativeReference::Slot {
                plugin: "Patch.esp",
                object_id: 0x800
            }
        );
        assert_eq!(
            resolve_relative_reference(&plugin, 0x03000800),
            RelativeReference::InvalidIndex(3)
        );
        assert_eq!(
            resolve_relative_reference(&plugin, 0xff000800),
            RelativeReference::InvalidIndex(255)
        );
        let masterless = Plugin {
            localized: false,
            name: "Alone.esp".into(),
            masters: vec![],
        };
        assert_eq!(
            resolve_relative_reference(&masterless, 1),
            RelativeReference::Slot {
                plugin: "Alone.esp",
                object_id: 1
            }
        );
        for invalid in [
            Plugin {
                localized: false,
                name: "".into(),
                masters: vec![],
            },
            Plugin {
                localized: false,
                name: "x.esp".into(),
                masters: vec!["".into()],
            },
            Plugin {
                localized: false,
                name: "x.esp".into(),
                masters: vec!["X.ESP".into()],
            },
            Plugin {
                localized: false,
                name: "x.esp".into(),
                masters: vec!["A.esm".into(), "a.ESM".into()],
            },
            Plugin {
                localized: false,
                name: "x.esp".into(),
                masters: vec!["a".into(); 255],
            },
        ] {
            assert_eq!(
                resolve_relative_reference(&invalid, 1),
                RelativeReference::InvalidMasters
            );
        }
    }
    proptest::proptest! {
        #[test]
        fn relative_reference_preserves_24_object_bits(object_id in 1u32..=0x00ff_ffff, index in 0u8..=4) {
            let plugin = Plugin { localized: false, name: "self.esp".into(), masters: vec!["a.esm".into(), "b.esm".into(), "c.esm".into(), "d.esm".into()] };
            let raw = (u32::from(index) << 24) | object_id;
            match resolve_relative_reference(&plugin, raw) {
                RelativeReference::Slot { object_id: resolved, .. } => proptest::prop_assert_eq!(object_id, resolved),
                _ => proptest::prop_assert!(false, "valid slot must resolve"),
            }
        }
    }
    #[test]
    fn editor_search_handles_matches_errors_compression_and_cancellation() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        fn sub(data: &[u8]) -> Vec<u8> {
            let mut v = b"EDID".to_vec();
            v.extend_from_slice(&(data.len() as u16).to_le_bytes());
            v.extend_from_slice(data);
            v
        }
        fn record(out: &mut Vec<u8>, id: u32, flags: u32, payload: &[u8]) {
            let mut h = [0; 24];
            h[..4].copy_from_slice(b"ARMO");
            h[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            h[8..12].copy_from_slice(&flags.to_le_bytes());
            h[12..16].copy_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&h);
            out.extend_from_slice(payload);
        }
        record(&mut bytes, 1, 0, &sub(b"IronArmor\0"));
        record(&mut bytes, 2, 0, &sub(b"bad"));
        record(&mut bytes, 3, 0, &[]);
        record(&mut bytes, 4, 0, &sub(b"\xff\0"));
        let raw = sub(b"IRONHelmet\0");
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&raw).unwrap();
        let mut compressed = (raw.len() as u32).to_le_bytes().to_vec();
        compressed.extend(encoder.finish().unwrap());
        record(&mut bytes, 5, 0x40000, &compressed);
        fs::write(dir.path().join("fixture.esp"), &bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
        let kind = index
            .types
            .iter()
            .find(|k| k.signature == *b"ARMO")
            .unwrap();
        let result = search_editor_ids(
            dir.path(),
            "fixture.esp",
            *b"ARMO",
            &kind.records,
            "iRoN",
            &cancel,
        )
        .unwrap();
        assert_eq!(
            result,
            EditorSearch {
                matches: vec![
                    EditorMatch {
                        index: 0,
                        preview: "IronArmor".into(),
                        drafted: false,
                    },
                    EditorMatch {
                        index: 4,
                        preview: "IRONHelmet".into(),
                        drafted: false,
                    }
                ],
                scanned: 5,
                skipped: 2,
                total: 5,
                limited: false
            }
        );
        assert!(
            search_editor_ids(
                dir.path(),
                "fixture.esp",
                *b"ARMO",
                &kind.records,
                " ",
                &cancel
            )
            .is_err()
        );
        assert!(
            search_editor_ids(
                dir.path(),
                "fixture.esp",
                *b"ARMO",
                &kind.records,
                "é",
                &cancel
            )
            .is_err()
        );
        assert!(
            search_editor_ids(
                dir.path(),
                "fixture.esp",
                *b"ARMO",
                &kind.records,
                &"a".repeat(129),
                &cancel
            )
            .is_err()
        );
        assert!(
            search_editor_ids(
                dir.path(),
                "../fixture.esp",
                *b"ARMO",
                &kind.records,
                "iron",
                &cancel
            )
            .is_err()
        );
        assert!(
            search_editor_ids(
                dir.path(),
                "fixture.esp",
                *b"WEAP",
                &kind.records,
                "iron",
                &cancel
            )
            .is_err()
        );
        assert_eq!(
            search_editor_ids(
                dir.path(),
                "fixture.esp",
                *b"ARMO",
                &kind.records,
                "iron",
                &AtomicBool::new(true)
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(fs::read(dir.path().join("fixture.esp")).unwrap(), bytes);
    }
    #[test]
    fn selected_editor_search_opens_hits_and_reports_failures_and_stale_results() {
        let dir = tempfile::tempdir().unwrap();
        fn fixture(sig: &[u8; 4], id: u32, editor: &[u8]) -> Vec<u8> {
            let mut bytes = vec![0; 24];
            bytes[..4].copy_from_slice(b"TES4");
            let mut header = [0; 24];
            header[..4].copy_from_slice(sig);
            header[4..8].copy_from_slice(&((editor.len() + 6) as u32).to_le_bytes());
            header[12..16].copy_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(&header);
            bytes.extend_from_slice(b"EDID");
            bytes.extend_from_slice(&(editor.len() as u16).to_le_bytes());
            bytes.extend_from_slice(editor);
            bytes
        }
        let a = fixture(b"ARMO", 1, b"IronArmor\0");
        let b = fixture(b"WEAP", 2, b"IronSword\0");
        fs::write(dir.path().join("a.esp"), &a).unwrap();
        fs::write(dir.path().join("b.esp"), &b).unwrap();
        let names = vec!["a.esp".into(), "missing.esp".into(), "b.esp".into()];
        let cancel = AtomicBool::new(false);
        let result = search_selected_editor_ids(dir.path(), &names, "iron", &cancel).unwrap();
        assert_eq!(result.plugins_searched, 2);
        assert_eq!(result.plugins_total, 3);
        assert_eq!(result.failed_plugins.len(), 1);
        assert_eq!(result.matches.len(), 2);
        assert_eq!(result.matches[0].plugin, "a.esp");
        assert_eq!(result.matches[1].plugin, "b.esp");
        let opened =
            open_selected_editor_match(dir.path(), &result.matches[1], &names, &cancel).unwrap();
        assert_eq!(opened.name, "b.esp");
        assert_eq!(opened.details.editor_id.as_deref(), Some(&b"IronSword"[..]));
        assert!(
            open_selected_editor_match(dir.path(), &result.matches[1], &names[..1], &cancel)
                .is_err()
        );
        fs::write(
            dir.path().join("b.esp"),
            fixture(b"WEAP", 2, b"GoldSword\0"),
        )
        .unwrap();
        assert!(
            open_selected_editor_match(dir.path(), &result.matches[1], &names, &cancel).is_err()
        );
        assert!(search_selected_editor_ids(dir.path(), &[], "x", &cancel).is_err());
        assert!(search_selected_editor_ids(dir.path(), &names, "", &cancel).is_err());
        assert!(
            search_selected_editor_ids(dir.path(), &["a.esp".into(), "A.ESP".into()], "x", &cancel)
                .is_err()
        );
        assert_eq!(
            search_selected_editor_ids(dir.path(), &names, "x", &AtomicBool::new(true))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(fs::read(dir.path().join("a.esp")).unwrap(), a);
    }
    #[test]
    fn session_editor_drafts_are_searchable_and_stale_drafts_are_refused() {
        fn record(sig: &[u8; 4], id: u32, name: &[u8]) -> Vec<u8> {
            let mut bytes = vec![0; 24];
            bytes[..4].copy_from_slice(sig);
            bytes[4..8].copy_from_slice(&((6 + name.len()) as u32).to_le_bytes());
            bytes[12..16].copy_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(b"EDID");
            bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
            bytes.extend_from_slice(name);
            bytes
        }
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        bytes.extend(record(b"ARMO", 0x800, b"OldSword\0"));
        bytes.extend(record(b"MISC", 0x801, b"OldHelmet\0"));
        fs::write(dir.path().join("a.esp"), &bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "a.esp", &cancel).unwrap();
        let armor = index
            .types
            .iter()
            .find(|kind| kind.signature == *b"ARMO")
            .unwrap();
        let source = draft::DraftSource {
            plugin: Plugin {
                localized: false,
                name: "a.esp".into(),
                masters: vec![],
            },
            signature: *b"ARMO",
            location: armor.records[0].clone(),
        };
        let original = draft::read_editor_id(dir.path(), &source, &cancel).unwrap();
        let mut workspace = draft::DraftWorkspace::default();
        let proposal = workspace
            .propose(original.clone(), "NewSword".into())
            .unwrap();
        workspace.apply(&proposal, &original).unwrap();
        let drafts = workspace.editor_drafts_snapshot();
        let old = search_editor_ids_with_drafts(
            dir.path(),
            "a.esp",
            *b"ARMO",
            &armor.records,
            "old",
            &cancel,
            &drafts,
        )
        .unwrap();
        assert!(old.matches.is_empty());
        let current = search_editor_ids_with_drafts(
            dir.path(),
            "a.esp",
            *b"ARMO",
            &armor.records,
            "new",
            &cancel,
            &drafts,
        )
        .unwrap();
        assert_eq!(current.matches.len(), 1);
        assert!(current.matches[0].drafted);
        assert_eq!(current.matches[0].preview, "NewSword");
        let disk = search_editor_ids(
            dir.path(),
            "a.esp",
            *b"ARMO",
            &armor.records,
            "old",
            &cancel,
        )
        .unwrap();
        assert_eq!(disk.matches.len(), 1);
        assert!(!disk.matches[0].drafted);
        let whole = search_plugin_editor_ids_with_drafts(
            dir.path(),
            "a.esp",
            &index,
            "old",
            &cancel,
            &drafts,
        )
        .unwrap();
        assert_eq!(whole.matches.len(), 1);
        assert_eq!(whole.matches[0].preview, "OldHelmet");
        let names = ["a.esp".to_string()];
        let selected = search_selected_editor_ids_page_with_drafts(
            dir.path(),
            &names,
            "new",
            &cancel,
            None,
            &drafts,
        )
        .unwrap();
        assert_eq!(selected.matches.len(), 1);
        assert!(selected.matches[0].drafted);
        let target = open_selected_editor_match_with_drafts(
            dir.path(),
            &selected.matches[0],
            &names,
            &cancel,
            &drafts,
        )
        .unwrap();
        assert_eq!(target.details.editor_id.as_deref(), Some(&b"OldSword"[..]));
        assert!(
            open_selected_editor_match(dir.path(), &selected.matches[0], &names, &cancel).is_err()
        );
        let mut many = vec!["a.esp".to_string()];
        many.extend((0..32).map(|i| format!("missing{i}.esp")));
        let page = search_selected_editor_ids_page_with_drafts(
            dir.path(),
            &many,
            "new",
            &cancel,
            None,
            &drafts,
        )
        .unwrap();
        let cursor = page.next.unwrap();
        workspace.undo().unwrap();
        let changed = workspace.editor_drafts_snapshot();
        assert!(
            search_selected_editor_ids_page_with_drafts(
                dir.path(),
                &many,
                "new",
                &cancel,
                Some(cursor),
                &changed
            )
            .is_err()
        );
        assert!(
            open_selected_editor_match_with_drafts(
                dir.path(),
                &selected.matches[0],
                &names,
                &cancel,
                &changed
            )
            .is_err()
        );
        bytes[source.location.offset as usize + 30] = b'X';
        fs::write(dir.path().join("a.esp"), bytes).unwrap();
        assert!(
            search_editor_ids_with_drafts(
                dir.path(),
                "a.esp",
                *b"ARMO",
                &armor.records,
                "new",
                &cancel,
                &drafts
            )
            .is_err()
        );
        let failed = search_selected_editor_ids_page_with_drafts(
            dir.path(),
            &names,
            "new",
            &cancel,
            None,
            &drafts,
        )
        .unwrap();
        assert_eq!(failed.failed_plugins.len(), 1);
    }

    #[test]
    fn selected_editor_search_reports_plugin_limit() {
        let dir = tempfile::tempdir().unwrap();
        let names: Vec<_> = (0..33).map(|i| format!("missing{i}.esp")).collect();
        let result =
            search_selected_editor_ids(dir.path(), &names, "x", &AtomicBool::new(false)).unwrap();
        assert_eq!(
            (
                result.plugins_searched,
                result.plugins_total,
                result.failed_plugins.len(),
                result.limited
            ),
            (0, 33, 32, true)
        );
    }

    #[test]
    fn selected_editor_search_names_partially_searched_plugin() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&8u32.to_le_bytes());
        for _ in 0..10_001 {
            bytes.extend_from_slice(&record);
            bytes.extend_from_slice(b"EDID\x02\x00x\x00");
        }
        fs::write(dir.path().join("many.esp"), bytes).unwrap();
        let result = search_selected_editor_ids(
            dir.path(),
            &["many.esp".into(), "later.esp".into()],
            "x",
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(result.limited);
        assert_eq!(result.partial_plugin.as_deref(), Some("many.esp"));
        assert_eq!(result.matches.len(), 10_000);
        assert_eq!(result.plugins_searched, 1);
        let cursor = result.next.unwrap();
        assert_eq!(cursor.plugin_index, 0);
        let names = ["many.esp".into(), "later.esp".into()];
        assert!(
            search_selected_editor_ids_page(
                dir.path(),
                &names,
                "different",
                &AtomicBool::new(false),
                Some(cursor.clone())
            )
            .is_err()
        );
        let next = search_selected_editor_ids_page(
            dir.path(),
            &names,
            "x",
            &AtomicBool::new(false),
            Some(cursor.clone()),
        )
        .unwrap();
        assert_eq!(next.matches.len(), 1);
        assert_eq!(next.matches[0].plugin, "many.esp");
        assert_eq!(next.failed_plugins[0].0, "later.esp");
        assert!(next.next.is_none());
        let mut changed = fs::read(dir.path().join("many.esp")).unwrap();
        changed.push(0);
        fs::write(dir.path().join("many.esp"), changed).unwrap();
        assert!(
            search_selected_editor_ids_page(
                dir.path(),
                &names,
                "x",
                &AtomicBool::new(false),
                Some(cursor)
            )
            .unwrap_err()
            .to_string()
            .contains("changed")
        );
    }

    #[test]
    fn selection_search_continues_without_losing_matches_between_types() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        for sig in [b"ARMO", b"WEAP"] {
            let mut record = [0; 24];
            record[..4].copy_from_slice(sig);
            record[4..8].copy_from_slice(&8u32.to_le_bytes());
            for id in 0..6_000u32 {
                record[12..16].copy_from_slice(&id.to_le_bytes());
                bytes.extend_from_slice(&record);
                bytes.extend_from_slice(b"EDID\x02\x00x\x00");
            }
        }
        fs::write(dir.path().join("fixture.esp"), bytes).unwrap();
        let names = ["fixture.esp".to_string()];
        let cancel = AtomicBool::new(false);
        let first = search_selected_editor_ids(dir.path(), &names, "x", &cancel).unwrap();
        assert_eq!(first.matches.len(), 10_000);
        assert_eq!(first.matches.last().unwrap().location.raw_form_id, 3999);
        let second =
            search_selected_editor_ids_page(dir.path(), &names, "x", &cancel, first.next).unwrap();
        assert_eq!(second.matches.len(), 2_000);
        assert_eq!(second.matches[0].location.raw_form_id, 4000);
        assert_eq!(second.matches.last().unwrap().location.raw_form_id, 5999);
        assert!(second.next.is_none());
    }

    #[test]
    fn selection_search_resumes_after_record_scan_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        for _ in 0..100_001 {
            bytes.extend_from_slice(&record);
        }
        fs::write(dir.path().join("large.esp"), bytes).unwrap();
        let names = ["large.esp".to_string()];
        let cancel = AtomicBool::new(false);
        let first = search_selected_editor_ids(dir.path(), &names, "x", &cancel).unwrap();
        assert_eq!(first.records_scanned, 100_000);
        assert_eq!(first.partial_plugin.as_deref(), Some("large.esp"));
        let second =
            search_selected_editor_ids_page(dir.path(), &names, "x", &cancel, first.next).unwrap();
        assert_eq!(second.records_scanned, 2);
        assert!(second.next.is_none());
    }

    #[test]
    fn plugin_editor_search_reports_skipped_records() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&7u32.to_le_bytes());
        bytes.extend_from_slice(&record);
        bytes.extend_from_slice(b"EDID\x01\x00x");
        fs::write(dir.path().join("fixture.esp"), bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
        let result =
            search_plugin_editor_ids(dir.path(), "fixture.esp", &index, "x", &cancel).unwrap();
        assert_eq!(
            (result.scanned, result.total, result.skipped, result.limited),
            (2, 2, 1, false)
        );
        assert!(result.matches.is_empty());
    }
    #[test]
    fn plugin_editor_search_finds_multiple_types_and_respects_global_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        for sig in [b"ARMO", b"WEAP"] {
            let mut record = [0; 24];
            record[..4].copy_from_slice(sig);
            record[4..8].copy_from_slice(&8u32.to_le_bytes());
            for _ in 0..6_000 {
                bytes.extend_from_slice(&record);
                bytes.extend_from_slice(b"EDID\x02\x00x\x00");
            }
        }
        fs::write(dir.path().join("fixture.esp"), &bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
        let result =
            search_plugin_editor_ids(dir.path(), "fixture.esp", &index, "X", &cancel).unwrap();
        assert_eq!(result.matches.len(), 10_000);
        assert!(result.limited);
        assert_eq!(result.total, 12_001);
        assert_eq!(result.scanned, 10_001);
        assert_eq!(result.skipped, 0);
        assert_eq!(
            index.types[result.matches[0].type_index].signature,
            *b"ARMO"
        );
        assert_eq!(
            index.types[result.matches[6_000].type_index].signature,
            *b"WEAP"
        );
        assert_eq!(result.matches[6_000].record_index, 0);
        assert_eq!(result.matches[6_000].preview, "x");
        let no_match =
            search_plugin_editor_ids(dir.path(), "fixture.esp", &index, "missing", &cancel)
                .unwrap();
        assert!(!no_match.limited);
        assert!(no_match.matches.is_empty());
        assert!(search_plugin_editor_ids(dir.path(), "fixture.esp", &index, "", &cancel).is_err());
        assert_eq!(
            search_plugin_editor_ids(
                dir.path(),
                "fixture.esp",
                &index,
                "x",
                &AtomicBool::new(true)
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(fs::read(dir.path().join("fixture.esp")).unwrap(), bytes);
    }
    #[test]
    fn editor_search_escapes_control_bytes_and_truncates_long_previews() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut id = vec![b'x'; 130];
        id[1] = b'\n';
        id.push(0);
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&((id.len() + 6) as u32).to_le_bytes());
        bytes.extend_from_slice(&record);
        bytes.extend_from_slice(b"EDID");
        bytes.extend_from_slice(&(id.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&id);
        fs::write(dir.path().join("fixture.esp"), bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
        let kind = index
            .types
            .iter()
            .find(|kind| kind.signature == *b"ARMO")
            .unwrap();
        let result = search_editor_ids(
            dir.path(),
            "fixture.esp",
            *b"ARMO",
            &kind.records,
            "x",
            &cancel,
        )
        .unwrap();
        assert_eq!(result.matches.len(), 1);
        assert!(result.matches[0].preview.starts_with(r"x\nx"));
        assert!(result.matches[0].preview.ends_with("… (truncated)"));
        assert!(!result.matches[0].preview.contains('\n'));
        assert!(result.matches[0].preview.len() < 160);
    }
    #[test]
    fn editor_search_reports_record_scan_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        for _ in 0..100_001 {
            bytes.extend_from_slice(&record);
        }
        fs::write(dir.path().join("fixture.esp"), bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
        let kind = index
            .types
            .iter()
            .find(|kind| kind.signature == *b"ARMO")
            .unwrap();
        let result = search_editor_ids(
            dir.path(),
            "fixture.esp",
            *b"ARMO",
            &kind.records,
            "x",
            &cancel,
        )
        .unwrap();
        assert_eq!(
            (
                result.scanned,
                result.matches.len(),
                result.skipped,
                result.total,
                result.limited
            ),
            (100_000, 0, 0, 100_001, true)
        );
    }
    #[test]
    fn editor_labels_follow_list_order_and_report_errors() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(&record);
        bytes.extend_from_slice(b"EDID\x02\x00a\x00");
        record[4..8].copy_from_slice(&0u32.to_le_bytes());
        record[12..16].copy_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&record);
        fs::write(dir.path().join("fixture.esp"), &bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
        let kind = index
            .types
            .iter()
            .find(|kind| kind.signature == *b"ARMO")
            .unwrap();
        let read = |signature, cancel: &AtomicBool| {
            record_labels(dir.path(), "fixture.esp", signature, &kind.records, cancel)
        };
        let labels = read(*b"ARMO", &cancel).unwrap();
        assert_eq!(labels[0].editor_id.as_deref(), Some("a"));
        assert_eq!(labels[1], RecordLabel::default());
        assert_eq!(
            read(*b"ARMA", &cancel).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            read(*b"ARMO", &AtomicBool::new(true)).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
    }

    #[test]
    fn every_record_of_a_large_group_has_its_name_read() {
        // The first version stopped after 5,000 and left the rest without names.
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        for number in 0..5_002u32 {
            let id = format!("Static{number:04}\0");
            let mut record = [0; 24];
            record[..4].copy_from_slice(b"STAT");
            record[4..8].copy_from_slice(&(id.len() as u32 + 6).to_le_bytes());
            record[12..16].copy_from_slice(&number.to_le_bytes());
            bytes.extend_from_slice(&record);
            bytes.extend_from_slice(b"EDID");
            bytes.extend_from_slice(&(id.len() as u16).to_le_bytes());
            bytes.extend_from_slice(id.as_bytes());
        }
        fs::write(dir.path().join("fixture.esp"), bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
        let kind = index
            .types
            .iter()
            .find(|kind| kind.signature == *b"STAT")
            .unwrap();
        let labels =
            record_labels(dir.path(), "fixture.esp", *b"STAT", &kind.records, &cancel).unwrap();
        assert_eq!(labels.len(), 5_002);
        assert_eq!(labels[5_001].editor_id.as_deref(), Some("Static5001"));
    }

    #[test]
    fn record_labels_read_inline_and_localized_names() {
        let read = |flags: u32, full: &[u8]| {
            let dir = tempfile::tempdir().unwrap();
            let mut bytes = vec![0; 24];
            bytes[..4].copy_from_slice(b"TES4");
            bytes[8..12].copy_from_slice(&flags.to_le_bytes());
            let mut body = b"FULL".to_vec();
            body.extend_from_slice(&(full.len() as u16).to_le_bytes());
            body.extend_from_slice(full);
            let mut record = [0; 24];
            record[..4].copy_from_slice(b"ARMO");
            record[4..8].copy_from_slice(&(body.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&record);
            bytes.extend_from_slice(&body);
            fs::write(dir.path().join("fixture.esp"), bytes).unwrap();
            let cancel = AtomicBool::new(false);
            let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
            let kind = index
                .types
                .iter()
                .find(|kind| kind.signature == *b"ARMO")
                .unwrap();
            record_labels(dir.path(), "fixture.esp", *b"ARMO", &kind.records, &cancel)
                .unwrap()
                .remove(0)
                .name
        };
        let text = |value: &str| RecordName::Text(value.to_owned());
        assert_eq!(read(0, "철 갑옷\0".as_bytes()), text("철 갑옷"));
        assert_eq!(read(0, b"Caf\xe9\tone\0"), text("Caf\u{fffd} one"));
        assert_eq!(read(0, b"\0"), RecordName::None);
        assert_eq!(
            read(0x80, &0x1234u32.to_le_bytes()),
            RecordName::Localized(0x1234)
        );
        assert_eq!(read(0x80, &[0; 4]), RecordName::None);
        assert_eq!(read(0x80, b"Iron\0"), RecordName::None);
    }

    #[test]
    fn plugin_kind_uses_extension_and_header_flags() {
        assert_eq!(plugin_kind("a.esp", 0), PluginKind::Regular);
        assert_eq!(plugin_kind("a.esm", 0), PluginKind::Master);
        assert_eq!(plugin_kind("a.esp", 0x1), PluginKind::Master);
        assert_eq!(plugin_kind("a.esl", 0), PluginKind::Light);
        assert_eq!(plugin_kind("a.esp", 0x201), PluginKind::Light);
        assert_eq!(plugin_kind("noextension", 0), PluginKind::Regular);
    }

    #[test]
    fn editor_search_reports_match_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&8u32.to_le_bytes());
        for _ in 0..10_001 {
            bytes.extend_from_slice(&record);
            bytes.extend_from_slice(b"EDID\x02\x00x\x00");
        }
        fs::write(dir.path().join("fixture.esp"), &bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
        let kind = index
            .types
            .iter()
            .find(|kind| kind.signature == *b"ARMO")
            .unwrap();
        let result = search_editor_ids(
            dir.path(),
            "fixture.esp",
            *b"ARMO",
            &kind.records,
            "x",
            &cancel,
        )
        .unwrap();
        assert_eq!(
            (
                result.scanned,
                result.matches.len(),
                result.skipped,
                result.total,
                result.limited
            ),
            (10_000, 10_000, 0, 10_001, true)
        );
    }
    #[test]
    fn follow_reference_opens_only_unique_selected_origin_and_detects_stale_data() {
        fn record(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let mut header = vec![0; 24];
            header[..4].copy_from_slice(sig);
            header[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            header[12..16].copy_from_slice(&id.to_le_bytes());
            header.extend_from_slice(payload);
            header
        }
        fn sub(sig: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
            let mut out = sig.to_vec();
            out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(bytes);
            out
        }
        let dir = tempfile::tempdir().unwrap();
        let mut target = record(b"TES4", 0, &[]);
        target.extend(record(b"ARMO", 0x800, &sub(b"EDID", b"TargetArmor\0")));
        let mut source = record(b"TES4", 0, &sub(b"MAST", b"target.esm\0"));
        source.extend(record(
            b"COBJ",
            0x01000800,
            &sub(b"CNAM", &0x800u32.to_le_bytes()),
        ));
        fs::write(dir.path().join("target.esm"), &target).unwrap();
        fs::write(dir.path().join("source.esp"), &source).unwrap();
        let cancel = AtomicBool::new(false);
        let source_index = inspect_plugin(dir.path(), "source.esp", &cancel).unwrap();
        let kind = source_index
            .types
            .iter()
            .find(|kind| kind.signature == *b"COBJ")
            .unwrap();
        let (source_detail, source_context) =
            inspect_record_with_context(dir.path(), "source.esp", *b"COBJ", &kind.records[0])
                .unwrap();
        assert_eq!(source_detail.subrecords[0].signature, *b"CNAM");
        let mut request = ReferenceRequest {
            source: source_context,
            source_signature: *b"COBJ",
            source_location: kind.records[0].clone(),
            subrecord_index: 0,
            subrecord_signature: *b"CNAM",
            raw: 0x800,
            allowed_plugins: vec!["source.esp".into(), "target.esm".into()],
        };
        let resolved = follow_reference(dir.path(), &request, &cancel).unwrap();
        assert_eq!(resolved.name, "target.esm");
        assert_eq!(
            resolved.summary.types[resolved.type_index].signature,
            *b"ARMO"
        );
        assert_eq!(
            resolved.details.editor_id.as_deref(),
            Some(&b"TargetArmor"[..])
        );
        request.allowed_plugins.pop();
        assert!(follow_reference(dir.path(), &request, &cancel).is_err());
        request.allowed_plugins.push("target.esm".into());
        request.raw = 0x801;
        assert!(follow_reference(dir.path(), &request, &cancel).is_err());
        request.raw = 0x800;
        request.source.masters.clear();
        assert!(follow_reference(dir.path(), &request, &cancel).is_err());
        request.source.masters.push("target.esm".into());
        request.subrecord_index = 1;
        assert!(follow_reference(dir.path(), &request, &cancel).is_err());
        request.subrecord_index = 0;
        assert_eq!(
            follow_reference(dir.path(), &request, &AtomicBool::new(true))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::Interrupted
        );
        fs::write(dir.path().join("target.esm"), record(b"TES4", 0, &[])).unwrap();
        assert!(
            follow_reference(dir.path(), &request, &cancel)
                .err()
                .unwrap()
                .to_string()
                .contains("not found")
        );
        target.extend(record(b"ARMO", 0x800, &[]));
        fs::write(dir.path().join("target.esm"), &target).unwrap();
        assert!(
            follow_reference(dir.path(), &request, &cancel)
                .err()
                .unwrap()
                .to_string()
                .contains("ambiguous")
        );
        assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), source);
    }

    #[test]
    fn follows_outfit_armatures_and_races_without_misidentifying_types() {
        fn record(signature: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let mut header = vec![0; 24];
            header[..4].copy_from_slice(signature);
            header[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            header[12..16].copy_from_slice(&id.to_le_bytes());
            header.extend_from_slice(payload);
            header
        }
        fn reference(signature: &[u8; 4], id: u32) -> Vec<u8> {
            let mut sub = signature.to_vec();
            sub.extend_from_slice(&4u16.to_le_bytes());
            sub.extend_from_slice(&id.to_le_bytes());
            sub
        }
        let dir = tempfile::tempdir().unwrap();
        let mut file = record(b"TES4", 0, &[]);
        let armor_payload = [
            reference(b"MODL", 0x801),
            reference(b"MODL", 0x802),
            reference(b"RNAM", 0x803),
            reference(b"TNAM", 0x800),
        ]
        .concat();
        file.extend(record(b"ARMO", 0x800, &armor_payload));
        file.extend(record(b"ARMA", 0x801, &reference(b"MODL", 0x803)));
        file.extend(record(b"MISC", 0x802, &[]));
        file.extend(record(b"RACE", 0x803, &[]));
        fs::write(dir.path().join("outfit.esp"), &file).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "outfit.esp", &cancel).unwrap();
        let armor = index
            .types
            .iter()
            .find(|kind| kind.signature == *b"ARMO")
            .unwrap();
        let (_, context) =
            inspect_record_with_context(dir.path(), "outfit.esp", *b"ARMO", &armor.records[0])
                .unwrap();
        let mut request = ReferenceRequest {
            source: context.clone(),
            source_signature: *b"ARMO",
            source_location: armor.records[0].clone(),
            subrecord_index: 0,
            subrecord_signature: *b"MODL",
            raw: 0x801,
            allowed_plugins: vec!["outfit.esp".into()],
        };
        let target = follow_reference(dir.path(), &request, &cancel).unwrap();
        assert_eq!(target.summary.types[target.type_index].signature, *b"ARMA");
        request.subrecord_index = 1;
        request.raw = 0x802;
        assert!(
            follow_reference(dir.path(), &request, &cancel)
                .err()
                .unwrap()
                .to_string()
                .contains("type does not match")
        );
        request.subrecord_index = 2;
        request.subrecord_signature = *b"RNAM";
        request.raw = 0x803;
        let race = follow_reference(dir.path(), &request, &cancel).unwrap();
        assert_eq!(race.summary.types[race.type_index].signature, *b"RACE");
        request.subrecord_index = 3;
        request.subrecord_signature = *b"TNAM";
        request.raw = 0x800;
        assert_eq!(
            follow_reference(dir.path(), &request, &cancel)
                .unwrap()
                .summary
                .types[armor_index(&index)]
            .signature,
            *b"ARMO"
        );
        let addon = index
            .types
            .iter()
            .find(|kind| kind.signature == *b"ARMA")
            .unwrap();
        request.source_signature = *b"ARMA";
        request.source_location = addon.records[0].clone();
        request.subrecord_index = 0;
        request.subrecord_signature = *b"MODL";
        request.raw = 0x803;
        let race = follow_reference(dir.path(), &request, &cancel).unwrap();
        assert_eq!(race.summary.types[race.type_index].signature, *b"RACE");
        assert_eq!(fs::read(dir.path().join("outfit.esp")).unwrap(), file);
        fn armor_index(index: &InspectionSummary) -> usize {
            index
                .types
                .iter()
                .position(|kind| kind.signature == *b"ARMO")
                .unwrap()
        }
    }

    #[test]
    fn finds_and_compares_overrides_across_file_relative_slots() {
        fn record(sig: &[u8; 4], id: u32, flags: u32, payload: &[u8]) -> Vec<u8> {
            let mut h = vec![0; 24];
            h[..4].copy_from_slice(sig);
            h[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            h[8..12].copy_from_slice(&flags.to_le_bytes());
            h[12..16].copy_from_slice(&id.to_le_bytes());
            h.extend_from_slice(payload);
            h
        }
        fn sub(sig: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
            let mut out = sig.to_vec();
            out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(bytes);
            out
        }
        let dir = tempfile::tempdir().unwrap();
        let mut master = record(b"TES4", 0, 0, &[]);
        let mut master_payload = sub(b"EDID", b"Old\0");
        master_payload.extend(sub(b"DATA", b"same"));
        master_payload.extend(sub(b"DATA", b"old"));
        master.extend(record(b"ARMO", 0x800, 0, &master_payload));
        let mut other = record(b"TES4", 0, 0, &[]);
        other.extend(record(b"MISC", 0x800, 0, &[]));
        let mut override_file = record(
            b"TES4",
            0,
            0,
            &[sub(b"MAST", b"other.esm\0"), sub(b"MAST", b"master.esm\0")].concat(),
        );
        let mut override_payload = sub(b"EDID", b"New\0");
        override_payload.extend(sub(b"DATA", b"same"));
        override_payload.extend(sub(b"EXTR", b"new"));
        override_file.extend(record(b"ARMO", 0x01000800, 0x20, &override_payload));
        override_file.extend(record(b"WEAP", 0x01000800, 0, &[]));
        fs::write(dir.path().join("master.esm"), &master).unwrap();
        fs::write(dir.path().join("other.esm"), &other).unwrap();
        fs::write(dir.path().join("override.esp"), &override_file).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "master.esm", &cancel).unwrap();
        let location = index
            .types
            .iter()
            .find(|k| k.signature == *b"ARMO")
            .unwrap()
            .records[0]
            .clone();
        let request = OverrideRequest {
            source: Plugin {
                localized: false,
                name: "master.esm".into(),
                masters: vec![],
            },
            signature: *b"ARMO",
            location,
            allowed_plugins: vec![
                "master.esm".into(),
                "other.esm".into(),
                "override.esp".into(),
                "missing.esp".into(),
            ],
        };
        let found = find_overrides(dir.path(), &request, &cancel).unwrap();
        assert_eq!(found.origin, "master.esm");
        assert_eq!(found.object_id, 0x800);
        assert_eq!(found.searched, 3);
        assert_eq!(found.failures.len(), 1);
        assert_eq!(found.matches.len(), 3);
        assert_eq!(found.matches[1].plugin, "override.esp");
        assert_eq!(found.matches[1].location.raw_form_id, 0x01000800);
        assert_eq!(found.matches[2].signature, *b"WEAP");
        let (target, comparison) =
            open_override_comparison(dir.path(), &request, &found.matches[1], &cancel).unwrap();
        assert_eq!(target.name, "override.esp");
        assert_eq!(
            (comparison.source_flags, comparison.target_flags),
            (0, 0x20)
        );
        assert_eq!(
            comparison
                .differences
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>(),
            [
                DifferenceKind::Changed,
                DifferenceKind::Same,
                DifferenceKind::SourceOnly,
                DifferenceKind::TargetOnly
            ]
        );
        assert_eq!(comparison.differences[2].occurrence, 2);
        let mut workspace = draft::DraftWorkspace::default();
        let source_draft = draft::DraftSource {
            plugin: request.source.clone(),
            signature: request.signature,
            location: request.location.clone(),
        };
        let target_draft = draft::DraftSource {
            plugin: target.context.clone(),
            signature: found.matches[1].signature,
            location: found.matches[1].location.clone(),
        };
        for src in [&source_draft, &target_draft] {
            let snapshot = draft::read_editor_id(dir.path(), src, &cancel).unwrap();
            let proposal = workspace
                .propose(snapshot.clone(), "Shared".into())
                .unwrap();
            workspace.apply(&proposal, &snapshot).unwrap();
        }
        let (_, overlay_comparison) = open_override_comparison_with_drafts(
            dir.path(),
            &request,
            &found.matches[1],
            &cancel,
            &workspace.snapshot(),
        )
        .unwrap();
        assert_eq!(
            (
                overlay_comparison.source_drafts,
                overlay_comparison.target_drafts
            ),
            (1, 1)
        );
        assert_eq!(overlay_comparison.differences[0].kind, DifferenceKind::Same);
        assert!(
            overlay_comparison.differences[0].source_drafted
                && overlay_comparison.differences[0].target_drafted
        );
        assert_eq!(
            overlay_comparison.differences[0]
                .source
                .as_ref()
                .unwrap()
                .preview,
            b"Shared\0"
        );
        let mut altered_source = master.clone();
        let at = request.location.offset as usize + 24 + 6;
        altered_source[at] = b'X';
        fs::write(dir.path().join("master.esm"), &altered_source).unwrap();
        assert!(
            open_override_comparison_with_drafts(
                dir.path(),
                &request,
                &found.matches[1],
                &cancel,
                &workspace.snapshot()
            )
            .is_err()
        );
        fs::write(dir.path().join("master.esm"), &master).unwrap();
        assert_eq!(
            comparison.differences[0].source.as_ref().unwrap().preview,
            b"Old\0"
        );
        assert_eq!(
            comparison.differences[0].target.as_ref().unwrap().preview,
            b"New\0"
        );
        assert!(comparison.differences[2].target.is_none());
        assert!(comparison.differences[3].source.is_none());
        let mut forbidden_source = request.clone();
        forbidden_source.allowed_plugins = vec!["override.esp".into()];
        assert!(
            open_override_comparison(dir.path(), &forbidden_source, &found.matches[1], &cancel)
                .is_err()
        );
        assert!(find_overrides(dir.path(), &forbidden_source, &cancel).is_err());
        let mut duplicate = request.clone();
        duplicate.allowed_plugins.push("MASTER.ESM".into());
        assert!(find_overrides(dir.path(), &duplicate, &cancel).is_err());
        assert_eq!(
            open_override_comparison(
                dir.path(),
                &request,
                &found.matches[1],
                &AtomicBool::new(true)
            )
            .err()
            .unwrap()
            .kind(),
            io::ErrorKind::Interrupted
        );
        let mut stale_source = request.clone();
        stale_source.source.masters.push("other.esm".into());
        assert!(find_overrides(dir.path(), &stale_source, &cancel).is_err());
        assert!(
            open_override_comparison(dir.path(), &stale_source, &found.matches[1], &cancel)
                .is_err()
        );
        let mut forbidden = request.clone();
        forbidden.allowed_plugins = vec!["master.esm".into()];
        assert!(
            open_override_comparison(dir.path(), &forbidden, &found.matches[1], &cancel).is_err()
        );
        assert_eq!(
            find_overrides(dir.path(), &request, &AtomicBool::new(true))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        let mut invalid = request.clone();
        invalid.location.raw_form_id = 0xff000800;
        assert!(find_overrides(dir.path(), &invalid, &cancel).is_err());
        fs::write(dir.path().join("override.esp"), record(b"TES4", 0, 0, &[])).unwrap();
        assert!(
            open_override_comparison(dir.path(), &request, &found.matches[1], &cancel).is_err()
        );
        assert_eq!(fs::read(dir.path().join("master.esm")).unwrap(), master);
    }

    #[test]
    fn override_search_reports_match_cap_and_file_failures() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
        for _ in 0..10_001 {
            bytes.extend_from_slice(&record);
        }
        fs::write(dir.path().join("many.esp"), bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "many.esp", &cancel).unwrap();
        let request = OverrideRequest {
            source: Plugin {
                localized: false,
                name: "many.esp".into(),
                masters: vec![],
            },
            signature: *b"ARMO",
            location: index
                .types
                .iter()
                .find(|kind| kind.signature == *b"ARMO")
                .unwrap()
                .records[0]
                .clone(),
            allowed_plugins: vec!["many.esp".into()],
        };
        let found = find_overrides(dir.path(), &request, &cancel).unwrap();
        assert_eq!(found.matches.len(), 10_000);
        assert!(found.limited);
        let mut stale = found.matches[0].clone();
        stale.location.offset += 1;
        assert!(open_override_comparison(dir.path(), &request, &stale, &cancel).is_err());
    }

    #[test]
    fn lazily_compares_supported_and_unknown_subrecords_with_drafts() {
        fn details(payload: &[u8]) -> RecordDetails {
            let header = sesp_format::NodeHeader::Record {
                signature: *b"ARMO",
                payload_size: payload.len() as u32,
                flags: 0,
                form_id: 1,
            };
            sesp_format::read_record_details(payload, &header).unwrap()
        }
        let mut source_payload = b"DATA\x08\x00".to_vec();
        source_payload.extend_from_slice(&10i32.to_le_bytes());
        source_payload.extend_from_slice(&1.5f32.to_le_bytes());
        source_payload.extend_from_slice(b"UNKN\x00\x00");
        source_payload.extend_from_slice(b"DNAM\x01\x00x");
        let mut target_payload = b"DATA\x08\x00".to_vec();
        target_payload.extend_from_slice(&20i32.to_le_bytes());
        target_payload.extend_from_slice(&1.5f32.to_le_bytes());
        target_payload.extend_from_slice(b"UNKN\x00\x00");
        target_payload.extend_from_slice(b"EXTR\x00\x00");
        let source = details(&source_payload);
        let target = details(&target_payload);
        let mut source_overlays = HashMap::new();
        let mut effective = source.subrecord_bytes(0).unwrap().to_vec();
        effective[..4].copy_from_slice(&42i32.to_le_bytes());
        source_overlays.insert(0, effective);
        let mut comparison =
            compare_record_bytes(&source, &target, 0, 0, (&source_overlays, &HashMap::new()));
        assert!(comparison.field_comparison(&target, 0).is_err());
        comparison.source_details = Some(source);
        comparison.source_overlays = source_overlays;
        comparison.signatures = (*b"ARMO", *b"ARMO");
        let fields = comparison.field_comparison(&target, 0).unwrap();
        let (FieldSide::Decoded(source), FieldSide::Decoded(target_side)) =
            (fields.source, fields.target)
        else {
            panic!("expected decoded fields")
        };
        assert_eq!(source.fields[0].value, SchemaValue::Signed(42));
        assert_eq!(target_side.fields[0].value, SchemaValue::Signed(20));
        let unknown = comparison.field_comparison(&target, 1).unwrap();
        assert!(matches!(unknown.source, FieldSide::Unsupported));
        assert!(matches!(unknown.target, FieldSide::Unsupported));
        let malformed = comparison.field_comparison(&target, 2).unwrap();
        assert!(matches!(malformed.source, FieldSide::Invalid));
        assert!(matches!(malformed.target, FieldSide::Missing));
        let target_only = comparison.field_comparison(&target, 3).unwrap();
        assert!(matches!(target_only.source, FieldSide::Missing));
        assert!(matches!(target_only.target, FieldSide::Unsupported));
        assert!(comparison.field_comparison(&target, 4).is_err());
        comparison.signatures.1 = *b"WEAP";
        assert!(
            !comparison
                .field_comparison(&target, 0)
                .unwrap()
                .signatures_match
        );
    }

    #[test]
    fn comparison_bounds_repeated_unknown_subrecords() {
        fn details(count: usize) -> RecordDetails {
            let mut payload = Vec::new();
            for _ in 0..count {
                payload.extend_from_slice(b"UNKN\x00\x00");
            }
            let header = sesp_format::NodeHeader::Record {
                signature: *b"ARMO",
                payload_size: payload.len() as u32,
                flags: 0,
                form_id: 1,
            };
            sesp_format::read_record_details(&payload[..], &header).unwrap()
        }
        let source = details(4_097);
        let target = details(4_098);
        let comparison =
            compare_record_bytes(&source, &target, 0, 0, (&HashMap::new(), &HashMap::new()));
        assert_eq!(comparison.differences.len(), 4_096);
        assert!(comparison.limited);
        let target_only = compare_record_bytes(
            &details(0),
            &target,
            0,
            0,
            (&HashMap::new(), &HashMap::new()),
        );
        assert_eq!(target_only.differences.len(), 4_096);
        assert!(target_only.limited);
        assert!(
            target_only
                .differences
                .iter()
                .all(|d| d.kind == DifferenceKind::TargetOnly)
        );
        let summary = byte_summary(&[7; 20]);
        assert_eq!(summary.len, 20);
        assert_eq!(summary.preview, vec![7; 16]);
    }

    #[test]
    fn parses_raw_ids_and_rejects_invalid_inputs() {
        assert_eq!(parse_raw_form_id("  "), Ok(None));
        assert_eq!(parse_raw_form_id(" 0x00aB12 "), Ok(Some(0xab12)));
        assert_eq!(parse_raw_form_id("0XFFFFFFFF"), Ok(Some(u32::MAX)));
        for value in ["0x", "0x123456789", "123456789", "12 34", "-1", "gg", "０"] {
            assert!(parse_raw_form_id(value).is_err(), "{value}");
        }
    }
    #[test]
    fn plugin_formid_search_finds_duplicate_ids_across_types_and_limits() {
        fn location(id: u32) -> RecordLocation {
            RecordLocation {
                raw_form_id: id,
                offset: 0,
                flags: 0,
            }
        }
        let summary = InspectionSummary {
            tree: Default::default(),
            records: 4,
            groups: 0,
            cells: Vec::new(),
            types: vec![
                RecordTypeIndex::new(*b"ARMO", vec![location(1), location(2), location(1)]),
                RecordTypeIndex::new(*b"WEAP", vec![location(1)]),
            ],
        };
        let result = search_plugin_form_id(&summary, 1);
        assert_eq!(
            result.matches,
            vec![
                PluginFormMatch {
                    type_index: 0,
                    record_index: 0
                },
                PluginFormMatch {
                    type_index: 0,
                    record_index: 2
                },
                PluginFormMatch {
                    type_index: 1,
                    record_index: 0
                }
            ]
        );
        assert_eq!(
            (result.types_searched, result.total_types, result.limited),
            (2, 2, false)
        );
        assert!(search_plugin_form_id(&summary, 9).matches.is_empty());
        let many = InspectionSummary {
            tree: Default::default(),
            records: 10_001,
            groups: 0,
            cells: Vec::new(),
            types: vec![RecordTypeIndex::new(
                *b"ARMO",
                (0..10_001).map(|_| location(1)).collect(),
            )],
        };
        let limited = search_plugin_form_id(&many, 1);
        assert_eq!(limited.matches.len(), 10_000);
        assert!(limited.limited);
        let types = InspectionSummary {
            tree: Default::default(),
            records: 513,
            groups: 0,
            cells: Vec::new(),
            types: (0..513)
                .map(|_| RecordTypeIndex::new(*b"ARMO", vec![location(9)]))
                .collect(),
        };
        let limited = search_plugin_form_id(&types, 1);
        assert_eq!(limited.types_searched, 512);
        assert!(limited.limited);
    }

    #[test]
    fn matching_ids_preserve_file_order_and_duplicates() {
        let records = [3, 1, 3, 2, 3]
            .into_iter()
            .enumerate()
            .map(|(i, raw_form_id)| RecordLocation {
                raw_form_id,
                offset: i as u64,
                flags: 0,
            })
            .collect();
        let index = RecordTypeIndex::new(*b"ARMO", records);
        assert_eq!(index.matching_raw_id(3), &[(3, 0), (3, 2), (3, 4)]);
        assert_eq!(index.matching_raw_id(1), &[(1, 1)]);
        assert!(index.matching_raw_id(0).is_empty());
        assert!(index.matching_raw_id(u32::MAX).is_empty());
    }
    proptest::proptest! {
        #[test]
        fn lookup_matches_linear_search(ids in proptest::collection::vec(0u32..8, 0..100), needle in 0u32..8) {
            let expected: Vec<_> = ids.iter().enumerate().filter_map(|(i, id)| (*id == needle).then_some((needle, i))).collect();
            let records = ids.into_iter().map(|raw_form_id| RecordLocation { raw_form_id, offset: 0, flags: 0 }).collect();
            let index = RecordTypeIndex::new(*b"ARMO", records);
            proptest::prop_assert_eq!(index.matching_raw_id(needle), expected.as_slice());
        }
    }
    #[test]
    fn reads_only_matching_record_and_rejects_bad_names() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = b"WEAP".to_vec();
        bytes.extend_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&7u32.to_le_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(b"EDID\x02\x00x\x00");
        fs::write(dir.path().join("fixture.esp"), bytes).unwrap();
        let location = RecordLocation {
            raw_form_id: 7,
            offset: 0,
            flags: 0,
        };
        assert_eq!(
            inspect_record(dir.path(), "fixture.esp", *b"WEAP", &location)
                .unwrap()
                .editor_id,
            Some(b"x".to_vec())
        );
        assert!(inspect_record(dir.path(), "fixture.esp", *b"ARMO", &location).is_err());
        assert!(inspect_record(dir.path(), "../fixture.esp", *b"WEAP", &location).is_err());
    }
}
pub use sesp_schema::{
    AlternateField, AlternateTexture, alternate_textures, is_alternate_texture_layout,
};
