//! Bounded, in-memory rewriting of approved subrecord changes for a new plugin copy.
//! No filesystem writes are performed by this module.
use crate::{NodeHeader, RECORD_HEADER_SIZE, index_plugin_cancellable, read_record_details};
use flate2::{Compression, write::ZlibEncoder};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Cursor, Write},
};
const MAX_FILE: usize = 256 * 1024 * 1024;
const MAX_RECORD: usize = 16 * 1024 * 1024;
const MAX_EDITS: usize = 128;
/// Most subrecords in one side of a block.
const MAX_BLOCK: usize = 512;
/// Largest changed or inserted subrecord, and largest insertion anchor.
pub const MAX_SUBRECORD_CHANGE: usize = 4096;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorIdChange {
    pub offset: u64,
    pub signature: [u8; 4],
    pub form_id: u32,
    pub flags: u32,
    pub expected: String,
    pub replacement: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubrecordChange {
    pub index: usize,
    pub signature: [u8; 4],
    pub expected: Vec<u8>,
    pub replacement: Vec<u8>,
}
/// Insert a new subrecord immediately after an unchanged original subrecord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubrecordInsertion {
    pub after_index: usize,
    pub anchor_signature: [u8; 4],
    pub anchor_expected: Vec<u8>,
    pub signature: [u8; 4],
    pub value: Vec<u8>,
}
/// Add a subrecord that the record lacks, before the first of those that follow it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubrecordAddition {
    pub signature: [u8; 4],
    pub value: Vec<u8>,
    /// The signatures that come later; with none of them there, it goes at the end.
    pub before: Vec<[u8; 4]>,
}
/// Replace a list that is a run of subrecords, found by its signatures. It may be empty
/// before or after, which a `SubrecordBlock` cannot be, and a record may hold several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubrecordRun {
    /// Every signature that belongs to the list, its count included.
    pub members: Vec<[u8; 4]>,
    pub expected: Vec<([u8; 4], Vec<u8>)>,
    pub replacement: Vec<([u8; 4], Vec<u8>)>,
    /// Where a list that was empty goes: before the first of these, else at the end.
    pub before: Vec<[u8; 4]>,
}
impl SubrecordRun {
    fn valid(&self) -> bool {
        let fits = |list: &[([u8; 4], Vec<u8>)]| {
            list.len() <= MAX_BLOCK
                && list.iter().all(|(signature, value)| {
                    value.len() <= MAX_SUBRECORD_CHANGE && self.members.contains(signature)
                })
        };
        !self.members.is_empty()
            && !self
                .members
                .iter()
                .any(|signature| matches!(signature, b"EDID" | b"MAST" | b"HEDR" | b"XXXX"))
            && fits(&self.expected)
            && fits(&self.replacement)
            && self.expected != self.replacement
    }
}
/// Replace a run of subrecords by another run, which may hold more or fewer of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubrecordBlock {
    pub first: usize,
    pub expected: Vec<([u8; 4], Vec<u8>)>,
    pub replacement: Vec<([u8; 4], Vec<u8>)>,
}
impl SubrecordBlock {
    fn covers(&self, index: usize) -> bool {
        index >= self.first && index - self.first < self.expected.len()
    }
    /// A block must replace something with something else that fits the limits.
    fn valid(&self) -> bool {
        let fits = |list: &[([u8; 4], Vec<u8>)]| {
            !list.is_empty()
                && list.len() <= MAX_BLOCK
                && list.iter().all(|(signature, value)| {
                    value.len() <= MAX_SUBRECORD_CHANGE
                        && !matches!(signature, b"EDID" | b"MAST" | b"HEDR" | b"XXXX")
                })
        };
        fits(&self.expected) && fits(&self.replacement) && self.expected != self.replacement
    }
}
/// Where an original subrecord ends up after the insertions and blocks before it.
fn moved(index: usize, insertions: &[SubrecordInsertion], blocks: &[SubrecordBlock]) -> usize {
    let mut at = index
        + insertions
            .iter()
            .filter(|insertion| insertion.after_index < index)
            .count();
    for block in blocks.iter().filter(|block| block.first < index) {
        at = at + block.replacement.len() - block.expected.len();
    }
    at
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordChange {
    pub offset: u64,
    pub signature: [u8; 4],
    pub form_id: u32,
    pub flags: u32,
    pub editor_id: Option<(String, String)>,
    pub subrecords: Vec<SubrecordChange>,
    pub insertions: Vec<SubrecordInsertion>,
    pub blocks: Vec<SubrecordBlock>,
    pub additions: Vec<SubrecordAddition>,
    pub runs: Vec<SubrecordRun>,
}
fn bad(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "rewrite cancelled")
}
fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}
fn patch_group(out: &mut [u8], start: usize) -> io::Result<()> {
    let size = u32::try_from(
        out.len()
            .checked_sub(start)
            .ok_or_else(|| bad("invalid group offset"))?,
    )
    .map_err(|_| bad("group size overflow"))?;
    out[start + 4..start + 8].copy_from_slice(&size.to_le_bytes());
    Ok(())
}

/// Bounds-check a record or group header before reading its bytes.
fn node_bytes(input: &[u8], offset: u64, payload_size: usize) -> io::Result<&[u8]> {
    let offset = usize::try_from(offset).map_err(|_| bad("offset overflow"))?;
    let end = offset
        .checked_add(RECORD_HEADER_SIZE)
        .and_then(|n| n.checked_add(payload_size))
        .ok_or_else(|| bad("node size overflow"))?;
    input
        .get(offset..end)
        .ok_or_else(|| bad("node unavailable"))
}

/// Rebuild a plugin in memory, changing only specified EditorIDs and enclosing sizes.
/// Unmodified records and unknown bytes are copied verbatim. Structural validation is
/// not full semantic validation, and caller must revalidate sources and destinations.
pub fn rewrite_editor_ids(
    input: &[u8],
    changes: &[EditorIdChange],
    is_cancelled: impl FnMut() -> bool,
) -> io::Result<Vec<u8>> {
    let records: Vec<_> = changes
        .iter()
        .map(|change| RecordChange {
            blocks: vec![],
            additions: vec![],
            runs: vec![],
            insertions: vec![],
            offset: change.offset,
            signature: change.signature,
            form_id: change.form_id,
            flags: change.flags,
            editor_id: Some((change.expected.clone(), change.replacement.clone())),
            subrecords: vec![],
        })
        .collect();
    rewrite_records(input, &records, is_cancelled)
}

