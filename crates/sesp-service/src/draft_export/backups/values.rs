//! What is different inside a record that restoring a backup changes, value by value.
use super::{RecordKey, Version, mark};
use crate::{
    RelativeReference,
    draft::{DraftSource, list_entries, reference_targets},
    draft_export::{check, copy_records::record_details},
    labels::field_name,
    reference_search::reference_labels,
    resolve_relative_reference,
};
use sesp_format::{IndexedNode, NodeHeader, RecordDetails};
use sesp_schema::Value;
use std::{
    collections::{BTreeMap, HashMap},
    io,
    sync::atomic::AtomicBool,
};

/// Values that are listed for one record; all of them are counted.
const MAX_VALUES: usize = 50;
/// The same for all records together.
const MAX_ALL_VALUES: usize = 500;
/// Longer texts are shown from shortly before their first difference.
const LONG_TEXT: usize = 160;

/// One value of a changed record: as it is now, and as restoring makes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoredValue {
    pub field: String,
    pub now: String,
    pub then: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Shown {
    Text(String),
    /// A record by its owner and object ID, so that links are equal when they lead to
    /// the same record, whatever the master order is.
    Link {
        owner: String,
        id: u32,
        raw: u32,
        target: Option<[u8; 4]>,
    },
}

impl Shown {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Link { owner, id, .. },
                Self::Link {
                    owner: other,
                    id: other_id,
                    ..
                },
            ) => id == other_id && owner.eq_ignore_ascii_case(other),
            _ => self == other,
        }
    }
}

/// A value inside a subrecord. Values with the same key are compared.
struct Part {
    key: String,
    label: String,
    value: Shown,
}

struct Parts {
    parts: Vec<Part>,
    /// Entries that are matched by what they are, not by their place.
    list: bool,
    /// Nothing in the bytes is left unexplained.
    complete: bool,
}

pub(super) struct Difference {
    field: String,
    now: Option<Shown>,
    then: Option<Shown>,
}

/// One version of the plugin and where its records are.
pub(super) struct Side<'a> {
    version: &'a Version<'a>,
    records: BTreeMap<RecordKey, &'a IndexedNode>,
    /// EditorIDs of records in masters, by raw FormID.
    names: HashMap<u32, String>,
}

fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|byte| *byte == 0);
    String::from_utf8_lossy(&bytes[..end.unwrap_or(bytes.len())]).into_owned()
}

impl<'a> Side<'a> {
    pub(super) fn new(version: &'a Version<'a>, cancel: &AtomicBool) -> io::Result<Self> {
        Ok(Self {
            version,
            records: version.records(cancel)?,
            names: HashMap::new(),
        })
    }

