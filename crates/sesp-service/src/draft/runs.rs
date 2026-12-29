//! Lists kept as a run of subrecords that may be missing: an NPC's factions, spells and
//! inventory, an armor's addons and an armor addon's extra races. A draft holds the whole
//! list.
use super::*;

/// The most entries a list may be given.
const MAX_RUN: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Factions,
    Spells,
    Items,
    /// The armor addons of an armor.
    Armature,
    /// The races, besides its main one, that an armor addon fits.
    Races,
}

impl ListKind {
    /// The subrecord that each entry has.
    pub fn entry(self) -> [u8; 4] {
        match self {
            Self::Factions => *b"SNAM",
            Self::Spells => *b"SPLO",
            Self::Items => *b"CNTO",
            Self::Armature | Self::Races => *b"MODL",
        }
    }
    fn count(self) -> Option<[u8; 4]> {
        match self {
            Self::Factions | Self::Armature | Self::Races => None,
            Self::Spells => Some(*b"SPCT"),
            Self::Items => Some(*b"COCT"),
        }
    }
    /// Every signature that belongs to the list.
    pub fn members(self) -> Vec<[u8; 4]> {
        match self {
            Self::Factions => vec![*b"SNAM"],
            Self::Spells => vec![*b"SPCT", *b"SPLO"],
            Self::Items => vec![*b"COCT", *b"CNTO", *b"COED"],
            Self::Armature | Self::Races => vec![*b"MODL"],
        }
    }
    /// What comes after the list in a record.
    pub fn before(self) -> &'static [[u8; 4]] {
        let last = match self {
            Self::Items => *b"COED",
            _ => self.entry(),
        };
        let record = match self {
            Self::Factions | Self::Spells | Self::Items => *b"NPC_",
            Self::Armature => *b"ARMO",
            Self::Races => *b"ARMA",
        };
        sesp_schema::definitions::fields_after(record, last)
    }
    fn size(self) -> usize {
        match self {
            Self::Spells | Self::Armature | Self::Races => 4,
            Self::Factions | Self::Items => 8,
        }
    }
    /// Its place among the lists of a record.
    pub fn at(self) -> usize {
        self as usize
    }
}

