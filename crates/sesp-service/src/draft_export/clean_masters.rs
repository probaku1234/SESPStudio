//! Find masters a plugin no longer references and build a cleaned copy.
//!
//! A master is only removable when every record, subrecord and header field of the
//! plugin has a verified reference layout. Anything else is reported as a blocker.
use super::{ExportPlan, check, check_size, read_source, translate_reference};
use crate::{Plugin, open_plugin, read_plugin};
use sesp_format::{
    IndexedNode, NodeHeader, RECORD_HEADER_SIZE,
    rewrite::{RecordChange, SubrecordChange, rewrite_records},
};
use std::{
    io::{self, Cursor},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_BLOCKERS: usize = 20;
const MAX_NODES: usize = 1_000_000;
/// The record rewriter's per-call limit.
const RECORDS_PER_REWRITE: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MasterUse {
    pub name: String,
    /// Records of this master that the plugin overrides.
    pub overrides: usize,
    /// Fields that point at this master.
    pub references: usize,
    /// Kept masters that list this one as their own master.
    pub required_by: Vec<String>,
    /// False whenever there are blockers.
    pub removable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MasterAnalysis {
    pub plugin: String,
    pub masters: Vec<MasterUse>,
    /// Reasons the analysis is incomplete; the first few, then a count.
    pub blockers: Vec<String>,
}

impl MasterAnalysis {
    pub fn removable(&self) -> Vec<&str> {
        self.masters
            .iter()
            .filter(|master| master.removable)
            .map(|master| master.name.as_str())
            .collect()
    }
}

#[derive(Default)]
struct Blockers {
    listed: Vec<String>,
    total: usize,
}

impl Blockers {
    fn add(&mut self, reason: impl Into<String>) {
        self.total += 1;
        if self.listed.len() < MAX_BLOCKERS {
            self.listed.push(reason.into());
        }
    }
    fn finish(mut self) -> Vec<String> {
        if self.total > self.listed.len() {
            self.listed
                .push(format!("and {} more", self.total - self.listed.len()));
        }
        self.listed
    }
}

/// Subrecord index, signature, bytes and the offsets of its FormIDs.
type ReferenceField = (usize, [u8; 4], Vec<u8>, Vec<usize>);

/// One record whose references were fully decoded.
struct Outfit {
    offset: u64,
    signature: [u8; 4],
    flags: u32,
    form_id: u32,
    references: Vec<ReferenceField>,
}

struct Scan {
    source: Vec<u8>,
    context: Plugin,
    records: Vec<Outfit>,
    analysis: MasterAnalysis,
    checked: Vec<(Plugin, u32, u32)>,
}

fn bad(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn read_u32(bytes: &[u8], offset: usize) -> io::Result<u32> {
    offset
        .checked_add(4)
        .and_then(|end| bytes.get(offset..end))
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| bad("reference offset is outside its field"))
}

fn text(signature: [u8; 4]) -> String {
    signature.escape_ascii().to_string()
}

fn payload<'a>(source: &'a [u8], node: &IndexedNode, size: u32) -> io::Result<&'a [u8]> {
    usize::try_from(node.offset)
        .ok()
        .and_then(|start| start.checked_add(RECORD_HEADER_SIZE))
        .and_then(|start| source.get(start..start.checked_add(size as usize)?))
        .ok_or_else(|| bad("record is outside the plugin"))
}