    pub(super) fn node(&self, key: &RecordKey) -> Option<&'a IndexedNode> {
        self.records.get(key).copied()
    }

    fn link(&self, raw: u32, target: Option<[u8; 4]>) -> Shown {
        match resolve_relative_reference(&self.version.plugin, raw) {
            RelativeReference::Null => Shown::Text("None".into()),
            RelativeReference::Slot { plugin, object_id } => Shown::Link {
                owner: plugin.to_owned(),
                id: object_id,
                raw,
                target,
            },
            _ => Shown::Text(format!(
                "{raw:08X} (names a master the plugin does not have)"
            )),
        }
    }

    fn parts(&self, record: [u8; 4], signature: [u8; 4], bytes: &[u8]) -> Parts {
        let one = |value, complete| Parts {
            parts: vec![Part {
                key: String::new(),
                label: String::new(),
                value,
            }],
            list: false,
            complete,
        };
        match &signature {
            b"FULL" | b"DESC" if self.version.plugin.localized => {
                if let Ok(id) = bytes.try_into().map(u32::from_le_bytes) {
                    return one(Shown::Text(format!("text number {id:08X}")), true);
                }
            }
            b"EDID" | b"FULL" | b"DESC" => return one(Shown::Text(text(bytes)), false),
            b"KSIZ" => {
                if let Ok(count) = bytes.try_into().map(u32::from_le_bytes) {
                    return one(Shown::Text(count.to_string()), true);
                }
            }
            b"KWDA" | b"INAM" if signature == *b"KWDA" || record == *b"OTFT" => {
                if let Ok(keywords) = list_entries(bytes) {
                    let parts = keywords.into_iter().map(|raw| {
                        let value = self.link(raw, (signature == *b"KWDA").then_some(*b"KYWD"));
                        let key = match &value {
                            Shown::Link { owner, id, .. } => {
                                format!("{} {id:06X}", owner.to_lowercase())
                            }
                            Shown::Text(text) => text.clone(),
                        };
                        Part {
                            key,
                            label: String::new(),
                            value,
                        }
                    });
                    return Parts {
                        parts: parts.collect(),
                        list: true,
                        complete: true,
                    };
                }
            }
            _ => {}
        }
        let target = match reference_targets(record, signature) {
            [only] => Some(*only),
            _ => None,
        };
        if crate::is_alternate_texture_layout(record, signature)
            && let Ok(entries) = crate::alternate_textures(bytes)
        {
            let parts = entries.iter().map(|entry| {
                let name = String::from_utf8_lossy(entry.name);
                let label = format!("{name}, 3D index {}", entry.index);
                Part {
                    key: label.clone(),
                    label,
                    value: self.link(entry.texture, target),
                }
            });
            return Parts {
                parts: parts.collect(),
                list: true,
                complete: true,
            };
        }
        let Ok(Some(decoded)) = crate::decode_schema_fields(record, signature, bytes) else {
            return Parts {
                parts: Vec::new(),
                list: false,
                complete: false,
            };
        };
        let several = decoded.fields.len() > 1;
        let parts = decoded.fields.into_iter().map(|field| Part {
            key: field.name.to_owned(),
            label: match several {
                true => field.name.to_owned(),
                false => String::new(),
            },
            value: match field.value {
                Value::FormId(raw) => self.link(raw, target),
                value => Shown::Text(plain(value)),
            },
        });
        Parts {
            parts: parts.collect(),
            list: false,
            complete: !decoded.partial,
        }
    }

    /// Read the names of linked records that are in masters.
    fn learn<'b>(
        &mut self,
        root: &std::path::Path,
        links: impl Iterator<Item = &'b Shown>,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        let mut wanted: BTreeMap<[u8; 4], Vec<u32>> = BTreeMap::new();
        for link in links {
            if let Shown::Link {
                raw,
                target: Some(target),
                ..
            } = link
                && self.own_name(*raw).is_none()
            {
                let raws = wanted.entry(*target).or_default();
                if !raws.contains(raw) {
                    raws.push(*raw);
                }
            }
        }
        for (target, raws) in wanted {
            let source = DraftSource {
                plugin: self.version.plugin.clone(),
                signature: target,
                location: crate::RecordLocation {
                    raw_form_id: 0,
                    offset: 0,
                    flags: 0,
                },
            };
            let found = reference_labels(root, &source, target, &raws, cancel)?;
            let found = found.into_iter();
            self.names
                .extend(found.filter_map(|(raw, name)| Some((raw, name?))));
        }
        Ok(())
    }

    /// The EditorID of a record that this version has itself.
    fn own_name(&self, raw: u32) -> Option<String> {
        let (owner, id) = mark(&self.version.plugin, raw)?;
        let node = self.records.get(&(owner, id, 0))?;
        let id = record_details(self.version.bytes, node).ok()?.editor_id?;
        Some(String::from_utf8_lossy(&id).into_owned())
    }

    fn show(&self, value: Option<&Shown>) -> String {
        match value {
            None => "(none)".into(),
            Some(Shown::Text(text)) if text.is_empty() => "(empty)".into(),
            Some(Shown::Text(text)) => text.clone(),
            Some(Shown::Link { owner, id, raw, .. }) => {
                let name = self.own_name(*raw);
                match name.or_else(|| self.names.get(raw).cloned()) {
                    Some(name) => format!("{name} [{id:06X}]"),
                    None => format!("{owner} {id:06X}"),
                }
            }
        }
    }
}

fn plain(value: Value) -> String {
    match value {
        Value::Signed(value) => value.to_string(),
        Value::Unsigned(value) => value.to_string(),
        Value::Float(value) => value.to_string(),
        Value::Scaled(value) => value.to_string(),
        Value::Hex(value) | Value::FormId(value) => format!("{value:08X}"),
        Value::Text(value) => value,
        Value::Flags { names, unknown, .. } => {
            let mut names: Vec<_> = names.into_iter().map(str::to_owned).collect();
            if unknown != 0 {
                names.push(format!("unknown bits 0x{unknown:X}"));
            }
            match names.is_empty() {
                true => "None".into(),
                false => names.join(", "),
            }
        }
        Value::Enum { raw, name } => {
            name.map_or_else(|| format!("unknown value {raw}"), str::to_owned)
        }
    }
}