/// Rewrite validated EditorID and bounded subrecord changes, preserving all other bytes.
pub fn rewrite_records(
    input: &[u8],
    changes: &[RecordChange],
    mut is_cancelled: impl FnMut() -> bool,
) -> io::Result<Vec<u8>> {
    if is_cancelled() {
        return Err(cancelled());
    }
    if input.len() > MAX_FILE {
        return Err(bad("plugin exceeds 256 MiB rewrite limit"));
    }
    if changes.is_empty() || changes.len() > MAX_EDITS {
        return Err(bad("expected 1–128 draft changes"));
    }
    let mut by_offset = HashMap::new();
    for change in changes {
        if change
            .subrecords
            .len()
            .checked_add(change.insertions.len())
            .is_none_or(|total| total > MAX_EDITS)
        {
            return Err(bad("too many subrecord changes"));
        }
        if let Some((expected, replacement)) = &change.editor_id
            && (!valid_id(expected) || !valid_id(replacement) || expected == replacement)
        {
            return Err(bad("invalid or unchanged EditorID"));
        }
        if change.editor_id.is_none()
            && change.subrecords.is_empty()
            && change.insertions.is_empty()
            && change.blocks.is_empty()
            && change.additions.is_empty()
            && change.runs.is_empty()
        {
            return Err(bad("record change is empty"));
        }
        let mut indices = HashSet::new();
        for sub in &change.subrecords {
            if !indices.insert(sub.index)
                || sub.expected.len() > MAX_SUBRECORD_CHANGE
                || sub.replacement.len() > MAX_SUBRECORD_CHANGE
                || sub.expected == sub.replacement
                || matches!(&sub.signature, b"EDID" | b"MAST" | b"HEDR")
            {
                return Err(bad("invalid or overlapping subrecord change"));
            }
        }
        let mut anchors = HashSet::new();
        let mut signatures = HashSet::new();
        for insertion in &change.insertions {
            if !anchors.insert(insertion.after_index)
                || !signatures.insert(insertion.signature)
                || insertion.anchor_expected.len() > MAX_SUBRECORD_CHANGE
                || insertion.value.len() > MAX_SUBRECORD_CHANGE
                || matches!(&insertion.signature, b"EDID" | b"MAST" | b"HEDR" | b"XXXX")
            {
                return Err(bad("invalid or overlapping subrecord insertion"));
            }
        }
        for addition in &change.additions {
            if !signatures.insert(addition.signature)
                || addition.value.len() > MAX_SUBRECORD_CHANGE
                || matches!(&addition.signature, b"EDID" | b"MAST" | b"HEDR" | b"XXXX")
            {
                return Err(bad("invalid or overlapping subrecord addition"));
            }
        }
        let mut members = HashSet::new();
        for run in &change.runs {
            if !run.valid()
                || run.members.iter().any(|member| !members.insert(*member))
                || change
                    .subrecords
                    .iter()
                    .any(|sub| run.members.contains(&sub.signature))
            {
                return Err(bad("invalid or overlapping subrecord list"));
            }
        }
        if change.blocks.len() > 1
            || change.blocks.iter().any(|block| {
                !block.valid()
                    || change.subrecords.iter().any(|sub| block.covers(sub.index))
                    || change
                        .insertions
                        .iter()
                        .any(|insertion| block.covers(insertion.after_index))
            })
        {
            return Err(bad("invalid or overlapping subrecord block"));
        }
        if by_offset.insert(change.offset, change).is_some() {
            return Err(bad("duplicate record offset"));
        }
    }
    let index = index_plugin_cancellable(Cursor::new(input), 1_000_000, &mut is_cancelled)?;
    let mut out = Vec::with_capacity(input.len());
    let mut groups = Vec::new();
    let mut changed = HashSet::new();
    let mut verify = Vec::new();
    for node in index {
        if is_cancelled() {
            return Err(cancelled());
        }
        while groups.len() > node.depth {
            let start = groups.pop().expect("nonempty");
            patch_group(&mut out, start)?;
        }
        if groups.len() != node.depth {
            return Err(bad("invalid group nesting"));
        }
        match node.header {
            NodeHeader::Group { .. } => {
                let header = node_bytes(input, node.offset, 0)?;
                groups.push(out.len());
                out.extend_from_slice(header);
            }
            header @ NodeHeader::Record { .. } => {
                let NodeHeader::Record {
                    signature,
                    payload_size,
                    flags,
                    form_id,
                } = header
                else {
                    unreachable!()
                };
                let stored = node_bytes(input, node.offset, payload_size as usize)?;
                if let Some(change) = by_offset.get(&node.offset) {
                    if (signature, form_id, flags)
                        != (change.signature, change.form_id, change.flags)
                    {
                        return Err(bad("draft record changed"));
                    }
                    let details = read_record_details(&stored[RECORD_HEADER_SIZE..], &header)?;
                    if let Some((expected, _)) = &change.editor_id
                        && details.editor_id.as_deref() != Some(expected.as_bytes())
                    {
                        return Err(bad("draft EditorID changed"));
                    }
                    for sub in &change.subrecords {
                        let item = details
                            .subrecords
                            .get(sub.index)
                            .ok_or_else(|| bad("draft subrecord changed"))?;
                        if item.signature != sub.signature
                            || details.subrecord_bytes(sub.index) != Some(sub.expected.as_slice())
                        {
                            return Err(bad("draft subrecord changed"));
                        }
                    }
                    for insertion in &change.insertions {
                        let anchor = details
                            .subrecords
                            .get(insertion.after_index)
                            .ok_or_else(|| bad("insertion anchor changed"))?;
                        if anchor.signature != insertion.anchor_signature
                            || details.subrecord_bytes(insertion.after_index)
                                != Some(insertion.anchor_expected.as_slice())
                            || details
                                .subrecords
                                .iter()
                                .any(|item| item.signature == insertion.signature)
                        {
                            return Err(bad("insertion anchor changed or target already exists"));
                        }
                    }
                    for block in &change.blocks {
                        let same = block.expected.iter().enumerate().all(|(at, expected)| {
                            let index = block.first.saturating_add(at);
                            details
                                .subrecords
                                .get(index)
                                .is_some_and(|item| item.signature == expected.0)
                                && details.subrecord_bytes(index) == Some(expected.1.as_slice())
                        });
                        if !same {
                            return Err(bad("draft subrecord block changed"));
                        }
                    }
                    if change.additions.iter().any(|addition| {
                        details
                            .subrecords
                            .iter()
                            .any(|item| item.signature == addition.signature)
                    }) {
                        return Err(bad("the record already has the field to add"));
                    }
                    for run in &change.runs {
                        let found = details
                            .subrecords
                            .iter()
                            .enumerate()
                            .filter(|(_, item)| run.members.contains(&item.signature))
                            .map(|(at, item)| (item.signature, details.subrecord_bytes(at)));
                        let expected = run
                            .expected
                            .iter()
                            .map(|(signature, value)| (*signature, Some(value.as_slice())));
                        if !found.eq(expected) {
                            return Err(bad("draft subrecord list changed"));
                        }
                    }
                    let mut payload = details.payload;
                    apply_subrecord_changes(
                        &mut payload,
                        &details.subrecords,
                        &change.subrecords,
                        &change.insertions,
                        &change.blocks,
                        &mut is_cancelled,
                    )?;
                    if let Some((_, replacement)) = &change.editor_id {
                        replace_editor_id(&mut payload, replacement)?;
                    }
                    for run in &change.runs {
                        replace_run(&mut payload, run)?;
                    }
                    for addition in &change.additions {
                        add_subrecord(&mut payload, addition)?;
                    }
                    if payload.len() > MAX_RECORD {
                        return Err(bad("edited record exceeds size limit"));
                    }
                    let encoded = if flags & 0x0004_0000 != 0 {
                        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
                        encoder.write_all(&payload)?;
                        let compressed = encoder.finish()?;
                        let mut bytes = Vec::with_capacity(compressed.len() + 4);
                        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
                        bytes.extend_from_slice(&compressed);
                        bytes
                    } else {
                        payload
                    };
                    if encoded.len() > MAX_RECORD {
                        return Err(bad("encoded record exceeds size limit"));
                    }
                    let new_offset = out.len();
                    out.extend_from_slice(&stored[..RECORD_HEADER_SIZE]);
                    out[new_offset + 4..new_offset + 8]
                        .copy_from_slice(&(encoded.len() as u32).to_le_bytes());
                    out.extend_from_slice(&encoded);
                    verify.push((
                        new_offset,
                        change.editor_id.as_ref().map(|(_, value)| value.clone()),
                        change.subrecords.clone(),
                        change.insertions.clone(),
                        change.blocks.clone(),
                        change.additions.clone(),
                        change.runs.clone(),
                    ));
                    changed.insert(node.offset);
                } else {
                    out.extend_from_slice(stored);
                }
            }
        }
        if out.len() > MAX_FILE {
            return Err(bad("rewritten plugin exceeds 256 MiB limit"));
        }
    }
    while let Some(start) = groups.pop() {
        patch_group(&mut out, start)?;
    }
    if changed.len() != changes.len() {
        return Err(bad("draft record no longer exists"));
    }
    if is_cancelled() {
        return Err(cancelled());
    }
    index_plugin_cancellable(Cursor::new(&out), 1_000_000, &mut is_cancelled)?;
    for (offset, editor_id, subrecords, insertions, blocks, additions, runs) in verify {
        if is_cancelled() {
            return Err(cancelled());
        }
        let header = crate::read_node_header(&out[offset..])?;
        let mut details = read_record_details(&out[offset + RECORD_HEADER_SIZE..], &header)?;
        // Take the added fields out again, so that the other changes are where expected.
        for addition in additions {
            let at = details
                .subrecords
                .iter()
                .position(|item| item.signature == addition.signature)
                .filter(|at| details.subrecord_bytes(*at) == Some(addition.value.as_slice()))
                .ok_or_else(|| bad("added subrecord failed validation"))?;
            details.subrecords.remove(at);
        }
        // Lists are checked whole, and taken out before the places of the rest are.
        // Other places were counted with the old entries, so those come back as gaps.
        for run in runs {
            let found: Vec<_> = (0..details.subrecords.len())
                .filter(|at| run.members.contains(&details.subrecords[*at].signature))
                .collect();
            let same = found.len() == run.replacement.len()
                && found.iter().zip(&run.replacement).all(|(at, wanted)| {
                    details.subrecords[*at].signature == wanted.0
                        && details.subrecord_bytes(*at) == Some(wanted.1.as_slice())
                });
            if !same {
                return Err(bad("rewritten subrecord list failed validation"));
            }
            if let Some(&first) = found.first() {
                let kept = details.subrecords[first].clone();
                details.subrecords.drain(first..first + found.len());
                for _ in 0..run.expected.len() {
                    details.subrecords.insert(first, kept.clone());
                }
            }
        }
        if let Some(expected) = editor_id
            && details.editor_id.as_deref() != Some(expected.as_bytes())
        {
            return Err(bad("rewritten EditorID failed validation"));
        }
        for sub in subrecords {
            let actual_index = moved(sub.index, &insertions, &blocks);
            if details
                .subrecords
                .get(actual_index)
                .is_none_or(|item| item.signature != sub.signature)
                || details.subrecord_bytes(actual_index) != Some(sub.replacement.as_slice())
            {
                return Err(bad("rewritten subrecord failed validation"));
            }
        }
        for insertion in &insertions {
            // One past the anchor, which itself may have moved.
            let actual_index = moved(insertion.after_index, &insertions, &blocks) + 1;
            if details
                .subrecords
                .get(actual_index)
                .is_none_or(|item| item.signature != insertion.signature)
                || details.subrecord_bytes(actual_index) != Some(insertion.value.as_slice())
            {
                return Err(bad("inserted subrecord failed validation"));
            }
        }
        for block in &blocks {
            let start = moved(block.first, &insertions, &blocks);
            let same = block.replacement.iter().enumerate().all(|(at, expected)| {
                details
                    .subrecords
                    .get(start + at)
                    .is_some_and(|item| item.signature == expected.0)
                    && details.subrecord_bytes(start + at) == Some(expected.1.as_slice())
            });
            if !same {
                return Err(bad("rewritten subrecord block failed validation"));
            }
        }
    }
    Ok(out)
}

