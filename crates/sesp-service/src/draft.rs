//! In-memory, reviewable EditorID drafts. This module never writes plugin files.
use crate::{
    Plugin, RecordDetails, RecordLocation,
    draft_export::SessionEdits,
    game_files::check_can_change,
    inspect_record_with_context,
    session::{self, Content},
};
use std::{
    borrow::Cow,
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

mod items;
pub(crate) use items::encode_ingredients;
pub use items::{
    Ingredient, ItemChange, ItemsEdit, ItemsSnapshot, has_ingredients, items_snapshot,
    open_items_draft, read_items,
};
mod runs;
pub use runs::{
    ListKind, Run, RunChange, RunEdit, RunEntry, RunProposal, RunSnapshot, lists_of,
    open_run_draft, preview_run, run_snapshot,
};
pub(crate) use runs::{link_run, replaced};
mod additions;
pub use additions::{
    AddEdit, AddProposal, AddSnapshot, AddValue, add_snapshot, missing_fields, open_add_draft,
    preview_add, read_add,
};
pub use sesp_schema::definitions::fields_after;
mod keywords;
pub use keywords::{
    EntryList, ListChange, ListEdit, ListProposal, ListSnapshot, entries_of, entry_list,
    has_keywords, list_entries, list_field, list_snapshot, open_list_draft, read_list,
};

const MAX_EDITS: usize = 128;
const MAX_HISTORY: usize = 128;
/// Earlier contents of whole plugins that the history may keep in memory.
const MAX_HISTORY_BYTES: usize = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftSource {
    pub plugin: Plugin,
    pub signature: [u8; 4],
    pub location: RecordLocation,
}

/// Reference fields whose target type is known.
pub fn reference_targets(record: [u8; 4], subrecord: [u8; 4]) -> &'static [[u8; 4]] {
    let typed = sesp_schema::definitions::subrecord(record, subrecord).map(|found| {
        if found.any_of.is_empty() {
            found.target.as_slice()
        } else {
            found.any_of
        }
    });
    // An entry may be described as a whole, with its link inside.
    match typed {
        Some(targets) if !targets.is_empty() => targets,
        _ => sesp_schema::definitions::entry_targets(record, subrecord),
    }
}

