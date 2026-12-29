//! A field that the record lacks, added with a linked record, such as an NPC's skin, or
//! with a file path, such as a texture set's environment map.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddSnapshot {
    pub source: DraftSource,
    pub subrecord: [u8; 4],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddEdit {
    pub snapshot: AddSnapshot,
    pub value: AddValue,
}

/// What an added field holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddValue {
    /// The linked record, as stored.
    Record(u32),
    Path(String),
}

impl AddValue {
    pub fn record(&self) -> Option<u32> {
        match self {
            Self::Record(raw) => Some(*raw),
            Self::Path(_) => None,
        }
    }

    /// The bytes of the new subrecord.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Record(raw) => raw.to_le_bytes().to_vec(),
            Self::Path(path) => path.bytes().chain([0]).collect(),
        }
    }
}

/// The name of the path that this field holds, if it holds a path.
fn path_field(record: [u8; 4], subrecord: [u8; 4]) -> Option<&'static str> {
    sesp_schema::editable_text_field(record, subrecord, b"\0")
        .ok()
        .flatten()
}

/// Check a path for a new field by the rules of one that is changed.
fn check_path(record: [u8; 4], subrecord: [u8; 4], path: &str) -> io::Result<()> {
    let field = path_field(record, subrecord).ok_or_else(|| invalid("enter a FormID"))?;
    if path.is_empty() {
        return Err(invalid("enter a file path"));
    }
    sesp_schema::set_text_field(record, subrecord, b"\0", field, path)?;
    match crate::assets::path_extension_error(record, subrecord, path) {
        Some(message) => Err(invalid(message)),
        None => Ok(()),
    }
}

/// The fields that can be added to this record, as read from the file.
pub fn missing_fields(source: &DraftSource, details: &RecordDetails) -> Vec<[u8; 4]> {
    sesp_schema::definitions::addable_fields(source.signature)
        .iter()
        .copied()
        .filter(|field| {
            details
                .subrecords
                .iter()
                .all(|item| item.signature != *field)
        })
        .collect()
}

pub fn add_snapshot(
    source: DraftSource,
    subrecord: [u8; 4],
    details: &RecordDetails,
) -> io::Result<AddSnapshot> {
    if !missing_fields(&source, details).contains(&subrecord) {
        return Err(invalid("this field cannot be added to the record"));
    }
    Ok(AddSnapshot { source, subrecord })
}

pub(super) fn key(snapshot: &AddSnapshot) -> Key {
    let mut key = Key::from(&snapshot.source);
    // Counted down from below a list's place, so that each field has its own draft.
    let at = sesp_schema::definitions::addable_fields(snapshot.source.signature)
        .iter()
        .position(|field| *field == snapshot.subrecord);
    key.subrecord = Some(usize::MAX - 1 - at.unwrap_or_default());
    key
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddProposal {
    pub snapshot: AddSnapshot,
    pub value: AddValue,
    pub revision: u64,
}

impl DraftWorkspace {
    pub fn get_added(&self, snapshot: &AddSnapshot) -> Option<&AddEdit> {
        match self.edits.get(&key(snapshot)) {
            Some(SessionEdit::Add(edit)) => Some(edit),
            _ => None,
        }
    }

    /// Give the added field its value. `revision` is the one the change was prepared on.
    pub fn set_added(
        &mut self,
        fresh: &AddSnapshot,
        value: AddValue,
        revision: u64,
    ) -> io::Result<()> {
        check_can_change(&fresh.source.plugin.name)?;
        if revision != self.revision {
            return Err(invalid("workspace changed; prepare the proposal again"));
        }
        match &value {
            AddValue::Record(raw) => {
                if !matches!(
                    crate::resolve_relative_reference(&fresh.source.plugin, *raw),
                    crate::RelativeReference::Slot { object_id, .. } if object_id != 0
                ) {
                    return Err(invalid(
                        "reference must use an existing master slot and nonzero object ID",
                    ));
                }
            }
            AddValue::Path(path) => check_path(fresh.source.signature, fresh.subrecord, path)?,
        }
        let key = key(fresh);
        let before = self.edits.get(&key).cloned();
        if before.is_none() && self.edits.len() >= MAX_EDITS {
            return Err(invalid(
                "128 fields have unsaved changes, which is the most; save first",
            ));
        }
        if self
            .get_added(fresh)
            .is_some_and(|edit| edit.value == value)
        {
            return Ok(());
        }
        let after = Some(SessionEdit::Add(AddEdit {
            snapshot: fresh.clone(),
            value,
        }));
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        self.set(key.clone(), after.clone());
        self.record(Change::Edit { key, before, after });
        Ok(())
    }

    pub fn discard_added(&mut self, snapshot: &AddSnapshot) -> io::Result<bool> {
        if self.get_added(snapshot).is_none() {
            return Ok(false);
        }
        let key = key(snapshot);
        let before = self.edits.get(&key).cloned();
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        self.set(key.clone(), None);
        self.record(Change::Edit {
            key,
            before,
            after: None,
        });
        Ok(true)
    }
}

pub fn read_add(
    root: &Path,
    source: &DraftSource,
    subrecord: [u8; 4],
    cancelled: &AtomicBool,
) -> io::Result<AddSnapshot> {
    let record = open_record(root, source, cancelled)?;
    add_snapshot(source.clone(), subrecord, &record.details)
}

/// Check the linked record or the path for the field, as one step.
pub fn preview_add(
    root: &Path,
    revision: u64,
    snapshot: &AddSnapshot,
    value: &str,
    cancelled: &AtomicBool,
) -> io::Result<AddProposal> {
    let text = value.trim();
    let fresh = read_add(root, &snapshot.source, snapshot.subrecord, cancelled)?;
    if fresh != *snapshot {
        return Err(invalid("source record changed; review drafts again"));
    }
    let value = if path_field(snapshot.source.signature, snapshot.subrecord).is_some() {
        check_path(snapshot.source.signature, snapshot.subrecord, text)?;
        AddValue::Path(text.to_owned())
    } else {
        let text = text.strip_prefix("0x").unwrap_or(text);
        let raw = u32::from_str_radix(text, 16).map_err(|_| invalid("enter a FormID"))?;
        validate_reference_target(root, &snapshot.source, snapshot.subrecord, raw, cancelled)?;
        AddValue::Record(raw)
    };
    Ok(AddProposal {
        snapshot: fresh,
        value,
        revision,
    })
}

pub fn open_add_draft(
    root: &Path,
    edit: &AddEdit,
    cancelled: &AtomicBool,
) -> io::Result<crate::ReferenceTarget> {
    let fresh = read_add(
        root,
        &edit.snapshot.source,
        edit.snapshot.subrecord,
        cancelled,
    )?;
    if fresh != edit.snapshot {
        return Err(invalid("source record changed; review drafts again"));
    }
    open_record(root, &edit.snapshot.source, cancelled)
}