/// Bytes that have no readable form, from their first difference on.
fn raw_bytes(bytes: &[u8], other: &[u8]) -> Shown {
    let from = bytes.iter().zip(other).take_while(|(a, b)| a == b).count();
    let shown = bytes[from..].iter().take(16);
    let shown: Vec<_> = shown.map(|byte| format!("{byte:02X}")).collect();
    let more = if bytes.len() - from > 16 { " …" } else { "" };
    Shown::Text(match shown.is_empty() {
        true => format!("{} bytes", bytes.len()),
        false => format!(
            "{} bytes, from byte {}: {}{more}",
            bytes.len(),
            from + 1,
            shown.join(" ")
        ),
    })
}

/// Two long texts can look the same at their start, so begin near the difference.
fn shorten(text: &str, other: &str) -> String {
    let count = text.chars().count();
    if count <= LONG_TEXT {
        return text.to_owned();
    }
    let same = text.chars().zip(other.chars());
    let from = same.take_while(|(a, b)| a == b).count().saturating_sub(20);
    let mut shown: String = text.chars().skip(from).take(LONG_TEXT).collect();
    if from > 0 {
        shown.insert(0, '…');
    }
    if from + LONG_TEXT < count {
        shown.push('…');
    }
    shown
}

fn subrecords(details: &RecordDetails, signature: [u8; 4]) -> Vec<&[u8]> {
    let items = details.subrecords.iter().enumerate();
    items
        .filter(|(_, item)| item.signature == signature)
        .filter_map(|(row, _)| details.subrecord_bytes(row))
        .collect()
}

/// Take out what both lists have, so that one removed entry does not shift the rest.
fn drop_common<'a>(now: &mut Vec<&'a [u8]>, then: &mut Vec<&'a [u8]>) {
    now.retain(|bytes| match then.iter().position(|other| other == bytes) {
        Some(at) => {
            then.remove(at);
            false
        }
        None => true,
    });
}

/// Compares the records of two versions of a plugin.
pub(super) struct Differ<'a> {
    pub(super) root: &'a std::path::Path,
    pub(super) now: Side<'a>,
    pub(super) then: Side<'a>,
}