fn scan(root: &Path, name: &str, cancel: &AtomicBool) -> io::Result<Scan> {
    let source = read_source(root, name, cancel)?;
    let (header, context) = read_plugin(name.to_owned(), Cursor::new(&source))?;
    if header.flags & 0x0004_0000 != 0
        || context.masters.len() >= 254
        || matches!(
            crate::resolve_relative_reference(&context, 1),
            crate::RelativeReference::InvalidMasters
        )
    {
        return Err(bad("plugin header or master list is unsupported"));
    }
    let nodes = sesp_format::index_plugin_cancellable(Cursor::new(&source), MAX_NODES, || {
        cancel.load(Ordering::Relaxed)
    })?;
    let mut blockers = Blockers::default();
    if context.localized {
        blockers.add("localized plugins are not supported yet");
    }
    let count = context.masters.len();
    let mut overrides = vec![0; count];
    let mut references = vec![0; count];
    let first = nodes.first().ok_or_else(|| bad("missing plugin header"))?;
    let NodeHeader::Record { payload_size, .. } = first.header else {
        return Err(bad("invalid plugin header"));
    };
    let tes4 =
        sesp_format::read_record_details(payload(&source, first, payload_size)?, &first.header)?;
    for (index, item) in tes4.subrecords.iter().enumerate() {
        let size = tes4.subrecord_bytes(index).map_or(0, <[u8]>::len);
        match &item.signature {
            b"HEDR" | b"CNAM" | b"SNAM" | b"MAST" => {}
            b"DATA" if size == 8 => {}
            b"INTV" | b"INCC" if size == 4 => {}
            other => blockers.add(format!(
                "file header field {} is not supported",
                text(*other)
            )),
        }
    }
    let mut records = Vec::new();
    let mut group = None;
    for node in nodes.iter().skip(1) {
        check(cancel)?;
        match node.header {
            NodeHeader::Group {
                label, group_type, ..
            } => {
                if node.depth == 0
                    && group_type == 0
                    && matches!(&label, b"ARMO" | b"ARMA" | b"TXST")
                {
                    group = Some(label);
                } else {
                    group = None;
                    blockers.add(format!(
                        "{} group is not covered; only ARMO, ARMA and TXST are",
                        if group_type == 0 {
                            text(label)
                        } else {
                            "a nested".to_owned()
                        }
                    ));
                }
            }
            NodeHeader::Record {
                signature,
                payload_size,
                form_id,
                flags,
            } => {
                if node.depth != 1 || group != Some(signature) {
                    // Records of an uncovered group are already reported once.
                    if group.is_some() {
                        blockers.add(format!("{} record is outside its group", text(signature)));
                    }
                    continue;
                }
                let slot = (form_id >> 24) as usize;
                if form_id & 0x00ff_ffff == 0 || slot > count {
                    blockers.add(format!(
                        "{} {form_id:08X} has an invalid FormID",
                        text(signature)
                    ));
                    continue;
                }
                if slot < count {
                    overrides[slot] += 1;
                }
                let details = match sesp_format::read_record_details(
                    payload(&source, node, payload_size)?,
                    &node.header,
                ) {
                    Ok(details) => details,
                    Err(error) => {
                        blockers.add(format!("{} {form_id:08X}: {error}", text(signature)));
                        continue;
                    }
                };
                let mut record = Outfit {
                    offset: node.offset,
                    signature,
                    flags,
                    form_id,
                    references: Vec::new(),
                };
                for (index, item) in details.subrecords.iter().enumerate() {
                    let bytes = details
                        .subrecord_bytes(index)
                        .ok_or_else(|| bad("subrecord bytes unavailable"))?;
                    let Some(offsets) =
                        sesp_schema::reference_offsets(signature, item.signature, bytes)
                    else {
                        blockers.add(format!(
                            "{} {form_id:08X}: references in {} cannot be checked",
                            text(signature),
                            text(item.signature)
                        ));
                        continue;
                    };
                    for &offset in &offsets {
                        let raw = read_u32(bytes, offset)?;
                        if raw == 0 {
                            continue;
                        }
                        let slot = (raw >> 24) as usize;
                        if raw & 0x00ff_ffff == 0 || slot > count {
                            blockers.add(format!(
                                "{} {form_id:08X}: {} holds the invalid reference {raw:08X}",
                                text(signature),
                                text(item.signature)
                            ));
                        } else if slot < count {
                            references[slot] += 1;
                        }
                    }
                    if !offsets.is_empty() {
                        record
                            .references
                            .push((index, item.signature, bytes.to_vec(), offsets));
                    }
                }
                records.push(record);
            }
        }
    }
    // A used master keeps its own masters, which must stay listed before it.
    let mut kept: Vec<bool> = (0..count)
        .map(|slot| overrides[slot] + references[slot] > 0)
        .collect();
    let mut required_by = vec![Vec::new(); count];
    let mut checked = Vec::new();
    for slot in (0..count).rev() {
        check(cancel)?;
        if !kept[slot] {
            continue;
        }
        let master = &context.masters[slot];
        match open_plugin(root, master).and_then(|file| read_plugin(master.clone(), file)) {
            Ok((header, plugin)) => {
                for dependency in &plugin.masters {
                    match context.masters[..slot]
                        .iter()
                        .position(|name| name.eq_ignore_ascii_case(dependency))
                    {
                        Some(position) => {
                            kept[position] = true;
                            required_by[position].push(master.clone());
                        }
                        None => blockers.add(format!(
                            "{master} needs {dependency}, which is not listed before it"
                        )),
                    }
                }
                checked.push((plugin, header.flags, header.payload_size));
            }
            Err(error) => blockers.add(format!(
                "cannot read {master} to check what it depends on: {error}"
            )),
        }
    }
    let blockers = blockers.finish();
    let masters = context
        .masters
        .iter()
        .enumerate()
        .zip(required_by)
        .map(|((slot, name), required_by)| MasterUse {
            name: name.clone(),
            overrides: overrides[slot],
            references: references[slot],
            required_by,
            removable: blockers.is_empty() && !kept[slot],
        })
        .collect();
    let analysis = MasterAnalysis {
        plugin: context.name.clone(),
        masters,
        blockers,
    };
    Ok(Scan {
        source,
        context,
        records,
        analysis,
        checked,
    })
}

