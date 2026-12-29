//! Recipe ingredients. The `CNTO` entries, the `COED` that may follow one and the `COCT`
//! count change together as one draft.
use super::*;

/// Far more than any recipe of the game holds.
const MAX_INGREDIENTS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ingredient {
    pub item: u32,
    pub count: i32,
    /// The owner data that stays with its ingredient, as stored.
    pub extra: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemsSnapshot {
    pub source: DraftSource,
    pub count_index: usize,
    /// The first `CNTO`; the others and their `COED` follow without a gap.
    pub first: usize,
    pub entries: Vec<Ingredient>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemsEdit {
    pub snapshot: ItemsSnapshot,
    pub entries: Vec<Ingredient>,
}

impl ItemsEdit {
    /// The replacement `COCT` payload.
    pub fn count_bytes(&self) -> Vec<u8> {
        (self.entries.len() as u32).to_le_bytes().to_vec()
    }

    /// Records that the original did not use and therefore need target checks.
    pub fn added(&self) -> Vec<u32> {
        self.entries
            .iter()
            .map(|entry| entry.item)
            .filter(|item| !self.snapshot.entries.iter().any(|old| old.item == *item))
            .collect()
    }
}

/// One change to the list. Positions count from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemChange {
    Add(u32),
    Remove(usize),
    Item(usize, u32),
    Count(usize, i32),
}

/// The record types whose ingredients can be edited.
pub fn has_ingredients(record: [u8; 4]) -> bool {
    &record == b"COBJ"
}

/// The subrecords that hold a list, in order.
pub(crate) fn encode_ingredients(entries: &[Ingredient]) -> Vec<([u8; 4], Vec<u8>)> {
    let mut encoded = Vec::with_capacity(entries.len());
    for entry in entries {
        let mut value = entry.item.to_le_bytes().to_vec();
        value.extend_from_slice(&entry.count.to_le_bytes());
        encoded.push((*b"CNTO", value));
        if let Some(extra) = &entry.extra {
            encoded.push((*b"COED", extra.clone()));
        }
    }
    encoded
}

/// Read the single `COCT` and the run of ingredients of a recipe.
pub fn items_snapshot(source: DraftSource, details: &RecordDetails) -> io::Result<ItemsSnapshot> {
    if !has_ingredients(source.signature) {
        return Err(invalid("ingredient editing is supported for recipes"));
    }
    let all = |signature: &[u8; 4]| {
        details
            .subrecords
            .iter()
            .enumerate()
            .filter(|(_, item)| item.signature == *signature)
            .map(|(index, _)| index)
            .collect::<Vec<_>>()
    };
    let [count_index] = all(b"COCT")[..] else {
        return Err(invalid("recipe has no single ingredient count"));
    };
    let Some(&first) = all(b"CNTO").first() else {
        return Err(invalid("recipe has no ingredients to edit"));
    };
    let mut entries: Vec<Ingredient> = Vec::new();
    let mut at = first;
    while let Some(item) = details.subrecords.get(at) {
        let bytes = details
            .subrecord_bytes(at)
            .ok_or_else(|| invalid("subrecord bytes unavailable"))?;
        match &item.signature {
            b"CNTO" => {
                let bytes: [u8; 8] = bytes
                    .try_into()
                    .map_err(|_| invalid("an ingredient has an unexpected size"))?;
                entries.push(Ingredient {
                    item: u32::from_le_bytes(bytes[..4].try_into().expect("checked width")),
                    count: i32::from_le_bytes(bytes[4..].try_into().expect("checked width")),
                    extra: None,
                });
            }
            b"COED" => match entries.last_mut() {
                Some(entry) if entry.extra.is_none() => entry.extra = Some(bytes.to_vec()),
                _ => return Err(invalid("recipe has owner data without an ingredient")),
            },
            _ => break,
        }
        at += 1;
    }
    let listed = encode_ingredients(&entries);
    let cnto = listed.iter().filter(|(kind, _)| kind == b"CNTO").count();
    if cnto != all(b"CNTO").len() {
        return Err(invalid("recipe ingredients are not listed together"));
    }
    if entries.len() > MAX_INGREDIENTS {
        return Err(invalid("recipe has more than 128 ingredients"));
    }
    if details.subrecord_bytes(count_index) != Some((cnto as u32).to_le_bytes().as_slice()) {
        return Err(invalid("ingredient count does not match the ingredients"));
    }
    Ok(ItemsSnapshot {
        source,
        count_index,
        first,
        entries,
    })
}

pub fn read_items(
    root: &Path,
    source: &DraftSource,
    cancelled: &AtomicBool,
) -> io::Result<ItemsSnapshot> {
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
    items_snapshot(source.clone(), &details)
}

pub(super) fn key(snapshot: &ItemsSnapshot) -> Key {
    let mut key = Key::from(&snapshot.source);
    key.subrecord = Some(snapshot.first);
    key
}

fn changed(entries: &mut Vec<Ingredient>, change: ItemChange, source: &Plugin) -> io::Result<()> {
    let linked = |raw| {
        matches!(
            crate::resolve_relative_reference(source, raw),
            crate::RelativeReference::Slot { object_id, .. } if object_id != 0
        )
    };
    let bad_link = || invalid("reference must use an existing master slot and nonzero object ID");
    let missing = || invalid("the recipe does not have this ingredient");
    match change {
        ItemChange::Add(item) => {
            if !linked(item) {
                return Err(bad_link());
            }
            if entries.iter().any(|entry| entry.item == item) {
                return Err(invalid("the recipe already uses this item"));
            }
            if entries.len() >= MAX_INGREDIENTS {
                return Err(invalid("recipe has more than 128 ingredients"));
            }
            entries.push(Ingredient {
                item,
                count: 1,
                extra: None,
            });
        }
        ItemChange::Remove(at) => {
            if at >= entries.len() {
                return Err(missing());
            }
            if entries.len() == 1 {
                return Err(invalid(
                    "removing the last ingredient is not supported; the list would be empty",
                ));
            }
            entries.remove(at);
        }
        ItemChange::Item(at, item) => {
            if !linked(item) {
                return Err(bad_link());
            }
            entries.get_mut(at).ok_or_else(missing)?.item = item;
        }
        ItemChange::Count(at, count) => {
            if count < 1 {
                return Err(invalid("an ingredient count must be 1 or more"));
            }
            entries.get_mut(at).ok_or_else(missing)?.count = count;
        }
    }
    Ok(())
}

impl DraftWorkspace {
    pub fn get_items(&self, snapshot: &ItemsSnapshot) -> Option<&ItemsEdit> {
        match self.edits.get(&key(snapshot)) {
            Some(SessionEdit::Items(edit)) => Some(edit),
            _ => None,
        }
    }

    /// Change the list in the session. `revision` is the one the change was prepared on.
    pub fn change_items(
        &mut self,
        fresh: &ItemsSnapshot,
        change: ItemChange,
        revision: u64,
    ) -> io::Result<()> {
        check_can_change(&fresh.source.plugin.name)?;
        if revision != self.revision {
            return Err(invalid("workspace changed; prepare the proposal again"));
        }
        let key = key(fresh);
        let existing = self.get_items(fresh);
        if self.edits.contains_key(&key) && existing.is_none() {
            return Err(invalid(
                "a different draft already exists for this subrecord",
            ));
        }
        if existing.is_some_and(|edit| edit.snapshot != *fresh) {
            return Err(invalid(
                "source subrecord changed; discard the draft before editing",
            ));
        }
        if existing.is_none() && self.edits.len() >= MAX_EDITS {
            return Err(invalid(
                "128 fields have unsaved changes, which is the most; save first",
            ));
        }
        let before = self.edits.get(&key).cloned();
        let mut entries = existing
            .map_or(&fresh.entries, |edit| &edit.entries)
            .clone();
        let previous = entries.clone();
        changed(&mut entries, change, &fresh.source.plugin)?;
        if entries == previous {
            return Ok(());
        }
        let after = (entries != fresh.entries).then(|| {
            SessionEdit::Items(ItemsEdit {
                snapshot: fresh.clone(),
                entries,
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

    pub fn discard_items(&mut self, snapshot: &ItemsSnapshot) -> io::Result<bool> {
        if self.get_items(snapshot).is_none() {
            return Ok(false);
        }
        self.discard_key(key(snapshot))
    }
}

/// Reopen the record that owns an ingredient draft.
pub fn open_items_draft(
    root: &Path,
    edit: &ItemsEdit,
    cancelled: &AtomicBool,
) -> io::Result<crate::ReferenceTarget> {
    let fresh = read_items(root, &edit.snapshot.source, cancelled)?;
    if fresh != edit.snapshot {
        return Err(invalid("ingredient draft source changed"));
    }
    open_record(root, &edit.snapshot.source, cancelled)
}

#[cfg(test)]
mod tests;