/// Apply later subrecords first so original offsets remain valid, including XXXX sizes.
fn apply_subrecord_changes(
    payload: &mut Vec<u8>,
    items: &[crate::SubrecordInfo],
    changes: &[SubrecordChange],
    insertions: &[SubrecordInsertion],
    blocks: &[SubrecordBlock],
    is_cancelled: &mut dyn FnMut() -> bool,
) -> io::Result<()> {
    let mut indices: Vec<_> = changes
        .iter()
        .map(|change| change.index)
        .chain(insertions.iter().map(|insertion| insertion.after_index))
        .chain(blocks.iter().map(|block| block.first))
        .collect();
    indices.sort_unstable();
    indices.dedup();
    for index in indices.into_iter().rev() {
        if is_cancelled() {
            return Err(cancelled());
        }
        if let Some(block) = blocks.iter().find(|block| block.first == index) {
            replace_block(payload, items, block)?;
            continue;
        }
        if let Some(insertion) = insertions
            .iter()
            .find(|insertion| insertion.after_index == index)
        {
            let item = items
                .get(index)
                .ok_or_else(|| bad("insertion anchor unavailable"))?;
            let end = item
                .payload_offset
                .checked_add(item.size)
                .filter(|end| *end <= payload.len())
                .ok_or_else(|| bad("insertion anchor unavailable"))?;
            let mut encoded = insertion.signature.to_vec();
            encoded.extend_from_slice(&(insertion.value.len() as u16).to_le_bytes());
            encoded.extend_from_slice(&insertion.value);
            payload.splice(end..end, encoded);
        }
        let Some(change) = changes.iter().find(|change| change.index == index) else {
            continue;
        };
        let item = items
            .get(change.index)
            .ok_or_else(|| bad("draft subrecord changed"))?;
        let header = item
            .payload_offset
            .checked_sub(6)
            .ok_or_else(|| bad("invalid subrecord offset"))?;
        let previous_end = if change.index == 0 {
            0
        } else {
            let previous = &items[change.index - 1];
            previous
                .payload_offset
                .checked_add(previous.size)
                .ok_or_else(|| bad("invalid subrecord offset"))?
        };
        if header == previous_end {
            payload
                .get_mut(header + 4..header + 6)
                .ok_or_else(|| bad("invalid subrecord header"))?
                .copy_from_slice(&(change.replacement.len() as u16).to_le_bytes());
        } else if header
            == previous_end
                .checked_add(10)
                .ok_or_else(|| bad("invalid extended size"))?
            && payload.get(previous_end..previous_end + 6) == Some(&b"XXXX\x04\x00"[..])
        {
            payload
                .get_mut(previous_end + 6..previous_end + 10)
                .ok_or_else(|| bad("invalid extended size"))?
                .copy_from_slice(&(change.replacement.len() as u32).to_le_bytes());
        } else {
            return Err(bad("invalid subrecord size marker"));
        }
        let end = item
            .payload_offset
            .checked_add(item.size)
            .ok_or_else(|| bad("invalid subrecord offset"))?;
        if end > payload.len() {
            return Err(bad("invalid subrecord bounds"));
        }
        payload.splice(item.payload_offset..end, change.replacement.iter().copied());
    }
    Ok(())
}

