//! Which fields of an open record differ from the plugin's file, for content that a
//! restore, a copy or another whole-plugin step put into the session.
use super::values::{Differ, Side};
use super::{Version, mark, record_details};
use crate::{RecordLocation, session};
use sesp_format::{IndexedNode, NodeHeader, RecordDetails};
use std::{collections::BTreeMap, io, path::Path, sync::atomic::AtomicBool};

/// How a record of the session compares with the plugin's file, unsaved edits aside.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnsavedFields {
    /// Subrecords that differ, by row, with what the file has in their place.
    pub rows: BTreeMap<usize, Option<Vec<u8>>>,
    /// Subrecords that only the file has.
    pub removed: Vec<[u8; 4]>,
}

type Rows<'a> = Vec<(usize, &'a [u8])>;

fn by_signature(details: &RecordDetails) -> BTreeMap<[u8; 4], Rows<'_>> {
    let mut found: BTreeMap<_, Rows> = BTreeMap::new();
    for (row, item) in details.subrecords.iter().enumerate() {
        if let Some(bytes) = details.subrecord_bytes(row) {
            found.entry(item.signature).or_default().push((row, bytes));
        }
    }
    found
}

/// Compare one record with the file. `None` when there is nothing to compare: the
/// plugin has no unsaved content, or its file does not have the record.
pub fn unsaved_fields(
    root: &Path,
    name: &str,
    signature: [u8; 4],
    location: &RecordLocation,
    cancel: &AtomicBool,
) -> io::Result<Option<UnsavedFields>> {
    let _timer = crate::logs::timer("compare with file", name);
    let Some(content) = session::content(root, name) else {
        return Ok(None);
    };
    let Some(base) = &content.base else {
        return Ok(None);
    };
    let file = Version::read(name, base, cancel)?;
    let session = Version::read(name, &content.bytes, cancel)?;
    let at = |node: &&IndexedNode| node.offset == location.offset;
    let Some(new) = session.nodes.iter().find(at) else {
        return Ok(None);
    };
    let differ = Differ {
        root,
        now: Side::new(&file, cancel)?,
        then: Side::new(&session, cancel)?,
    };
    let old = if signature == *b"TES4" {
        file.nodes.first()
    } else {
        let key = mark(&session.plugin, location.raw_form_id);
        key.and_then(|(owner, id)| differ.now.node(&(owner, id, 0)))
    };
    let same_type = |node: &&IndexedNode| matches!(node.header, NodeHeader::Record { signature: found, .. } if found == signature);
    let Some(old) = old.filter(same_type) else {
        return Ok(None);
    };
    let before = record_details(file.bytes, old)?;
    let after = record_details(session.bytes, new)?;
    let mut before = by_signature(&before);
    let mut fields = UnsavedFields::default();
    for (field, rows) in by_signature(&after) {
        let mut old = before.remove(&field).unwrap_or_default();
        // What both have is no change, even when an entry before it is gone.
        let mut left = Vec::new();
        for (row, bytes) in rows {
            let same =
                |(_, other): &(usize, &[u8])| !differ.differs(signature, field, other, bytes);
            match old.iter().position(same) {
                Some(at) => {
                    old.remove(at);
                }
                None => left.push(row),
            }
        }
        let mut old = old.into_iter();
        for row in left {
            let place = old.next().map(|(_, bytes)| bytes.to_vec());
            fields.rows.insert(row, place);
        }
        fields.removed.extend(old.map(|_| field));
    }
    let gone = before.into_iter();
    let gone = gone.flat_map(|(field, rows)| rows.into_iter().map(move |_| field));
    fields.removed.extend(gone);
    Ok(Some(fields))
}

#[cfg(test)]
mod tests;