/// Read-only report of which masters the saved plugin still needs.
pub fn analyze_masters(root: &Path, name: &str, cancel: &AtomicBool) -> io::Result<MasterAnalysis> {
    let _timer = crate::logs::timer("check masters", name);
    Ok(scan(root, name, cancel)?.analysis)
}

/// What every record ID and reference points at, independent of slot numbers.
fn identities(
    source: &[u8],
    masters: &[String],
    plugin: &str,
    cancel: &AtomicBool,
) -> io::Result<Vec<(String, u32)>> {
    let identity = |raw: u32| -> io::Result<(String, u32)> {
        if raw == 0 {
            return Ok((String::new(), 0));
        }
        let slot = (raw >> 24) as usize;
        let owner = match masters.get(slot) {
            Some(name) => name.as_str(),
            None if slot == masters.len() => plugin,
            None => return Err(bad("cleaned plugin has a reference outside its masters")),
        };
        Ok((owner.to_ascii_lowercase(), raw & 0x00ff_ffff))
    };
    let mut found = Vec::new();
    let nodes = sesp_format::index_plugin_cancellable(Cursor::new(source), MAX_NODES, || {
        cancel.load(Ordering::Relaxed)
    })?;
    for node in nodes.iter().skip(1) {
        check(cancel)?;
        let NodeHeader::Record {
            signature,
            payload_size,
            form_id,
            ..
        } = node.header
        else {
            continue;
        };
        found.push(identity(form_id)?);
        let details =
            sesp_format::read_record_details(payload(source, node, payload_size)?, &node.header)?;
        for (index, item) in details.subrecords.iter().enumerate() {
            let bytes = details
                .subrecord_bytes(index)
                .ok_or_else(|| bad("subrecord bytes unavailable"))?;
            for offset in sesp_schema::reference_offsets(signature, item.signature, bytes)
                .ok_or_else(|| bad("cleaned plugin has an unchecked field"))?
            {
                found.push(identity(read_u32(bytes, offset)?)?);
            }
        }
    }
    Ok(found)
}