fn add_subrecord(payload: &mut Vec<u8>, addition: &SubrecordAddition) -> io::Result<()> {
    let short = || bad("invalid subrecord header");
    let (mut at, mut extended) = (0, None);
    while at < payload.len() {
        let header = payload.get(at..at + 6).ok_or_else(short)?;
        let signature: [u8; 4] = header[..4].try_into().map_err(|_| short())?;
        let size = usize::from(u16::from_le_bytes([header[4], header[5]]));
        if &signature == b"XXXX" {
            let large = payload.get(at + 6..at + 10).ok_or_else(short)?;
            let large = u32::from_le_bytes(large.try_into().map_err(|_| short())?);
            extended = Some((at, large as usize));
            at += 6 + size;
            continue;
        }
        let (start, size) = extended
            .take()
            .map_or((at, size), |(start, large)| (start, large));
        if addition.before.contains(&signature) {
            at = start;
            break;
        }
        at = at
            .checked_add(6 + size)
            .filter(|end| *end <= payload.len())
            .ok_or_else(short)?;
    }
    let mut encoded = addition.signature.to_vec();
    encoded.extend_from_slice(&(addition.value.len() as u16).to_le_bytes());
    encoded.extend_from_slice(&addition.value);
    payload.splice(at..at, encoded);
    Ok(())
}

/// Where each subrecord starts, its large-size marker included, and where it ends.
fn spans(payload: &[u8]) -> io::Result<Vec<([u8; 4], usize, usize)>> {
    let short = || bad("invalid subrecord header");
    let (mut at, mut extended) = (0, None);
    let mut found = Vec::new();
    while at < payload.len() {
        let header = payload.get(at..at + 6).ok_or_else(short)?;
        let signature: [u8; 4] = header[..4].try_into().map_err(|_| short())?;
        let size = usize::from(u16::from_le_bytes([header[4], header[5]]));
        if &signature == b"XXXX" {
            let large = payload.get(at + 6..at + 10).ok_or_else(short)?;
            let large = u32::from_le_bytes(large.try_into().map_err(|_| short())?);
            extended = Some((at, large as usize));
            at += 6 + size;
            continue;
        }
        let (start, size) = extended
            .take()
            .map_or((at, size), |(start, large)| (start, large));
        let end = at
            .checked_add(6 + size)
            .filter(|end| *end <= payload.len())
            .ok_or_else(short)?;
        found.push((signature, start, end));
        at = end;
    }
    Ok(found)
}

fn replace_run(payload: &mut Vec<u8>, run: &SubrecordRun) -> io::Result<()> {
    let spans = spans(payload)?;
    let own: Vec<_> = spans
        .iter()
        .enumerate()
        .filter(|(_, span)| run.members.contains(&span.0))
        .collect();
    let range = match (own.first(), own.last()) {
        (Some(first), Some(last)) => {
            if last.0 - first.0 + 1 != own.len() {
                return Err(bad("the list's entries are not together"));
            }
            first.1.1..last.1.2
        }
        _ => {
            let at = spans
                .iter()
                .find(|span| run.before.contains(&span.0))
                .map_or(payload.len(), |span| span.1);
            at..at
        }
    };
    let mut encoded = Vec::new();
    for (signature, value) in &run.replacement {
        encoded.extend_from_slice(signature);
        encoded.extend_from_slice(&(value.len() as u16).to_le_bytes());
        encoded.extend_from_slice(value);
    }
    payload.splice(range, encoded);
    Ok(())
}

/// Splice a validated block over the subrecords it replaces, headers included.
fn replace_block(
    payload: &mut Vec<u8>,
    items: &[crate::SubrecordInfo],
    block: &SubrecordBlock,
) -> io::Result<()> {
    let mut end = None;
    let mut start = None;
    for at in 0..block.expected.len() {
        let item = items
            .get(block.first + at)
            .ok_or_else(|| bad("draft subrecord block changed"))?;
        let header = item
            .payload_offset
            .checked_sub(6)
            .ok_or_else(|| bad("invalid subrecord offset"))?;
        // An extended size marker between two of them would be lost.
        if end.is_some_and(|end| end != header) {
            return Err(bad("unsupported extended subrecord in the block"));
        }
        if start.is_none() {
            let previous_end = block.first.checked_sub(1).map_or(Some(0), |previous| {
                let previous = items.get(previous)?;
                previous.payload_offset.checked_add(previous.size)
            });
            if previous_end != Some(header) {
                return Err(bad("unsupported extended subrecord in the block"));
            }
            start = Some(header);
        }
        end = item.payload_offset.checked_add(item.size);
    }
    let (start, end) = start
        .zip(end)
        .filter(|(start, end)| start <= end && *end <= payload.len())
        .ok_or_else(|| bad("invalid subrecord bounds"))?;
    let mut encoded = Vec::new();
    for (signature, value) in &block.replacement {
        encoded.extend_from_slice(signature);
        encoded.extend_from_slice(&(value.len() as u16).to_le_bytes());
        encoded.extend_from_slice(value);
    }
    payload.splice(start..end, encoded);
    Ok(())
}

