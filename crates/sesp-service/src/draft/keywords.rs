//! Lists of links held in one subrecord, changed as one draft: armor and weapon keywords
//! (`KWDA`, with its `KSIZ` count) and outfit items (`INAM`, which has no count). The extra
//! parts of a head part and the head parts of an NPC are lists too, stored as one subrecord
//! for each entry (see `EntryList`).
use super::*;

/// Kept at 256 bytes, well within the rewrite layer's limit.
const MAX_ENTRIES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListSnapshot {
    pub source: DraftSource,
    /// The subrecord that counts the entries, where the record has one.
    pub count_index: Option<usize>,
    /// The list's subrecord. For extra parts, the `PNAM` that the entries follow.
    pub list_index: usize,
    /// The entries, four bytes each.
    pub bytes: Vec<u8>,
    /// The stored `PNAM` of a head part, which extra parts are written after. Else empty.
    pub anchor: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListEdit {
    pub snapshot: ListSnapshot,
    pub bytes: Vec<u8>,
}
impl ListEdit {
    /// The replacement `KSIZ` payload matching the drafted list.
    pub fn count_bytes(&self) -> Vec<u8> {
        ((self.bytes.len() / 4) as u32).to_le_bytes().to_vec()
    }
    /// Entries that were not in the original list and therefore need target checks.
    pub fn added(&self) -> Vec<u32> {
        let original = entries(&self.snapshot.bytes);
        entries(&self.bytes)
            .into_iter()
            .filter(|raw| !original.contains(raw))
            .collect()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListChange {
    Add(u32),
    Remove(u32),
    /// Put another record where this one is, keeping its place.
    Replace(u32, u32),
}
impl ListChange {
    /// The record that the change brings into the list.
    pub fn added(self) -> Option<u32> {
        match self {
            Self::Add(raw) | Self::Replace(_, raw) => Some(raw),
            Self::Remove(_) => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListProposal {
    pub snapshot: ListSnapshot,
    pub change: ListChange,
    after_bytes: Vec<u8>,
    revision: u64,
}

/// The record types whose keyword lists can be edited.
pub fn has_keywords(record: [u8; 4]) -> bool {
    matches!(&record, b"ARMO" | b"WEAP")
}

/// A list kept as one subrecord for each entry, which may be empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryList {
    /// The subrecord of each entry.
    pub entry: [u8; 4],
    /// The subrecord that the entries follow, which is there also with no entry.
    pub after: [u8; 4],
    /// The list's name in the record.
    pub title: &'static str,
}

/// The list of this kind that records of a type have.
pub fn entry_list(record: [u8; 4]) -> Option<EntryList> {
    let (entry, after, title) = match &record {
        b"HDPT" => (*b"HNAM", *b"PNAM", "Extra Parts"),
        b"NPC_" => (*b"PNAM", *b"DNAM", "Head Parts"),
        _ => return None,
    };
    Some(EntryList {
        entry,
        after,
        title,
    })
}

/// The subrecord holding the list that can be edited in records of this type.
pub fn list_field(record: [u8; 4]) -> Option<[u8; 4]> {
    match &record {
        b"ARMO" | b"WEAP" => Some(*b"KWDA"),
        b"OTFT" => Some(*b"INAM"),
        _ => entry_list(record).map(|list| list.entry),
    }
}

/// Whether the list is one subrecord for each entry, so that it may also be empty.
pub(crate) fn one_subrecord_each(record: [u8; 4]) -> bool {
    entry_list(record).is_some()
}

/// The entries of a record's list. Only a list of extra parts may be empty.
pub fn entries_of(record: [u8; 4], bytes: &[u8]) -> io::Result<Vec<u32>> {
    if one_subrecord_each(record) && bytes.is_empty() {
        return Ok(Vec::new());
    }
    list_entries(bytes)
}

/// File-relative FormIDs in a validated keyword list.
pub fn list_entries(bytes: &[u8]) -> io::Result<Vec<u32>> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) || bytes.len() > MAX_ENTRIES * 4 {
        return Err(invalid("a list must hold 1 to 64 entries"));
    }
    Ok(entries(bytes))
}
fn entries(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks_exact(4)
        .map(|raw| u32::from_le_bytes(raw.try_into().expect("checked width")))
        .collect()
}

/// Locate the list of a record, and its count where the record has one.
pub fn list_snapshot(source: DraftSource, details: &RecordDetails) -> io::Result<ListSnapshot> {
    let Some(field) = list_field(source.signature) else {
        return Err(invalid(
            "list editing is supported for armor, weapon, outfit, head part and NPC records",
        ));
    };
    let only = |signature: &[u8; 4]| {
        let mut found = details
            .subrecords
            .iter()
            .enumerate()
            .filter(|(_, item)| item.signature == *signature)
            .map(|(index, _)| index);
        match (found.next(), found.next()) {
            (Some(index), None) => Ok(index),
            (None, _) => Err(invalid("record has no list to edit")),
            _ => Err(invalid("record has duplicate list subrecords")),
        }
    };
    if let Some(kind) = entry_list(source.signature) {
        let anchor_index = only(&kind.after)?;
        let anchor = details
            .subrecord_bytes(anchor_index)
            .ok_or_else(|| invalid("subrecord bytes unavailable"))?
            .to_vec();
        let mut bytes = Vec::new();
        let mut entries = 0;
        for at in anchor_index + 1..details.subrecords.len() {
            if details.subrecords[at].signature != field {
                break;
            }
            let value = details
                .subrecord_bytes(at)
                .filter(|value| value.len() == 4)
                .ok_or_else(|| invalid("a part in the list has an unexpected size"))?;
            bytes.extend_from_slice(value);
            entries += 1;
        }
        let all = details
            .subrecords
            .iter()
            .filter(|item| item.signature == field)
            .count();
        if all != entries {
            return Err(invalid("the parts are not listed together"));
        }
        entries_of(source.signature, &bytes)?;
        return Ok(ListSnapshot {
            source,
            count_index: None,
            list_index: anchor_index,
            bytes,
            anchor,
        });
    }
    let count_index = has_keywords(source.signature)
        .then(|| only(b"KSIZ"))
        .transpose()?;
    let list_index = only(&field)?;
    let bytes = details
        .subrecord_bytes(list_index)
        .ok_or_else(|| invalid("subrecord bytes unavailable"))?;
    let count = list_entries(bytes)?.len() as u32;
    if count_index
        .is_some_and(|at| details.subrecord_bytes(at) != Some(count.to_le_bytes().as_slice()))
    {
        return Err(invalid("keyword count does not match keyword entries"));
    }
    Ok(ListSnapshot {
        source,
        count_index,
        list_index,
        bytes: bytes.to_vec(),
        anchor: Vec::new(),
    })
}

pub fn read_list(
    root: &Path,
    source: &DraftSource,
    cancelled: &AtomicBool,
) -> io::Result<ListSnapshot> {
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
    list_snapshot(source.clone(), &details)
}

pub(super) fn key(snapshot: &ListSnapshot) -> Key {
    let mut key = Key::from(&snapshot.source);
    // Extra parts start after PNAM, which has drafts of its own.
    key.subrecord = Some(if one_subrecord_each(snapshot.source.signature) {
        usize::MAX
    } else {
        snapshot.list_index
    });
    key
}

impl DraftWorkspace {
    pub fn get_list(&self, snapshot: &ListSnapshot) -> Option<&ListEdit> {
        match self.edits.get(&key(snapshot)) {
            Some(SessionEdit::List(edit)) => Some(edit),
            _ => None,
        }
    }
    pub fn propose_list(
        &self,
        snapshot: ListSnapshot,
        change: ListChange,
    ) -> io::Result<ListProposal> {
        check_can_change(&snapshot.source.plugin.name)?;
        let existing = self.get_list(&snapshot);
        if self.edits.contains_key(&key(&snapshot)) && existing.is_none() {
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
        let mut list = entries(existing.map_or(&snapshot.bytes, |edit| &edit.bytes));
        let keywords = has_keywords(snapshot.source.signature);
        let usable = |raw| {
            matches!(
                crate::resolve_relative_reference(&snapshot.source.plugin, raw),
                crate::RelativeReference::Slot { object_id, .. } if object_id != 0
            )
        };
        if change.added().is_some_and(|raw| !usable(raw)) {
            return Err(invalid(
                "reference must use an existing master slot and nonzero object ID",
            ));
        }
        if snapshot.source.signature == *b"HDPT"
            && change.added() == Some(snapshot.source.location.raw_form_id)
        {
            return Err(invalid("a head part cannot be its own extra part"));
        }
        if change.added().is_some_and(|raw| list.contains(&raw)) {
            return Err(invalid(if keywords {
                "the armor already has this keyword"
            } else {
                "the list already has this record"
            }));
        }
        let position = |list: &[u32], raw| {
            list.iter().position(|entry| *entry == raw).ok_or_else(|| {
                invalid(if keywords {
                    "the armor does not have this keyword"
                } else {
                    "the list does not have this record"
                })
            })
        };
        match change {
            ListChange::Add(raw) => list.push(raw),
            ListChange::Replace(old, raw) => {
                let at = position(&list, old)?;
                list[at] = raw;
            }
            ListChange::Remove(raw) => {
                let at = position(&list, raw)?;
                list.remove(at);
                if list.is_empty() && !one_subrecord_each(snapshot.source.signature) {
                    return Err(invalid(if keywords {
                        "removing the last keyword is not supported; the list would be empty"
                    } else {
                        "removing the last entry is not supported; the list would be empty"
                    }));
                }
            }
        }
        let after_bytes: Vec<u8> = list.iter().flat_map(|raw| raw.to_le_bytes()).collect();
        entries_of(snapshot.source.signature, &after_bytes)?;
        Ok(ListProposal {
            snapshot,
            change,
            after_bytes,
            revision: self.revision,
        })
    }
    pub fn apply_list(&mut self, proposal: &ListProposal, fresh: &ListSnapshot) -> io::Result<()> {
        if proposal.revision != self.revision {
            return Err(invalid("workspace changed; prepare the proposal again"));
        }
        if &proposal.snapshot != fresh {
            return Err(invalid("source changed; prepare the proposal again"));
        }
        if &self.propose_list(fresh.clone(), proposal.change)? != proposal {
            return Err(invalid("proposal no longer matches the workspace"));
        }
        let key = key(fresh);
        let before = self.edits.get(&key).cloned();
        let after = (proposal.after_bytes != fresh.bytes).then(|| {
            SessionEdit::List(ListEdit {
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
    pub fn discard_list(&mut self, snapshot: &ListSnapshot) -> io::Result<bool> {
        if self.get_list(snapshot).is_none() {
            return Ok(false);
        }
        self.discard_key(key(snapshot))
    }
}

/// Reopen the record that owns a keyword draft.
pub fn open_list_draft(
    root: &Path,
    edit: &ListEdit,
    cancelled: &AtomicBool,
) -> io::Result<crate::ReferenceTarget> {
    let fresh = read_list(root, &edit.snapshot.source, cancelled)?;
    if fresh != edit.snapshot {
        return Err(invalid("list draft source changed"));
    }
    open_record(root, &edit.snapshot.source, cancelled)
}

#[cfg(test)]
mod tests;