/// The lists of this record type.
pub fn lists_of(record: [u8; 4]) -> &'static [ListKind] {
    match &record {
        b"NPC_" => &[ListKind::Factions, ListKind::Spells, ListKind::Items],
        b"ARMO" => &[ListKind::Armature],
        b"ARMA" => &[ListKind::Races],
        _ => &[],
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunEntry {
    /// The entry's subrecord, which starts with the linked record.
    pub bytes: Vec<u8>,
    /// The owner data that may follow an inventory item.
    pub extra: Option<Vec<u8>>,
}

impl RunEntry {
    pub fn form(&self) -> u32 {
        let mut form = [0; 4];
        for (to, from) in form.iter_mut().zip(&self.bytes) {
            *to = *from;
        }
        u32::from_le_bytes(form)
    }
    /// The rank in a faction, or how many of an item.
    pub fn number(&self, kind: ListKind) -> Option<i32> {
        match kind {
            ListKind::Factions => self.bytes.get(4).map(|rank| i32::from(rank.cast_signed())),
            ListKind::Items => {
                let count = self.bytes.get(4..8)?.try_into().ok()?;
                Some(i32::from_le_bytes(count))
            }
            ListKind::Spells | ListKind::Armature | ListKind::Races => None,
        }
    }
}

/// A list's entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run(pub Vec<RunEntry>);

impl Run {
    /// The subrecords that store the list. An empty one has none, not even a count.
    pub fn encode(&self, kind: ListKind) -> Vec<([u8; 4], Vec<u8>)> {
        let mut result = Vec::new();
        if let Some(count) = kind.count()
            && !self.0.is_empty()
        {
            result.push((count, (self.0.len() as u32).to_le_bytes().to_vec()));
        }
        for entry in &self.0 {
            result.push((kind.entry(), entry.bytes.clone()));
            if let Some(extra) = &entry.extra {
                result.push((*b"COED", extra.clone()));
            }
        }
        result
    }

    fn changed(&self, kind: ListKind, change: RunChange) -> io::Result<Self> {
        let mut entries = self.0.clone();
        let taken = |entries: &[RunEntry], form: u32| entries.iter().any(|one| one.form() == form);
        let missing = || invalid("the entry is no longer in the list");
        match change {
            RunChange::Add(form) => {
                if taken(&entries, form) {
                    return Err(invalid("the record is already in the list"));
                }
                if entries.len() >= MAX_RUN {
                    return Err(invalid("a list can have at most 128 entries"));
                }
                let mut bytes = form.to_le_bytes().to_vec();
                bytes.resize(kind.size(), 0);
                if kind == ListKind::Items {
                    bytes[4] = 1;
                }
                entries.push(RunEntry { bytes, extra: None });
            }
            RunChange::Remove(at) => {
                if at >= entries.len() {
                    return Err(missing());
                }
                entries.remove(at);
            }
            RunChange::Replace(at, form) => {
                let entry = entries.get(at).ok_or_else(missing)?;
                if entry.form() != form && taken(&entries, form) {
                    return Err(invalid("the record is already in the list"));
                }
                entries[at].bytes[..4].copy_from_slice(&form.to_le_bytes());
            }
            RunChange::Number(at, number) => {
                let entry = entries.get_mut(at).ok_or_else(missing)?;
                match kind {
                    ListKind::Factions => {
                        let rank = i8::try_from(number)
                            .map_err(|_| invalid("a rank is from -128 to 127"))?;
                        entry.bytes[4] = rank.cast_unsigned();
                    }
                    ListKind::Items => {
                        if number < 1 {
                            return Err(invalid("a count is at least 1"));
                        }
                        entry.bytes[4..8].copy_from_slice(&number.to_le_bytes());
                    }
                    ListKind::Spells | ListKind::Armature | ListKind::Races => {
                        return Err(invalid("this list has no numbers"));
                    }
                }
            }
        }
        Ok(Self(entries))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunChange {
    Add(u32),
    Remove(usize),
    Replace(usize, u32),
    Number(usize, i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunSnapshot {
    pub source: DraftSource,
    pub kind: ListKind,
    pub entries: Run,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunEdit {
    pub snapshot: RunSnapshot,
    pub entries: Run,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunProposal {
    pub edit: RunEdit,
    pub revision: u64,
}

/// The list as the file has it.
pub fn run_snapshot(
    source: DraftSource,
    kind: ListKind,
    details: &RecordDetails,
) -> io::Result<RunSnapshot> {
    if !lists_of(source.signature).contains(&kind) {
        return Err(invalid("this record has no such list"));
    }
    let odd = || invalid("this list is stored in a way that cannot be changed");
    let mut entries: Vec<RunEntry> = Vec::new();
    for (at, item) in details.subrecords.iter().enumerate() {
        if !kind.members().contains(&item.signature) {
            continue;
        }
        let bytes = details.subrecord_bytes(at).ok_or_else(odd)?.to_vec();
        if item.signature == kind.entry() {
            if bytes.len() != kind.size() {
                return Err(odd());
            }
            entries.push(RunEntry { bytes, extra: None });
        } else if item.signature == *b"COED" {
            let last = entries.last_mut().filter(|last| last.extra.is_none());
            last.ok_or_else(odd)?.extra = Some(bytes);
        }
    }
    let entries = Run(entries);
    // The file must hold exactly what would be written back, in one piece.
    let places: Vec<_> = (0..details.subrecords.len())
        .filter(|at| kind.members().contains(&details.subrecords[*at].signature))
        .collect();
    let together = places.windows(2).all(|two| two[0] + 1 == two[1]);
    let stored = places.iter().map(|at| {
        (
            details.subrecords[*at].signature,
            details.subrecord_bytes(*at).unwrap_or_default().to_vec(),
        )
    });
    if !together || !stored.eq(entries.encode(kind)) {
        return Err(odd());
    }
    Ok(RunSnapshot {
        source,
        kind,
        entries,
    })
}

pub(super) fn key(snapshot: &RunSnapshot) -> Key {
    let mut key = Key::from(&snapshot.source);
    // Below the places that lists and added fields count down from.
    key.subrecord = Some(usize::MAX - 64 - snapshot.kind.at());
    key
}

/// The list that a field's subrecords are the entries of, for an armor and its addon.
/// Each of their entries is one link, which other tools may name by itself.
pub(crate) fn link_run(record: [u8; 4], field: [u8; 4]) -> Option<ListKind> {
    lists_of(record)
        .iter()
        .copied()
        .find(|kind| matches!(kind, ListKind::Armature | ListKind::Races) && kind.entry() == field)
}

/// The list with one entry led to a record that was already checked.
pub(crate) fn replaced(
    revision: u64,
    snapshot: RunSnapshot,
    current: &Run,
    at: usize,
    raw: u32,
) -> io::Result<RunProposal> {
    let entries = current.changed(snapshot.kind, RunChange::Replace(at, raw))?;
    Ok(RunProposal {
        edit: RunEdit { snapshot, entries },
        revision,
    })
}

/// Work out the list after one change, checking the record that it brings in.
pub fn preview_run(
    root: &Path,
    revision: u64,
    snapshot: &RunSnapshot,
    drafted: Option<Run>,
    change: RunChange,
    cancelled: &AtomicBool,
) -> io::Result<RunProposal> {
    let record = open_record(root, &snapshot.source, cancelled)?;
    let fresh = run_snapshot(snapshot.source.clone(), snapshot.kind, &record.details)?;
    if fresh != *snapshot {
        return Err(invalid("source record changed; review drafts again"));
    }
    if let RunChange::Add(raw) | RunChange::Replace(_, raw) = change {
        validate_reference_target(
            root,
            &snapshot.source,
            snapshot.kind.entry(),
            raw,
            cancelled,
        )?;
    }
    let current = drafted.unwrap_or_else(|| fresh.entries.clone());
    let entries = current.changed(snapshot.kind, change)?;
    Ok(RunProposal {
        edit: RunEdit {
            snapshot: fresh,
            entries,
        },
        revision,
    })
}

impl DraftWorkspace {
    pub fn get_run(&self, snapshot: &RunSnapshot) -> Option<&RunEdit> {
        match self.edits.get(&key(snapshot)) {
            Some(SessionEdit::Run(edit)) => Some(edit),
            _ => None,
        }
    }

    /// Take a prepared list. One equal to the file's ends the draft.
    pub fn set_run(&mut self, proposal: RunProposal) -> io::Result<()> {
        let RunProposal { edit, revision } = proposal;
        check_can_change(&edit.snapshot.source.plugin.name)?;
        if revision != self.revision {
            return Err(invalid("workspace changed; prepare the proposal again"));
        }
        let key = key(&edit.snapshot);
        let before = self.edits.get(&key).cloned();
        let after = (edit.entries != edit.snapshot.entries).then_some(SessionEdit::Run(edit));
        if before == after {
            return Ok(());
        }
        if before.is_none() && self.edits.len() >= MAX_EDITS {
            return Err(invalid(
                "128 fields have unsaved changes, which is the most; save first",
            ));
        }
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("workspace revision exhausted"))?;
        self.set(key.clone(), after.clone());
        self.record(Change::Edit { key, before, after });
        Ok(())
    }

    pub fn discard_run(&mut self, snapshot: &RunSnapshot) -> io::Result<bool> {
        if self.get_run(snapshot).is_none() {
            return Ok(false);
        }
        self.discard_key(key(snapshot))
    }
}

pub fn open_run_draft(
    root: &Path,
    edit: &RunEdit,
    cancelled: &AtomicBool,
) -> io::Result<crate::ReferenceTarget> {
    let record = open_record(root, &edit.snapshot.source, cancelled)?;
    let fresh = run_snapshot(
        edit.snapshot.source.clone(),
        edit.snapshot.kind,
        &record.details,
    )?;
    if fresh != edit.snapshot {
        return Err(invalid("source record changed; review drafts again"));
    }
    Ok(record)
}

#[cfg(test)]
mod tests;