/// Build a copy without its unused masters. Nothing is written until `write_copy`.
pub fn prepare_master_cleanup(
    root: &Path,
    name: &str,
    revision: u64,
    cancel: &AtomicBool,
) -> io::Result<ExportPlan> {
    let _timer = crate::logs::timer("prepare master cleanup", name);
    crate::game_files::check_can_change(name)?;
    let Scan {
        source,
        context,
        records,
        analysis,
        checked,
    } = scan(root, name, cancel)?;
    if !analysis.blockers.is_empty() {
        return Err(bad(
            "reference coverage is incomplete; no master can be removed safely",
        ));
    }
    let mut masters = Vec::new();
    let mut removed = Vec::new();
    // Removed slots keep a value no verified reference uses.
    let mut slots = Vec::with_capacity(analysis.masters.len() + 1);
    let mut moved = Vec::new();
    for (old, master) in analysis.masters.iter().enumerate() {
        if master.removable {
            removed.push(master.name.clone());
            slots.push(u8::MAX);
        } else {
            let new = masters.len() as u8;
            if usize::from(new) != old {
                moved.push((master.name.clone(), old as u8, new));
            }
            slots.push(new);
            masters.push(master.name.clone());
        }
    }
    if removed.is_empty() {
        return Err(bad("every master is in use; there is nothing to clean"));
    }
    let old_self = analysis.masters.len() as u8;
    let new_self = masters.len() as u8;
    slots.push(new_self);

    let mut changes = Vec::new();
    for record in &records {
        check(cancel)?;
        let mut subrecords = Vec::new();
        for (index, field, original, offsets) in &record.references {
            let mut replacement = original.clone();
            for &offset in offsets {
                let mapped = translate_reference(read_u32(original, offset)?, &slots)?;
                replacement[offset..offset + 4].copy_from_slice(&mapped.to_le_bytes());
            }
            if replacement != *original {
                if original.len() > sesp_format::rewrite::MAX_SUBRECORD_CHANGE {
                    return Err(bad("a reference field is too large to rewrite"));
                }
                subrecords.push(SubrecordChange {
                    index: *index,
                    signature: *field,
                    expected: original.clone(),
                    replacement,
                });
            }
        }
        if !subrecords.is_empty() {
            changes.push(RecordChange {
                blocks: vec![],
                additions: vec![],
                runs: vec![],
                offset: record.offset,
                signature: record.signature,
                form_id: record.form_id,
                flags: record.flags,
                editor_id: None,
                subrecords,
                insertions: vec![],
            });
        }
    }
    // Later records first, so earlier offsets stay valid when compressed sizes change.
    changes.sort_by_key(|change| std::cmp::Reverse(change.offset));
    let mut output = source.clone();
    for batch in changes.chunks(RECORDS_PER_REWRITE) {
        output = rewrite_records(&output, batch, || cancel.load(Ordering::Relaxed))?;
    }
    let nodes = sesp_format::index_plugin_cancellable(Cursor::new(&output), MAX_NODES, || {
        cancel.load(Ordering::Relaxed)
    })?;
    for node in nodes.iter().skip(1) {
        check(cancel)?;
        if let NodeHeader::Record { form_id, .. } = node.header {
            let mapped = translate_reference(form_id, &slots)?;
            let offset = node.offset as usize + 12;
            output[offset..offset + 4].copy_from_slice(&mapped.to_le_bytes());
        }
    }
    let output = without_masters(&output, &removed)?;
    // Removing masters saves bytes, but recompressed records can need more.
    check_size(&output)?;

    let (_, cleaned) = read_plugin(context.name.clone(), Cursor::new(&output))?;
    if cleaned.masters != masters
        || identities(&source, &context.masters, &context.name, cancel)?
            != identities(&output, &masters, &context.name, cancel)?
    {
        return Err(bad("cleaned plugin failed verification"));
    }
    Ok(ExportPlan {
        revision,
        name: context.name.clone(),
        source_name: context.name,
        new_plugin: false,
        new_plugin_masters: Vec::new(),
        count: changes.len(),
        original_size: source.len(),
        output_size: output.len(),
        duplicated_form_id: None,
        source,
        output,
        reference_checks: Vec::new(),
        additional_source: None,
        reference_slot_map: moved,
        added_masters: Vec::new(),
        checked_masters: checked,
        shifted_self_slot: (old_self != new_self).then_some((old_self, new_self)),
        removed_masters: removed,
        included_edits: Vec::new(),
        new_records: Vec::new(),
    })
}

/// Drop each removed `MAST` and the `DATA` that follows it from the file header.
fn without_masters(plugin: &[u8], removed: &[String]) -> io::Result<Vec<u8>> {
    let header = sesp_format::read_node_header(Cursor::new(plugin))?;
    let NodeHeader::Record { payload_size, .. } = header else {
        return Err(bad("invalid plugin header"));
    };
    let end = RECORD_HEADER_SIZE + payload_size as usize;
    let details = sesp_format::read_record_details(
        plugin
            .get(RECORD_HEADER_SIZE..end)
            .ok_or_else(|| bad("invalid plugin header size"))?,
        &header,
    )?;
    let mut fields = Vec::with_capacity(payload_size as usize);
    let mut dropping = false;
    for (index, item) in details.subrecords.iter().enumerate() {
        let bytes = details
            .subrecord_bytes(index)
            .ok_or_else(|| bad("header field unavailable"))?;
        if item.signature == *b"MAST" {
            let name = bytes.strip_suffix(&[0]).unwrap_or(bytes);
            dropping = removed
                .iter()
                .any(|master| master.as_bytes().eq_ignore_ascii_case(name));
        }
        let drop_field = dropping && matches!(&item.signature, b"MAST" | b"DATA");
        if item.signature == *b"DATA" {
            dropping = false;
        }
        if !drop_field {
            let size = u16::try_from(bytes.len())
                .map_err(|_| bad("header field is too large to rewrite"))?;
            fields.extend_from_slice(&item.signature);
            fields.extend_from_slice(&size.to_le_bytes());
            fields.extend_from_slice(bytes);
        }
    }
    let size = u32::try_from(fields.len()).map_err(|_| bad("header size overflow"))?;
    let mut output = plugin[..RECORD_HEADER_SIZE].to_vec();
    output[4..8].copy_from_slice(&size.to_le_bytes());
    output.extend_from_slice(&fields);
    output.extend_from_slice(&plugin[end..]);
    Ok(output)
}

#[cfg(test)]
mod tests;