/// Check a file-relative reference against the originating plugin and target type.
pub fn validate_reference_target(
    root: &Path,
    source: &DraftSource,
    subrecord: [u8; 4],
    raw: u32,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let expected = reference_targets(source.signature, subrecord);
    if expected.is_empty() {
        return Err(invalid("unsupported reference field"));
    }
    let (name, object_id) = match crate::resolve_relative_reference(&source.plugin, raw) {
        crate::RelativeReference::Slot { plugin, object_id } if object_id != 0 => {
            (plugin, object_id)
        }
        _ => {
            return Err(invalid(
                "reference must use an existing master slot and nonzero object ID",
            ));
        }
    };
    let inspected = crate::inspect_plugin_with_context(root, name, cancel);
    let (summary, context) = inspected.map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => {
            invalid("the plugin that a changed link points to is not in the Data folder")
        }
        _ => error,
    })?;
    if matches!(
        crate::resolve_relative_reference(&context, 1),
        crate::RelativeReference::InvalidMasters
    ) {
        return Err(invalid("target plugin master list is invalid"));
    }
    let target_raw = ((context.masters.len() as u32) << 24) | object_id;
    let found = crate::search_plugin_form_id(&summary, target_raw);
    if found.limited || found.matches.len() != 1 {
        return Err(invalid(
            "reference target is missing, ambiguous, or search incomplete",
        ));
    }
    let hit = &found.matches[0];
    let kind = &summary.types[hit.type_index];
    if !expected.contains(&kind.signature) {
        return Err(invalid("reference target has the wrong record type"));
    }
    if kind.records[hit.record_index].flags & 0x20 != 0 {
        return Err(invalid("reference target is deleted"));
    }
    let (_, fresh) = crate::inspect_record_with_context(
        root,
        name,
        kind.signature,
        &kind.records[hit.record_index],
    )?;
    if fresh != context || cancel.load(Ordering::Relaxed) {
        return Err(invalid("target changed or check was cancelled"));
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorIdSnapshot {
    pub source: DraftSource,
    pub value: String,
}

/// Extract only an unambiguous, NUL-terminated printable ASCII EDID.
pub fn editor_id_snapshot(
    source: DraftSource,
    details: &RecordDetails,
) -> io::Result<EditorIdSnapshot> {
    let mut found = details
        .subrecords
        .iter()
        .enumerate()
        .filter(|(_, item)| item.signature == *b"EDID");
    let index = found
        .next()
        .map(|(index, _)| index)
        .ok_or_else(|| invalid("record has no EditorID"))?;
    if found.next().is_some() {
        return Err(invalid("record has multiple EditorID subrecords"));
    }
    let bytes = details
        .subrecord_bytes(index)
        .ok_or_else(|| invalid("EditorID is unavailable"))?;
    let value = bytes
        .strip_suffix(&[0])
        .ok_or_else(|| invalid("EditorID is not NUL terminated"))?;
    if value.is_empty()
        || value.len() > 128
        || !value.iter().all(|b| b.is_ascii_graphic() || *b == b' ')
    {
        return Err(invalid("EditorID must be 1–128 printable ASCII characters"));
    }
    let value = String::from_utf8(value.to_vec()).map_err(|_| invalid("EditorID is not ASCII"))?;
    Ok(EditorIdSnapshot { source, value })
}

/// Reread and validate the source through the selected data directory.
pub fn read_editor_id(
    root: &Path,
    source: &DraftSource,
    cancelled: &AtomicBool,
) -> io::Result<EditorIdSnapshot> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin {
        return Err(invalid(
            "plugin master list changed; inspect the record again",
        ));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    editor_id_snapshot(source.clone(), &details)
}
/// Open a draft's source record for browsing, refusing stale EditorID content.
pub fn open_draft(
    root: &Path,
    edit: &DraftEdit,
    cancelled: &AtomicBool,
) -> io::Result<crate::ReferenceTarget> {
    let source = &edit.snapshot.source;
    let summary = crate::inspect_plugin(root, &source.plugin.name, cancelled)?;
    let type_index = summary
        .types
        .iter()
        .position(|kind| kind.signature == source.signature)
        .ok_or_else(|| invalid("draft record changed; discard or reload the draft"))?;
    let record_index = summary.types[type_index]
        .records
        .iter()
        .position(|location| location == &source.location)
        .ok_or_else(|| invalid("draft record changed; discard or reload the draft"))?;
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin || editor_id_snapshot(source.clone(), &details)? != edit.snapshot {
        return Err(invalid("draft source changed; discard or reload the draft"));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    Ok(crate::ReferenceTarget {
        name: source.plugin.name.clone(),
        summary,
        type_index,
        record_index,
        details,
        context,
    })
}
/// Reopen the source of a numeric draft, rejecting a changed subrecord.
pub fn open_numeric_draft(
    root: &Path,
    edit: &NumericEdit,
    cancelled: &AtomicBool,
) -> io::Result<crate::ReferenceTarget> {
    let source = &edit.snapshot.source;
    let summary = crate::inspect_plugin(root, &source.plugin.name, cancelled)?;
    let type_index = summary
        .types
        .iter()
        .position(|kind| kind.signature == source.signature)
        .ok_or_else(|| invalid("draft record changed; discard or reload the draft"))?;
    let record_index = summary.types[type_index]
        .records
        .iter()
        .position(|location| location == &source.location)
        .ok_or_else(|| invalid("draft record changed; discard or reload the draft"))?;
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin
        || numeric_snapshot(source.clone(), edit.snapshot.subrecord_index, &details)?
            != edit.snapshot
    {
        return Err(invalid("draft source changed; discard or reload the draft"));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    Ok(crate::ReferenceTarget {
        name: source.plugin.name.clone(),
        summary,
        type_index,
        record_index,
        details,
        context,
    })
}
/// Reopen the source of an alternate texture draft, rejecting changed bytes.
pub fn open_alternate_draft(
    root: &Path,
    edit: &AlternateEdit,
    cancelled: &AtomicBool,
) -> io::Result<crate::ReferenceTarget> {
    let source = &edit.snapshot.source;
    let summary = crate::inspect_plugin(root, &source.plugin.name, cancelled)?;
    let type_index = summary
        .types
        .iter()
        .position(|kind| kind.signature == source.signature)
        .ok_or_else(|| invalid("draft record changed"))?;
    let record_index = summary.types[type_index]
        .records
        .iter()
        .position(|location| location == &source.location)
        .ok_or_else(|| invalid("draft record changed"))?;
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin
        || alternate_snapshot(source.clone(), edit.snapshot.subrecord_index, &details)?
            != edit.snapshot
    {
        return Err(invalid("draft source changed"));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    Ok(crate::ReferenceTarget {
        name: source.plugin.name.clone(),
        summary,
        type_index,
        record_index,
        details,
        context,
    })
}

/// Reopen the source of a text draft, rejecting changed source bytes.
pub fn open_text_draft(
    root: &Path,
    edit: &TextEdit,
    cancelled: &AtomicBool,
) -> io::Result<crate::ReferenceTarget> {
    let source = &edit.snapshot.source;
    let summary = crate::inspect_plugin(root, &source.plugin.name, cancelled)?;
    let type_index = summary
        .types
        .iter()
        .position(|kind| kind.signature == source.signature)
        .ok_or_else(|| invalid("draft record changed; discard or reload the draft"))?;
    let record_index = summary.types[type_index]
        .records
        .iter()
        .position(|location| location == &source.location)
        .ok_or_else(|| invalid("draft record changed; discard or reload the draft"))?;
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin
        || text_snapshot(source.clone(), edit.snapshot.subrecord_index, &details)? != edit.snapshot
    {
        return Err(invalid("draft source changed; discard or reload the draft"));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    Ok(crate::ReferenceTarget {
        name: source.plugin.name.clone(),
        summary,
        type_index,
        record_index,
        details,
        context,
    })
}
/// Locate and read a draft's record; callers have already checked that it is unchanged.
fn open_record(
    root: &Path,
    source: &DraftSource,
    cancelled: &AtomicBool,
) -> io::Result<crate::ReferenceTarget> {
    let summary = crate::inspect_plugin(root, &source.plugin.name, cancelled)?;
    let missing = || invalid("draft record changed; discard or reload the draft");
    let type_index = summary
        .types
        .iter()
        .position(|kind| kind.signature == source.signature)
        .ok_or_else(missing)?;
    let record_index = summary.types[type_index]
        .records
        .iter()
        .position(|location| location == &source.location)
        .ok_or_else(missing)?;
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin || cancelled.load(Ordering::Relaxed) {
        return Err(missing());
    }
    Ok(crate::ReferenceTarget {
        name: source.plugin.name.clone(),
        summary,
        type_index,
        record_index,
        details,
        context,
    })
}
fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn interrupted() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "draft operation cancelled")
}
fn validate_new(value: &str) -> io::Result<()> {
    if value.is_empty()
        || value.len() > 128
        || !value.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "EditorID must be 1–128 printable ASCII characters",
        ));
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    plugin: String,
    signature: [u8; 4],
    raw: u32,
    offset: u64,
    flags: u32,
    subrecord: Option<usize>,
    /// A new texture list is keyed by its model field, apart from that field's own draft.
    creation: bool,
}
impl From<&DraftSource> for Key {
    fn from(source: &DraftSource) -> Self {
        Self {
            plugin: source.plugin.name.to_lowercase(),
            signature: source.signature,
            raw: source.location.raw_form_id,
            offset: source.location.offset,
            flags: source.location.flags,
            subrecord: None,
            creation: false,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftEdit {
    pub snapshot: EditorIdSnapshot,
    pub value: String,
}
/// Immutable EditorID overlay and revision for a background search.
#[derive(Clone, Debug, Default)]
pub struct EditorDraftSnapshot {
    pub revision: u64,
    pub(crate) edits: Vec<DraftEdit>,
}
/// Immutable session changes for background record comparisons.
#[derive(Clone, Debug, Default)]
pub struct DraftSnapshot {
    pub revision: u64,
    pub(crate) edits: Vec<SessionEdit>,
}
/// A selected subrecord's session value, or its original file bytes.
pub struct SubrecordView<'a> {
    pub bytes: Cow<'a, [u8]>,
    pub drafted: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftProposal {
    pub snapshot: EditorIdSnapshot,
    pub before: String,
    pub after: String,
    revision: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumericSnapshot {
    pub source: DraftSource,
    pub subrecord_index: usize,
    pub subrecord: [u8; 4],
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumericEdit {
    pub snapshot: NumericSnapshot,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumericProposal {
    pub snapshot: NumericSnapshot,
    pub field: String,
    pub before_display: String,
    pub after_display: String,
    before: Vec<u8>,
    after: Vec<u8>,
    revision: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlternateEdit {
    pub snapshot: NumericSnapshot,
    pub bytes: Vec<u8>,
    pub(crate) checked_textures: Vec<u32>,
    pub(crate) structure_changed: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlternateProposal {
    pub snapshot: NumericSnapshot,
    pub entry: usize,
    pub field: sesp_schema::AlternateField,
    pub before: String,
    pub after: String,
    after_bytes: Vec<u8>,
    checked_textures: Vec<u32>,
    structure_changed: bool,
    revision: u64,
}
/// A texture list to be inserted after a model that currently has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreationEdit {
    pub snapshot: AlternateInsertionSnapshot,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreationProposal {
    pub snapshot: AlternateInsertionSnapshot,
    pub entry: usize,
    pub field: sesp_schema::AlternateField,
    pub before: String,
    pub after: String,
    after_bytes: Vec<u8>,
    revision: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSnapshot {
    pub source: DraftSource,
    pub subrecord_index: usize,
    pub subrecord: [u8; 4],
    pub field: String,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub snapshot: TextSnapshot,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextProposal {
    pub snapshot: TextSnapshot,
    pub before: String,
    pub after: String,
    after_bytes: Vec<u8>,
    revision: u64,
}
/// Strings that live in string tables when a plugin is localized, mapped to the
/// inline TES4 layout that validates them: (label, TES4 signature).
fn armor_string(record: [u8; 4], subrecord: [u8; 4]) -> Option<(&'static str, [u8; 4])> {
    match sesp_schema::definitions::subrecord(record, subrecord)?.data {
        sesp_schema::definitions::Data::LocalString { label, rules } => Some((label, rules)),
        _ => None,
    }
}
/// Extract an unambiguous approved text subrecord from the decoded record.
pub fn text_snapshot(
    source: DraftSource,
    index: usize,
    details: &RecordDetails,
) -> io::Result<TextSnapshot> {
    let item = details
        .subrecords
        .get(index)
        .ok_or_else(|| invalid("subrecord no longer exists"))?;
    let bytes = details
        .subrecord_bytes(index)
        .ok_or_else(|| invalid("subrecord bytes unavailable"))?;
    let field = if let Some((label, layout)) = armor_string(source.signature, item.signature) {
        if source.plugin.localized {
            return Err(invalid(
                "localized strings require external string tables and cannot be edited",
            ));
        }
        sesp_schema::read_shown_text(layout, bytes)?;
        label
    } else {
        sesp_schema::editable_text_field(source.signature, item.signature, bytes)?
            .ok_or_else(|| invalid("subrecord has no supported editable text"))?
    };
    Ok(TextSnapshot {
        source,
        subrecord_index: index,
        subrecord: item.signature,
        field: field.into(),
        bytes: bytes.to_vec(),
    })
}
pub fn read_text(
    root: &Path,
    source: &DraftSource,
    index: usize,
    cancelled: &AtomicBool,
) -> io::Result<TextSnapshot> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin {
        return Err(invalid(
            "plugin master list changed; inspect the record again",
        ));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    text_snapshot(source.clone(), index, &details)
}
pub fn text_snapshot_value(snapshot: &TextSnapshot) -> io::Result<String> {
    text_value(snapshot, &snapshot.bytes)
}
pub fn text_change_values(edit: &TextEdit) -> io::Result<(String, String)> {
    Ok((
        text_value(&edit.snapshot, &edit.snapshot.bytes)?,
        text_value(&edit.snapshot, &edit.bytes)?,
    ))
}
fn text_value(snapshot: &TextSnapshot, bytes: &[u8]) -> io::Result<String> {
    if let Some((label, layout)) = armor_string(snapshot.source.signature, snapshot.subrecord) {
        if snapshot.source.plugin.localized || snapshot.field != label {
            return Err(invalid("localized or invalid armor string"));
        }
        return sesp_schema::read_shown_text(layout, bytes);
    }
    let decoded = sesp_schema::decode(snapshot.source.signature, snapshot.subrecord, bytes)?
        .ok_or_else(|| invalid("text schema unavailable"))?;
    match decoded
        .fields
        .into_iter()
        .find(|field| field.name == snapshot.field)
        .map(|field| field.value)
    {
        Some(sesp_schema::Value::Text(value)) => Ok(value),
        _ => Err(invalid("text field unavailable")),
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEdit {
    EditorId(DraftEdit),
    Numeric(NumericEdit),
    Text(TextEdit),
    Alternate(AlternateEdit),
    CreateAlternate(CreationEdit),
    List(ListEdit),
    Items(ItemsEdit),
    /// A list that is a run of subrecords: factions, spells or inventory.
    Run(RunEdit),
    /// A field that the record lacks, with its linked record.
    Add(AddEdit),
}
impl SessionEdit {
    pub fn source(&self) -> &DraftSource {
        match self {
            Self::EditorId(edit) => &edit.snapshot.source,
            Self::Numeric(edit) => &edit.snapshot.source,
            Self::Text(edit) => &edit.snapshot.source,
            Self::Alternate(edit) => &edit.snapshot.source,
            Self::CreateAlternate(edit) => &edit.snapshot.source,
            Self::List(edit) => &edit.snapshot.source,
            Self::Items(edit) => &edit.snapshot.source,
            Self::Add(edit) => &edit.snapshot.source,
            Self::Run(edit) => &edit.snapshot.source,
        }
    }
}
fn same_file_offset(a: &DraftSource, b: &DraftSource) -> bool {
    a.plugin.name.eq_ignore_ascii_case(&b.plugin.name) && a.location.offset == b.location.offset
}
/// Validate and materialize only the draft bytes belonging to this record.
pub(crate) fn overlays_for_record(
    snapshot: &DraftSnapshot,
    source: &DraftSource,
    details: &RecordDetails,
) -> io::Result<HashMap<usize, Vec<u8>>> {
    let mut result = HashMap::new();
    for edit in snapshot
        .edits
        .iter()
        .filter(|edit| same_file_offset(edit.source(), source))
    {
        if edit.source() != source {
            return Err(invalid(
                "draft source changed; discard or refresh the draft",
            ));
        }
        let (index, bytes) = match edit {
            SessionEdit::EditorId(edit) => {
                if editor_id_snapshot(source.clone(), details)? != edit.snapshot {
                    return Err(invalid(
                        "EditorID draft source changed; discard or refresh the draft",
                    ));
                }
                let index = details
                    .subrecords
                    .iter()
                    .position(|item| item.signature == *b"EDID")
                    .ok_or_else(|| invalid("EditorID is unavailable"))?;
                let mut bytes = edit.value.as_bytes().to_vec();
                bytes.push(0);
                (index, bytes)
            }
            SessionEdit::Numeric(edit) => {
                if numeric_snapshot(source.clone(), edit.snapshot.subrecord_index, details)?
                    != edit.snapshot
                {
                    return Err(invalid(
                        "numeric draft source changed; discard or refresh the draft",
                    ));
                }
                (edit.snapshot.subrecord_index, edit.bytes.clone())
            }
            SessionEdit::Text(edit) => {
                if text_snapshot(source.clone(), edit.snapshot.subrecord_index, details)?
                    != edit.snapshot
                {
                    return Err(invalid(
                        "text draft source changed; discard or refresh the draft",
                    ));
                }
                (edit.snapshot.subrecord_index, edit.bytes.clone())
            }
            SessionEdit::Alternate(edit) => {
                if alternate_snapshot(source.clone(), edit.snapshot.subrecord_index, details)?
                    != edit.snapshot
                {
                    return Err(invalid("alternate texture draft source changed"));
                }
                (edit.snapshot.subrecord_index, edit.bytes.clone())
            }
            SessionEdit::CreateAlternate(edit) => {
                // There is no original subrecord to overlay; only staleness is checked.
                if alternate_insertion_snapshot(source.clone(), edit.snapshot.model_index, details)?
                    != edit.snapshot
                {
                    return Err(invalid("alternate texture draft source changed"));
                }
                continue;
            }
            SessionEdit::List(edit) => {
                if list_snapshot(source.clone(), details)? != edit.snapshot {
                    return Err(invalid("list draft source changed"));
                }
                if let Some(at) = edit.snapshot.count_index
                    && result.insert(at, edit.count_bytes()).is_some()
                {
                    return Err(invalid("conflicting drafts for one subrecord"));
                }
                if keywords::one_subrecord_each(source.signature) {
                    // Each entry keeps its place only while none is added or removed.
                    if edit.bytes.len() != edit.snapshot.bytes.len() {
                        return Err(invalid(
                            "parts were added or removed; save before comparing",
                        ));
                    }
                    let entries = edit.bytes.chunks_exact(4);
                    for (at, bytes) in (edit.snapshot.list_index + 1..).zip(entries) {
                        if details.subrecord_bytes(at) != Some(bytes)
                            && result.insert(at, bytes.to_vec()).is_some()
                        {
                            return Err(invalid("conflicting drafts for one subrecord"));
                        }
                    }
                    continue;
                }
                (edit.snapshot.list_index, edit.bytes.clone())
            }
            SessionEdit::Items(edit) => {
                if items_snapshot(source.clone(), details)? != edit.snapshot {
                    return Err(invalid("ingredient draft source changed"));
                }
                // Each entry keeps its place only while none is added or removed.
                if edit.entries.len() != edit.snapshot.entries.len() {
                    return Err(invalid(
                        "ingredients were added or removed; save before comparing",
                    ));
                }
                let listed = encode_ingredients(&edit.entries);
                for (at, (_, bytes)) in (edit.snapshot.first..).zip(listed) {
                    if details.subrecord_bytes(at) != Some(bytes.as_slice())
                        && result.insert(at, bytes).is_some()
                    {
                        return Err(invalid("conflicting drafts for one subrecord"));
                    }
                }
                continue;
            }
            SessionEdit::Run(edit) => {
                if run_snapshot(source.clone(), edit.snapshot.kind, details)? != edit.snapshot {
                    return Err(invalid("source record changed; review drafts again"));
                }
                return Err(invalid("a list was changed; save before comparing"));
            }
            SessionEdit::Add(edit) => {
                if add_snapshot(source.clone(), edit.snapshot.subrecord, details)? != edit.snapshot
                {
                    return Err(invalid("source record changed; review drafts again"));
                }
                return Err(invalid("a field was added; save before comparing"));
            }
        };
        if result.insert(index, bytes).is_some() {
            return Err(invalid("conflicting drafts for one subrecord"));
        }
    }
    Ok(result)
}
fn edit_key(edit: &SessionEdit) -> Key {
    match edit {
        SessionEdit::EditorId(edit) => Key::from(&edit.snapshot.source),
        SessionEdit::Numeric(edit) => numeric_key(&edit.snapshot),
        SessionEdit::Alternate(edit) => numeric_key(&edit.snapshot),
        SessionEdit::CreateAlternate(edit) => creation_key(&edit.snapshot),
        SessionEdit::List(edit) => keywords::key(&edit.snapshot),
        SessionEdit::Items(edit) => items::key(&edit.snapshot),
        SessionEdit::Add(edit) => additions::key(&edit.snapshot),
        SessionEdit::Run(edit) => runs::key(&edit.snapshot),
        SessionEdit::Text(edit) => {
            let mut key = Key::from(&edit.snapshot.source);
            key.subrecord = Some(edit.snapshot.subrecord_index);
            key
        }
    }
}
fn creation_key(snapshot: &AlternateInsertionSnapshot) -> Key {
    let mut key = Key::from(&snapshot.source);
    key.subrecord = Some(snapshot.model_index);
    key.creation = true;
    key
}
fn numeric_key(snapshot: &NumericSnapshot) -> Key {
    let mut key = Key::from(&snapshot.source);
    key.subrecord = Some(snapshot.subrecord_index);
    key
}
/// Locate an unambiguous insertion point for a model's missing texture list.
/// The returned snapshot is intended to be checked again before export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlternateInsertionSnapshot {
    pub source: DraftSource,
    pub model_index: usize,
    pub after_index: usize,
    pub signature: [u8; 4],
    pub details: RecordDetails,
}

pub fn alternate_insertion_snapshot(
    source: DraftSource,
    model_index: usize,
    details: &RecordDetails,
) -> io::Result<AlternateInsertionSnapshot> {
    let model = details
        .subrecords
        .get(model_index)
        .ok_or_else(|| invalid("model field no longer exists"))?;
    let (hash, alternate) =
        sesp_schema::definitions::model_companions(source.signature, model.signature)
            .ok_or_else(|| invalid("model field does not support alternate textures"))?;
    if details
        .subrecords
        .iter()
        .filter(|item| item.signature == model.signature)
        .count()
        != 1
        || details
            .subrecords
            .iter()
            .any(|item| item.signature == alternate)
    {
        return Err(invalid(
            "model field is ambiguous or alternate textures already exist",
        ));
    }
    let hashes: Vec<_> = details
        .subrecords
        .iter()
        .enumerate()
        .filter(|(_, item)| item.signature == hash)
        .map(|(index, _)| index)
        .collect();
    let after_index = match hashes.as_slice() {
        [] => model_index,
        [index] if *index == model_index + 1 => *index,
        _ => return Err(invalid("model texture hash is ambiguous or out of order")),
    };
    if details
        .subrecords
        .last()
        .and_then(|item| item.payload_offset.checked_add(item.size))
        .is_none_or(|size| size > 64 * 1024)
        || details
            .subrecord_bytes(after_index)
            .is_none_or(|bytes| bytes.len() > sesp_format::rewrite::MAX_SUBRECORD_CHANGE)
    {
        return Err(invalid(
            "record or insertion anchor exceeds the editing limit",
        ));
    }
    Ok(AlternateInsertionSnapshot {
        source,
        model_index,
        after_index,
        signature: alternate,
        details: details.clone(),
    })
}

/// Reread a model field and confirm its texture list is still missing.
pub fn read_alternate_insertion(
    root: &Path,
    source: &DraftSource,
    model_index: usize,
    cancelled: &AtomicBool,
) -> io::Result<AlternateInsertionSnapshot> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin {
        return Err(invalid("plugin master list changed; inspect again"));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    alternate_insertion_snapshot(source.clone(), model_index, &details)
}
/// Reopen the source of a new texture list draft, rejecting a changed record.
pub fn open_alternate_creation_draft(
    root: &Path,
    edit: &CreationEdit,
    cancelled: &AtomicBool,
) -> io::Result<crate::ReferenceTarget> {
    let source = &edit.snapshot.source;
    let summary = crate::inspect_plugin(root, &source.plugin.name, cancelled)?;
    let type_index = summary
        .types
        .iter()
        .position(|kind| kind.signature == source.signature)
        .ok_or_else(|| invalid("draft record changed"))?;
    let record_index = summary.types[type_index]
        .records
        .iter()
        .position(|location| location == &source.location)
        .ok_or_else(|| invalid("draft record changed"))?;
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin
        || alternate_insertion_snapshot(source.clone(), edit.snapshot.model_index, &details)?
            != edit.snapshot
    {
        return Err(invalid("draft source changed"));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    Ok(crate::ReferenceTarget {
        name: source.plugin.name.clone(),
        summary,
        type_index,
        record_index,
        details,
        context,
    })
}
/// Render the entries of a texture list, keeping non-ASCII names as raw bytes.
pub fn alternate_list(bytes: &[u8]) -> io::Result<String> {
    let entries = sesp_schema::alternate_textures(bytes)?;
    if entries.is_empty() {
        return Ok("<empty>".to_owned());
    }
    Ok(entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let name = if entry.name.iter().all(|byte| matches!(byte, b' '..=b'~')) {
                format!("{:?}", String::from_utf8_lossy(entry.name))
            } else {
                format!(
                    "raw[{}]",
                    entry
                        .name
                        .iter()
                        .map(|byte| format!("{byte:02X}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            };
            format!(
                "{}: {name}, {:08X}, {}",
                index + 1,
                entry.texture,
                entry.index
            )
        })
        .collect::<Vec<_>>()
        .join("; "))
}

pub fn alternate_snapshot(
    source: DraftSource,
    index: usize,
    details: &RecordDetails,
) -> io::Result<NumericSnapshot> {
    let item = details
        .subrecords
        .get(index)
        .ok_or_else(|| invalid("subrecord no longer exists"))?;
    let bytes = details
        .subrecord_bytes(index)
        .ok_or_else(|| invalid("subrecord unavailable"))?;
    if !sesp_schema::is_alternate_texture_layout(source.signature, item.signature)
        || bytes.len() > sesp_schema::MAX_ALTERNATE_TEXTURES
    {
        return Err(invalid(
            "alternate texture editing requires a supported array of at most 4096 bytes",
        ));
    }
    sesp_schema::alternate_textures(bytes)?;
    Ok(NumericSnapshot {
        source,
        subrecord_index: index,
        subrecord: item.signature,
        bytes: bytes.to_vec(),
    })
}
pub fn read_alternate(
    root: &Path,
    source: &DraftSource,
    index: usize,
    cancelled: &AtomicBool,
) -> io::Result<NumericSnapshot> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin {
        return Err(invalid("plugin master list changed; inspect again"));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    alternate_snapshot(source.clone(), index, &details)
}
fn alternate_value(
    bytes: &[u8],
    index: usize,
    field: sesp_schema::AlternateField,
) -> io::Result<String> {
    let entries = sesp_schema::alternate_textures(bytes)?;
    let entry = entries
        .get(index)
        .ok_or_else(|| invalid("alternate texture entry unavailable"))?;
    Ok(match field {
        sesp_schema::AlternateField::Name => {
            if entry.name.iter().all(|b| matches!(b, b' '..=b'~')) {
                String::from_utf8_lossy(entry.name).into_owned()
            } else {
                format!(
                    "<raw bytes: {}>",
                    entry
                        .name
                        .iter()
                        .map(|byte| format!("{byte:02X}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            }
        }
        sesp_schema::AlternateField::Texture => format!("{:08X}", entry.texture),
        sesp_schema::AlternateField::Index => entry.index.to_string(),
        sesp_schema::AlternateField::Add | sesp_schema::AlternateField::Remove => {
            return Err(invalid("not a value field"));
        }
    })
}
pub fn alternate_changes(edit: &AlternateEdit) -> io::Result<Vec<(String, String, String)>> {
    let before = sesp_schema::alternate_textures(&edit.snapshot.bytes)?;
    let after = sesp_schema::alternate_textures(&edit.bytes)?;
    if edit.structure_changed {
        return Ok(vec![(
            "Alternate texture entries".into(),
            alternate_list(&edit.snapshot.bytes)?,
            alternate_list(&edit.bytes)?,
        )]);
    }
    if before.len() != after.len() {
        return Err(invalid("alternate texture count changed unexpectedly"));
    }
    let mut result = Vec::new();
    for index in 0..before.len() {
        for (field, label) in [
            (sesp_schema::AlternateField::Name, "3D name"),
            (sesp_schema::AlternateField::Texture, "Texture"),
            (sesp_schema::AlternateField::Index, "3D index"),
        ] {
            let mut a = alternate_value(&edit.snapshot.bytes, index, field)?;
            let b = alternate_value(&edit.bytes, index, field)?;
            let changed = match field {
                sesp_schema::AlternateField::Name => before[index].name != after[index].name,
                sesp_schema::AlternateField::Texture => {
                    before[index].texture != after[index].texture
                }
                sesp_schema::AlternateField::Index => before[index].index != after[index].index,
                sesp_schema::AlternateField::Add | sesp_schema::AlternateField::Remove => {
                    unreachable!()
                }
            };
            if changed {
                if a == b {
                    a.push_str(" (raw bytes)");
                }
                result.push((format!("Entry {} {label}", index + 1), a, b));
            }
        }
    }
    Ok(result)
}
/// Extract and validate an editable numeric subrecord from a decoded record.
pub fn numeric_snapshot(
    source: DraftSource,
    index: usize,
    details: &RecordDetails,
) -> io::Result<NumericSnapshot> {
    let item = details
        .subrecords
        .get(index)
        .ok_or_else(|| invalid("subrecord no longer exists"))?;
    let bytes = details
        .subrecord_bytes(index)
        .ok_or_else(|| invalid("subrecord bytes unavailable"))?;
    if keywords::entry_list(source.signature).is_some_and(|list| list.entry == item.signature) {
        return Err(invalid("these parts are changed as a list"));
    }
    // An armor's addons and an addon's extra races can also be added and removed, so a
    // change to one of them belongs to the whole list.
    if runs::link_run(source.signature, item.signature).is_some() {
        return Err(invalid("these entries are changed as a list"));
    }
    // Weapon data is 100 bytes, the longest block of numbers that can be edited.
    if bytes.len() > 256
        || sesp_schema::editable_numeric_fields(source.signature, item.signature, bytes)?.is_empty()
    {
        return Err(invalid(
            "subrecord has no supported editable numeric fields",
        ));
    }
    Ok(NumericSnapshot {
        source,
        subrecord_index: index,
        subrecord: item.signature,
        bytes: bytes.to_vec(),
    })
}
pub fn read_numeric(
    root: &Path,
    source: &DraftSource,
    index: usize,
    cancelled: &AtomicBool,
) -> io::Result<NumericSnapshot> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    let (details, context) = inspect_record_with_context(
        root,
        &source.plugin.name,
        source.signature,
        &source.location,
    )?;
    if context != source.plugin {
        return Err(invalid(
            "plugin master list changed; inspect the record again",
        ));
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(interrupted());
    }
    numeric_snapshot(source.clone(), index, &details)
}
/// Human-readable differences for approved numeric fields in one subrecord draft.
pub fn numeric_changes(edit: &NumericEdit) -> io::Result<Vec<(String, String, String)>> {
    let fields = sesp_schema::editable_numeric_fields(
        edit.snapshot.source.signature,
        edit.snapshot.subrecord,
        &edit.snapshot.bytes,
    )?;
    let mut changes = Vec::new();
    for field in fields {
        let before = numeric_display(&edit.snapshot, &edit.snapshot.bytes, field)?;
        let after = numeric_display(&edit.snapshot, &edit.bytes, field)?;
        if before != after {
            changes.push((field.into(), before, after));
        }
    }
    Ok(changes)
}
/// The text of one editable number field as stored in `bytes`.
pub fn numeric_display(snapshot: &NumericSnapshot, bytes: &[u8], name: &str) -> io::Result<String> {
    let decoded = sesp_schema::decode(snapshot.source.signature, snapshot.subrecord, bytes)?
        .ok_or_else(|| invalid("unknown numeric schema"))?;
    let value = decoded
        .fields
        .into_iter()
        .find(|field| field.name == name)
        .ok_or_else(|| invalid("numeric field unavailable"))?
        .value;
    match value {
        sesp_schema::Value::Signed(v) => Ok(v.to_string()),
        sesp_schema::Value::Unsigned(v) => Ok(v.to_string()),
        sesp_schema::Value::FormId(v) => Ok(format!("{v:08X}")),
        sesp_schema::Value::Flags { raw, .. } | sesp_schema::Value::Enum { raw, .. } => {
            Ok(raw.to_string())
        }
        sesp_schema::Value::Float(v) => Ok(v.to_string()),
        sesp_schema::Value::Scaled(v) => Ok(v.to_string()),
        _ => Err(invalid("field is not an editable number")),
    }
}

#[derive(Clone, Debug)]
enum Change {
    Edit {
        key: Key,
        before: Option<SessionEdit>,
        after: Option<SessionEdit>,
    },
    Plugin(PluginStep),
}
impl Change {
    fn is_for(&self, name: &str) -> bool {
        match self {
            Self::Edit { before, after, .. } => before
                .as_ref()
                .or(after.as_ref())
                .is_some_and(|edit| edit.source().plugin.name.eq_ignore_ascii_case(name)),
            Self::Plugin(step) => step.name.eq_ignore_ascii_case(name),
        }
    }
    /// Plugin content that only this step keeps in memory.
    fn size(&self) -> usize {
        match self {
            Self::Edit { .. } => 0,
            Self::Plugin(step) => step.before.as_ref().map_or(0, Content::len),
        }
    }
}
/// A step that changed a whole plugin, such as copying records into it. Edits made
/// before it became part of the new content; undo brings both back.
#[derive(Clone, Debug)]
pub struct PluginStep {
    root: PathBuf,
    pub name: String,
    /// What the user did.
    pub note: String,
    before: Option<Content>,
    after: Content,
    edits: Vec<(Key, SessionEdit)>,
    /// The new content took the place of the edits instead of including them.
    replaced: bool,
}
/// What happens to a plugin's edits when it gets new content.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OwnEdits {
    /// It may not have any.
    None,
    Included,
    Replaced,
}
impl PluginStep {
    /// The edits that became part of the plugin with this step.
    pub fn included_edits(&self) -> impl Iterator<Item = &SessionEdit> {
        let edits = self.edits.iter().filter(|_| !self.replaced);
        edits.map(|(_, edit)| edit)
    }
}
/// One session change, seen from outside: the field's draft before and after it.
#[derive(Clone, Copy, Debug)]
pub struct HistoryStep<'a> {
    pub before: Option<&'a SessionEdit>,
    pub after: Option<&'a SessionEdit>,
    /// Set instead of `before` and `after` when a whole plugin changed.
    pub plugin: Option<&'a PluginStep>,
    /// False for a step that has been undone and can still be redone.
    pub applied: bool,
}
#[derive(Default)]
pub struct DraftWorkspace {
    revision: u64,
    edits: HashMap<Key, SessionEdit>,
    undo: Vec<Change>,
    redo: Vec<Change>,
}
impl DraftWorkspace {
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn len(&self) -> usize {
        self.edits.len()
    }
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn all_edits(&self) -> Vec<&SessionEdit> {
        let mut edits: Vec<_> = self.edits.values().collect();
        edits.sort_by(|a, b| {
            let position = |edit: &SessionEdit| match edit {
                SessionEdit::EditorId(_) => None,
                SessionEdit::Numeric(edit) => Some((edit.snapshot.subrecord_index, false)),
                SessionEdit::Text(edit) => Some((edit.snapshot.subrecord_index, false)),
                SessionEdit::Alternate(edit) => Some((edit.snapshot.subrecord_index, false)),
                SessionEdit::CreateAlternate(edit) => Some((edit.snapshot.model_index, true)),
                SessionEdit::List(edit) => Some((edit.snapshot.list_index, false)),
                SessionEdit::Items(edit) => Some((edit.snapshot.first, false)),
                SessionEdit::Add(_) => Some((usize::MAX, true)),
                SessionEdit::Run(edit) => Some((usize::MAX - edit.snapshot.kind.at(), true)),
            };
            a.source()
                .plugin
                .name
                .to_lowercase()
                .cmp(&b.source().plugin.name.to_lowercase())
                .then(a.source().location.offset.cmp(&b.source().location.offset))
                .then(position(a).cmp(&position(b)))
        });
        edits
    }
    pub fn snapshot(&self) -> DraftSnapshot {
        DraftSnapshot {
            revision: self.revision,
            edits: self.all_edits().into_iter().cloned().collect(),
        }
    }
    /// Return an effective subrecord from the current in-memory record snapshot.
    pub fn view_subrecord<'a>(
        &'a self,
        source: &DraftSource,
        index: usize,
        details: &'a RecordDetails,
    ) -> io::Result<SubrecordView<'a>> {
        let item = details
            .subrecords
            .get(index)
            .ok_or_else(|| invalid("subrecord no longer exists"))?;
        let original = details
            .subrecord_bytes(index)
            .ok_or_else(|| invalid("subrecord bytes unavailable"))?;
        if self
            .edits
            .values()
            .any(|edit| same_file_offset(edit.source(), source) && edit.source() != source)
        {
            return Err(invalid(
                "draft source changed; discard or refresh the draft",
            ));
        }
        if item.signature == *b"EDID"
            && let Some(edit) = self.get(source)
        {
            if editor_id_snapshot(source.clone(), details)? != edit.snapshot {
                return Err(invalid(
                    "EditorID draft source changed; discard or refresh the draft",
                ));
            }
            let mut value = edit.value.as_bytes().to_vec();
            value.push(0);
            return Ok(SubrecordView {
                bytes: Cow::Owned(value),
                drafted: true,
            });
        }
        if let Some(edit) = self.edits.values().find_map(|edit| match edit {
            SessionEdit::List(edit)
                if same_file_offset(&edit.snapshot.source, source)
                    && edit.snapshot.count_index == Some(index) =>
            {
                Some(edit)
            }
            _ => None,
        }) {
            if list_snapshot(source.clone(), details)? != edit.snapshot {
                return Err(invalid("list draft source changed"));
            }
            return Ok(SubrecordView {
                bytes: Cow::Owned(edit.count_bytes()),
                drafted: true,
            });
        }
        // The count follows the drafted list; the entries are read from the draft.
        if let Some(edit) = self.edits.values().find_map(|edit| match edit {
            SessionEdit::Items(edit)
                if same_file_offset(&edit.snapshot.source, source)
                    && edit.snapshot.count_index == index =>
            {
                Some(edit)
            }
            _ => None,
        }) {
            if items_snapshot(source.clone(), details)? != edit.snapshot {
                return Err(invalid("ingredient draft source changed"));
            }
            return Ok(SubrecordView {
                drafted: edit.entries.len() != edit.snapshot.entries.len(),
                bytes: Cow::Owned(edit.count_bytes()),
            });
        }
        let mut key = Key::from(source);
        key.subrecord = Some(index);
        match self.edits.get(&key) {
            Some(SessionEdit::Numeric(edit)) => {
                if numeric_snapshot(source.clone(), index, details)? != edit.snapshot {
                    return Err(invalid(
                        "numeric draft source changed; discard or refresh the draft",
                    ));
                }
                Ok(SubrecordView {
                    bytes: Cow::Borrowed(&edit.bytes),
                    drafted: true,
                })
            }
            Some(SessionEdit::Text(edit)) => {
                if text_snapshot(source.clone(), index, details)? != edit.snapshot {
                    return Err(invalid(
                        "text draft source changed; discard or refresh the draft",
                    ));
                }
                Ok(SubrecordView {
                    bytes: Cow::Borrowed(&edit.bytes),
                    drafted: true,
                })
            }
            Some(SessionEdit::Alternate(edit)) => {
                if alternate_snapshot(source.clone(), index, details)? != edit.snapshot {
                    return Err(invalid("alternate texture draft source changed"));
                }
                Ok(SubrecordView {
                    bytes: Cow::Borrowed(&edit.bytes),
                    drafted: true,
                })
            }
            Some(SessionEdit::List(edit)) => {
                if list_snapshot(source.clone(), details)? != edit.snapshot {
                    return Err(invalid("list draft source changed"));
                }
                Ok(SubrecordView {
                    bytes: Cow::Borrowed(&edit.bytes),
                    drafted: true,
                })
            }
            // The first entry's place; the whole list is read with `get_items`.
            Some(SessionEdit::Items(_)) => Ok(SubrecordView {
                bytes: Cow::Borrowed(original),
                drafted: false,
            }),
            Some(
                SessionEdit::EditorId(_)
                | SessionEdit::CreateAlternate(_)
                | SessionEdit::Add(_)
                | SessionEdit::Run(_),
            ) => Err(invalid("draft type does not match subrecord")),
            None => Ok(SubrecordView {
                bytes: Cow::Borrowed(original),
                drafted: false,
            }),
        }
    }
    pub fn editor_drafts_snapshot(&self) -> EditorDraftSnapshot {
        EditorDraftSnapshot {
            revision: self.revision,
            edits: self.edits().into_iter().cloned().collect(),
        }
    }
    pub fn edits(&self) -> Vec<&DraftEdit> {
        self.all_edits()
            .into_iter()
            .filter_map(|edit| match edit {
                SessionEdit::EditorId(edit) => Some(edit),
                _ => None,
            })
            .collect()
    }
    pub fn numeric_edits(&self) -> Vec<&NumericEdit> {
        self.all_edits()
            .into_iter()
            .filter_map(|edit| match edit {
                SessionEdit::Numeric(edit) => Some(edit),
                _ => None,
            })
            .collect()
    }
    pub fn get(&self, source: &DraftSource) -> Option<&DraftEdit> {
        match self.edits.get(&Key::from(source)) {
            Some(SessionEdit::EditorId(edit)) => Some(edit),
            _ => None,
        }
    }
    pub fn get_numeric(&self, snapshot: &NumericSnapshot) -> Option<&NumericEdit> {
        match self.edits.get(&numeric_key(snapshot)) {
            Some(SessionEdit::Numeric(edit)) => Some(edit),
            _ => None,
        }
    }
    pub fn get_alternate(&self, snapshot: &NumericSnapshot) -> Option<&AlternateEdit> {
        match self.edits.get(&numeric_key(snapshot)) {
            Some(SessionEdit::Alternate(edit)) => Some(edit),
            _ => None,
        }
    }
    pub fn propose_alternate(
        &self,
        snapshot: NumericSnapshot,
        entry: usize,
        field: sesp_schema::AlternateField,
        value: &str,
    ) -> io::Result<AlternateProposal> {
        check_can_change(&snapshot.source.plugin.name)?;
        if !sesp_schema::is_alternate_texture_layout(snapshot.source.signature, snapshot.subrecord)
            || snapshot.bytes.len() > sesp_schema::MAX_ALTERNATE_TEXTURES
        {
            return Err(invalid("unsupported alternate texture snapshot"));
        }
        sesp_schema::alternate_textures(&snapshot.bytes)?;
        let key = numeric_key(&snapshot);
        let existing = self.get_alternate(&snapshot);
        if self.edits.contains_key(&key) && existing.is_none() {
            return Err(invalid("a different draft exists for this subrecord"));
        }
        if existing.is_some_and(|edit| edit.snapshot != snapshot) {
            return Err(invalid("source changed; discard the draft"));
        }
        if existing.is_none() && self.edits.len() >= MAX_EDITS {
            return Err(invalid(
                "128 fields have unsaved changes, which is the most; save first",
            ));
        }
        let before_bytes =
            existing.map_or_else(|| snapshot.bytes.clone(), |edit| edit.bytes.clone());
        let after_bytes = sesp_schema::edit_alternate_texture(&before_bytes, entry, field, value)?;
        if matches!(
            field,
            sesp_schema::AlternateField::Texture | sesp_schema::AlternateField::Add
        ) {
            let texture = sesp_schema::alternate_textures(&after_bytes)?[entry].texture;
            if !matches!(crate::resolve_relative_reference(&snapshot.source.plugin, texture), crate::RelativeReference::Slot { object_id, .. } if object_id != 0)
            {
                return Err(invalid(
                    "texture reference must use an existing master slot and nonzero object ID",
                ));
            }
        }
        if before_bytes == after_bytes {
            return Err(invalid("the proposed value is unchanged"));
        }
        let (before, after) = match field {
            sesp_schema::AlternateField::Add => (
                "<new entry>".into(),
                alternate_value(&after_bytes, entry, sesp_schema::AlternateField::Texture)?,
            ),
            sesp_schema::AlternateField::Remove => (
                format!(
                    "{} · {} · index {}",
                    alternate_value(&before_bytes, entry, sesp_schema::AlternateField::Name)?,
                    alternate_value(&before_bytes, entry, sesp_schema::AlternateField::Texture)?,
                    alternate_value(&before_bytes, entry, sesp_schema::AlternateField::Index)?
                ),
                "<removed>".into(),
            ),
            _ => (
                alternate_value(&before_bytes, entry, field)?,
                alternate_value(&after_bytes, entry, field)?,
            ),
        };
        let mut checked_textures =
            existing.map_or_else(Vec::new, |edit| edit.checked_textures.clone());
        if matches!(
            field,
            sesp_schema::AlternateField::Texture | sesp_schema::AlternateField::Add
        ) {
            let raw = sesp_schema::alternate_textures(&after_bytes)?[entry].texture;
            if !checked_textures.contains(&raw) {
                checked_textures.push(raw);
            }
        }
        let final_entries = sesp_schema::alternate_textures(&after_bytes)?;
        checked_textures.retain(|raw| final_entries.iter().any(|item| item.texture == *raw));
        let structure_changed = existing.is_some_and(|edit| edit.structure_changed)
            || matches!(
                field,
                sesp_schema::AlternateField::Add | sesp_schema::AlternateField::Remove
            );
        Ok(AlternateProposal {
            snapshot,
            entry,
            field,
            before,
            after,
            after_bytes,
            checked_textures,
            structure_changed,
            revision: self.revision,
        })
    }
    pub fn apply_alternate(
        &mut self,
        proposal: &AlternateProposal,
        fresh: &NumericSnapshot,
    ) -> io::Result<()> {
        if proposal.revision != self.revision || &proposal.snapshot != fresh {
            return Err(invalid("workspace or source changed; prepare again"));
        }
        if self.propose_alternate(
            fresh.clone(),
            proposal.entry,
            proposal.field,
            &proposal.after,
        )? != *proposal
        {
            return Err(invalid("proposal no longer matches the workspace"));
        }
        let key = numeric_key(fresh);
        let before = self.edits.get(&key).cloned();
        let after = (proposal.after_bytes != fresh.bytes).then(|| {
            SessionEdit::Alternate(AlternateEdit {
                snapshot: fresh.clone(),
                bytes: proposal.after_bytes.clone(),
                checked_textures: proposal.checked_textures.clone(),
                structure_changed: proposal.structure_changed,
            })
        });
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        self.set(key.clone(), after.clone());
        self.record(Change::Edit { key, before, after });
        Ok(())
    }
    pub fn discard_alternate(&mut self, snapshot: &NumericSnapshot) -> io::Result<bool> {
        let key = numeric_key(snapshot);
        if !matches!(self.edits.get(&key), Some(SessionEdit::Alternate(_))) {
            return Ok(false);
        }
        self.discard_key(key)
    }
    pub fn get_creation(&self, snapshot: &AlternateInsertionSnapshot) -> Option<&CreationEdit> {
        match self.edits.get(&creation_key(snapshot)) {
            Some(SessionEdit::CreateAlternate(edit)) => Some(edit),
            _ => None,
        }
    }
    /// Propose a change to a texture list that does not exist in the source yet.
    /// The first change must add entry zero.
    pub fn propose_creation(
        &self,
        snapshot: AlternateInsertionSnapshot,
        entry: usize,
        field: sesp_schema::AlternateField,
        value: &str,
    ) -> io::Result<CreationProposal> {
        check_can_change(&snapshot.source.plugin.name)?;
        if !sesp_schema::is_alternate_texture_layout(snapshot.source.signature, snapshot.signature)
        {
            return Err(invalid("unsupported alternate texture snapshot"));
        }
        let existing = self.get_creation(&snapshot);
        if existing.is_some_and(|edit| edit.snapshot != snapshot) {
            return Err(invalid("source changed; discard the draft"));
        }
        if existing.is_none() && self.edits.len() >= MAX_EDITS {
            return Err(invalid(
                "128 fields have unsaved changes, which is the most; save first",
            ));
        }
        let before_bytes =
            existing.map_or_else(|| 0u32.to_le_bytes().to_vec(), |edit| edit.bytes.clone());
        let after_bytes = sesp_schema::edit_alternate_texture(&before_bytes, entry, field, value)?;
        if matches!(
            field,
            sesp_schema::AlternateField::Texture | sesp_schema::AlternateField::Add
        ) {
            let texture = sesp_schema::alternate_textures(&after_bytes)?[entry].texture;
            if !matches!(crate::resolve_relative_reference(&snapshot.source.plugin, texture), crate::RelativeReference::Slot { object_id, .. } if object_id != 0)
            {
                return Err(invalid(
                    "texture reference must use an existing master slot and nonzero object ID",
                ));
            }
        }
        if before_bytes == after_bytes {
            return Err(invalid("the proposed value is unchanged"));
        }
        let (before, after) = match field {
            sesp_schema::AlternateField::Add => (
                "<new entry>".into(),
                alternate_value(&after_bytes, entry, sesp_schema::AlternateField::Texture)?,
            ),
            sesp_schema::AlternateField::Remove => {
                (alternate_list(&before_bytes)?, "<removed>".into())
            }
            _ => (
                alternate_value(&before_bytes, entry, field)?,
                alternate_value(&after_bytes, entry, field)?,
            ),
        };
        Ok(CreationProposal {
            snapshot,
            entry,
            field,
            before,
            after,
            after_bytes,
            revision: self.revision,
        })
    }
    pub fn apply_creation(
        &mut self,
        proposal: &CreationProposal,
        fresh: &AlternateInsertionSnapshot,
    ) -> io::Result<()> {
        if proposal.revision != self.revision || &proposal.snapshot != fresh {
            return Err(invalid("workspace or source changed; prepare again"));
        }
        let value = match proposal.field {
            sesp_schema::AlternateField::Remove => "",
            _ => &proposal.after,
        };
        if self.propose_creation(fresh.clone(), proposal.entry, proposal.field, value)? != *proposal
        {
            return Err(invalid("proposal no longer matches the workspace"));
        }
        let key = creation_key(fresh);
        let before = self.edits.get(&key).cloned();
        // Removing the last entry returns the record to having no texture list.
        let after = (proposal.after_bytes != 0u32.to_le_bytes()).then(|| {
            SessionEdit::CreateAlternate(CreationEdit {
                snapshot: fresh.clone(),
                bytes: proposal.after_bytes.clone(),
            })
        });
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        self.set(key.clone(), after.clone());
        self.record(Change::Edit { key, before, after });
        Ok(())
    }
    pub fn discard_creation(&mut self, snapshot: &AlternateInsertionSnapshot) -> io::Result<bool> {
        self.discard_key(creation_key(snapshot))
    }
    pub fn text_edits(&self) -> Vec<&TextEdit> {
        self.all_edits()
            .into_iter()
            .filter_map(|edit| match edit {
                SessionEdit::Text(edit) => Some(edit),
                _ => None,
            })
            .collect()
    }
    pub fn get_text(&self, snapshot: &TextSnapshot) -> Option<&TextEdit> {
        let mut key = Key::from(&snapshot.source);
        key.subrecord = Some(snapshot.subrecord_index);
        match self.edits.get(&key) {
            Some(SessionEdit::Text(edit)) => Some(edit),
            _ => None,
        }
    }
    pub fn propose_text(&self, snapshot: TextSnapshot, value: &str) -> io::Result<TextProposal> {
        check_can_change(&snapshot.source.plugin.name)?;
        let mut key = Key::from(&snapshot.source);
        key.subrecord = Some(snapshot.subrecord_index);
        let existing = self.get_text(&snapshot);
        if self.edits.contains_key(&key) && existing.is_none() {
            return Err(invalid(
                "a different draft already exists for this subrecord",
            ));
        }
        if existing.is_some_and(|edit| edit.snapshot != snapshot) {
            return Err(invalid(
                "source subrecord changed; discard the draft before editing",
            ));
        }
        if existing.is_none() && self.edits.len() >= MAX_EDITS {
            return Err(invalid(
                "128 fields have unsaved changes, which is the most; save first",
            ));
        }
        if let Some(message) = crate::assets::path_extension_error(
            snapshot.source.signature,
            snapshot.subrecord,
            value,
        ) {
            return Err(invalid(message));
        }
        let before_bytes =
            existing.map_or_else(|| snapshot.bytes.clone(), |edit| edit.bytes.clone());
        let after_bytes = if let Some((label, layout)) =
            armor_string(snapshot.source.signature, snapshot.subrecord)
        {
            if snapshot.source.plugin.localized || snapshot.field != label {
                return Err(invalid("localized or invalid armor string"));
            }
            sesp_schema::write_shown_text(layout, &before_bytes, value)?
        } else {
            sesp_schema::set_text_field(
                snapshot.source.signature,
                snapshot.subrecord,
                &before_bytes,
                &snapshot.field,
                value,
            )?
        };
        if before_bytes == after_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the proposed text is unchanged",
            ));
        }
        let before = text_value(&snapshot, &before_bytes)?;
        Ok(TextProposal {
            snapshot,
            before,
            after: value.into(),
            after_bytes,
            revision: self.revision,
        })
    }
    pub fn apply_text(&mut self, proposal: &TextProposal, fresh: &TextSnapshot) -> io::Result<()> {
        if proposal.revision != self.revision {
            return Err(invalid("workspace changed; prepare the proposal again"));
        }
        if &proposal.snapshot != fresh {
            return Err(invalid("source changed; prepare the proposal again"));
        }
        let expected = self.propose_text(fresh.clone(), &proposal.after)?;
        if &expected != proposal {
            return Err(invalid("proposal no longer matches the workspace"));
        }
        let mut key = Key::from(&fresh.source);
        key.subrecord = Some(fresh.subrecord_index);
        let before = self.edits.get(&key).cloned();
        let after = (proposal.after_bytes != fresh.bytes).then(|| {
            SessionEdit::Text(TextEdit {
                snapshot: fresh.clone(),
                bytes: proposal.after_bytes.clone(),
            })
        });
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        self.set(key.clone(), after.clone());
        self.record(Change::Edit { key, before, after });
        Ok(())
    }
    pub fn discard_text(&mut self, snapshot: &TextSnapshot) -> io::Result<bool> {
        let mut key = Key::from(&snapshot.source);
        key.subrecord = Some(snapshot.subrecord_index);
        if !matches!(self.edits.get(&key), Some(SessionEdit::Text(_))) {
            return Ok(false);
        }
        self.discard_key(key)
    }
    pub fn propose_numeric(
        &self,
        snapshot: NumericSnapshot,
        field: &str,
        text: &str,
    ) -> io::Result<NumericProposal> {
        check_can_change(&snapshot.source.plugin.name)?;
        let existing = self.get_numeric(&snapshot);
        if self.edits.contains_key(&numeric_key(&snapshot)) && existing.is_none() {
            return Err(invalid(
                "a different draft already exists for this subrecord",
            ));
        }
        if existing.is_some_and(|edit| edit.snapshot != snapshot) {
            return Err(invalid(
                "source subrecord changed; discard the draft before editing",
            ));
        }
        if existing.is_none() && self.edits.len() >= MAX_EDITS {
            return Err(invalid(
                "128 fields have unsaved changes, which is the most; save first",
            ));
        }
        let before = existing.map_or_else(|| snapshot.bytes.clone(), |edit| edit.bytes.clone());
        let after = sesp_schema::set_numeric_field(
            snapshot.source.signature,
            snapshot.subrecord,
            &before,
            field,
            text,
        )?;
        if !reference_targets(snapshot.source.signature, snapshot.subrecord).is_empty() {
            let raw = u32::from_le_bytes(
                after
                    .as_slice()
                    .try_into()
                    .map_err(|_| invalid("invalid reference size"))?,
            );
            if !matches!(crate::resolve_relative_reference(&snapshot.source.plugin, raw), crate::RelativeReference::Slot { object_id, .. } if object_id != 0)
            {
                return Err(invalid(
                    "reference must use an existing master slot and nonzero object ID",
                ));
            }
        }
        if after == before {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the proposed value is unchanged",
            ));
        }
        let before_display = numeric_display(&snapshot, &before, field)?;
        let after_display = numeric_display(&snapshot, &after, field)?;
        Ok(NumericProposal {
            snapshot,
            field: field.into(),
            before_display,
            after_display,
            before,
            after,
            revision: self.revision,
        })
    }
    pub fn apply_numeric(
        &mut self,
        proposal: &NumericProposal,
        fresh: &NumericSnapshot,
    ) -> io::Result<()> {
        if proposal.revision != self.revision {
            return Err(invalid("workspace changed; prepare the proposal again"));
        }
        if &proposal.snapshot != fresh {
            return Err(invalid("source changed; prepare the proposal again"));
        }
        let expected =
            self.propose_numeric(fresh.clone(), &proposal.field, &proposal.after_display)?;
        if &expected != proposal {
            return Err(invalid("proposal no longer matches the workspace"));
        }
        let key = numeric_key(fresh);
        let before = self.edits.get(&key).cloned();
        let after = (proposal.after != fresh.bytes).then(|| {
            SessionEdit::Numeric(NumericEdit {
                snapshot: fresh.clone(),
                bytes: proposal.after.clone(),
            })
        });
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        self.set(key.clone(), after.clone());
        self.record(Change::Edit { key, before, after });
        Ok(())
    }
    pub fn discard_numeric(&mut self, snapshot: &NumericSnapshot) -> io::Result<bool> {
        let key = numeric_key(snapshot);
        if !matches!(self.edits.get(&key), Some(SessionEdit::Numeric(_))) {
            return Ok(false);
        }
        self.discard_key(key)
    }
    /// Plan against a validated disk snapshot and the current workspace revision.
    pub fn propose(&self, snapshot: EditorIdSnapshot, after: String) -> io::Result<DraftProposal> {
        check_can_change(&snapshot.source.plugin.name)?;
        validate_new(&after)?;
        let existing = self.get(&snapshot.source);
        if existing.is_some_and(|edit| edit.snapshot != snapshot) {
            return Err(invalid(
                "source EditorID or master list changed; discard the draft before editing",
            ));
        }
        let before = existing.map_or_else(|| snapshot.value.clone(), |edit| edit.value.clone());
        if before == after {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the proposed EditorID is unchanged",
            ));
        }
        if existing.is_none() && self.edits.len() >= MAX_EDITS {
            return Err(invalid(
                "128 fields have unsaved changes, which is the most; save first",
            ));
        }
        Ok(DraftProposal {
            snapshot,
            before,
            after,
            revision: self.revision,
        })
    }
    /// Apply only if revision and a freshly read source snapshot still match the preview.
    pub fn apply(&mut self, proposal: &DraftProposal, fresh: &EditorIdSnapshot) -> io::Result<()> {
        if proposal.revision != self.revision {
            return Err(invalid("workspace changed; prepare the proposal again"));
        }
        if &proposal.snapshot != fresh {
            return Err(invalid("source changed; prepare the proposal again"));
        }
        let expected = self.propose(fresh.clone(), proposal.after.clone())?;
        if &expected != proposal {
            return Err(invalid("proposal no longer matches the workspace"));
        }
        let key = Key::from(&fresh.source);
        let before = self.edits.get(&key).cloned();
        let after = (proposal.after != fresh.value).then(|| {
            SessionEdit::EditorId(DraftEdit {
                snapshot: fresh.clone(),
                value: proposal.after.clone(),
            })
        });
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        self.set(key.clone(), after.clone());
        self.record(Change::Edit { key, before, after });
        Ok(())
    }
    /// The same edits without their history, to try changes on before the real ones.
    pub(crate) fn trial(edits: &SessionEdits) -> Self {
        let edits_by_key = edits.all().map(|edit| (edit_key(edit), edit.clone()));
        Self {
            revision: edits.revision(),
            edits: edits_by_key.collect(),
            ..Self::default()
        }
    }
    /// Steps that can be undone, and the way back to that number of them.
    pub(crate) fn steps(&self) -> usize {
        self.undo.len()
    }
    pub(crate) fn back_to(&mut self, steps: usize) -> io::Result<()> {
        while self.undo.len() > steps {
            self.undo()?;
        }
        self.redo.clear();
        Ok(())
    }
    /// Take over what was applied to a trial of the edits at `revision`, each change as
    /// its own undoable step.
    pub(crate) fn adopt(&mut self, trial: Self, revision: u64) -> io::Result<()> {
        if self.revision != revision {
            return Err(invalid("the changes in the session are different now"));
        }
        self.revision = revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        for change in trial.undo {
            if let Change::Edit { key, after, .. } = &change {
                self.set(key.clone(), after.clone());
            }
            self.record(change);
        }
        Ok(())
    }
    fn record(&mut self, change: Change) {
        self.undo.push(change);
        let mut size: usize = self.undo.iter().map(Change::size).sum();
        while self.undo.len() > MAX_HISTORY || (size > MAX_HISTORY_BYTES && self.undo.len() > 1) {
            size -= self.undo.remove(0).size();
        }
        self.redo.clear();
    }
    /// Give a plugin new content as one undoable step. `edits` says what that means for
    /// its current edits.
    pub(crate) fn change_plugin(
        &mut self,
        root: &Path,
        before: Option<Content>,
        after: Content,
        own_edits: OwnEdits,
        note: String,
    ) -> io::Result<()> {
        let name = after.name.clone();
        check_can_change(&name)?;
        let own = |edit: &SessionEdit| edit.source().plugin.name.eq_ignore_ascii_case(&name);
        if own_edits == OwnEdits::None && self.edits.values().any(own) {
            return Err(invalid(
                "the plugin has edits that are not in the new content",
            ));
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        let seen = before.as_ref().map(|content| content.version);
        session::swap(root, &name, seen, Some(after.clone()))?;
        let edits = self.edits.iter().filter(|(_, edit)| own(edit));
        let edits: Vec<_> = edits
            .map(|(key, edit)| (key.clone(), edit.clone()))
            .collect();
        self.edits.retain(|_, edit| !own(edit));
        self.record(Change::Plugin(PluginStep {
            root: root.to_owned(),
            name,
            note,
            before,
            after,
            edits,
            replaced: own_edits == OwnEdits::Replaced,
        }));
        self.revision = revision;
        Ok(())
    }
    /// Move one step back or forward.
    fn replay(&mut self, change: &Change, forward: bool) -> io::Result<()> {
        match change {
            Change::Edit { key, before, after } => {
                let edit = if forward { after } else { before };
                self.set(key.clone(), edit.clone());
            }
            Change::Plugin(step) => {
                let after = Some(step.after.clone());
                let (seen, new) = if forward {
                    (&step.before, after)
                } else {
                    (&after, step.before.clone())
                };
                let seen = seen.as_ref().map(|content| content.version);
                session::swap(&step.root, &step.name, seen, new)?;
                for (key, edit) in &step.edits {
                    self.set(key.clone(), (!forward).then(|| edit.clone()));
                }
            }
        }
        Ok(())
    }
    /// Applied steps that changed whole plugins, oldest first.
    pub fn plugin_steps(&self) -> impl Iterator<Item = &PluginStep> {
        self.undo.iter().filter_map(|change| match change {
            Change::Plugin(step) => Some(step),
            Change::Edit { .. } => None,
        })
    }
    fn set(&mut self, key: Key, edit: Option<SessionEdit>) {
        if let Some(edit) = edit {
            self.edits.insert(key, edit);
        } else {
            self.edits.remove(&key);
        }
    }
    /// Every step still kept, oldest first. Undone steps follow the applied ones.
    pub fn history(&self) -> Vec<HistoryStep<'_>> {
        let applied = self.undo.iter().map(|change| (change, true));
        let undone = self.redo.iter().rev().map(|change| (change, false));
        applied
            .chain(undone)
            .map(|(change, applied)| match change {
                Change::Edit { before, after, .. } => HistoryStep {
                    before: before.as_ref(),
                    after: after.as_ref(),
                    plugin: None,
                    applied,
                },
                Change::Plugin(step) => HistoryStep {
                    before: None,
                    after: None,
                    plugin: Some(step),
                    applied,
                },
            })
            .collect()
    }
    /// Undo or redo until exactly the first `applied` steps of `history` are applied.
    pub fn step_to(&mut self, applied: usize) -> io::Result<()> {
        if applied > self.undo.len() + self.redo.len() {
            return Err(invalid("that step is no longer in the history"));
        }
        while self.undo.len() > applied {
            self.undo()?;
        }
        while self.undo.len() < applied {
            self.redo()?;
        }
        Ok(())
    }
    pub fn undo(&mut self) -> io::Result<bool> {
        let Some(change) = self.undo.pop() else {
            return Ok(false);
        };
        let Some(revision) = self.revision.checked_add(1) else {
            self.undo.push(change);
            return Err(invalid("workspace revision exhausted"));
        };
        if let Err(error) = self.replay(&change, false) {
            self.undo.push(change);
            return Err(error);
        }
        self.redo.push(change);
        self.revision = revision;
        Ok(true)
    }
    pub fn redo(&mut self) -> io::Result<bool> {
        let Some(change) = self.redo.pop() else {
            return Ok(false);
        };
        let Some(revision) = self.revision.checked_add(1) else {
            self.redo.push(change);
            return Err(invalid("workspace revision exhausted"));
        };
        if let Err(error) = self.replay(&change, true) {
            self.redo.push(change);
            return Err(error);
        }
        self.undo.push(change);
        self.revision = revision;
        Ok(true)
    }
    /// Discard one applied draft as an undoable session change.
    pub fn discard(&mut self, source: &DraftSource) -> io::Result<bool> {
        self.discard_key(Key::from(source))
    }
    fn discard_key(&mut self, key: Key) -> io::Result<bool> {
        let Some(before) = self.edits.get(&key).cloned() else {
            return Ok(false);
        };
        let revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        self.set(key.clone(), None);
        self.record(Change::Edit {
            key,
            before: Some(before),
            after: None,
        });
        self.revision = revision;
        Ok(true)
    }
    /// Drop one plugin's drafts and history after they have been written over it.
    /// Undo cannot restore them, because the file they were drafted against is gone.
    pub fn forget_plugin(&mut self, name: &str) -> io::Result<()> {
        let revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        let other = |edit: &SessionEdit| !edit.source().plugin.name.eq_ignore_ascii_case(name);
        self.edits.retain(|_, edit| other(edit));
        for history in [&mut self.undo, &mut self.redo] {
            history.retain(|change| !change.is_for(name));
        }
        self.revision = revision;
        Ok(())
    }
    /// Explicit user discard; also invalidates every outstanding proposal.
    pub fn discard_all(&mut self) -> io::Result<()> {
        let revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        self.edits.clear();
        self.undo.clear();
        self.redo.clear();
        self.revision = revision;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::strategy::Strategy;
    use std::fs;
    fn source(offset: u64) -> DraftSource {
        DraftSource {
            plugin: Plugin {
                localized: false,
                name: "test.esp".into(),
                masters: vec![],
            },
            signature: *b"ARMO",
            location: RecordLocation {
                raw_form_id: 0x800 + offset as u32,
                offset,
                flags: 0,
            },
        }
    }
    fn snapshot(offset: u64, value: &str) -> EditorIdSnapshot {
        EditorIdSnapshot {
            source: source(offset),
            value: value.into(),
        }
    }
    fn details(payload: &[u8]) -> RecordDetails {
        let header = sesp_format::NodeHeader::Record {
            signature: *b"ARMO",
            payload_size: payload.len() as u32,
            flags: 0,
            form_id: 0x800,
        };
        sesp_format::read_record_details(payload, &header).unwrap()
    }
    fn sub(bytes: &[u8]) -> Vec<u8> {
        let mut out = b"EDID".to_vec();
        out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(bytes);
        out
    }
    #[test]
    fn history_lists_every_step_and_returns_to_any_of_them() {
        let mut workspace = DraftWorkspace::default();
        for (offset, value) in [(0, "First"), (100, "Second"), (200, "Third")] {
            let original = snapshot(offset, "Old");
            let proposal = workspace.propose(original.clone(), value.into()).unwrap();
            workspace.apply(&proposal, &original).unwrap();
        }
        workspace.step_to(1).unwrap();
        assert_eq!(workspace.len(), 1);
        let applied: Vec<bool> = workspace
            .history()
            .iter()
            .map(|step| step.applied)
            .collect();
        assert_eq!(applied, [true, false, false]);
        let order: Vec<u64> = workspace
            .history()
            .iter()
            .map(|step| step.after.unwrap().source().location.offset)
            .collect();
        assert_eq!(order, [0, 100, 200]);
        assert!(workspace.history()[0].before.is_none());
        workspace.step_to(3).unwrap();
        assert_eq!(workspace.len(), 3);
        workspace.step_to(0).unwrap();
        assert!(workspace.is_empty());
        let revision = workspace.revision();
        assert!(workspace.step_to(4).is_err());
        assert_eq!(workspace.revision(), revision);
    }
    #[test]
    fn missing_alternate_textures_require_unique_model_and_ordered_hash() {
        fn field(signature: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
            let mut value = signature.to_vec();
            value.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            value.extend_from_slice(bytes);
            value
        }
        let model = field(b"MOD2", b"model.nif\0");
        let hash = field(b"MO2T", b"hash");
        let other = field(b"UNKN", b"keep");
        let source = source(24);
        let snapshot = alternate_insertion_snapshot(
            source.clone(),
            0,
            &details(&[model.clone(), hash.clone(), other.clone()].concat()),
        )
        .unwrap();
        assert_eq!((snapshot.signature, snapshot.after_index), (*b"MO2S", 1));
        let without_hash =
            alternate_insertion_snapshot(source.clone(), 0, &details(&model)).unwrap();
        assert_eq!(without_hash.after_index, 0);
        for payload in [
            [model.clone(), model.clone()].concat(),
            [model.clone(), field(b"MO2S", &[0; 4])].concat(),
            [model.clone(), other.clone(), hash.clone()].concat(),
            [model.clone(), hash.clone(), hash.clone()].concat(),
            field(
                b"MOD2",
                &[0; sesp_format::rewrite::MAX_SUBRECORD_CHANGE + 1],
            ),
        ] {
            assert!(alternate_insertion_snapshot(source.clone(), 0, &details(&payload)).is_err());
        }
        assert!(alternate_insertion_snapshot(source.clone(), 3, &details(&model)).is_err());
        assert!(
            alternate_insertion_snapshot(source.clone(), 0, &details(&field(b"MOD3", b"x")))
                .is_err()
        );
        let mut addon = source;
        addon.signature = *b"ARMA";
        let snapshot =
            alternate_insertion_snapshot(addon, 0, &details(&field(b"MOD3", b"x"))).unwrap();
        assert_eq!(snapshot.signature, *b"MO3S");
    }

    #[test]
    fn validates_exact_editor_id_and_reports_ambiguity() {
        assert_eq!(
            editor_id_snapshot(source(24), &details(&sub(b"Before\0")))
                .unwrap()
                .value,
            "Before"
        );
        for payload in [
            vec![],
            sub(b"missing-nul"),
            sub(b"embedded\0nul\0"),
            sub(b"\x80\0"),
            sub(b"\0"),
            [sub(b"One\0"), sub(b"Two\0")].concat(),
            sub(&[vec![b'a'; 129], vec![0]].concat()),
        ] {
            let header = sesp_format::NodeHeader::Record {
                signature: *b"ARMO",
                payload_size: payload.len() as u32,
                flags: 0,
                form_id: 0x800,
            };
            if let Ok(parsed) = sesp_format::read_record_details(&payload[..], &header) {
                assert!(editor_id_snapshot(source(24), &parsed).is_err());
            }
        }
    }
    #[test]
    fn plans_applies_undoes_redoes_and_invalidates_stale_proposals() {
        let mut workspace = DraftWorkspace::default();
        let original = snapshot(24, "Before");
        let first = workspace.propose(original.clone(), "After".into()).unwrap();
        assert!(workspace.is_empty());
        assert_eq!(first.before, "Before");
        let mut changed = original.clone();
        changed.value = "External".into();
        assert!(workspace.apply(&first, &changed).is_err());
        workspace.apply(&first, &original).unwrap();
        assert_eq!(workspace.revision(), 1);
        assert_eq!(workspace.get(&source(24)).unwrap().value, "After");
        assert!(workspace.apply(&first, &original).is_err());
        assert!(workspace.propose(changed, "Another".into()).is_err());
        let second = workspace.propose(original.clone(), "Final".into()).unwrap();
        workspace.apply(&second, &original).unwrap();
        assert!(workspace.undo().unwrap());
        assert_eq!(workspace.get(&source(24)).unwrap().value, "After");
        assert!(workspace.undo().unwrap());
        assert!(workspace.is_empty());
        assert!(!workspace.undo().unwrap());
        assert!(workspace.redo().unwrap());
        assert_eq!(workspace.get(&source(24)).unwrap().value, "After");
        assert!(workspace.redo().unwrap());
        assert!(!workspace.redo().unwrap());
        assert_eq!(workspace.get(&source(24)).unwrap().value, "Final");
        let revert = workspace
            .propose(original.clone(), "Before".into())
            .unwrap();
        workspace.apply(&revert, &original).unwrap();
        assert!(workspace.is_empty());
        assert!(workspace.undo().unwrap());
        assert_eq!(workspace.get(&source(24)).unwrap().value, "Final");
        assert!(workspace.discard(&source(24)).unwrap());
        assert!(workspace.is_empty());
        assert!(!workspace.discard(&source(24)).unwrap());
        assert!(workspace.undo().unwrap());
        assert_eq!(workspace.get(&source(24)).unwrap().value, "Final");
        assert!(workspace.redo().unwrap());
        assert!(workspace.is_empty());
        workspace.discard_all().unwrap();
        assert!(workspace.is_empty());
        assert!(!workspace.can_undo() && !workspace.can_redo());
        assert!(workspace.apply(&revert, &original).is_err());
    }
    #[test]
    fn validates_targets_capacity_and_new_branch_clears_redo() {
        let mut workspace = DraftWorkspace::default();
        let base = snapshot(0, "original");
        for value in ["", "a\0b", "a\nb", "한글", &"a".repeat(129)] {
            assert!(workspace.propose(base.clone(), value.into()).is_err());
        }
        assert!(workspace.propose(base.clone(), "original".into()).is_err());
        for index in 0..128 {
            let snapshot = snapshot(index, "original");
            let plan = workspace
                .propose(snapshot.clone(), "changed".into())
                .unwrap();
            workspace.apply(&plan, &snapshot).unwrap();
        }
        assert_eq!(workspace.len(), 128);
        assert!(
            workspace
                .propose(snapshot(129, "original"), "changed".into())
                .is_err()
        );
        assert!(workspace.undo().unwrap());
        assert!(workspace.can_redo());
        let other = snapshot(129, "original");
        let plan = workspace.propose(other.clone(), "changed".into()).unwrap();
        workspace.apply(&plan, &other).unwrap();
        assert!(!workspace.can_redo());
        assert_eq!(workspace.edits().len(), 128);
    }
    #[test]
    fn rejected_or_exhausted_transactions_leave_history_unchanged() {
        let mut workspace = DraftWorkspace::default();
        let fresh = snapshot(24, "Before");
        let mut proposal = workspace.propose(fresh.clone(), "After".into()).unwrap();
        proposal.before = "tampered".into();
        assert!(workspace.apply(&proposal, &fresh).is_err());
        assert!(workspace.is_empty());
        let proposal = workspace.propose(fresh.clone(), "After".into()).unwrap();
        workspace.apply(&proposal, &fresh).unwrap();
        workspace.revision = u64::MAX;
        assert!(workspace.undo().is_err());
        assert!(workspace.can_undo());
        assert_eq!(workspace.get(&fresh.source).unwrap().value, "After");
        assert!(workspace.discard_all().is_err());
        workspace.revision = 1;
        assert!(workspace.undo().unwrap());
        workspace.revision = u64::MAX;
        assert!(workspace.redo().is_err());
        assert!(workspace.can_redo());
        assert!(workspace.is_empty());
        let proposal = workspace.propose(fresh.clone(), "Other".into()).unwrap();
        assert!(workspace.apply(&proposal, &fresh).is_err());
        assert!(workspace.is_empty());
    }
    #[test]
    fn forgetting_a_saved_plugin_keeps_other_drafts_and_their_history() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut workspace = DraftWorkspace::default();
        for name in ["a.esp", "b.esp"] {
            let mut tes4 = vec![0; 24];
            tes4[..4].copy_from_slice(b"TES4");
            let payload = b"EDID\x04\x00Old\x00";
            let mut record = vec![0; 24];
            record[..4].copy_from_slice(b"ARMO");
            record[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
            record.extend_from_slice(payload);
            tes4.extend(record);
            std::fs::write(dir.path().join(name), tes4).unwrap();
            let index =
                sesp_format::index_plugin(std::fs::File::open(dir.path().join(name)).unwrap(), 10)
                    .unwrap();
            let sesp_format::NodeHeader::Record { flags, form_id, .. } = index[1].header else {
                panic!("record expected");
            };
            let source = DraftSource {
                plugin: crate::Plugin {
                    name: name.into(),
                    masters: Vec::new(),
                    localized: false,
                },
                location: crate::RecordLocation {
                    offset: index[1].offset,
                    raw_form_id: form_id,
                    flags,
                },
                signature: *b"ARMO",
            };
            let snapshot = read_editor_id(dir.path(), &source, &cancel).unwrap();
            let proposal = workspace.propose(snapshot.clone(), "New".into()).unwrap();
            workspace.apply(&proposal, &snapshot).unwrap();
        }
        let revision = workspace.revision();
        workspace.forget_plugin("A.ESP").unwrap();
        assert_eq!((workspace.len(), workspace.revision()), (1, revision + 1));
        assert!(workspace.undo().unwrap());
        assert!(workspace.is_empty() && !workspace.can_undo());
    }

    #[test]
    fn caps_history_and_validates_defensive_subrecord_boundaries() {
        let mut workspace = DraftWorkspace::default();
        let fresh = snapshot(24, "Before");
        for index in 0..130 {
            let proposal = workspace
                .propose(fresh.clone(), format!("Value{index}"))
                .unwrap();
            workspace.apply(&proposal, &fresh).unwrap();
        }
        assert_eq!(workspace.undo.len(), 128);
        let mut parsed = details(&sub(b"Before\0"));
        parsed.subrecords.push(sesp_format::SubrecordInfo {
            signature: *b"EDID",
            size: 7,
            payload_offset: 6,
        });
        assert!(editor_id_snapshot(source(24), &parsed).is_err());
        parsed.subrecords.pop();
        parsed.subrecords[0].payload_offset = usize::MAX;
        assert!(editor_id_snapshot(source(24), &parsed).is_err());
    }

    #[test]
    fn numeric_drafts_share_revision_and_history_with_editor_ids() {
        let mut payload = sub(b"Original\0");
        payload.extend_from_slice(b"DATA\x08\x00");
        payload.extend_from_slice(&10i32.to_le_bytes());
        payload.extend_from_slice(&1.5f32.to_le_bytes());
        let parsed = details(&payload);
        let src = source(24);
        let numeric = numeric_snapshot(src.clone(), 1, &parsed).unwrap();
        assert!(numeric_display(&numeric, &numeric.bytes, "Missing field").is_err());
        let mut unknown = numeric.clone();
        unknown.subrecord = *b"UNKN";
        assert!(numeric_display(&unknown, &unknown.bytes, "Value").is_err());
        let mut broken = details(&payload);
        broken.subrecords[1].payload_offset = usize::MAX;
        assert!(numeric_snapshot(src.clone(), 1, &broken).is_err());
        assert!(numeric_snapshot(src.clone(), 0, &parsed).is_err());
        assert!(numeric_snapshot(src.clone(), 99, &parsed).is_err());
        let editor = editor_id_snapshot(src.clone(), &parsed).unwrap();
        let mut workspace = DraftWorkspace::default();
        let weight = workspace
            .propose_numeric(numeric.clone(), "Weight", "2.75")
            .unwrap();
        assert_eq!(
            (
                weight.before_display.as_str(),
                weight.after_display.as_str()
            ),
            ("1.5", "2.75")
        );
        let stale = workspace.propose(editor.clone(), "NewName".into()).unwrap();
        workspace.apply_numeric(&weight, &numeric).unwrap();
        let wrong_type = TextSnapshot {
            source: numeric.source.clone(),
            subrecord_index: numeric.subrecord_index,
            subrecord: *b"CNAM",
            field: "Author".into(),
            bytes: b"x\0".to_vec(),
        };
        assert!(!workspace.discard_text(&wrong_type).unwrap());
        assert!(workspace.apply(&stale, &editor).is_err());
        let value = workspace
            .propose_numeric(numeric.clone(), "Value", "42")
            .unwrap();
        assert_eq!(value.before_display, "10");
        workspace.apply_numeric(&value, &numeric).unwrap();
        let current = workspace.get_numeric(&numeric).unwrap();
        assert_eq!(
            i32::from_le_bytes(current.bytes[..4].try_into().unwrap()),
            42
        );
        assert_eq!(
            f32::from_le_bytes(current.bytes[4..8].try_into().unwrap()),
            2.75
        );
        assert_eq!(
            numeric_changes(current).unwrap(),
            [
                ("Value".into(), "10".into(), "42".into()),
                ("Weight".into(), "1.5".into(), "2.75".into())
            ]
        );
        let editor_change = workspace.propose(editor.clone(), "NewName".into()).unwrap();
        workspace.apply(&editor_change, &editor).unwrap();
        assert_eq!(workspace.len(), 2);
        let effective_id = workspace.view_subrecord(&src, 0, &parsed).unwrap();
        assert!(effective_id.drafted);
        assert_eq!(effective_id.bytes.as_ref(), b"NewName\0");
        let effective_data = workspace.view_subrecord(&src, 1, &parsed).unwrap();
        assert!(effective_data.drafted);
        assert_eq!(
            i32::from_le_bytes(effective_data.bytes[..4].try_into().unwrap()),
            42
        );
        let overlays = overlays_for_record(&workspace.snapshot(), &src, &parsed).unwrap();
        assert_eq!(overlays.len(), 2);
        let mut wrong_source = src.clone();
        wrong_source.location.flags ^= 1;
        assert!(workspace.view_subrecord(&wrong_source, 0, &parsed).is_err());
        assert!(overlays_for_record(&workspace.snapshot(), &wrong_source, &parsed).is_err());
        let mut changed_payload = payload.clone();
        changed_payload[6] = b'X';
        let changed_details = details(&changed_payload);
        assert!(workspace.view_subrecord(&src, 0, &changed_details).is_err());
        assert!(overlays_for_record(&workspace.snapshot(), &src, &changed_details).is_err());
        assert!(workspace.undo().unwrap());
        assert_eq!(workspace.len(), 1);
        assert!(workspace.undo().unwrap());
        assert_eq!(
            i32::from_le_bytes(
                workspace.get_numeric(&numeric).unwrap().bytes[..4]
                    .try_into()
                    .unwrap()
            ),
            10
        );
        assert!(workspace.redo().unwrap());
        let mut stale = numeric.clone();
        stale.bytes[0] ^= 1;
        assert!(workspace.propose_numeric(stale, "Value", "12").is_err());
        assert!(
            workspace
                .propose_numeric(numeric.clone(), "Weight", "NaN")
                .is_err()
        );
        assert!(workspace.discard_numeric(&numeric).unwrap());
        assert!(workspace.is_empty());
        assert!(workspace.undo().unwrap());
        assert_eq!(workspace.len(), 1);
    }

    #[test]
    fn numeric_drafts_reject_stale_tampered_and_exhausted_changes() {
        let payload = [
            b"DATA\x08\x00".as_slice(),
            &10i32.to_le_bytes(),
            &1.5f32.to_le_bytes(),
        ]
        .concat();
        let numeric = numeric_snapshot(source(24), 0, &details(&payload)).unwrap();
        let mut workspace = DraftWorkspace::default();
        assert!(
            workspace
                .propose_numeric(numeric.clone(), "Value", "10")
                .is_err()
        );
        assert!(!workspace.discard_numeric(&numeric).unwrap());
        let proposal = workspace
            .propose_numeric(numeric.clone(), "Value", "42")
            .unwrap();
        let mut fresh = numeric.clone();
        fresh.bytes[0] ^= 1;
        assert!(workspace.apply_numeric(&proposal, &fresh).is_err());
        let mut tampered = proposal.clone();
        tampered.before_display = "wrong".into();
        assert!(workspace.apply_numeric(&tampered, &numeric).is_err());
        workspace.apply_numeric(&proposal, &numeric).unwrap();
        assert!(workspace.apply_numeric(&proposal, &numeric).is_err());
        workspace.revision = u64::MAX;
        let second = workspace
            .propose_numeric(numeric.clone(), "Value", "43")
            .unwrap();
        assert!(workspace.apply_numeric(&second, &numeric).is_err());
        assert_eq!(workspace.get_numeric(&numeric).unwrap().bytes[0], 42);
    }
    #[test]
    fn numeric_displays_unsigned_and_scaled_fields_and_sorts_drafts() {
        let mut weapon_source = source(24);
        weapon_source.signature = *b"WEAP";
        let weapon_payload = [
            b"DATA\x0a\x00".as_slice(),
            &10u32.to_le_bytes(),
            &1f32.to_le_bytes(),
            &2u16.to_le_bytes(),
        ]
        .concat();
        let weapon = numeric_snapshot(weapon_source, 0, &details(&weapon_payload)).unwrap();
        let rating_payload = [b"DNAM\x04\x00".as_slice(), &1234i32.to_le_bytes()].concat();
        let rating = numeric_snapshot(source(40), 0, &details(&rating_payload)).unwrap();
        let mut workspace = DraftWorkspace::default();
        for (snapshot, field, text) in [(weapon, "Value", "15"), (rating, "Armor rating", "20.5")] {
            let proposal = workspace
                .propose_numeric(snapshot.clone(), field, text)
                .unwrap();
            workspace.apply_numeric(&proposal, &snapshot).unwrap();
        }
        assert_eq!(workspace.numeric_edits().len(), 2);
        assert_eq!(workspace.all_edits().len(), 2);
        assert_eq!(
            numeric_changes(workspace.numeric_edits()[1]).unwrap()[0].2,
            "20.5"
        );
    }
    #[test]
    fn numeric_draft_capacity_and_multiple_subrecord_order_are_bounded() {
        let payload = [
            b"DATA\x08\x00".as_slice(),
            &10i32.to_le_bytes(),
            &1.5f32.to_le_bytes(),
            b"DATA\x08\x00".as_slice(),
            &11i32.to_le_bytes(),
            &2f32.to_le_bytes(),
        ]
        .concat();
        let parsed = details(&payload);
        let first = numeric_snapshot(source(24), 0, &parsed).unwrap();
        let second = numeric_snapshot(source(24), 1, &parsed).unwrap();
        let mut workspace = DraftWorkspace::default();
        for snapshot in [second.clone(), first.clone()] {
            let plan = workspace
                .propose_numeric(snapshot.clone(), "Value", "20")
                .unwrap();
            workspace.apply_numeric(&plan, &snapshot).unwrap();
        }
        assert_eq!(
            workspace
                .numeric_edits()
                .iter()
                .map(|edit| edit.snapshot.subrecord_index)
                .collect::<Vec<_>>(),
            [0, 1]
        );
        for index in 0..126 {
            let snapshot = snapshot(100 + index, "Original");
            let proposal = workspace.propose(snapshot.clone(), "New".into()).unwrap();
            workspace.apply(&proposal, &snapshot).unwrap();
        }
        assert_eq!(workspace.len(), 128);
        let mut additional = first.clone();
        additional.source.location.offset += 5000;
        assert!(
            workspace
                .propose_numeric(additional, "Value", "30")
                .is_err()
        );
        assert!(workspace.propose_numeric(first, "Value", "30").is_ok());
    }

    #[test]
    fn numeric_file_reads_and_reopen_detect_changed_source() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let payload = [
            b"DATA\x08\x00".as_slice(),
            &10i32.to_le_bytes(),
            &1.5f32.to_le_bytes(),
        ]
        .concat();
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
        bytes.extend_from_slice(&record);
        bytes.extend_from_slice(&payload);
        fs::write(dir.path().join("test.esp"), &bytes).unwrap();
        let mut src = source(24);
        src.location.raw_form_id = 0x800;
        let cancel = AtomicBool::new(false);
        let snapshot = read_numeric(dir.path(), &src, 0, &cancel).unwrap();
        assert_eq!(
            read_numeric(dir.path(), &src, 0, &AtomicBool::new(true))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        let mut wrong_header = src.clone();
        wrong_header.plugin.masters.push("missing.esm".into());
        assert!(read_numeric(dir.path(), &wrong_header, 0, &cancel).is_err());
        let mut workspace = DraftWorkspace::default();
        let proposal = workspace
            .propose_numeric(snapshot.clone(), "Weight", "3")
            .unwrap();
        workspace.apply_numeric(&proposal, &snapshot).unwrap();
        let edit = workspace.numeric_edits()[0].clone();
        let mut wrong_type = edit.clone();
        wrong_type.snapshot.source.signature = *b"WEAP";
        assert!(open_numeric_draft(dir.path(), &wrong_type, &cancel).is_err());
        let mut wrong_location = edit.clone();
        wrong_location.snapshot.source.location.offset += 1;
        assert!(open_numeric_draft(dir.path(), &wrong_location, &cancel).is_err());
        bytes[54] ^= 1;
        fs::write(dir.path().join("test.esp"), bytes).unwrap();
        assert!(open_numeric_draft(dir.path(), &edit, &cancel).is_err());
    }

    #[test]
    fn armor_names_require_nonlocalized_header_even_when_id_looks_like_text() {
        let parsed = details(b"FULL\x04\x00ABC\x00");
        let plain = source(24);
        let snapshot = text_snapshot(plain.clone(), 0, &parsed).unwrap();
        assert_eq!(text_snapshot_value(&snapshot).unwrap(), "ABC");
        let mut localized = plain;
        localized.plugin.localized = true;
        assert!(text_snapshot(localized.clone(), 0, &parsed).is_err());
        let mut forged = snapshot.clone();
        forged.source = localized;
        let workspace = DraftWorkspace::default();
        assert!(workspace.propose_text(forged, "Changed").is_err());
        assert!(
            workspace
                .propose_text(snapshot.clone(), "Bad\nName")
                .is_err()
        );
        assert!(workspace.propose_text(snapshot, &"a".repeat(256)).is_err());
    }

    #[test]
    fn text_drafts_support_review_revert_undo_and_stale_detection() {
        let payload = [
            b"EDID\x04\x00Id0\x00".as_slice(),
            b"TX00\x08\x00old.dds\x00".as_slice(),
            b"TX01\x08\x00two.dds\x00".as_slice(),
        ]
        .concat();
        let mut src = source(24);
        src.signature = *b"TXST";
        let parsed = details(&payload);
        let first = text_snapshot(src.clone(), 1, &parsed).unwrap();
        let second = text_snapshot(src.clone(), 2, &parsed).unwrap();
        assert!(text_snapshot(src.clone(), 0, &parsed).is_err());
        assert!(text_snapshot(src.clone(), 99, &parsed).is_err());
        let mut workspace = DraftWorkspace::default();
        assert!(workspace.propose_text(first.clone(), "old.dds").is_err());
        assert!(workspace.propose_text(first.clone(), "비ASCII").is_err());
        let plan = workspace
            .propose_text(first.clone(), "textures\\new.dds")
            .unwrap();
        assert_eq!(
            (&plan.before, &plan.after),
            (&"old.dds".to_string(), &"textures\\new.dds".to_string())
        );
        let mut changed = first.clone();
        changed.bytes[0] ^= 1;
        assert!(workspace.apply_text(&plan, &changed).is_err());
        workspace.apply_text(&plan, &first).unwrap();
        assert!(workspace.apply_text(&plan, &first).is_err());
        assert!(workspace.propose_text(changed, "different").is_err());
        let plan = workspace.propose_text(second.clone(), "next.dds").unwrap();
        workspace.apply_text(&plan, &second).unwrap();
        assert_eq!(workspace.len(), 2);
        assert_eq!(
            workspace
                .text_edits()
                .iter()
                .map(|edit| edit.snapshot.subrecord_index)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        let effective = workspace.view_subrecord(&src, 1, &parsed).unwrap();
        assert!(effective.drafted);
        assert_eq!(effective.bytes.as_ref(), b"textures\\new.dds\0");
        assert_eq!(
            overlays_for_record(&workspace.snapshot(), &src, &parsed)
                .unwrap()
                .len(),
            2
        );
        let original = workspace.view_subrecord(&src, 0, &parsed).unwrap();
        assert!(!original.drafted);
        let first_edit = workspace.get_text(&first).unwrap();
        assert_eq!(
            text_change_values(first_edit).unwrap(),
            ("old.dds".into(), "textures\\new.dds".into())
        );
        assert!(workspace.discard_text(&first).unwrap());
        assert!(workspace.undo().unwrap());
        assert!(workspace.get_text(&first).is_some());
        assert!(workspace.redo().unwrap());
        assert!(workspace.get_text(&first).is_none());
        assert!(!workspace.discard_text(&first).unwrap());
        let restore = workspace.propose_text(second.clone(), "two.dds").unwrap();
        workspace.apply_text(&restore, &second).unwrap();
        assert!(workspace.is_empty());
    }
    #[test]
    fn text_proposals_are_bounded_and_reject_tampering_and_conflicting_drafts() {
        let payload = b"TX00\x08\x00old.dds\x00";
        let mut src = source(24);
        src.signature = *b"TXST";
        let snapshot = text_snapshot(src, 0, &details(payload)).unwrap();
        let mut workspace = DraftWorkspace::default();
        let proposal = workspace.propose_text(snapshot.clone(), "new.dds").unwrap();
        let mut tampered = proposal.clone();
        tampered.before = "wrong".into();
        assert!(workspace.apply_text(&tampered, &snapshot).is_err());
        workspace.apply_text(&proposal, &snapshot).unwrap();
        let conflicting = NumericSnapshot {
            source: snapshot.source.clone(),
            subrecord_index: 0,
            subrecord: *b"DATA",
            bytes: vec![0; 8],
        };
        assert!(
            workspace
                .propose_numeric(conflicting.clone(), "Value", "1")
                .is_err()
        );
        assert!(!workspace.discard_numeric(&conflicting).unwrap());
        assert_eq!(workspace.len(), 1);
        workspace.revision = u64::MAX;
        let next = workspace
            .propose_text(snapshot.clone(), "other.dds")
            .unwrap();
        assert!(workspace.apply_text(&next, &snapshot).is_err());
        assert_eq!(workspace.get_text(&snapshot).unwrap().bytes, b"new.dds\0");
        assert!(workspace.discard_text(&snapshot).is_err());
        assert_eq!(workspace.len(), 1);
    }

    #[test]
    fn text_file_reads_and_reopen_detect_changed_source() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let payload = b"TX00\x08\x00old.dds\x00";
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"TXST");
        record[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
        bytes.extend_from_slice(&record);
        bytes.extend_from_slice(payload);
        fs::write(dir.path().join("test.esp"), &bytes).unwrap();
        let mut src = source(24);
        src.signature = *b"TXST";
        src.location.raw_form_id = 0x800;
        let cancel = AtomicBool::new(false);
        let snapshot = read_text(dir.path(), &src, 0, &cancel).unwrap();
        assert_eq!(text_snapshot_value(&snapshot).unwrap(), "old.dds");
        let mut wrong_header = src.clone();
        wrong_header.plugin.masters.push("missing.esm".into());
        assert!(read_text(dir.path(), &wrong_header, 0, &cancel).is_err());
        assert_eq!(
            read_text(dir.path(), &src, 0, &AtomicBool::new(true))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        let mut workspace = DraftWorkspace::default();
        let proposal = workspace.propose_text(snapshot.clone(), "new.dds").unwrap();
        workspace.apply_text(&proposal, &snapshot).unwrap();
        let edit = workspace.text_edits()[0].clone();
        assert_eq!(
            open_text_draft(dir.path(), &edit, &cancel).unwrap().name,
            "test.esp"
        );
        assert_eq!(
            open_text_draft(dir.path(), &edit, &AtomicBool::new(true))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::Interrupted
        );
        let mut wrong = edit.clone();
        wrong.snapshot.source.signature = *b"ARMO";
        assert!(open_text_draft(dir.path(), &wrong, &cancel).is_err());
        let mut wrong = edit.clone();
        wrong.snapshot.source.location.offset += 1;
        assert!(open_text_draft(dir.path(), &wrong, &cancel).is_err());
        bytes[54] = b'X';
        fs::write(dir.path().join("test.esp"), bytes).unwrap();
        assert!(open_text_draft(dir.path(), &edit, &cancel).is_err());
    }

    #[test]
    fn rereads_file_without_writing_and_rejects_stale_source() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let payload = sub(b"Before\0");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
        bytes.extend_from_slice(&record);
        bytes.extend_from_slice(&payload);
        fs::write(dir.path().join("test.esp"), &bytes).unwrap();
        let mut src = source(24);
        src.location.raw_form_id = 0x800;
        let cancel = AtomicBool::new(false);
        let fresh = read_editor_id(dir.path(), &src, &cancel).unwrap();
        let mut workspace = DraftWorkspace::default();
        let proposal = workspace.propose(fresh.clone(), "Changed".into()).unwrap();
        workspace
            .apply(
                &proposal,
                &read_editor_id(dir.path(), &src, &cancel).unwrap(),
            )
            .unwrap();
        let edit = workspace.get(&src).unwrap().clone();
        let opened = open_draft(dir.path(), &edit, &cancel).unwrap();
        assert_eq!(opened.name, "test.esp");
        assert_eq!(opened.details.editor_id.as_deref(), Some(&b"Before"[..]));
        let mut wrong_type = edit.clone();
        wrong_type.snapshot.source.signature = *b"WEAP";
        assert!(open_draft(dir.path(), &wrong_type, &cancel).is_err());
        let mut wrong_location = edit.clone();
        wrong_location.snapshot.source.location.offset += 1;
        assert!(open_draft(dir.path(), &wrong_location, &cancel).is_err());
        let mut wrong_value = edit.clone();
        wrong_value.snapshot.value = "Changed externally".into();
        assert!(open_draft(dir.path(), &wrong_value, &cancel).is_err());
        assert_eq!(
            open_draft(dir.path(), &edit, &AtomicBool::new(true))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(fs::read(dir.path().join("test.esp")).unwrap(), bytes);
        assert_eq!(
            read_editor_id(dir.path(), &src, &AtomicBool::new(true))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        src.plugin.masters.push("missing.esm".into());
        assert!(read_editor_id(dir.path(), &src, &cancel).is_err());
    }
    proptest::proptest! {
        #[test]
        fn proposals_reject_control_and_non_ascii_characters(c in proptest::char::any().prop_filter("not printable ASCII", |c| !c.is_ascii_graphic() && *c != ' ')) {
            let workspace = DraftWorkspace::default();
            let candidate = format!("x{}", c);
            proptest::prop_assert!(workspace.propose(snapshot(24, "original"), candidate).is_err());
        }
    }
}