impl Differ<'_> {
    /// What restoring changes in a record that both versions have.
    pub(super) fn values(
        &self,
        key: &RecordKey,
        cancel: &AtomicBool,
    ) -> io::Result<Vec<Difference>> {
        check(cancel)?;
        let (Some(old), Some(new)) = (self.now.records.get(key), self.then.records.get(key)) else {
            return Ok(Vec::new());
        };
        let mut found = self.header(old, new);
        let read = (
            record_details(self.now.version.bytes, old),
            record_details(self.then.version.bytes, new),
        );
        let (Ok(before), Ok(after)) = read else {
            let unreadable = Shown::Text("cannot be read".into());
            found.push(Difference {
                field: "Contents".into(),
                now: Some(unreadable.clone()),
                then: Some(unreadable),
            });
            return Ok(found);
        };
        let NodeHeader::Record {
            signature: record, ..
        } = new.header
        else {
            return Ok(Vec::new());
        };
        let mut signatures: Vec<[u8; 4]> = Vec::new();
        for item in before.subrecords.iter().chain(&after.subrecords) {
            if !signatures.contains(&item.signature) {
                signatures.push(item.signature);
            }
        }
        // The count says nothing that the changed list does not.
        let of = |signature| {
            (
                subrecords(&before, signature),
                subrecords(&after, signature),
            )
        };
        let (old_list, new_list) = of(*b"KWDA");
        if old_list != new_list {
            signatures.retain(|signature| signature != b"KSIZ");
        }
        for signature in signatures {
            check(cancel)?;
            let (mut now, mut then) = of(signature);
            self.field(record, signature, &mut now, &mut then, &mut found);
        }
        Ok(found)
    }

    /// Whether a subrecord says something else in the other version.
    pub(super) fn differs(
        &self,
        record: [u8; 4],
        signature: [u8; 4],
        now: &[u8],
        then: &[u8],
    ) -> bool {
        let mut found = Vec::new();
        let (mut now, mut then) = (vec![now], vec![then]);
        self.field(record, signature, &mut now, &mut then, &mut found);
        !found.is_empty()
    }

    fn same_masters(&self) -> bool {
        self.now.version.plugin.masters == self.then.version.plugin.masters
    }

    fn header(&self, old: &IndexedNode, new: &IndexedNode) -> Vec<Difference> {
        let flags = |node: &IndexedNode| match node.header {
            NodeHeader::Record { flags, .. } => flags,
            NodeHeader::Group { .. } => 0,
        };
        let (old, new) = (flags(old), flags(new));
        let shown = |flags| Some(Shown::Text(format!("0x{flags:X}")));
        let change = (old != new).then(|| Difference {
            field: "Record flags".into(),
            now: shown(old),
            then: shown(new),
        });
        change.into_iter().collect()
    }

    /// All subrecords with one signature.
    fn field<'b>(
        &self,
        record: [u8; 4],
        signature: [u8; 4],
        now: &mut Vec<&'b [u8]>,
        then: &mut Vec<&'b [u8]>,
        found: &mut Vec<Difference>,
    ) {
        let name = field_name(record, signature);
        let same_masters = self.same_masters();
        let reordered = |found: &mut Vec<Difference>| {
            found.push(Difference {
                field: name.clone(),
                now: Some(Shown::Text("(same entries)".into())),
                then: Some(Shown::Text("(in another order)".into())),
            });
        };
        // With other masters, the same bytes can lead to another record.
        if same_masters {
            if now == then {
                return;
            }
            drop_common(now, then);
            if now.is_empty() && then.is_empty() {
                return reordered(found);
            }
        }
        for at in 0..now.len().max(then.len()) {
            let (old, new) = (now.get(at).copied(), then.get(at).copied());
            let read = |side: &Side, bytes: Option<&[u8]>| {
                bytes.map(|bytes| side.parts(record, signature, bytes))
            };
            let (before, after) = (read(&self.now, old), read(&self.then, new));
            let list = [&before, &after].into_iter().flatten().any(|it| it.list);
            let complete = [&before, &after]
                .into_iter()
                .flatten()
                .all(|it| it.complete);
            let count = found.len();
            compare(&name, before, after, found);
            // Something differs that has no readable form.
            if found.len() == count && old != new && !(complete && !same_masters) {
                if list {
                    reordered(found);
                    continue;
                }
                found.push(Difference {
                    field: name.clone(),
                    now: old.map(|bytes| raw_bytes(bytes, new.unwrap_or_default())),
                    then: new.map(|bytes| raw_bytes(bytes, old.unwrap_or_default())),
                });
            }
        }
    }

    /// The differences of each record in words, and how many more it has. Masters are
    /// read once for all records.
    pub(super) fn in_words(
        &mut self,
        mut records: Vec<Vec<Difference>>,
        cancel: &AtomicBool,
    ) -> io::Result<Vec<(Vec<RestoredValue>, usize)>> {
        let mut left = MAX_ALL_VALUES;
        let more: Vec<_> = records
            .iter_mut()
            .map(|found| {
                let count = found.len();
                found.truncate(MAX_VALUES.min(left));
                left -= found.len();
                count - found.len()
            })
            .collect();
        let now = records.iter().flatten().filter_map(|it| it.now.as_ref());
        self.now.learn(self.root, now, cancel)?;
        let then = records.iter().flatten().filter_map(|it| it.then.as_ref());
        self.then.learn(self.root, then, cancel)?;
        let words = |it: Difference| {
            let now = self.now.show(it.now.as_ref());
            let then = self.then.show(it.then.as_ref());
            RestoredValue {
                field: it.field,
                now: shorten(&now, &then),
                then: shorten(&then, &now),
            }
        };
        let records = records.into_iter();
        let records = records.map(|found| found.into_iter().map(words).collect());
        Ok(records.zip(more).collect())
    }
}

fn compare(name: &str, before: Option<Parts>, after: Option<Parts>, found: &mut Vec<Difference>) {
    let mut after = after.map_or_else(Vec::new, |it| it.parts);
    let field = |label: &str| match label.is_empty() || label.eq_ignore_ascii_case(name) {
        true => name.to_owned(),
        false => format!("{name} · {label}"),
    };
    for part in before.map_or_else(Vec::new, |it| it.parts) {
        let same = after.iter().position(|other| other.key == part.key);
        let other = same.map(|at| after.remove(at).value);
        if other.as_ref().is_none_or(|other| !part.value.same(other)) {
            found.push(Difference {
                field: field(&part.label),
                now: Some(part.value),
                then: other,
            });
        }
    }
    found.extend(after.into_iter().map(|part| Difference {
        field: field(&part.label),
        now: None,
        then: Some(part.value),
    }));
}

#[cfg(test)]
pub(super) mod tests;