/// Called only after read_record_details has validated the complete payload.
fn replace_editor_id(payload: &mut Vec<u8>, replacement: &str) -> io::Result<()> {
    let mut cursor = 0usize;
    let mut extended: Option<(usize, usize)> = None;
    while cursor < payload.len() {
        let header = cursor;
        let short = u16::from_le_bytes([payload[header + 4], payload[header + 5]]) as usize;
        cursor += 6;
        if &payload[header..header + 4] == b"XXXX" {
            let size = u32::from_le_bytes(
                payload[cursor..cursor + 4]
                    .try_into()
                    .expect("validated payload"),
            ) as usize;
            extended = Some((cursor, size));
            cursor += 4;
            continue;
        }
        let marker = extended.take();
        let size = marker.map_or(short, |(_, size)| size);
        let end = cursor + size;
        if &payload[header..header + 4] == b"EDID" {
            let new_size = replacement.len() + 1;
            if let Some((position, _)) = marker {
                payload[position..position + 4].copy_from_slice(&(new_size as u32).to_le_bytes());
            } else {
                payload[header + 4..header + 6].copy_from_slice(&(new_size as u16).to_le_bytes());
            }
            payload.splice(cursor..end, replacement.bytes().chain(std::iter::once(0)));
            return Ok(());
        }
        cursor = end;
    }
    Err(bad("EditorID disappeared"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{index_plugin, read_node_header};
    fn sub(sig: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
        let mut out = sig.to_vec();
        out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(bytes);
        out
    }
    fn record(sig: &[u8; 4], id: u32, flags: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0; 24];
        out[..4].copy_from_slice(sig);
        out[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        out[8..12].copy_from_slice(&flags.to_le_bytes());
        out[12..16].copy_from_slice(&id.to_le_bytes());
        out[16..24].copy_from_slice(b"MYSTERY!");
        out.extend_from_slice(payload);
        out
    }
    fn group(label: &[u8; 4], children: &[u8]) -> Vec<u8> {
        let mut out = vec![0; 24];
        out[..4].copy_from_slice(b"GRUP");
        out[4..8].copy_from_slice(&((24 + children.len()) as u32).to_le_bytes());
        out[8..12].copy_from_slice(label);
        out[16..24].copy_from_slice(b"GROUPXYZ");
        out.extend_from_slice(children);
        out
    }
    fn fixture(compressed: bool, extended: bool) -> (Vec<u8>, EditorIdChange) {
        let mut body = sub(b"UNKN", &[9, 0, 8, 0xff]);
        if extended {
            body.extend_from_slice(b"XXXX\x04\x00\x04\x00\x00\x00EDID\x00\x00Old\x00");
        } else {
            body.extend(sub(b"EDID", b"Old\0"));
        }
        body.extend(sub(b"ZZZZ", b"unchanged"));
        let payload = if compressed {
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(&body).unwrap();
            let mut payload = (body.len() as u32).to_le_bytes().to_vec();
            payload.extend(encoder.finish().unwrap());
            payload
        } else {
            body
        };
        let flags = if compressed { 0x40000 } else { 0 };
        let changed = record(b"ARMO", 0x800, flags, &payload);
        let untouched = record(b"WEAP", 0x801, 0, &sub(b"UNKN", b"preserve"));
        let nested = group(b"NEST", &[changed, untouched].concat());
        let mut input = record(b"TES4", 0, 0, &sub(b"UNKN", b"header"));
        let offset = (input.len() + 48) as u64;
        input.extend(group(b"OUTR", &nested));
        let change = EditorIdChange {
            offset,
            signature: *b"ARMO",
            form_id: 0x800,
            flags,
            expected: "Old".into(),
            replacement: "Longer_Editor_ID".into(),
        };
        (input, change)
    }
    #[test]
    fn changes_nested_records_and_preserves_unknown_data() {
        for compressed in [false, true] {
            for extended in [false, true] {
                let (input, change) = fixture(compressed, extended);
                let output =
                    rewrite_editor_ids(&input, std::slice::from_ref(&change), || false).unwrap();
                let before = index_plugin(Cursor::new(&input), 10).unwrap();
                let after = index_plugin(Cursor::new(&output), 10).unwrap();
                assert_eq!(before.len(), after.len());
                assert_eq!(
                    output.len() as i64 - input.len() as i64,
                    match &after[1].header {
                        NodeHeader::Group { total_size, .. } => *total_size as i64,
                        _ => unreachable!(),
                    } - match &before[1].header {
                        NodeHeader::Group { total_size, .. } => *total_size as i64,
                        _ => unreachable!(),
                    }
                );
                for index in [0, 4] {
                    let old = before[index].offset as usize;
                    let new = after[index].offset as usize;
                    let NodeHeader::Record { payload_size, .. } = before[index].header else {
                        unreachable!()
                    };
                    let size = 24 + payload_size as usize;
                    assert_eq!(&input[old..old + size], &output[new..new + size]);
                }
                for index in [1, 2] {
                    let old = before[index].offset as usize;
                    let new = after[index].offset as usize;
                    assert_eq!(&input[old..old + 4], &output[new..new + 4]);
                    assert_eq!(&input[old + 8..old + 24], &output[new + 8..new + 24]);
                }
                let position = after[3].offset as usize;
                let header = read_node_header(&output[position..]).unwrap();
                let details = read_record_details(&output[position + 24..], &header).unwrap();
                assert_eq!(details.editor_id.as_deref(), Some(&b"Longer_Editor_ID"[..]));
                assert_eq!(details.subrecord_bytes(0), Some(&[9, 0, 8, 0xff][..]));
                assert_eq!(details.subrecord_bytes(2), Some(&b"unchanged"[..]));
                assert_eq!(
                    &input[change.offset as usize + 16..change.offset as usize + 24],
                    &output[position + 16..position + 24]
                );
            }
        }
    }
    #[test]
    fn rewrites_fixed_subrecords_and_editor_id_in_same_compressed_or_plain_record() {
        for compressed in [false, true] {
            for extended in [false, true] {
                let (input, editor) = fixture(compressed, extended);
                let sub = SubrecordChange {
                    index: 2,
                    signature: *b"ZZZZ",
                    expected: b"unchanged".to_vec(),
                    replacement: b"CHANGED!!".to_vec(),
                };
                let change = RecordChange {
                    blocks: vec![],
                    additions: vec![],
                    runs: vec![],
                    insertions: vec![],
                    offset: editor.offset,
                    signature: editor.signature,
                    form_id: editor.form_id,
                    flags: editor.flags,
                    editor_id: Some((editor.expected, editor.replacement)),
                    subrecords: vec![sub.clone()],
                };
                let out = rewrite_records(&input, std::slice::from_ref(&change), || false).unwrap();
                let node = index_plugin(Cursor::new(&out), 10).unwrap().into_iter().find(|node| matches!(node.header, NodeHeader::Record { signature, .. } if signature == *b"ARMO")).unwrap();
                let details =
                    read_record_details(&out[node.offset as usize + 24..], &node.header).unwrap();
                assert_eq!(details.editor_id.as_deref(), Some(&b"Longer_Editor_ID"[..]));
                assert_eq!(details.subrecord_bytes(0), Some(&[9, 0, 8, 255][..]));
                assert_eq!(details.subrecord_bytes(2), Some(&b"CHANGED!!"[..]));
                let mut stale = change.clone();
                stale.subrecords[0].expected[0] ^= 1;
                assert!(rewrite_records(&input, &[stale], || false).is_err());
                let mut duplicate = change.clone();
                duplicate.subrecords.push(sub);
                assert!(rewrite_records(&input, &[duplicate], || false).is_err());
                let mut invalid = change.clone();
                invalid.subrecords[0].replacement = vec![1; MAX_SUBRECORD_CHANGE + 1];
                assert!(rewrite_records(&input, &[invalid], || false).is_err());
                let mut signature = change;
                signature.subrecords[0].signature = *b"EDID";
                assert!(rewrite_records(&input, &[signature], || false).is_err());
            }
        }
    }

    #[test]
    fn replaces_a_run_of_subrecords_with_more_or_fewer() {
        let entry = |value: u8| (*b"CNTO", vec![value; 8]);
        let mut body = sub(b"COCT", &2u32.to_le_bytes());
        for (signature, value) in [entry(1), entry(2)] {
            body.extend(sub(&signature, &value));
        }
        body.extend(sub(b"CNAM", &[9; 4]));
        for compressed in [false, true] {
            let stored = if compressed {
                let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(&body).unwrap();
                let mut stored = (body.len() as u32).to_le_bytes().to_vec();
                stored.extend(encoder.finish().unwrap());
                stored
            } else {
                body.clone()
            };
            let flags = if compressed { 0x40000 } else { 0 };
            let mut input = record(b"TES4", 0, 0, &[]);
            let offset = (input.len() + 24) as u64;
            input.extend(group(b"COBJ", &record(b"COBJ", 0x800, flags, &stored)));
            let count = |from: u32, to: u32| SubrecordChange {
                index: 0,
                signature: *b"COCT",
                expected: from.to_le_bytes().to_vec(),
                replacement: to.to_le_bytes().to_vec(),
            };
            let after = SubrecordChange {
                index: 3,
                signature: *b"CNAM",
                expected: vec![9; 4],
                replacement: vec![7; 4],
            };
            for replacement in [vec![entry(1), entry(2), entry(3)], vec![entry(2)]] {
                let change = RecordChange {
                    offset,
                    signature: *b"COBJ",
                    form_id: 0x800,
                    flags,
                    editor_id: None,
                    subrecords: vec![count(2, replacement.len() as u32), after.clone()],
                    insertions: vec![],
                    additions: vec![],
                    runs: vec![],
                    blocks: vec![SubrecordBlock {
                        first: 1,
                        expected: vec![entry(1), entry(2)],
                        replacement: replacement.clone(),
                    }],
                };
                let out = rewrite_records(&input, std::slice::from_ref(&change), || false).unwrap();
                let nodes = index_plugin(Cursor::new(&out), 10).unwrap();
                let details =
                    read_record_details(&out[nodes[2].offset as usize + 24..], &nodes[2].header)
                        .unwrap();
                assert_eq!(details.subrecords.len(), replacement.len() + 2);
                for (at, (_, value)) in replacement.iter().enumerate() {
                    assert_eq!(details.subrecord_bytes(at + 1), Some(value.as_slice()));
                }
                assert_eq!(
                    details.subrecord_bytes(replacement.len() + 1),
                    Some(&[7; 4][..])
                );

                let refused = |edit: fn(&mut RecordChange)| {
                    let mut wrong = change.clone();
                    edit(&mut wrong);
                    rewrite_records(&input, &[wrong], || false).is_err()
                };
                assert!(refused(|c| c.blocks[0].expected[1].1[0] ^= 1));
                assert!(refused(|c| c.blocks[0].first = 9));
                assert!(refused(|c| c.blocks[0].replacement.clear()));
                assert!(refused(|c| c.blocks[0].replacement[0].0 = *b"EDID"));
                assert!(refused(|c| c.subrecords[1].index = 2));
                assert!(refused(|c| {
                    let again = c.blocks[0].clone();
                    c.blocks.push(again);
                }));
            }
        }
    }

    #[test]
    fn inserts_fields_with_other_edits_and_rejects_stale_or_ambiguous_input() {
        for compressed in [false, true] {
            for extended in [false, true] {
                let (input, editor) = fixture(compressed, extended);
                let insertion = SubrecordInsertion {
                    after_index: 0,
                    anchor_signature: *b"UNKN",
                    anchor_expected: vec![9, 0, 8, 255],
                    signature: *b"MO3S",
                    value: vec![0, 0, 0, 0],
                };
                let change = RecordChange {
                    blocks: vec![],
                    additions: vec![],
                    runs: vec![],
                    offset: editor.offset,
                    signature: editor.signature,
                    form_id: editor.form_id,
                    flags: editor.flags,
                    editor_id: Some((editor.expected, editor.replacement)),
                    subrecords: vec![SubrecordChange {
                        index: 2,
                        signature: *b"ZZZZ",
                        expected: b"unchanged".to_vec(),
                        replacement: b"new".to_vec(),
                    }],
                    insertions: vec![insertion.clone()],
                };
                let output =
                    rewrite_records(&input, std::slice::from_ref(&change), || false).unwrap();
                let nodes = index_plugin(Cursor::new(&output), 10).unwrap();
                let node = &nodes[3];
                let details =
                    read_record_details(&output[node.offset as usize + 24..], &node.header)
                        .unwrap();
                assert_eq!(details.subrecord_bytes(0), Some(&[9, 0, 8, 255][..]));
                assert_eq!(details.subrecords[1].signature, *b"MO3S");
                assert_eq!(details.subrecord_bytes(1), Some(&[0, 0, 0, 0][..]));
                assert_eq!(details.editor_id.as_deref(), Some(&b"Longer_Editor_ID"[..]));
                assert_eq!(details.subrecord_bytes(3), Some(&b"new"[..]));
                let mut stale = change.clone();
                stale.insertions[0].anchor_expected[0] ^= 1;
                assert!(rewrite_records(&input, &[stale], || false).is_err());
                let mut duplicate = change.clone();
                duplicate.insertions.push(insertion.clone());
                assert!(rewrite_records(&input, &[duplicate], || false).is_err());
                let mut existing = change.clone();
                existing.insertions[0].signature = *b"ZZZZ";
                assert!(rewrite_records(&input, &[existing], || false).is_err());
                let mut missing = change.clone();
                missing.insertions[0].after_index = 99;
                assert!(rewrite_records(&input, &[missing], || false).is_err());
                let mut oversized = change;
                oversized.insertions[0].value = vec![0; MAX_SUBRECORD_CHANGE + 1];
                assert!(rewrite_records(&input, &[oversized], || false).is_err());
            }
        }
    }

    #[test]
    fn adds_missing_fields_in_the_game_order_and_refuses_present_ones() {
        let mut payload = sub(b"EDID", b"Guard\0");
        payload.extend(sub(b"RNAM", b"race"));
        // A large subrecord keeps its size in the marker before it.
        payload.extend(sub(b"XXXX", &4u32.to_le_bytes()));
        payload.extend(b"AIDT\x00\x00talk");
        payload.extend(sub(b"QNAM", b"tint"));
        let mut input = record(b"TES4", 0, 0, &sub(b"HEDR", &[0; 12]));
        let offset = input.len() as u64;
        input.extend(record(b"NPC_", 0x800, 0, &payload));
        let addition = |signature: &[u8; 4], before: &[&[u8; 4]]| SubrecordAddition {
            signature: *signature,
            value: signature.to_vec(),
            before: before.iter().map(|one| **one).collect(),
        };
        let change = |additions| RecordChange {
            offset,
            signature: *b"NPC_",
            form_id: 0x800,
            flags: 0,
            editor_id: None,
            subrecords: vec![],
            insertions: vec![],
            blocks: vec![],
            additions,
            runs: vec![],
        };
        let added = change(vec![
            addition(b"WNAM", &[b"AIDT", b"DOFT", b"QNAM"]),
            addition(b"DOFT", &[b"QNAM"]),
            addition(b"ZZZZ", &[]),
        ]);
        let out = rewrite_records(&input, &[added], || false).unwrap();
        let npc = &out[offset as usize..];
        let header = crate::read_node_header(npc).unwrap();
        let read = read_record_details(&npc[RECORD_HEADER_SIZE..], &header).unwrap();
        let order: Vec<_> = read.subrecords.iter().map(|item| item.signature).collect();
        assert_eq!(
            order,
            [
                b"EDID", b"RNAM", b"WNAM", b"AIDT", b"DOFT", b"QNAM", b"ZZZZ"
            ]
            .map(|one| *one)
        );
        assert_eq!(read.subrecord_bytes(3), Some(b"talk".as_slice()));
        for refused in [
            vec![addition(b"RNAM", &[])],
            vec![addition(b"EDID", &[])],
            vec![addition(b"WNAM", &[]), addition(b"WNAM", &[])],
        ] {
            assert!(rewrite_records(&input, &[change(refused)], || false).is_err());
        }
    }

    #[test]
    fn replaces_lists_that_may_be_empty_before_or_after() {
        let mut payload = sub(b"EDID", b"Guard\0");
        payload.extend(sub(b"RNAM", b"race"));
        payload.extend(sub(b"SPCT", &1u32.to_le_bytes()));
        payload.extend(sub(b"SPLO", b"bolt"));
        payload.extend(sub(b"AIDT", b"talk"));
        let mut input = record(b"TES4", 0, 0, &sub(b"HEDR", &[0; 12]));
        let offset = input.len() as u64;
        input.extend(record(b"NPC_", 0x800, 0, &payload));
        let spells = SubrecordRun {
            members: vec![*b"SPCT", *b"SPLO"],
            expected: vec![
                (*b"SPCT", 1u32.to_le_bytes().to_vec()),
                (*b"SPLO", b"bolt".to_vec()),
            ],
            replacement: vec![],
            before: vec![*b"AIDT"],
        };
        let items = SubrecordRun {
            members: vec![*b"COCT", *b"CNTO"],
            expected: vec![],
            replacement: vec![
                (*b"COCT", 1u32.to_le_bytes().to_vec()),
                (*b"CNTO", vec![7; 8]),
            ],
            before: vec![*b"AIDT"],
        };
        let change = |runs| RecordChange {
            offset,
            signature: *b"NPC_",
            form_id: 0x800,
            flags: 0,
            editor_id: None,
            subrecords: vec![],
            insertions: vec![],
            blocks: vec![],
            additions: vec![],
            runs,
        };
        let both = change(vec![spells.clone(), items.clone()]);
        let out = rewrite_records(&input, &[both], || false).unwrap();
        let npc = &out[offset as usize..];
        let header = crate::read_node_header(npc).unwrap();
        let read = read_record_details(&npc[RECORD_HEADER_SIZE..], &header).unwrap();
        let order: Vec<_> = read.subrecords.iter().map(|item| item.signature).collect();
        assert_eq!(
            order,
            [b"EDID", b"RNAM", b"COCT", b"CNTO", b"AIDT"].map(|one| *one)
        );
        let mut stale = spells.clone();
        stale.expected.pop();
        let mut foreign = items.clone();
        foreign.replacement.push((*b"ZZZZ", vec![]));
        let mut same = items.clone();
        same.replacement.clear();
        for refused in [
            vec![stale],
            vec![foreign],
            vec![same],
            vec![items.clone(), items],
        ] {
            assert!(rewrite_records(&input, &[change(refused)], || false).is_err());
        }
    }

    #[test]
    fn variable_length_text_preserves_extended_markers_and_neighboring_bytes() {
        for compressed in [false, true] {
            let mut payload = sub(b"UNKN", b"keep");
            payload.extend_from_slice(b"XXXX\x04\x00\x04\x00\x00\x00TX00\x00\x00old\x00");
            payload.extend(sub(b"TX01", b"second\0"));
            payload.extend(sub(b"ZZZZ", b"tail"));
            let stored = if compressed {
                let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(&payload).unwrap();
                let mut stored = (payload.len() as u32).to_le_bytes().to_vec();
                stored.extend(encoder.finish().unwrap());
                stored
            } else {
                payload
            };
            let flags = if compressed { 0x40000 } else { 0 };
            let target = record(b"TXST", 0x800, flags, &stored);
            let mut input = record(b"TES4", 0, 0, &[]);
            let offset = (input.len() + 24) as u64;
            input.extend(group(b"TXST", &target));
            let change = RecordChange {
                blocks: vec![],
                additions: vec![],
                runs: vec![],
                insertions: vec![],
                offset,
                signature: *b"TXST",
                form_id: 0x800,
                flags,
                editor_id: None,
                subrecords: vec![
                    SubrecordChange {
                        index: 1,
                        signature: *b"TX00",
                        expected: b"old\0".to_vec(),
                        replacement: b"textures\\much_longer.dds\0".to_vec(),
                    },
                    SubrecordChange {
                        index: 2,
                        signature: *b"TX01",
                        expected: b"second\0".to_vec(),
                        replacement: b"x\0".to_vec(),
                    },
                ],
            };
            let output = rewrite_records(&input, &[change], || false).unwrap();
            let nodes = index_plugin(Cursor::new(&output), 10).unwrap();
            let position = nodes[2].offset as usize;
            let details = read_record_details(&output[position + 24..], &nodes[2].header).unwrap();
            assert_eq!(details.subrecord_bytes(0), Some(&b"keep"[..]));
            assert_eq!(
                details.subrecord_bytes(1),
                Some(&b"textures\\much_longer.dds\0"[..])
            );
            assert_eq!(details.subrecord_bytes(2), Some(&b"x\0"[..]));
            assert_eq!(details.subrecord_bytes(3), Some(&b"tail"[..]));
            let raw = &details.payload;
            assert!(raw.windows(4).any(|window| window == b"XXXX"));
        }
    }

    #[test]
    fn malformed_subrecord_metadata_fails_closed() {
        fn item(offset: usize, size: usize) -> crate::SubrecordInfo {
            crate::SubrecordInfo {
                signature: *b"TX00",
                size,
                payload_offset: offset,
            }
        }
        let change = SubrecordChange {
            index: 0,
            signature: *b"TX00",
            expected: b"old\0".to_vec(),
            replacement: b"new\0".to_vec(),
        };
        let mut cancel = || false;
        assert!(
            apply_subrecord_changes(
                &mut vec![],
                &[],
                std::slice::from_ref(&change),
                &[],
                &[],
                &mut cancel
            )
            .is_err()
        );
        assert!(
            apply_subrecord_changes(
                &mut vec![],
                &[item(1, 0)],
                std::slice::from_ref(&change),
                &[],
                &[],
                &mut cancel
            )
            .is_err()
        );
        assert!(
            apply_subrecord_changes(
                &mut vec![],
                &[item(6, 0)],
                std::slice::from_ref(&change),
                &[],
                &[],
                &mut cancel
            )
            .is_err()
        );
        assert!(
            apply_subrecord_changes(
                &mut vec![0; 6],
                &[item(6, 10)],
                std::slice::from_ref(&change),
                &[],
                &[],
                &mut cancel
            )
            .is_err()
        );
        assert!(
            apply_subrecord_changes(
                &mut vec![0; 32],
                &[item(30, 0)],
                std::slice::from_ref(&change),
                &[],
                &[],
                &mut cancel
            )
            .is_err()
        );
        assert!(
            apply_subrecord_changes(
                &mut b"XXXX\x04\x00x".to_vec(),
                &[item(16, 0)],
                std::slice::from_ref(&change),
                &[],
                &[],
                &mut cancel
            )
            .is_err()
        );
        assert!(
            apply_subrecord_changes(
                &mut vec![0; 6],
                &[item(6, usize::MAX)],
                std::slice::from_ref(&change),
                &[],
                &[],
                &mut cancel
            )
            .is_err()
        );
        let mut second = change.clone();
        second.index = 1;
        assert!(
            apply_subrecord_changes(
                &mut vec![0; 32],
                &[item(usize::MAX - 5, 0), item(16, 0)],
                std::slice::from_ref(&second),
                &[],
                &[],
                &mut cancel
            )
            .is_err()
        );
        assert!(
            apply_subrecord_changes(
                &mut vec![0; 32],
                &[item(usize::MAX, 2), item(16, 0)],
                &[second],
                &[],
                &[],
                &mut cancel
            )
            .is_err()
        );
        assert_eq!(
            apply_subrecord_changes(&mut vec![], &[item(6, 0)], &[change], &[], &[], &mut || {
                true
            })
            .unwrap_err()
            .kind(),
            io::ErrorKind::Interrupted
        );
    }

    #[test]
    fn refuses_stale_ambiguous_and_invalid_inputs_without_mutation() {
        let (input, change) = fixture(false, false);
        let original = input.clone();
        assert!(rewrite_editor_ids(&input, &[], || false).is_err());
        assert!(rewrite_editor_ids(&input, &[change.clone(), change.clone()], || false).is_err());
        let mut stale_id = change.clone();
        stale_id.form_id = 0x900;
        let mut stale_signature = change.clone();
        stale_signature.signature = *b"WEAP";
        let mut stale_flags = change.clone();
        stale_flags.flags ^= 1;
        for stale in [stale_id, stale_signature, stale_flags] {
            assert!(rewrite_editor_ids(&input, &[stale], || false).is_err());
        }
        let mut stale = change.clone();
        stale.expected = "Other".into();
        assert!(rewrite_editor_ids(&input, &[stale], || false).is_err());
        let mut missing = change.clone();
        missing.offset += 1;
        assert!(rewrite_editor_ids(&input, &[missing], || false).is_err());
        let mut bad_id = change.clone();
        bad_id.replacement = "bad\0id".into();
        assert!(rewrite_editor_ids(&input, &[bad_id], || false).is_err());
        assert_eq!(
            rewrite_editor_ids(&input, std::slice::from_ref(&change), || true)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        assert!(rewrite_editor_ids(&input[..input.len() - 1], &[change], || false).is_err());
        assert_eq!(input, original);
    }
    #[test]
    fn handles_multiple_edits_empty_groups_and_cancellation_boundaries() {
        let (mut input, first) = fixture(false, false);
        input.extend(group(b"EMPT", &[]));
        let second_offset = input.len() as u64;
        input.extend(record(b"MISC", 0x900, 0, &sub(b"EDID", b"Small\0")));
        let second = EditorIdChange {
            offset: second_offset,
            signature: *b"MISC",
            form_id: 0x900,
            flags: 0,
            expected: "Small".into(),
            replacement: "Z".into(),
        };
        let output =
            rewrite_editor_ids(&input, &[first.clone(), second.clone()], || false).unwrap();
        let nodes = index_plugin(Cursor::new(&output), 20).unwrap();
        let last = nodes.last().unwrap().offset as usize;
        let header = read_node_header(&output[last..]).unwrap();
        assert_eq!(
            read_record_details(&output[last + 24..], &header)
                .unwrap()
                .editor_id
                .as_deref(),
            Some(&b"Z"[..])
        );
        let mut stopped = 0;
        for point in 0..60 {
            let mut calls = 0;
            let result = rewrite_editor_ids(&input, &[first.clone(), second.clone()], || {
                calls += 1;
                calls >= point
            });
            if result
                .as_ref()
                .is_err_and(|error| error.kind() == io::ErrorKind::Interrupted)
            {
                stopped += 1;
            }
        }
        assert!(stopped > 10);
        assert!(node_bytes(&input, u64::MAX, 0).is_err());
        assert!(node_bytes(&input, input.len() as u64, 0).is_err());
        assert!(node_bytes(&input, 0, usize::MAX).is_err());
        assert_eq!(node_bytes(&input, 0, 0).unwrap().len(), 24);
        assert!(patch_group(&mut [], 1).is_err());
        assert!(replace_editor_id(&mut sub(b"UNKN", b"x"), "New").is_err());
    }

    proptest::proptest! {
        #[test]
        fn variable_text_round_trips_and_preserves_neighbors(value in "[a-z0-9_/]{0,100}", compressed in proptest::bool::ANY, extended in proptest::bool::ANY) {
            let mut body = sub(b"UNKN", b"untouched");
            if extended { body.extend_from_slice(b"XXXX\x04\x00\x05\x00\x00\x00TX00\x00\x00orig\x00"); }
            else { body.extend(sub(b"TX00", b"orig\0")); }
            body.extend(sub(b"ZZZZ", b"tail"));
            let stored = if compressed {
                let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default()); encoder.write_all(&body).unwrap();
                let mut stored = (body.len() as u32).to_le_bytes().to_vec(); stored.extend(encoder.finish().unwrap()); stored
            } else { body };
            let flags = if compressed { 0x40000 } else { 0 };
            let mut input = record(b"TES4", 0, 0, &[]); let offset = (input.len() + 24) as u64;
            input.extend(group(b"TXST", &record(b"TXST", 0x800, flags, &stored)));
            let mut replacement = format!("p{value}").into_bytes(); replacement.push(0);
            let change = RecordChange { blocks: vec![], additions: vec![], runs: vec![],
            insertions: vec![], offset, signature: *b"TXST", form_id: 0x800, flags, editor_id: None, subrecords: vec![SubrecordChange { index: 1, signature: *b"TX00", expected: b"orig\0".to_vec(), replacement: replacement.clone() }] };
            let output = rewrite_records(&input, &[change], || false).unwrap(); let nodes = index_plugin(Cursor::new(&output), 10).unwrap();
            let details = read_record_details(&output[nodes[2].offset as usize + 24..], &nodes[2].header).unwrap();
            proptest::prop_assert_eq!(details.subrecord_bytes(0), Some(&b"untouched"[..]));
            proptest::prop_assert_eq!(details.subrecord_bytes(1), Some(replacement.as_slice()));
            proptest::prop_assert_eq!(details.subrecord_bytes(2), Some(&b"tail"[..]));
        }
        #[test]
        fn replacement_round_trips_for_ascii_editor_ids(name in "[A-Za-z0-9_]{1,64}") {
            let (input, mut change) = fixture(false, false);
            change.replacement = name;
            if change.replacement != change.expected {
                let output = rewrite_editor_ids(&input, &[change.clone()], || false).unwrap();
                let header = read_node_header(&output[change.offset as usize..]).unwrap();
                let parsed = read_record_details(&output[change.offset as usize + 24..], &header).unwrap();
                proptest::prop_assert_eq!(parsed.editor_id.as_deref(), Some(change.replacement.as_bytes()));
            }
        }
    }
}
