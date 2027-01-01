//! Copy records into a plugin copy, as new ones or as overrides.
//!
//! A reference to a record that is copied along points to its copy. Every other
//! reference keeps its target; only its master slot is translated. An override keeps its
//! EditorID and stays the same record: its FormID names the same plugin and object.
use super::{
    Current, ExportPlan, MasterAddition, SKYRIM_GROUP_ORDER, SessionEdits, add_missing_masters,
    allocate_fresh_form_id, bad, check, check_size, missing_among, missing_group_insertion,
    read_u32, valid_new_plugin_name,
};
use crate::{Plugin, RelativeReference, draft::DraftSource, open_plugin, read_plugin};
use sesp_format::{
    IndexedNode, NodeHeader, RECORD_HEADER_SIZE, RecordDetails,
    rewrite::{RecordChange, SubrecordChange, rewrite_records},
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Cursor},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// The record rewriter's limit for one call.
pub const MAX_COPIED_RECORDS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyItem {
    pub source: DraftSource,
    pub new_editor_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyTarget {
    /// The plugin the records come from.
    Same,
    Existing(String),
    New {
        name: String,
        light: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiedRecord {
    pub signature: [u8; 4],
    pub old_editor_id: String,
    pub new_editor_id: String,
    /// FormID inside the source plugin.
    pub old_form_id: u32,
    /// FormID inside the written plugin.
    pub new_form_id: u32,
}

/// A field that now points to a copied record instead of the original.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiedLink {
    /// Positions in `CopySummary::records`.
    pub record: usize,
    pub target: usize,
    pub field: [u8; 4],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopySummary {
    pub records: Vec<CopiedRecord>,
    pub links: Vec<CopiedLink>,
    /// Masters of the written plugin, in order.
    pub masters: Vec<String>,
    /// Fields copied within one plugin whose links could not be checked.
    pub unchecked: Vec<(usize, [u8; 4])>,
    /// The light plugin's next object ID, when it was above the light range and the new
    /// records got the IDs after the highest one instead.
    pub passed_counter: Option<u32>,
}

/// Why this cannot be a new EditorID, apart from being taken.
pub fn editor_id_problem(value: &str) -> Option<&'static str> {
    if value.is_empty() {
        Some("enter an EditorID")
    } else if value.len() > 128 || !value.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
        Some("use 1–128 English letters, digits or symbols")
    } else {
        None
    }
}

fn problem(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn text(signature: &[u8; 4]) -> String {
    String::from_utf8_lossy(signature).into_owned()
}

pub(super) fn index(bytes: &[u8], cancel: &AtomicBool) -> io::Result<Vec<IndexedNode>> {
    sesp_format::index_plugin_cancellable(Cursor::new(bytes), 1_000_000, || {
        cancel.load(Ordering::Relaxed)
    })
}

/// A whole record, header included.
pub(super) fn record_bytes<'a>(bytes: &'a [u8], node: &IndexedNode) -> io::Result<&'a [u8]> {
    let NodeHeader::Record { payload_size, .. } = node.header else {
        return Err(bad("record expected"));
    };
    let start = usize::try_from(node.offset).map_err(|_| bad("record offset overflow"))?;
    start
        .checked_add(RECORD_HEADER_SIZE)
        .and_then(|end| end.checked_add(payload_size as usize))
        .and_then(|end| bytes.get(start..end))
        .ok_or_else(|| bad("record unavailable"))
}

pub(super) fn record_details(bytes: &[u8], node: &IndexedNode) -> io::Result<RecordDetails> {
    let raw = record_bytes(bytes, node)?;
    sesp_format::read_record_details(&raw[RECORD_HEADER_SIZE..], &node.header)
}

/// Lowercase EditorIDs of every record.
fn editor_ids(
    bytes: &[u8],
    nodes: &[IndexedNode],
    cancel: &AtomicBool,
) -> io::Result<HashSet<String>> {
    let mut ids = HashSet::new();
    for node in nodes.iter().skip(1) {
        check(cancel)?;
        if matches!(node.header, NodeHeader::Record { .. })
            && let Some(id) = record_details(bytes, node)?.editor_id
        {
            ids.insert(String::from_utf8_lossy(&id).to_lowercase());
        }
    }
    Ok(ids)
}

/// Lowercase EditorIDs already used in a plugin, for checking names while typing.
pub fn plugin_editor_ids(
    root: &Path,
    name: &str,
    edits: &SessionEdits,
    cancel: &AtomicBool,
) -> io::Result<HashSet<String>> {
    let current = Current::read(root, name, edits, cancel)?;
    let nodes = index(current.bytes(), cancel)?;
    editor_ids(current.bytes(), &nodes, cancel)
}

/// The same records in another version of a plugin. Edits change fields only, so every
/// record keeps its place in the order.
pub(super) fn relocate(
    sources: &[DraftSource],
    from: &[IndexedNode],
    to: &[IndexedNode],
) -> io::Result<Vec<DraftSource>> {
    let moved = || bad("source record location changed; inspect it again");
    if from.len() != to.len() {
        return Err(moved());
    }
    sources
        .iter()
        .map(|source| {
            let at = from
                .binary_search_by_key(&source.location.offset, |node| node.offset)
                .map_err(|_| moved())?;
            let mut source = source.clone();
            source.location.offset = to[at].offset;
            Ok(source)
        })
        .collect()
}

/// Offsets of every reference in a record, by subrecord. An unverified layout is an
/// error, because a reference in it would be missed.
pub(super) fn reference_fields(
    signature: [u8; 4],
    details: &RecordDetails,
) -> Result<Vec<(usize, Vec<usize>)>, [u8; 4]> {
    let mut fields = Vec::new();
    for (row, item) in details.subrecords.iter().enumerate() {
        let offsets = details
            .subrecord_bytes(row)
            .and_then(|bytes| sesp_schema::reference_offsets(signature, item.signature, bytes))
            .ok_or(item.signature)?;
        if !offsets.is_empty() {
            fields.push((row, offsets));
        }
    }
    Ok(fields)
}

/// One reference inside a record being copied.
struct Reference {
    row: usize,
    offset: usize,
    raw: u32,
    /// The copied record it points to.
    target: Option<usize>,
}

pub(super) struct Picked {
    signature: [u8; 4],
    flags: u32,
    form_id: u32,
    raw: Vec<u8>,
    pub(super) details: RecordDetails,
    pub(super) editor_id: String,
    references: Vec<Reference>,
    /// The copy stays the same record instead of becoming a new one.
    overrides: bool,
}

pub(super) fn pick(
    source: &[u8],
    nodes: &[IndexedNode],
    context: &Plugin,
    item: &DraftSource,
) -> io::Result<Picked> {
    if !matches!(&item.signature, b"ARMO" | b"ARMA" | b"TXST") {
        return Err(bad(
            "only armor, armor addon and texture set records can be copied",
        ));
    }
    let position = nodes
        .iter()
        .position(|node| node.offset == item.location.offset)
        .ok_or_else(|| bad("source record not found; inspect it again"))?;
    let node = &nodes[position];
    let NodeHeader::Record {
        signature,
        flags,
        form_id,
        ..
    } = node.header
    else {
        return Err(bad("source record not found; inspect it again"));
    };
    if (signature, form_id, flags)
        != (
            item.signature,
            item.location.raw_form_id,
            item.location.flags,
        )
        || flags & 0x20 != 0
    {
        return Err(bad("source record changed or is deleted"));
    }
    let in_group = node.depth == 1
        && nodes[..position]
            .iter()
            .rev()
            .find(|node| node.depth == 0)
            .is_some_and(|parent| {
                matches!(parent.header, NodeHeader::Group { label, group_type: 0, .. } if label == signature)
            });
    if !in_group {
        return Err(bad("source is not in a matching top-level group"));
    }
    if !matches!(
        crate::resolve_relative_reference(context, form_id),
        RelativeReference::Slot { object_id, .. } if object_id != 0
    ) {
        return Err(bad("source record FormID is invalid"));
    }
    let details = record_details(source, node)?;
    let editor_id = details
        .editor_id
        .clone()
        .and_then(|id| String::from_utf8(id).ok())
        .filter(|id| editor_id_problem(id).is_none())
        .ok_or_else(|| {
            problem(format!(
                "record {form_id:08X} has no EditorID that can be copied"
            ))
        })?;
    Ok(Picked {
        signature,
        flags,
        form_id,
        raw: record_bytes(source, node)?.to_vec(),
        details,
        editor_id,
        references: Vec::new(),
        overrides: false,
    })
}

/// What a raw FormID means. The same record can be written with different slot bytes.
pub(super) fn identity(context: &Plugin, raw: u32) -> Option<(String, u32)> {
    match crate::resolve_relative_reference(context, raw) {
        RelativeReference::Slot { plugin, object_id } if object_id != 0 => {
            Some((plugin.to_lowercase(), object_id))
        }
        _ => None,
    }
}

/// Find each record's references and which of them point to another copied record.
fn link(picked: &mut [Picked], context: &Plugin, same: bool) -> io::Result<Vec<(usize, [u8; 4])>> {
    let copies: HashMap<_, _> = picked
        .iter()
        .enumerate()
        .filter_map(|(at, record)| Some((identity(context, record.form_id)?, at)))
        .collect();
    let mut unchecked = Vec::new();
    for (at, record) in picked.iter_mut().enumerate() {
        let fields = match reference_fields(record.signature, &record.details) {
            Ok(fields) => fields,
            // Slots do not change inside one plugin, so the bytes stay correct.
            Err(_) if same => {
                let mut fields = Vec::new();
                for (row, item) in record.details.subrecords.iter().enumerate() {
                    let bytes = record.details.subrecord_bytes(row).unwrap_or_default();
                    match sesp_schema::reference_offsets(record.signature, item.signature, bytes) {
                        Some(offsets) => fields.push((row, offsets)),
                        None => unchecked.push((at, item.signature)),
                    }
                }
                fields
            }
            Err(field) => {
                return Err(problem(format!(
                    "{} has a {} field whose links cannot be checked, so it cannot be copied to another plugin",
                    record.editor_id,
                    text(&field)
                )));
            }
        };
        for (row, offsets) in fields {
            let bytes = record
                .details
                .subrecord_bytes(row)
                .ok_or_else(|| bad("source subrecord unavailable"))?;
            for offset in offsets {
                let raw = read_u32(bytes, offset)?;
                if raw == 0 {
                    continue;
                }
                let Some(key) = identity(context, raw) else {
                    let field = record.details.subrecords[row].signature;
                    if same {
                        unchecked.push((at, field));
                        continue;
                    }
                    return Err(problem(format!(
                        "{} has an invalid link in {}",
                        record.editor_id,
                        text(&field)
                    )));
                };
                record.references.push(Reference {
                    row,
                    offset,
                    raw,
                    target: copies.get(&key).copied(),
                });
            }
        }
    }
    unchecked.dedup();
    Ok(unchecked)
}

/// The file the records go into, before they are added.
struct Base {
    bytes: Vec<u8>,
    name: String,
    /// Source slot to written slot. Unused slots may be missing.
    slots: Vec<Option<u8>>,
    original: Vec<u8>,
    masters: MasterAddition,
}

fn no_masters_added() -> MasterAddition {
    MasterAddition {
        bytes: Vec::new(),
        added: Vec::new(),
        checked: Vec::new(),
        shifted: None,
    }
}

fn new_header(version: f32, masters: &[String], light: bool) -> Vec<u8> {
    let mut payload = b"HEDR\x0c\x00".to_vec();
    payload.extend(version.to_le_bytes());
    payload.extend(0u32.to_le_bytes());
    payload.extend(0x800u32.to_le_bytes());
    for master in masters {
        payload.extend(b"MAST");
        payload.extend(((master.len() + 1) as u16).to_le_bytes());
        payload.extend(master.as_bytes());
        payload.push(0);
        payload.extend(b"DATA\x08\x00");
        payload.extend([0; 8]);
    }
    let mut header = vec![0; RECORD_HEADER_SIZE];
    header[..4].copy_from_slice(b"TES4");
    header[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    // The record version that the Creation Kit for Skyrim SE writes.
    header[20..22].copy_from_slice(&44u16.to_le_bytes());
    if light {
        header[8..12].copy_from_slice(&0x200u32.to_le_bytes());
    }
    header.extend(payload);
    header
}

/// The plugin header's HEDR values and where they are stored.
fn hedr(bytes: &[u8], nodes: &[IndexedNode]) -> io::Result<(sesp_format::HedrFields, usize)> {
    let first = nodes.first().ok_or_else(|| bad("missing plugin header"))?;
    let details = record_details(bytes, first)?;
    let mut found = details
        .subrecords
        .iter()
        .enumerate()
        .filter(|(_, item)| item.signature == *b"HEDR");
    let (Some((row, item)), None) = (found.next(), found.next()) else {
        return Err(bad("plugin must contain exactly one HEDR"));
    };
    let values = sesp_format::decode_hedr(
        details
            .subrecord_bytes(row)
            .ok_or_else(|| bad("HEDR unavailable"))?,
    )?;
    Ok((values, RECORD_HEADER_SIZE + item.payload_offset))
}

/// Masters that the copied records still point to, in the source's order. For an
/// existing plugin, a master it lacks brings the masters that one needs.
fn needed_masters(
    root: &Path,
    picked: &[Picked],
    context: &Plugin,
    destination: Option<&Plugin>,
) -> io::Result<Vec<String>> {
    let mut all = context.masters.clone();
    all.push(context.name.clone());
    let mut needed = HashSet::new();
    for reference in picked.iter().flat_map(|record| &record.references) {
        if reference.target.is_none()
            && let RelativeReference::Slot { plugin, .. } =
                crate::resolve_relative_reference(context, reference.raw)
        {
            needed.insert(plugin.to_lowercase());
        }
    }
    for record in picked.iter().filter(|record| record.overrides) {
        needed.extend(identity(context, record.form_id).map(|(owner, _)| owner));
    }
    if let Some(destination) = destination {
        needed.remove(&destination.name.to_lowercase());
        let present = |name: &str| {
            destination
                .masters
                .iter()
                .any(|master| master.eq_ignore_ascii_case(name))
        };
        // Later masters can need earlier ones, never the other way round.
        for name in all.iter().rev() {
            if needed.contains(&name.to_lowercase()) && !present(name) {
                let (_, plugin) = read_plugin(name.clone(), open_plugin(root, name)?)?;
                needed.extend(plugin.masters.iter().map(|master| master.to_lowercase()));
            }
        }
        needed.remove(&destination.name.to_lowercase());
    }
    Ok(all
        .into_iter()
        .filter(|name| needed.contains(&name.to_lowercase()))
        .collect())
}

#[allow(clippy::too_many_arguments)]
fn prepare_base(
    root: &Path,
    current: &Current,
    context: &Plugin,
    picked: &[Picked],
    target: &CopyTarget,
    version: f32,
    edits: &SessionEdits,
    cancel: &AtomicBool,
) -> io::Result<Base> {
    let mut all = context.masters.clone();
    all.push(context.name.clone());
    let slots = |plugin: &Plugin| -> Vec<Option<u8>> {
        all.iter()
            .map(|name| {
                if plugin.name.eq_ignore_ascii_case(name) {
                    return Some(plugin.masters.len() as u8);
                }
                let mut masters = plugin.masters.iter();
                masters
                    .position(|master| master.eq_ignore_ascii_case(name))
                    .map(|slot| slot as u8)
            })
            .collect()
    };
    match target {
        CopyTarget::Same => Ok(Base {
            bytes: current.bytes().to_vec(),
            name: context.name.clone(),
            slots: slots(context),
            original: current.stored.clone(),
            masters: no_masters_added(),
        }),
        CopyTarget::Existing(name) => {
            let destination = Current::read(root, name, edits, cancel)?;
            let before = destination.bytes();
            let (header, plugin) = read_plugin(name.clone(), Cursor::new(before))?;
            if !name.to_ascii_lowercase().ends_with(".esp") {
                return Err(bad("records can only be copied into an .esp plugin"));
            }
            if plugin.localized
                || header.flags & 0x0004_0000 != 0
                || matches!(
                    crate::resolve_relative_reference(&plugin, 1),
                    RelativeReference::InvalidMasters
                )
            {
                return Err(bad("destination header or master list is unsupported"));
            }
            let required = needed_masters(root, picked, context, Some(&plugin))?;
            let is_master = |name: &String| name.eq_ignore_ascii_case(&plugin.name);
            if required.contains(&context.name) && context.masters.iter().any(is_master) {
                return Err(problem(format!(
                    "{} is a master of {}, so it cannot use records from it",
                    plugin.name, context.name
                )));
            }
            let mut masters = add_missing_masters(root, before, &plugin, &required, cancel)?;
            let bytes = std::mem::take(&mut masters.bytes);
            let (_, plugin) = read_plugin(name.clone(), Cursor::new(&bytes))?;
            Ok(Base {
                slots: slots(&plugin),
                bytes,
                name: plugin.name,
                original: destination.stored,
                masters,
            })
        }
        CopyTarget::New { name, light } => {
            if !valid_new_plugin_name(name) {
                return Err(bad("new plugin name must be a valid ASCII .esp filename"));
            }
            if all.iter().any(|other| other.eq_ignore_ascii_case(name)) {
                return Err(bad("the new plugin needs a different name"));
            }
            if crate::session_state(root, name).is_some() {
                return Err(problem(format!("{name} is already in the plugin list")));
            }
            match fs::symlink_metadata(root.join(name)) {
                Ok(_) => return Err(bad("a plugin with that name already exists in Data")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            let masters = needed_masters(root, picked, context, None)?;
            if masters.iter().any(|master| {
                master.len() > 254
                    || master
                        .bytes()
                        .any(|b| b == 0 || matches!(b, b'/' | b'\\' | b':'))
            }) {
                return Err(bad("a required master has an unsupported filename"));
            }
            let plugin = Plugin {
                name: name.clone(),
                masters,
                localized: false,
            };
            Ok(Base {
                bytes: new_header(version, &plugin.masters, *light),
                name: name.clone(),
                slots: slots(&plugin),
                original: current.stored.clone(),
                masters: no_masters_added(),
            })
        }
    }
}

/// Refuse EditorIDs that are malformed, repeated or already used.
fn check_names(items: &[CopyItem], used: &[(&str, &HashSet<String>)]) -> io::Result<()> {
    let mut seen = HashSet::new();
    for item in items {
        let name = &item.new_editor_id;
        if let Some(reason) = editor_id_problem(name) {
            return Err(problem(format!("invalid EditorID “{name}”: {reason}")));
        }
        let key = name.to_lowercase();
        for (plugin, ids) in used {
            if ids.contains(&key) {
                return Err(problem(format!(
                    "EditorID {name} already exists in {plugin}"
                )));
            }
        }
        if !seen.insert(key) {
            return Err(problem(format!("EditorID {name} is used twice")));
        }
    }
    Ok(())
}

/// FormIDs that name the same records in the written plugin. A record that the plugin
/// has already is refused, so that no version of it is replaced or doubled.
fn override_ids(
    picked: &[Picked],
    context: &Plugin,
    output: &Plugin,
    nodes: &[IndexedNode],
) -> io::Result<Vec<u32>> {
    let mut present: HashSet<_> = nodes
        .iter()
        .skip(1)
        .filter_map(|node| match node.header {
            NodeHeader::Record { form_id, .. } => identity(output, form_id),
            _ => None,
        })
        .collect();
    let mut ids = Vec::with_capacity(picked.len());
    for record in picked {
        let (owner, object_id) =
            identity(context, record.form_id).ok_or_else(|| bad("source FormID is invalid"))?;
        if owner == output.name.to_lowercase() {
            return Err(problem(format!(
                "{} belongs to {}, which cannot override its own record",
                record.editor_id, output.name
            )));
        }
        let slot = output
            .masters
            .iter()
            .position(|master| master.to_lowercase() == owner)
            .ok_or_else(|| bad("destination is missing a required master"))?;
        if !present.insert((owner, object_id)) {
            return Err(problem(format!(
                "{} is already in {}",
                record.editor_id, output.name
            )));
        }
        ids.push(((slot as u32) << 24) | object_id);
    }
    Ok(ids)
}

/// The file with raw copies added to their groups, and where each copy starts.
fn insert(
    base: &[u8],
    nodes: &[IndexedNode],
    picked: &[Picked],
    new_ids: &[u32],
) -> io::Result<(Vec<u8>, Vec<u64>, u32)> {
    struct Block {
        at: usize,
        group: Option<(usize, u32)>,
        records: Vec<usize>,
        size: usize,
    }
    let mut blocks = Vec::new();
    // Blocks that share a position must follow the game's group order.
    for name in SKYRIM_GROUP_ORDER.split_ascii_whitespace() {
        let records: Vec<_> = (0..picked.len())
            .filter(|at| picked[*at].signature == name.as_bytes())
            .collect();
        let Some(first) = records.first() else {
            continue;
        };
        let signature = picked[*first].signature;
        let mut groups = nodes.iter().filter_map(|node| match node.header {
            NodeHeader::Group {
                label,
                group_type: 0,
                total_size,
            } if node.depth == 0 && label == signature => Some((node.offset as usize, total_size)),
            _ => None,
        });
        let group = groups.next();
        if groups.next().is_some() {
            return Err(bad("destination has duplicate record groups"));
        }
        let at = match group {
            Some((offset, size)) => offset
                .checked_add(size as usize)
                .filter(|end| *end <= base.len())
                .ok_or_else(|| bad("destination group bounds invalid"))?,
            None => missing_group_insertion(nodes, signature, base.len())?,
        };
        let size = records
            .iter()
            .map(|at| picked[*at].raw.len())
            .sum::<usize>()
            + if group.is_none() {
                RECORD_HEADER_SIZE
            } else {
                0
            };
        blocks.push(Block {
            at,
            group,
            records,
            size,
        });
    }
    blocks.sort_by_key(|block| block.at);
    let mut output = Vec::with_capacity(base.len() + blocks.iter().map(|b| b.size).sum::<usize>());
    let mut offsets = vec![0u64; picked.len()];
    let mut copied = 0;
    for block in &blocks {
        output.extend(&base[copied..block.at]);
        copied = block.at;
        if block.group.is_none() {
            let size = u32::try_from(block.size).map_err(|_| bad("group too large"))?;
            let mut header = [0u8; RECORD_HEADER_SIZE];
            header[..4].copy_from_slice(b"GRUP");
            header[4..8].copy_from_slice(&size.to_le_bytes());
            header[8..12].copy_from_slice(&picked[block.records[0]].signature);
            output.extend(header);
        }
        for at in &block.records {
            let start = output.len();
            offsets[*at] = start as u64;
            output.extend(&picked[*at].raw);
            output[start + 12..start + 16].copy_from_slice(&new_ids[*at].to_le_bytes());
        }
    }
    output.extend(&base[copied..]);
    for block in &blocks {
        let Some((offset, size)) = block.group else {
            continue;
        };
        let moved: usize = blocks
            .iter()
            .filter(|other| other.at <= offset)
            .map(|other| other.size)
            .sum();
        let size = u32::try_from(size as usize + block.size).map_err(|_| bad("group too large"))?;
        output[offset + moved + 4..offset + moved + 8].copy_from_slice(&size.to_le_bytes());
    }
    let new_groups = blocks.iter().filter(|block| block.group.is_none()).count();
    Ok((output, offsets, new_groups as u32))
}

/// Read the written copies back and compare every field with what was intended.
fn verify(
    output: &[u8],
    expected_nodes: usize,
    items: &[CopyItem],
    picked: &[Picked],
    new_ids: &[u32],
    fields: &[HashMap<usize, Vec<u8>>],
    cancel: &AtomicBool,
) -> io::Result<()> {
    let nodes = index(output, cancel)?;
    if nodes.len() != expected_nodes {
        return Err(bad("copy failed structural verification"));
    }
    for (at, record) in picked.iter().enumerate() {
        check(cancel)?;
        let mut found = nodes.iter().filter(|node| {
            matches!(node.header, NodeHeader::Record { form_id, .. } if form_id == new_ids[at])
        });
        let (Some(node), None) = (found.next(), found.next()) else {
            return Err(bad(
                "a copied record is missing or its FormID is not unique",
            ));
        };
        let written = record_details(output, node)?;
        let same_kind = matches!(node.header, NodeHeader::Record { signature, flags, .. }
            if signature == record.signature && flags == record.flags);
        if !same_kind || written.subrecords.len() != record.details.subrecords.len() {
            return Err(bad("a copied record changed unexpectedly"));
        }
        for (row, item) in record.details.subrecords.iter().enumerate() {
            let name;
            let wanted = if item.signature == *b"EDID" {
                name = [items[at].new_editor_id.as_bytes(), &[0]].concat();
                Some(name.as_slice())
            } else {
                fields[at]
                    .get(&row)
                    .map(Vec::as_slice)
                    .or_else(|| record.details.subrecord_bytes(row))
            };
            if written.subrecords[row].signature != item.signature
                || written.subrecord_bytes(row) != wanted
            {
                return Err(bad("a copied field changed unexpectedly"));
            }
        }
    }
    Ok(())
}

/// Plan copies of several records of one plugin. Nothing is written.
pub fn prepare_records_copy(
    root: &Path,
    items: &[CopyItem],
    target: &CopyTarget,
    edits: &SessionEdits,
    cancel: &AtomicBool,
) -> io::Result<(ExportPlan, CopySummary)> {
    prepare_checked_copy(root, items, target, edits, cancel, None)
}

/// Plan overrides of several records of one plugin in another one. Nothing is written.
pub fn prepare_records_override(
    root: &Path,
    sources: &[DraftSource],
    target: &CopyTarget,
    edits: &SessionEdits,
    cancel: &AtomicBool,
) -> io::Result<(ExportPlan, CopySummary)> {
    let items: Vec<_> = sources
        .iter()
        .map(|source| CopyItem {
            source: source.clone(),
            new_editor_id: String::new(),
        })
        .collect();
    prepare(root, &items, target, edits, cancel, None, true)
}

/// `expected` is the content of a single record as it was shown to the user.
pub(super) fn prepare_checked_copy(
    root: &Path,
    items: &[CopyItem],
    target: &CopyTarget,
    edits: &SessionEdits,
    cancel: &AtomicBool,
    expected: Option<&RecordDetails>,
) -> io::Result<(ExportPlan, CopySummary)> {
    let _timer = crate::logs::timer("prepare copy", "");
    prepare(root, items, target, edits, cancel, expected, false)
}

/// For overrides, the new EditorIDs of the items are ignored.
fn prepare(
    root: &Path,
    items: &[CopyItem],
    target: &CopyTarget,
    edits: &SessionEdits,
    cancel: &AtomicBool,
    expected: Option<&RecordDetails>,
    overrides: bool,
) -> io::Result<(ExportPlan, CopySummary)> {
    let plugin = match items.first() {
        Some(first) if items.len() <= MAX_COPIED_RECORDS => &first.source.plugin,
        _ => return Err(bad("select 1–128 records to copy")),
    };
    let mut places = HashSet::new();
    if items
        .iter()
        .any(|item| item.source.plugin != *plugin || !places.insert(item.source.location.offset))
    {
        return Err(bad("select different records of one plugin"));
    }
    let same = match target {
        CopyTarget::Same => true,
        CopyTarget::Existing(name) => name.eq_ignore_ascii_case(&plugin.name),
        CopyTarget::New { .. } => false,
    };
    let target = if same { &CopyTarget::Same } else { target };
    crate::game_files::check_can_change(match target {
        CopyTarget::Same => &plugin.name,
        CopyTarget::Existing(name) | CopyTarget::New { name, .. } => name,
    })?;
    if same && overrides {
        return Err(bad("choose another plugin for the overrides"));
    }

    let current = Current::read(root, &plugin.name, edits, cancel)?;
    let source = current.bytes();
    let (header, context) = read_plugin(plugin.name.clone(), Cursor::new(source))?;
    if context != *plugin {
        return Err(bad("source plugin header changed; inspect it again"));
    }
    if header.flags & 0x0004_0000 != 0
        || matches!(
            crate::resolve_relative_reference(&context, 1),
            RelativeReference::InvalidMasters
        )
    {
        return Err(bad("unsupported plugin header or master list"));
    }
    if context.localized && !same {
        return Err(problem(format!(
            "{} is localized: its names are stored in separate string files, which cannot be copied to another plugin yet",
            context.name
        )));
    }
    let nodes = index(source, cancel)?;
    let mut sources: Vec<_> = items.iter().map(|item| item.source.clone()).collect();
    if current.edited.is_some() {
        sources = relocate(&sources, &index(&current.stored, cancel)?, &nodes)?;
    }
    let mut picked = Vec::with_capacity(items.len());
    for record in &sources {
        check(cancel)?;
        picked.push(pick(source, &nodes, &context, record)?);
    }
    if expected.is_some_and(|expected| *expected != picked[0].details) {
        return Err(bad("source record contents changed; inspect it again"));
    }
    let unchecked = link(&mut picked, &context, same)?;
    let kept_names: Vec<_>;
    let mut items = items;
    if overrides {
        for record in &mut picked {
            record.overrides = true;
            // The records stay the same, so links to them do too.
            for reference in &mut record.references {
                reference.target = None;
            }
        }
        kept_names = items
            .iter()
            .zip(&picked)
            .map(|(item, record)| CopyItem {
                source: item.source.clone(),
                new_editor_id: record.editor_id.clone(),
            })
            .collect();
        items = &kept_names;
    } else {
        let source_ids = editor_ids(source, &nodes, cancel)?;
        check_names(items, &[(&context.name, &source_ids)])?;
    }

    let version = hedr(source, &nodes)?.0.version;
    let base = prepare_base(
        root, &current, &context, &picked, target, version, edits, cancel,
    )?;
    let nodes = index(&base.bytes, cancel)?;
    if !same && !overrides {
        let ids = editor_ids(&base.bytes, &nodes, cancel)?;
        check_names(items, &[(&base.name, &ids)])?;
    }
    let (header, output_context) = read_plugin(base.name.clone(), Cursor::new(&base.bytes))?;
    let (values, hedr_offset) = hedr(&base.bytes, &nodes)?;
    if values.declared_records_and_groups as usize != nodes.len() - 1 {
        return Err(bad("header record count differs from the structural index"));
    }
    let self_slot = output_context.masters.len() as u32;
    let mut highest = 0;
    for node in nodes.iter().skip(1) {
        if let NodeHeader::Record { form_id, .. } = node.header {
            if form_id & 0x00ff_ffff == 0 || form_id >> 24 > self_slot {
                return Err(bad("destination contains an invalid record FormID"));
            }
            if form_id >> 24 == self_slot {
                highest = highest.max(form_id & 0x00ff_ffff);
            }
        }
    }
    let mut new_ids = Vec::with_capacity(picked.len());
    let mut next = values.next_object_id;
    if overrides {
        new_ids = override_ids(&picked, &context, &output_context, &nodes)?;
    }
    for _ in new_ids.len()..picked.len() {
        let (id, following) =
            allocate_fresh_form_id(self_slot, next, highest, header.flags & 0x200 != 0)?;
        new_ids.push(id);
        highest = id & 0x00ff_ffff;
        next = following;
    }

    let (mut staged, offsets, new_groups) = insert(&base.bytes, &nodes, &picked, &new_ids)?;
    let added = picked.len() as u32 + new_groups;
    let count = values
        .declared_records_and_groups
        .checked_add(added)
        .ok_or_else(|| bad("header count overflow"))?;
    staged[hedr_offset + 4..hedr_offset + 8].copy_from_slice(&count.to_le_bytes());
    staged[hedr_offset + 8..hedr_offset + 12].copy_from_slice(&next.to_le_bytes());

    let mut links = Vec::new();
    let mut fields = Vec::with_capacity(picked.len());
    let mut changes = Vec::new();
    for (at, record) in picked.iter().enumerate() {
        let mut replaced: HashMap<usize, Vec<u8>> = HashMap::new();
        for reference in &record.references {
            let new = match reference.target {
                Some(target) => {
                    links.push(CopiedLink {
                        record: at,
                        target,
                        field: record.details.subrecords[reference.row].signature,
                    });
                    new_ids[target]
                }
                None if same => reference.raw,
                None => {
                    // Slots without a counterpart are only those that nothing uses.
                    let slot = base.slots.get((reference.raw >> 24) as usize);
                    let slot = slot
                        .copied()
                        .flatten()
                        .ok_or_else(|| bad("destination is missing a required master"))?;
                    (u32::from(slot) << 24) | (reference.raw & 0x00ff_ffff)
                }
            };
            let original = record
                .details
                .subrecord_bytes(reference.row)
                .ok_or_else(|| bad("source subrecord unavailable"))?;
            replaced
                .entry(reference.row)
                .or_insert_with(|| original.to_vec())[reference.offset..reference.offset + 4]
                .copy_from_slice(&new.to_le_bytes());
        }
        replaced
            .retain(|row, bytes| record.details.subrecord_bytes(*row) != Some(bytes.as_slice()));
        let mut subrecords: Vec<_> = replaced
            .iter()
            .map(|(row, bytes)| SubrecordChange {
                index: *row,
                signature: record.details.subrecords[*row].signature,
                expected: record
                    .details
                    .subrecord_bytes(*row)
                    .unwrap_or_default()
                    .to_vec(),
                replacement: bytes.clone(),
            })
            .collect();
        subrecords.sort_by_key(|change| change.index);
        fields.push(replaced);
        let editor_id =
            (!overrides).then(|| (record.editor_id.clone(), items[at].new_editor_id.clone()));
        if editor_id.is_none() && subrecords.is_empty() {
            continue;
        }
        changes.push(RecordChange {
            blocks: vec![],
            additions: vec![],
            runs: vec![],
            insertions: vec![],
            offset: offsets[at],
            signature: record.signature,
            form_id: new_ids[at],
            flags: record.flags,
            editor_id,
            subrecords,
        });
    }
    let output = if changes.is_empty() {
        staged
    } else {
        rewrite_records(&staged, &changes, || cancel.load(Ordering::Relaxed))?
    };
    check_size(&output)?;
    let expected_nodes = nodes.len() + added as usize;
    verify(
        &output,
        expected_nodes,
        items,
        &picked,
        &new_ids,
        &fields,
        cancel,
    )?;
    let (_, written) = read_plugin(base.name.clone(), Cursor::new(&output))?;
    if written != output_context {
        return Err(bad("destination master list changed"));
    }
    check(cancel)?;

    let is_new = matches!(target, CopyTarget::New { .. });
    let mut all = context.masters.clone();
    all.push(context.name.clone());
    let reference_slot_map = if same || is_new {
        Vec::new()
    } else {
        all.iter()
            .enumerate()
            .filter_map(|(old, name)| {
                let new = base.slots[old]?;
                (old != usize::from(new)).then(|| (name.clone(), old as u8, new))
            })
            .collect()
    };
    let summary = CopySummary {
        records: picked
            .iter()
            .enumerate()
            .map(|(at, record)| CopiedRecord {
                signature: record.signature,
                old_editor_id: record.editor_id.clone(),
                new_editor_id: items[at].new_editor_id.clone(),
                old_form_id: record.form_id,
                new_form_id: new_ids[at],
            })
            .collect(),
        links,
        masters: output_context.masters.clone(),
        unchecked,
        passed_counter: (!overrides && header.flags & 0x200 != 0 && values.next_object_id > 0xfff)
            .then_some(values.next_object_id),
    };
    let mut included_edits = Vec::new();
    for name in [&context.name, &base.name] {
        if edits.of(name).is_some() {
            included_edits.push(name.clone());
        }
    }
    let missing_masters = missing_among(root, output_context.masters.clone());
    let plan = ExportPlan {
        revision: edits.revision,
        included_edits,
        new_records: if overrides || !is_new {
            new_ids.clone()
        } else {
            Vec::new()
        },
        source_name: if is_new {
            context.name.clone()
        } else {
            base.name.clone()
        },
        name: base.name,
        new_plugin: is_new,
        new_plugin_masters: if is_new {
            output_context.masters
        } else {
            Vec::new()
        },
        count: picked.len(),
        original_size: base.original.len(),
        output_size: output.len(),
        duplicated_form_id: Some(new_ids[0]),
        source: base.original,
        output,
        reference_checks: Vec::new(),
        additional_source: (!same && !is_new).then_some((context.name, current.stored)),
        reference_slot_map,
        added_masters: base.masters.added,
        checked_masters: base.masters.checked,
        shifted_self_slot: base.masters.shifted,
        removed_masters: Vec::new(),
        missing_masters,
    };
    Ok((plan, summary))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft_export::read_source;
    use crate::draft_export::{LinkedRecords, find_linked_records, write_copy};

    fn sub(signature: &[u8; 4], value: &[u8]) -> Vec<u8> {
        let mut bytes = signature.to_vec();
        bytes.extend((value.len() as u16).to_le_bytes());
        bytes.extend(value);
        bytes
    }
    fn link_to(signature: &[u8; 4], raw: u32) -> Vec<u8> {
        sub(signature, &raw.to_le_bytes())
    }
    fn named(name: &str, fields: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = sub(b"EDID", format!("{name}\0").as_bytes());
        bytes.extend(fields.concat());
        bytes
    }
    type Group<'a> = (&'a [u8; 4], Vec<(u32, Vec<u8>)>);
    fn plugin(masters: &[&str], next: u32, groups: &[Group]) -> Vec<u8> {
        let record = |signature: &[u8; 4], id: u32, payload: &[u8]| {
            let mut bytes = vec![0; 24];
            bytes[..4].copy_from_slice(signature);
            bytes[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            bytes[12..16].copy_from_slice(&id.to_le_bytes());
            bytes.extend(payload);
            bytes
        };
        let count: usize = groups.iter().map(|(_, records)| records.len() + 1).sum();
        let mut values = 1.7f32.to_le_bytes().to_vec();
        values.extend((count as u32).to_le_bytes());
        values.extend(next.to_le_bytes());
        let mut header = sub(b"HEDR", &values);
        for master in masters {
            header.extend(sub(b"MAST", format!("{master}\0").as_bytes()));
            header.extend(sub(b"DATA", &[0; 8]));
        }
        let mut bytes = record(b"TES4", 0, &header);
        for (signature, records) in groups {
            let mut content = Vec::new();
            for (id, payload) in records {
                content.extend(record(signature, *id, payload));
            }
            bytes.extend(b"GRUP");
            bytes.extend((content.len() as u32 + 24).to_le_bytes());
            bytes.extend(*signature);
            bytes.extend([0; 12]);
            bytes.extend(content);
        }
        bytes
    }

    /// An outfit in `source.esp`: armor to addon to texture, with a race in `base.esm`.
    struct Fixture {
        _dir: tempfile::TempDir,
        root: std::path::PathBuf,
        out: std::path::PathBuf,
        source: Vec<u8>,
    }
    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let (root, out) = (dir.path().join("Data"), dir.path().join("Output"));
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        fs::write(root.join("base.esm"), plugin(&[], 0x800, &[])).unwrap();
        fs::write(root.join("other.esm"), plugin(&[], 0x800, &[])).unwrap();
        let mut textures = 1u32.to_le_bytes().to_vec();
        textures.extend(4u32.to_le_bytes());
        textures.extend(b"body");
        textures.extend(0x0200_0800u32.to_le_bytes());
        textures.extend(3i32.to_le_bytes());
        let source = plugin(
            &["base.esm", "other.esm"],
            0x810,
            &[
                (b"TXST", vec![(0x0200_0800, named("Skin", &[]))]),
                (
                    b"ARMO",
                    vec![(
                        0x0200_0802,
                        named(
                            "Body",
                            &[link_to(b"RNAM", 0x19), link_to(b"MODL", 0x0200_0801)],
                        ),
                    )],
                ),
                (
                    b"ARMA",
                    vec![(
                        0x0200_0801,
                        named(
                            "Addon",
                            &[
                                link_to(b"RNAM", 0x19),
                                sub(b"MOD3", b"a.nif\0"),
                                sub(b"MO3T", &[9; 24]),
                                sub(b"MO3S", &textures),
                            ],
                        ),
                    )],
                ),
            ],
        );
        fs::write(root.join("source.esp"), &source).unwrap();
        Fixture {
            _dir: dir,
            root,
            out,
            source,
        }
    }
    impl Fixture {
        fn items(&self, file: &str, names: &[(&str, &str)]) -> Vec<CopyItem> {
            let bytes = read_source(&self.root, file, &AtomicBool::new(false)).unwrap();
            let (_, context) = read_plugin(file.into(), Cursor::new(&bytes)).unwrap();
            let nodes = index(&bytes, &AtomicBool::new(false)).unwrap();
            let find = |name: &str| {
                nodes
                    .iter()
                    .skip(1)
                    .find_map(|node| {
                        let NodeHeader::Record {
                            signature,
                            form_id,
                            flags,
                            ..
                        } = node.header
                        else {
                            return None;
                        };
                        let id = record_details(&bytes, node).unwrap().editor_id;
                        (id.as_deref() == Some(name.as_bytes())).then(|| DraftSource {
                            plugin: context.clone(),
                            signature,
                            location: crate::RecordLocation {
                                raw_form_id: form_id,
                                offset: node.offset,
                                flags,
                            },
                        })
                    })
                    .unwrap()
            };
            names
                .iter()
                .map(|(old, new)| CopyItem {
                    source: find(old),
                    new_editor_id: (*new).to_owned(),
                })
                .collect()
        }
        fn plan(
            &self,
            names: &[(&str, &str)],
            target: &CopyTarget,
        ) -> io::Result<(ExportPlan, CopySummary)> {
            let items = self.items("source.esp", names);
            prepare_records_copy(
                &self.root,
                &items,
                target,
                &0.into(),
                &AtomicBool::new(false),
            )
        }
    }
    const OUTFIT: [(&str, &str); 3] =
        [("Body", "Body_B"), ("Addon", "Addon_B"), ("Skin", "Skin_B")];

    /// Every reference of a written record, by EditorID.
    fn references(bytes: &[u8], name: &str) -> Vec<u32> {
        let nodes = index(bytes, &AtomicBool::new(false)).unwrap();
        let (node, details) = nodes
            .iter()
            .skip(1)
            .filter(|node| matches!(node.header, NodeHeader::Record { .. }))
            .map(|node| (node, record_details(bytes, node).unwrap()))
            .find(|(_, details)| details.editor_id.as_deref() == Some(name.as_bytes()))
            .unwrap();
        let NodeHeader::Record { signature, .. } = node.header else {
            unreachable!()
        };
        reference_fields(signature, &details)
            .unwrap()
            .into_iter()
            .flat_map(|(row, offsets)| {
                let bytes = details.subrecord_bytes(row).unwrap().to_vec();
                offsets
                    .into_iter()
                    .map(move |offset| read_u32(&bytes, offset).unwrap())
            })
            .collect()
    }
    fn groups(bytes: &[u8]) -> Vec<[u8; 4]> {
        index(bytes, &AtomicBool::new(false))
            .unwrap()
            .iter()
            .filter_map(|node| match node.header {
                NodeHeader::Group { label, .. } => Some(label),
                _ => None,
            })
            .collect()
    }
    fn new_plugin(name: &str) -> CopyTarget {
        CopyTarget::New {
            name: name.into(),
            light: true,
        }
    }

    #[test]
    fn a_whole_outfit_becomes_a_new_plugin_without_its_source() {
        let fixture = fixture();
        let (plan, summary) = fixture.plan(&OUTFIT, &new_plugin("new.esp")).unwrap();
        // Everything from the source came along, and nothing used the other master.
        assert_eq!(summary.masters, ["base.esm"]);
        assert_eq!(summary.passed_counter, None);
        assert_eq!(plan.new_plugin_masters(), ["base.esm"]);
        assert_eq!(groups(&plan.output), [*b"TXST", *b"ARMO", *b"ARMA"]);
        let ids: Vec<_> = summary.records.iter().map(|r| r.new_form_id).collect();
        assert_eq!(ids, [0x0100_0800, 0x0100_0801, 0x0100_0802]);
        assert_eq!(references(&plan.output, "Body_B"), [0x19, ids[1]]);
        assert_eq!(references(&plan.output, "Addon_B"), [0x19, ids[2]]);
        let link = |record, target, field: &[u8; 4]| CopiedLink {
            record,
            target,
            field: *field,
        };
        assert_eq!(summary.links, [link(0, 1, b"MODL"), link(1, 2, b"MO3S")]);
        let (values, _) = hedr(
            &plan.output,
            &index(&plan.output, &AtomicBool::new(false)).unwrap(),
        )
        .unwrap();
        assert_eq!(
            (values.declared_records_and_groups, values.next_object_id),
            (6, 0x803)
        );
        let copy = fixture.out.join("new.esp");
        write_copy(&fixture.root, &plan, 0, &copy, &AtomicBool::new(false)).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), plan.output);
        assert_eq!(
            fs::read(fixture.root.join("source.esp")).unwrap(),
            fixture.source
        );
    }

    #[test]
    fn a_link_to_a_record_that_stays_behind_keeps_its_target() {
        let fixture = fixture();
        let names = [("Body", "Body_B")];
        let (plan, summary) = fixture.plan(&names, &new_plugin("new.esp")).unwrap();
        assert_eq!(summary.masters, ["base.esm", "source.esp"]);
        assert!(summary.links.is_empty());
        assert_eq!(references(&plan.output, "Body_B"), [0x19, 0x0100_0801]);
    }

    #[test]
    fn copies_inside_one_plugin_link_to_each_other_and_leave_the_originals() {
        let fixture = fixture();
        for target in [CopyTarget::Same, CopyTarget::Existing("SOURCE.esp".into())] {
            let (plan, summary) = fixture.plan(&OUTFIT, &target).unwrap();
            assert!(!plan.is_cross_plugin_copy() && !plan.is_new_plugin());
            let ids: Vec<_> = summary.records.iter().map(|r| r.new_form_id).collect();
            assert_eq!(ids, [0x0200_0810, 0x0200_0811, 0x0200_0812]);
            assert_eq!(references(&plan.output, "Body_B"), [0x19, ids[1]]);
            assert_eq!(references(&plan.output, "Body"), [0x19, 0x0200_0801]);
            assert_eq!(references(&plan.output, "Addon"), [0x19, 0x0200_0800]);
            assert_eq!(groups(&plan.output).len(), 3);
        }
    }

    #[test]
    fn an_existing_plugin_gains_groups_masters_and_translated_links() {
        let fixture = fixture();
        // It lacks base.esm, so its own records move to a new slot.
        let dest = plugin(
            &["other.esm"],
            0x900,
            &[(
                b"ARMO",
                vec![(0x0100_0850, named("Mine", &[link_to(b"TNAM", 0x0100_0850)]))],
            )],
        );
        fs::write(fixture.root.join("dest.esp"), &dest).unwrap();
        let target = CopyTarget::Existing("dest.esp".into());
        let (plan, summary) = fixture.plan(&OUTFIT, &target).unwrap();
        assert_eq!(summary.masters, ["other.esm", "base.esm"]);
        assert_eq!(plan.shifted_self_slot(), Some((1, 2)));
        assert_eq!(groups(&plan.output), [*b"TXST", *b"ARMO", *b"ARMA"]);
        let ids: Vec<_> = summary.records.iter().map(|r| r.new_form_id).collect();
        assert_eq!(ids, [0x0200_0900, 0x0200_0901, 0x0200_0902]);
        assert_eq!(references(&plan.output, "Mine"), [0x0200_0850]);
        assert_eq!(references(&plan.output, "Body_B"), [0x0100_0019, ids[1]]);
        assert_eq!(references(&plan.output, "Addon_B"), [0x0100_0019, ids[2]]);
        // A name used in either plugin is refused.
        for name in ["mine", "ADDON"] {
            let error = fixture.plan(&[("Skin", name)], &target).unwrap_err();
            assert!(error.to_string().contains("already exists"), "{error}");
        }
    }

    #[test]
    fn a_plugin_receives_records_that_already_point_into_it() {
        let fixture = fixture();
        let patch = plugin(
            &["base.esm", "source.esp"],
            0x801,
            &[(
                b"ARMO",
                vec![(
                    0x0200_0800,
                    named(
                        "Patch",
                        &[link_to(b"RNAM", 0x19), link_to(b"MODL", 0x0100_0801)],
                    ),
                )],
            )],
        );
        fs::write(fixture.root.join("patch.esp"), patch).unwrap();
        let items = fixture.items("patch.esp", &[("Patch", "Patch_B")]);
        let (plan, _) = prepare_records_copy(
            &fixture.root,
            &items,
            &CopyTarget::Existing("source.esp".into()),
            &0.into(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(references(&plan.output, "Patch_B"), [0x19, 0x0200_0801]);
        assert!(plan.added_masters().is_empty());
    }

    #[test]
    fn unverified_fields_block_other_plugins_and_are_reported_inside_one() {
        let fixture = fixture();
        let source = plugin(
            &["base.esm"],
            0x810,
            &[(
                b"ARMO",
                vec![(0x0100_0800, named("Scripted", &[sub(b"VMAD", &[5; 9])]))],
            )],
        );
        fs::write(fixture.root.join("source.esp"), source).unwrap();
        let names = [("Scripted", "Scripted_B")];
        let error = fixture.plan(&names, &new_plugin("new.esp")).unwrap_err();
        assert!(error.to_string().contains("VMAD"), "{error}");
        let (_, summary) = fixture.plan(&names, &CopyTarget::Same).unwrap();
        assert_eq!(summary.unchecked, [(0, *b"VMAD")]);
    }

    #[test]
    fn bad_names_selections_and_destinations_are_refused() {
        let fixture = fixture();
        let new = new_plugin("new.esp");
        let long = "x".repeat(129);
        for name in ["", "bad\nname", "갑옷", "Addon", long.as_str()] {
            assert!(fixture.plan(&[("Body", name)], &new).is_err(), "{name}");
        }
        assert!(fixture.plan(&[("Body", "A"), ("Skin", "a")], &new).is_err());
        assert!(fixture.plan(&[("Body", "A"), ("Body", "B")], &new).is_err());
        assert!(fixture.plan(&[], &new).is_err());
        for name in ["source.esp", "base.esm", "other.esm", "CON.esp", "a/b.esp"] {
            assert!(fixture.plan(&OUTFIT, &new_plugin(name)).is_err(), "{name}");
        }
        for name in ["base.esm", "missing.esp"] {
            let target = CopyTarget::Existing(name.into());
            assert!(fixture.plan(&OUTFIT, &target).is_err(), "{name}");
        }
        let items = fixture.items("source.esp", &OUTFIT);
        let cancel = AtomicBool::new(true);
        let stopped = prepare_records_copy(&fixture.root, &items, &new, &0.into(), &cancel);
        assert_eq!(stopped.unwrap_err().kind(), io::ErrorKind::Interrupted);
        let mut moved = items.clone();
        moved[1].source.location.offset += 1;
        let cancel = AtomicBool::new(false);
        assert!(prepare_records_copy(&fixture.root, &moved, &new, &0.into(), &cancel).is_err());
        let mut many = items.clone();
        many.resize(MAX_COPIED_RECORDS + 1, items[0].clone());
        assert!(prepare_records_copy(&fixture.root, &many, &new, &0.into(), &cancel).is_err());
    }

    #[test]
    fn used_editor_ids_are_listed_in_lowercase() {
        let fixture = fixture();
        let ids = plugin_editor_ids(
            &fixture.root,
            "source.esp",
            &0.into(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(ids.len(), 3);
        assert!(ids.contains("addon"));
    }

    fn linked(fixture: &Fixture, names: &[&str]) -> io::Result<LinkedRecords> {
        let names: Vec<_> = names.iter().map(|name| (*name, "")).collect();
        let sources: Vec<_> = fixture
            .items("source.esp", &names)
            .into_iter()
            .map(|item| item.source)
            .collect();
        find_linked_records(&fixture.root, &sources, &0.into(), &AtomicBool::new(false))
    }
    fn found(linked: &LinkedRecords) -> Vec<(&str, &[usize])> {
        linked
            .records
            .iter()
            .map(|record| (record.editor_id.as_str(), record.from.as_slice()))
            .collect()
    }

    #[test]
    fn linked_records_are_found_through_each_other() {
        let fixture = fixture();
        let all = linked(&fixture, &["Body"]).unwrap();
        assert_eq!(found(&all), [("Addon", &[0][..]), ("Skin", &[1])]);
        assert!(all.skipped.is_empty());
        // What is selected already is not found again.
        let rest = linked(&fixture, &["Body", "Addon"]).unwrap();
        assert_eq!(found(&rest), [("Skin", &[1][..])]);
        assert!(linked(&fixture, &["Skin"]).unwrap().records.is_empty());

        // The found records can be copied together, with every link kept.
        let mut items = fixture.items("source.esp", &[("Body", "Body_B")]);
        items.extend(all.records.into_iter().map(|record| CopyItem {
            new_editor_id: format!("{}_B", record.editor_id),
            source: record.source,
        }));
        let stop = AtomicBool::new(false);
        let (_, summary) =
            prepare_records_copy(&fixture.root, &items, &CopyTarget::Same, &0.into(), &stop)
                .unwrap();
        assert_eq!((summary.records.len(), summary.links.len()), (3, 2));
        let sources: Vec<_> = items.into_iter().map(|item| item.source).collect();
        stop.store(true, Ordering::Relaxed);
        assert_eq!(
            find_linked_records(&fixture.root, &sources, &0.into(), &stop)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
    }

    #[test]
    fn linked_records_that_cannot_be_copied_are_explained() {
        let fixture = fixture();
        let to = |ids: &[u32]| {
            ids.iter()
                .map(|id| link_to(b"MODL", *id))
                .collect::<Vec<_>>()
        };
        let write = |masters: &[&str], armor: &[(u32, Vec<u8>)], addons: &[(u32, Vec<u8>)]| {
            let bytes = plugin(
                masters,
                0xC00,
                &[(b"ARMO", armor.to_vec()), (b"ARMA", addons.to_vec())],
            );
            fs::write(fixture.root.join("source.esp"), bytes).unwrap();
        };
        // An override, a missing record, one without a name and a doubled FormID.
        write(
            &["base.esm"],
            &[
                (
                    0x0100_0800,
                    named("One", &to(&[0x801, 0x0100_0999, 0x0100_0803])),
                ),
                (0x0100_0801, named("Two", &to(&[0x0100_0804, 0x0100_0805]))),
            ],
            &[
                (0x801, named("Override", &[])),
                (0x0100_0803, vec![]),
                (0x0100_0804, named("Double", &[])),
                (0x0100_0804, named("Double2", &[])),
                (0x0100_0805, named("Shared", &[])),
            ],
        );
        let result = linked(&fixture, &["One", "Two"]).unwrap();
        assert_eq!(found(&result), [("Shared", &[1][..])]);
        assert_eq!(result.skipped.len(), 2);
        assert!(
            result.skipped[0].starts_with("01000803: ")
                && result.skipped[0].contains("no EditorID")
        );
        assert!(result.skipped[1].starts_with("01000804: several"));

        // One addon used twice is listed once, with both users.
        write(
            &[],
            &[
                (0x800, named("One", &to(&[0x805, 0x805]))),
                (0x801, named("Two", &to(&[0x805]))),
            ],
            &[(0x805, named("Shared", &[]))],
        );
        assert_eq!(
            found(&linked(&fixture, &["One", "Two"]).unwrap()),
            [("Shared", &[0, 1][..])]
        );

        // The limit counts the selected and the found records together.
        let ids: Vec<u32> = (0x900..0x980).collect();
        let addons: Vec<_> = ids
            .iter()
            .map(|id| (*id, named(&format!("A{id:X}"), &[])))
            .collect();
        write(&[], &[(0x800, named("One", &to(&ids[1..])))], &addons);
        assert_eq!(linked(&fixture, &["One"]).unwrap().records.len(), 127);
        write(&[], &[(0x800, named("One", &to(&ids)))], &addons);
        let error = linked(&fixture, &["One"]).unwrap_err().to_string();
        assert!(error.contains("more than 128"), "{error}");
        assert!(
            find_linked_records(&fixture.root, &[], &0.into(), &AtomicBool::new(false)).is_err()
        );
    }

    fn override_plan(
        fixture: &Fixture,
        names: &[&str],
        target: &CopyTarget,
    ) -> io::Result<(ExportPlan, CopySummary)> {
        let names: Vec<_> = names.iter().map(|name| (*name, "")).collect();
        let items = fixture.items("source.esp", &names);
        let sources: Vec<_> = items.into_iter().map(|item| item.source).collect();
        let stop = AtomicBool::new(false);
        prepare_records_override(&fixture.root, &sources, target, &0.into(), &stop)
    }
    fn into(name: &str) -> CopyTarget {
        CopyTarget::Existing(name.into())
    }

    #[test]
    fn overrides_keep_their_identity_in_a_new_plugin() {
        let fixture = fixture();
        let names = ["Body", "Addon", "Skin"];
        let (plan, summary) = override_plan(&fixture, &names, &new_plugin("patch.esp")).unwrap();
        // The source is needed because it owns the records; other.esm is not used.
        assert_eq!(summary.masters, ["base.esm", "source.esp"]);
        let ids: Vec<_> = summary.records.iter().map(|r| r.new_form_id).collect();
        assert_eq!(ids, [0x0100_0802, 0x0100_0801, 0x0100_0800]);
        assert!(summary.links.is_empty());
        for record in &summary.records {
            assert_eq!(record.old_editor_id, record.new_editor_id);
        }
        // Links still name the same records, through the new master slots.
        assert_eq!(references(&plan.output, "Body"), [0x19, 0x0100_0801]);
        assert_eq!(references(&plan.output, "Addon"), [0x19, 0x0100_0800]);
        let nodes = index(&plan.output, &AtomicBool::new(false)).unwrap();
        let (values, _) = hedr(&plan.output, &nodes).unwrap();
        // No ID of the new plugin itself was used.
        assert_eq!(
            (values.declared_records_and_groups, values.next_object_id),
            (6, 0x800)
        );
        let copy = fixture.out.join("patch.esp");
        write_copy(&fixture.root, &plan, 0, &copy, &AtomicBool::new(false)).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), plan.output);
        assert_eq!(
            fs::read(fixture.root.join("source.esp")).unwrap(),
            fixture.source
        );
    }

    #[test]
    fn overrides_join_an_existing_plugin_once() {
        let fixture = fixture();
        let own = (0x0100_0800, named("Mine", &[link_to(b"RNAM", 0x19)]));
        let patch = plugin(&["base.esm"], 0x801, &[(b"ARMO", vec![own])]);
        fs::write(fixture.root.join("patch.esp"), &patch).unwrap();
        let (plan, summary) = override_plan(&fixture, &["Body"], &into("patch.esp")).unwrap();
        // The source needs other.esm, so both are added and the patch's own slot moves.
        assert_eq!(summary.masters, ["base.esm", "other.esm", "source.esp"]);
        assert_eq!(plan.shifted_self_slot(), Some((1, 3)));
        assert_eq!(summary.records[0].new_form_id, 0x0200_0802);
        assert_eq!(references(&plan.output, "Body"), [0x19, 0x0200_0801]);
        assert_eq!(references(&plan.output, "Mine"), [0x19]);

        // The slots are now the same as in the source, so nothing has to be rewritten.
        fs::write(fixture.root.join("patch.esp"), &plan.output).unwrap();
        let (again, _) = override_plan(&fixture, &["Skin"], &into("patch.esp")).unwrap();
        assert_eq!(groups(&again.output), [*b"TXST", *b"ARMO"]);
        // A record that is there already is not replaced.
        let error = override_plan(&fixture, &["Skin", "Body"], &into("patch.esp"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("Body is already in patch.esp"), "{error}");
    }

    #[test]
    fn an_override_of_a_masters_record_needs_only_that_master() {
        let fixture = fixture();
        let bytes = plugin(
            &["base.esm", "other.esm"],
            0x800,
            &[(b"TXST", vec![(0x0100_0900, named("Theirs", &[]))])],
        );
        fs::write(fixture.root.join("source.esp"), bytes).unwrap();
        let (plan, summary) =
            override_plan(&fixture, &["Theirs"], &new_plugin("patch.esp")).unwrap();
        assert_eq!(summary.masters, ["other.esm"]);
        assert_eq!(summary.records[0].old_form_id, 0x0100_0900);
        assert_eq!(summary.records[0].new_form_id, 0x900);
        assert_eq!(plan.new_plugin_masters(), ["other.esm"]);
    }

    #[test]
    fn impossible_overrides_are_refused() {
        let fixture = fixture();
        let refused = |names: &[&str], target: &CopyTarget| {
            override_plan(&fixture, names, target)
                .unwrap_err()
                .to_string()
        };
        for target in [CopyTarget::Same, into("Source.esp")] {
            assert!(refused(&["Body"], &target).contains("another plugin"));
        }
        assert!(refused(&["Body", "Body"], &new_plugin("patch.esp")).contains("different"));

        // A plugin cannot depend on one that depends on it, or override its own record.
        fs::write(fixture.root.join("early.esp"), plugin(&[], 0x800, &[])).unwrap();
        let bytes = plugin(
            &["early.esp"],
            0x810,
            &[(
                b"TXST",
                vec![
                    (0x0100_0800, named("Own", &[])),
                    (0x0000_0900, named("Theirs", &[])),
                ],
            )],
        );
        fs::write(fixture.root.join("source.esp"), bytes).unwrap();
        assert!(refused(&["Own"], &into("early.esp")).contains("early.esp is a master of"));
        assert!(refused(&["Theirs"], &into("early.esp")).contains("belongs to early.esp"));

        // Two records with one FormID cannot both be the override.
        let twice = vec![(0x800, named("A", &[])), (0x800, named("B", &[]))];
        let bytes = plugin(&[], 0x810, &[(b"TXST", twice)]);
        fs::write(fixture.root.join("source.esp"), bytes).unwrap();
        assert!(refused(&["A", "B"], &new_plugin("patch.esp")).contains("already in"));

        // Names in string files would be lost.
        let mut bytes = plugin(&[], 0x810, &[(b"TXST", vec![(0x800, named("A", &[]))])]);
        bytes[8] = 0x80;
        fs::write(fixture.root.join("source.esp"), bytes).unwrap();
        assert!(refused(&["A"], &new_plugin("patch.esp")).contains("string files"));
    }

    #[test]
    fn a_light_plugin_with_a_counter_above_its_range_can_be_copied_into() {
        let fixture = fixture();
        // Like a plugin that was compacted for ESL: a high counter and an INTV field.
        let light = |bytes: &[u8]| {
            let mut bytes = bytes.to_vec();
            let end = 24 + read_u32(&bytes, 4).unwrap() as usize;
            bytes.splice(end..end, sub(b"INTV", &1u32.to_le_bytes()));
            bytes[4..8].copy_from_slice(&(end as u32 - 14).to_le_bytes());
            bytes[8..12].copy_from_slice(&0x200u32.to_le_bytes());
            bytes[38..42].copy_from_slice(&0x1306u32.to_le_bytes());
            bytes
        };
        fs::write(fixture.root.join("source.esp"), light(&fixture.source)).unwrap();
        let (plan, summary) = fixture.plan(&OUTFIT, &CopyTarget::Same).unwrap();
        let ids: Vec<_> = summary.records.iter().map(|r| r.new_form_id).collect();
        assert_eq!(ids, [0x0200_0803, 0x0200_0804, 0x0200_0805]);
        assert_eq!(summary.passed_counter, Some(0x1306));
        let next = |bytes: &[u8]| {
            let nodes = index(bytes, &AtomicBool::new(false)).unwrap();
            hedr(bytes, &nodes).unwrap().0.next_object_id
        };
        // The counter never goes back, and the copy can be copied into again.
        assert_eq!(next(&plan.output), 0x1306);
        fs::write(fixture.root.join("source.esp"), &plan.output).unwrap();
        let (_, summary) = fixture
            .plan(&[("Skin", "Skin_C")], &CopyTarget::Same)
            .unwrap();
        assert_eq!(summary.records[0].new_form_id, 0x0200_0806);

        // Masters are added before INTV, as in every plugin with that field.
        let patch = light(&plugin(&["base.esm"], 0x800, &[]));
        fs::write(fixture.root.join("patch.esp"), patch).unwrap();
        let (plan, summary) = override_plan(&fixture, &["Skin"], &into("patch.esp")).unwrap();
        assert_eq!(summary.masters, ["base.esm", "other.esm", "source.esp"]);
        let nodes = index(&plan.output, &AtomicBool::new(false)).unwrap();
        let header = record_details(&plan.output, &nodes[0]).unwrap();
        let fields: Vec<_> = header
            .subrecords
            .iter()
            .map(|item| item.signature)
            .collect();
        assert_eq!(fields.first(), Some(b"HEDR"));
        assert_eq!(fields.last(), Some(b"INTV"));
        assert_eq!(fields.iter().filter(|field| *field == b"MAST").count(), 3);
        assert_eq!(
            header.subrecord_bytes(fields.len() - 1),
            Some(&[1, 0, 0, 0][..])
        );

        // A full light range is an error, not a wrapped or reused ID.
        let full = plugin(&[], 0x1306, &[(b"TXST", vec![(0xFFF, named("Skin", &[]))])]);
        fs::write(fixture.root.join("source.esp"), light(&full)).unwrap();
        let error = fixture
            .plan(&[("Skin", "Skin_B")], &CopyTarget::Same)
            .unwrap_err()
            .to_string();
        assert!(error.contains("no free object ID"), "{error}");
    }

    use crate::{
        SessionState,
        draft::DraftWorkspace,
        draft_export::{check_for_session, save_over_original, save_plugins, save_session_plugin},
        inspect_plugin, session_marks, session_plugins, session_state,
    };

    /// A fixture with a session, as the app uses it.
    struct Session {
        fixture: Fixture,
        work: DraftWorkspace,
        stop: AtomicBool,
    }
    impl Session {
        fn new() -> Self {
            Self {
                fixture: fixture(),
                work: DraftWorkspace::default(),
                stop: AtomicBool::new(false),
            }
        }
        fn root(&self) -> &Path {
            &self.fixture.root
        }
        fn copy(
            &self,
            from: &str,
            names: &[(&str, &str)],
            target: &CopyTarget,
        ) -> io::Result<(ExportPlan, CopySummary)> {
            let edits = self.work.session_edits().unwrap();
            let items = self.fixture.items(from, names);
            prepare_records_copy(self.root(), &items, target, &edits, &self.stop)
        }
        fn apply(&mut self, plan: &ExportPlan) -> io::Result<crate::SessionPlugin> {
            check_for_session(&self.fixture.root, plan, &self.stop)?;
            self.work
                .apply_plan(&self.fixture.root, plan, "copied".into())
        }
        fn add(&mut self, from: &str, names: &[(&str, &str)], target: &CopyTarget) -> CopySummary {
            let (plan, summary) = self.copy(from, names, target).unwrap();
            self.apply(&plan).unwrap();
            summary
        }
        fn rename(&mut self, file: &str, name: &str, new: &str) {
            let source = self.fixture.items(file, &[(name, "")]).remove(0).source;
            let snapshot = crate::draft::read_editor_id(self.root(), &source, &self.stop).unwrap();
            let proposal = self.work.propose(snapshot.clone(), new.into()).unwrap();
            self.work.apply(&proposal, &snapshot).unwrap();
        }
        fn save(&self, name: &str) -> io::Result<crate::draft_export::SavedPlugin> {
            let edits = self.work.session_edits().unwrap();
            let backups = Some(self.fixture.out.as_path());
            save_session_plugin(self.root(), name, &edits, backups, &self.stop)
        }
        fn bytes(&self, name: &str) -> Vec<u8> {
            read_source(self.root(), name, &self.stop).unwrap()
        }
        fn disk(&self, name: &str) -> Vec<u8> {
            fs::read(self.root().join(name)).unwrap()
        }
        fn state(&self, name: &str) -> Option<SessionState> {
            session_state(self.root(), name)
        }
    }

    #[test]
    fn a_new_plugin_lives_in_memory_until_it_is_saved() {
        let mut session = Session::new();
        let path = session.root().join("patch.esp");
        let (plan, _) = session
            .copy("source.esp", &OUTFIT, &new_plugin("patch.esp"))
            .unwrap();
        let added = session.apply(&plan).unwrap();
        assert_eq!(added.plugin.masters, ["base.esm"]);
        assert_eq!(added.state, SessionState::New);
        assert_eq!(session_plugins(session.root()).unwrap(), [added]);
        assert!(!path.exists());
        assert_eq!(session.state("PATCH.esp"), Some(SessionState::New));
        // It reads like a file, its name is taken, and an old plan no longer applies.
        let records = |session: &Session| {
            let found = inspect_plugin(session.root(), "patch.esp", &session.stop);
            found.unwrap().records
        };
        assert_eq!(records(&session), 4);
        assert!(session.apply(&plan).is_err());
        let error = session
            .copy("source.esp", &OUTFIT, &new_plugin("Patch.esp"))
            .unwrap_err();
        assert!(error.to_string().contains("already in the plugin list"));

        // More records can be added, from another plugin and from itself.
        let more = |fixture: &Fixture, work: &DraftWorkspace| {
            let source = fixture
                .items("source.esp", &[("Body", "")])
                .remove(0)
                .source;
            let edits = work.session_edits().unwrap();
            let stop = AtomicBool::new(false);
            prepare_records_override(&fixture.root, &[source], &into("patch.esp"), &edits, &stop)
                .unwrap()
                .0
        };
        let plan = more(&session.fixture, &session.work);
        let out = session.fixture.out.clone();
        assert!(save_over_original(session.root(), &plan, 1, &out, &session.stop).is_err());
        let updated = session.apply(&plan).unwrap();
        assert_eq!(
            updated.plugin.masters,
            ["base.esm", "other.esm", "source.esp"]
        );
        session.add("patch.esp", &[("Skin_B", "Skin_C")], &CopyTarget::Same);
        assert_eq!(records(&session), 6);
        assert!(!path.exists());

        // Saving writes exactly what was in memory, and then the file is used.
        let expected = session.bytes("patch.esp");
        let saved = session.save("patch.esp").unwrap();
        assert_eq!((saved.path, saved.backup), (path, None));
        assert_eq!(session.disk("patch.esp"), expected);
        assert_eq!(session.state("patch.esp"), None);
        assert_eq!(records(&session), 6);
        assert!(session.save("patch.esp").is_err());
        assert_eq!(session.disk("source.esp"), session.fixture.source);
    }

    #[test]
    fn copies_include_edits_and_undo_brings_everything_back() {
        let mut session = Session::new();
        let own = (0x0100_0800, named("Mine", &[link_to(b"RNAM", 0x19)]));
        let patch = plugin(&["base.esm"], 0x801, &[(b"ARMO", vec![own])]);
        fs::write(session.root().join("patch.esp"), &patch).unwrap();
        session.rename("source.esp", "Skin", "SkinLonger");
        session.rename("patch.esp", "Mine", "MineEdited");
        assert_eq!(session.work.len(), 2);

        // The edited name of the source is taken, and found by its new name.
        let edits = session.work.session_edits().unwrap();
        let ids = plugin_editor_ids(session.root(), "source.esp", &edits, &session.stop).unwrap();
        assert!(ids.contains("skinlonger") && !ids.contains("skin"));
        let taken = [("Body", "SkinLonger")];
        assert!(
            session
                .copy("source.esp", &taken, &CopyTarget::Same)
                .is_err()
        );
        let sources: Vec<_> = session
            .fixture
            .items("source.esp", &[("Body", "")])
            .into_iter()
            .map(|item| item.source)
            .collect();
        let linked = find_linked_records(session.root(), &sources, &edits, &session.stop).unwrap();
        assert_eq!(found(&linked), [("Addon", &[0][..]), ("SkinLonger", &[1])]);
        // Linked records are named by where they are stored, so they can be copied.
        let skin = session
            .fixture
            .items("source.esp", &[("Skin", "")])
            .remove(0);
        assert_eq!(linked.records[1].source, skin.source);

        let summary = session.add("source.esp", &OUTFIT, &into("patch.esp"));
        assert!(
            summary
                .records
                .iter()
                .any(|it| it.old_editor_id == "SkinLonger")
        );
        // Only the changed plugin takes its edits in; the source keeps its own.
        assert_eq!(session.work.len(), 1);
        assert_eq!(session.state("patch.esp"), Some(SessionState::Changed));
        assert_eq!(session.state("source.esp"), None);
        assert_eq!(
            references(&session.bytes("patch.esp"), "MineEdited"),
            [0x19]
        );
        assert_eq!(session.disk("patch.esp"), patch);
        let step = session.work.plugin_steps().next().unwrap();
        assert_eq!(
            (step.note.as_str(), step.included_edits().count()),
            ("copied", 1)
        );
        let context = session_plugins(session.root()).unwrap().remove(0).plugin;
        let marks = session_marks(session.root(), &context);
        let mut ids: Vec<_> = summary.records.iter().map(|it| it.new_form_id).collect();
        ids.push(0x0100_0800);
        assert_eq!(marks, ids.into_iter().collect());

        // A second copy, an edit in between, and all the way back.
        session.rename("patch.esp", "Body_B", "Body_Edited");
        let edited = session.work.len();
        session.add("patch.esp", &[("Skin_B", "Skin_C")], &CopyTarget::Same);
        let last = session.bytes("patch.esp");
        assert_eq!(references(&last, "Body_Edited").len(), 2);
        assert_eq!(session.work.len(), edited - 1);
        assert!(session.work.undo().unwrap());
        assert_eq!(session.work.len(), edited);
        assert_ne!(session.bytes("patch.esp"), last);
        session.work.step_to(2).unwrap();
        assert_eq!(session.state("patch.esp"), None);
        assert_eq!(
            (session.work.len(), session.bytes("patch.esp")),
            (2, patch.clone())
        );
        session.work.step_to(5).unwrap();
        assert_eq!(session.bytes("patch.esp"), last);
        assert_eq!(
            session
                .work
                .history()
                .iter()
                .filter(|it| it.plugin.is_some())
                .count(),
            2
        );
        assert_eq!(session.disk("patch.esp"), patch);
        assert_eq!(session.disk("source.esp"), session.fixture.source);
    }

    #[test]
    fn several_plugins_are_saved_in_an_order_that_works() {
        let mut session = Session::new();
        session.add("source.esp", &OUTFIT, &new_plugin("base-copy.esp"));
        let item = session.fixture.items("base-copy.esp", &[("Skin_B", "")]);
        let sources: Vec<_> = item.into_iter().map(|item| item.source).collect();
        let edits = session.work.session_edits().unwrap();
        let target = new_plugin("addition.esp");
        let (plan, _) =
            prepare_records_override(session.root(), &sources, &target, &edits, &session.stop)
                .unwrap();
        let added = session.apply(&plan).unwrap();
        assert!(added.plugin.masters.contains(&"base-copy.esp".to_owned()));
        // Only edited, never copied into.
        session.rename("source.esp", "Skin", "SkinEdited");
        let save = |names: &[&str]| {
            let names: Vec<_> = names.iter().map(|name| name.to_string()).collect();
            let edits = session.work.session_edits().unwrap();
            let backups = Some(session.fixture.out.as_path());
            save_plugins(session.root(), &names, &edits, backups, &session.stop)
        };
        // Without the new plugin it needs, a plugin is not saved.
        let alone = save(&["addition.esp"]).remove(0).1.unwrap_err();
        assert!(alone.to_string().contains("Save base-copy.esp first"));
        let results = save(&["addition.esp", "source.esp", "base-copy.esp", "none.esp"]);
        let order: Vec<_> = results
            .iter()
            .map(|(name, result)| (name.as_str(), result.is_ok()))
            .collect();
        assert_eq!(
            order,
            [
                ("source.esp", true),
                ("base-copy.esp", true),
                ("addition.esp", true),
                ("none.esp", false)
            ]
        );
        let backup = results[0].1.as_ref().unwrap().backup.clone();
        assert_eq!(fs::read(backup.unwrap()).unwrap(), session.fixture.source);
        assert_ne!(session.disk("source.esp"), session.fixture.source);
        assert!(session_plugins(session.root()).unwrap().is_empty());
    }

    #[test]
    fn a_backup_is_restored_as_a_step_that_can_be_undone() {
        use crate::draft_export::{RestoredAs, list_backups, prepare_restore};
        let mut session = Session::new();
        let root = session.root().to_owned();
        let out = session.fixture.out.clone();
        let original = session.fixture.source.clone();
        let restore = |session: &Session, at: usize| {
            let backups = list_backups(&out, "SOURCE.esp").unwrap();
            let edits = session.work.session_edits().unwrap();
            prepare_restore(&root, "source.esp", &backups[at], &edits, &session.stop)
        };
        session.rename("source.esp", "Body", "BodyEdited");
        session.add("source.esp", &[("Skin", "Skin_B")], &CopyTarget::Same);
        session.save("source.esp").unwrap();
        session.work.forget_plugin("source.esp").unwrap();
        let saved = session.disk("source.esp");

        // One more edit, which the backup takes the place of.
        session.rename("source.esp", "Addon", "AddonEdited");
        let plan = restore(&session, 0).unwrap();
        let changes = &plan.changes;
        assert_eq!((changes.removed, changes.changed, changes.added), (1, 2, 0));
        assert!(!changes.identical && changes.header_differs);
        assert_eq!(changes.masters_now, changes.masters_then);
        assert_eq!(changes.replaced_edits, 1);
        let records = changes.records.iter();
        let listed: Vec<_> = records
            .map(|record| (record.what, record.editor_id.as_deref().unwrap()))
            .collect();
        assert_eq!(
            listed,
            [
                (RestoredAs::Removed, "Skin_B"),
                (RestoredAs::Changed, "Addon"),
                (RestoredAs::Changed, "Body"),
            ]
        );
        let note = || "restored".to_owned();
        session.work.apply_restore(&root, &plan, note()).unwrap();
        assert_eq!(session.bytes("source.esp"), original);
        assert_eq!(session.disk("source.esp"), saved);
        assert_eq!(session.state("source.esp"), Some(SessionState::Changed));
        assert!(session.work.is_empty());
        let step = session.work.plugin_steps().next().unwrap();
        assert_eq!(step.included_edits().count(), 0);
        // Compared with the file, only the renamed record differs.
        let context = session_plugins(&root).unwrap().remove(0).plugin;
        assert_eq!(session_marks(&root, &context), [0x0200_0802].into());
        // The same plan does not apply twice, and the same content is no change.
        let again = session.work.apply_restore(&root, &plan, note());
        assert!(again.unwrap_err().to_string().contains("pick the backup"));
        let plan = restore(&session, 0).unwrap();
        assert!(plan.changes.identical && plan.changes.records.is_empty());
        assert!(session.work.apply_restore(&root, &plan, note()).is_err());

        // Undo brings the saved version and the edit back, and redo the backup.
        assert!(session.work.undo().unwrap());
        assert_eq!(session.bytes("source.esp"), saved);
        assert_eq!((session.state("source.esp"), session.work.len()), (None, 1));
        assert!(session.work.redo().unwrap());
        assert!(session.work.is_empty());
        // Saving keeps a backup of the version that was replaced.
        session.save("source.esp").unwrap();
        session.work.forget_plugin("source.esp").unwrap();
        assert_eq!(session.disk("source.esp"), original);
        assert_eq!(list_backups(&out, "source.esp").unwrap().len(), 2);
        let plan = restore(&session, 0).unwrap();
        assert_eq!((plan.changes.added, plan.changes.changed), (1, 1));

        // A damaged backup, a missing master and cancelling change nothing.
        session.stop.store(true, Ordering::Relaxed);
        assert!(restore(&session, 0).is_err());
        session.stop.store(false, Ordering::Relaxed);
        fs::rename(root.join("other.esm"), root.join("gone.esm")).unwrap();
        let error = restore(&session, 0).unwrap_err().to_string();
        assert!(error.contains("needs other.esm"), "{error}");
        fs::rename(root.join("gone.esm"), root.join("other.esm")).unwrap();
        let directory = out.join("SESPstudio").join("backups");
        for file in fs::read_dir(directory).unwrap() {
            let cut = &original[..original.len() - 5];
            fs::write(file.unwrap().path(), cut).unwrap();
        }
        assert!(restore(&session, 0).is_err());
        assert_eq!(session.state("source.esp"), None);
    }

    #[test]
    fn a_changed_plugin_is_saved_with_a_backup() {
        let mut session = Session::new();
        session.add("source.esp", &[("Skin", "Skin_B")], &CopyTarget::Same);
        session.rename("source.esp", "Skin_B", "Renamed");
        let original = session.fixture.source.clone();
        let edits = session.work.session_edits().unwrap();
        let root = session.root().to_owned();
        let without = save_session_plugin(&root, "source.esp", &edits, None, &session.stop);
        assert!(without.unwrap_err().to_string().contains("no backup"));

        // Another program wrote the file meanwhile: nothing is lost on either side.
        let mut other = original.clone();
        *other.last_mut().unwrap() ^= 1;
        fs::write(root.join("source.esp"), &other).unwrap();
        let error = session.save("source.esp").unwrap_err();
        assert!(error.to_string().contains("another program"), "{error}");
        assert_eq!(session.disk("source.esp"), other);
        assert_eq!(session.state("source.esp"), Some(SessionState::Changed));
        fs::write(root.join("source.esp"), &original).unwrap();

        session.stop.store(true, Ordering::Relaxed);
        assert!(session.save("source.esp").is_err());
        session.stop.store(false, Ordering::Relaxed);
        assert_eq!(session.disk("source.esp"), original);

        let saved = session.save("source.esp").unwrap();
        assert_eq!(fs::read(saved.backup.unwrap()).unwrap(), original);
        let written = session.disk("source.esp");
        let nodes = index(&written, &session.stop).unwrap();
        assert!(
            editor_ids(&written, &nodes, &session.stop)
                .unwrap()
                .contains("renamed")
        );
        assert_eq!(session.state("source.esp"), None);
        // The old undo steps belong to the old file.
        assert!(session.work.undo().is_ok());
        assert!(session.work.undo().is_err());
        session.work.forget_plugin("source.esp").unwrap();
        assert!(!session.work.can_undo() && !session.work.can_redo());
        let left = fs::read_dir(&root).unwrap();
        let mut names = left.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        assert!(!names.any(|name| name.contains("sesp-save")));
    }

    const LIMIT: usize = crate::draft_export::MAX_SOURCE as usize;

    /// Fill `source.esp` with other records until the file has exactly this size.
    fn pad(session: &Session, size: usize) -> Vec<u8> {
        let mut bytes = session.fixture.source.clone();
        let mut left = size - bytes.len() - 24;
        bytes.extend(b"GRUP");
        bytes.extend((left as u32 + 24).to_le_bytes());
        bytes.extend(b"MISC");
        bytes.extend([0; 12]);
        let mut id = 0x0200_5000_u32;
        while left > 0 {
            // A record header and a field header take 30 bytes.
            let mut take = left.min(60_030);
            if (1..30).contains(&(left - take)) {
                take -= 30;
            }
            bytes.extend(b"MISC");
            bytes.extend((take as u32 - 24).to_le_bytes());
            bytes.extend([0; 4]);
            bytes.extend(id.to_le_bytes());
            bytes.extend([0; 8]);
            bytes.extend(sub(b"ZZZZ", &vec![0; take - 30]));
            left -= take;
            id += 1;
        }
        // The header counts the new group and its records, and names the next free ID.
        let count = read_u32(&bytes, 34).unwrap() + id - 0x0200_5000 + 1;
        bytes[34..38].copy_from_slice(&count.to_le_bytes());
        bytes[38..42].copy_from_slice(&(id & 0xff_ffff).to_le_bytes());
        assert_eq!(bytes.len(), size);
        fs::write(session.root().join("source.esp"), &bytes).unwrap();
        bytes
    }

    #[test]
    fn an_edit_that_makes_a_plugin_too_large_is_not_saved() {
        use crate::draft_export::{list_backups, prepare_export, prepare_restore};
        let mut session = Session::new();
        let root = session.root().to_owned();
        let out = session.fixture.out.clone();
        let original = pad(&session, LIMIT - 10);
        let too_large = |error: io::Error| {
            assert!(error.to_string().contains("larger than 64 MiB"), "{error}");
        };

        // One byte too many: nothing is written, and the edit stays.
        session.rename("source.esp", "Body", &"B".repeat(15));
        too_large(session.save("source.esp").unwrap_err());
        let request = session.work.export_request("source.esp").unwrap();
        let prepared = prepare_export(&root, &request, &session.stop);
        // `unwrap_err` would print the whole plugin.
        too_large(prepared.err().unwrap());
        assert_eq!(session.disk("source.esp"), original);
        assert!(list_backups(&out, "source.esp").unwrap().is_empty());
        assert_eq!(session.work.len(), 1);

        // Exactly the limit works, and the file can still be read for editing.
        assert!(session.work.undo().unwrap());
        session.rename("source.esp", "Body", &"B".repeat(14));
        session.save("source.esp").unwrap();
        session.work.forget_plugin("source.esp").unwrap();
        assert_eq!(session.bytes("source.esp").len(), LIMIT);

        // Edits that are too large do not stand in the way of a backup.
        session.rename("source.esp", &"B".repeat(14), &"B".repeat(15));
        let restore = |session: &Session| {
            let backup = list_backups(&out, "source.esp").unwrap().remove(0);
            let edits = session.work.session_edits().unwrap();
            prepare_restore(&root, "source.esp", &backup, &edits, &session.stop)
        };
        let plan = restore(&session).unwrap();
        let note = "restored".to_owned();
        session.work.apply_restore(&root, &plan, note).unwrap();
        assert_eq!(session.bytes("source.esp"), original);
        // A backup that is too large itself is refused.
        let directory = out.join("SESPstudio").join("backups");
        let backup = fs::read_dir(directory).unwrap().next().unwrap().unwrap();
        let file = fs::OpenOptions::new().write(true).open(backup.path());
        file.unwrap().set_len(LIMIT as u64 + 1).unwrap();
        let error = restore(&session).unwrap_err().to_string();
        assert!(error.contains("64 MiB"), "{error}");
    }

    #[test]
    fn a_copy_that_makes_a_plugin_too_large_is_refused() {
        let mut session = Session::new();
        let same = CopyTarget::Same;
        let (plan, _) = session
            .copy("source.esp", &[("Body", "Body_B")], &same)
            .unwrap();
        let growth = plan.output_size() - plan.original_size();
        let original = pad(&session, LIMIT - growth);

        let error = session
            .copy("source.esp", &[("Body", "Body_BB")], &same)
            .err()
            .unwrap();
        assert!(error.to_string().contains("larger than 64 MiB"), "{error}");
        assert_eq!(session.state("source.esp"), None);

        // One byte less fits, and then there is no room for an edit.
        session.add("source.esp", &[("Body", "Body_B")], &same);
        assert_eq!(session.bytes("source.esp").len(), LIMIT);
        session.rename("source.esp", "Body", "Body2");
        let error = session.save("source.esp").unwrap_err();
        assert!(error.to_string().contains("larger than 64 MiB"), "{error}");
        assert_eq!(session.disk("source.esp"), original);
        assert_eq!(session.state("source.esp"), Some(SessionState::Changed));
        assert!(session.work.undo().unwrap());
        session.save("source.esp").unwrap();
        assert_eq!(session.disk("source.esp").len(), LIMIT);
    }

    #[test]
    fn only_masters_that_are_nowhere_are_missing() {
        use crate::missing_masters;
        let mut session = Session::new();
        let root = session.root().to_owned();
        session.add("source.esp", &OUTFIT, &new_plugin("first.esp"));
        session.add(
            "first.esp",
            &[("Body_B", "Body_C")],
            &new_plugin("second.esp"),
        );
        let masters = |name: &str| {
            let open = crate::open_plugin(&root, name).unwrap();
            crate::read_plugin(name.into(), open).unwrap().1.masters
        };
        // `first.esp` is only in the session, and that is enough.
        assert_eq!(masters("second.esp"), ["base.esm", "first.esp"]);
        assert!(missing_masters(&root, "second.esp").unwrap().is_empty());
        assert!(missing_masters(&root, "source.esp").unwrap().is_empty());
        fs::remove_file(root.join("base.esm")).unwrap();
        for name in ["first.esp", "second.esp", "source.esp"] {
            assert_eq!(missing_masters(&root, name).unwrap(), ["base.esm"]);
        }
        // A folder is no plugin, and a name from a file never leads out of Data.
        fs::create_dir(root.join("base.esm")).unwrap();
        fs::write(session.fixture.out.join("outside.esm"), b"").unwrap();
        let outside = "../Output/outside.esm".to_owned();
        let found = crate::session::missing_among(&root, vec!["base.esm".into(), outside.clone()]);
        assert_eq!(found, ["base.esm".to_owned(), outside]);
        assert!(missing_masters(&root, "nothing.esp").is_err());
    }

    #[test]
    fn a_file_that_appears_before_saving_a_new_plugin_is_kept() {
        let mut session = Session::new();
        let patch = new_plugin("patch.esp");
        let (plan, _) = session.copy("source.esp", &OUTFIT, &patch).unwrap();
        let path = session.root().join("patch.esp");
        fs::write(&path, b"someone else").unwrap();
        let error = session.apply(&plan).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        fs::remove_file(&path).unwrap();
        session.apply(&plan).unwrap();
        fs::write(&path, b"someone else").unwrap();
        let error = session.save("patch.esp").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(session.disk("patch.esp"), b"someone else");
        assert_eq!(session.state("patch.esp"), Some(SessionState::New));
    }

    #[test]
    fn a_copy_never_drops_edits_it_does_not_contain() {
        let mut session = Session::new();
        session.rename("source.esp", "Skin", "SkinEdited");
        let items = session.fixture.items("source.esp", &[("Body", "Body_B")]);
        let revision = session.work.revision();
        let (plan, _) = prepare_records_copy(
            session.root(),
            &items,
            &CopyTarget::Same,
            &revision.into(),
            &session.stop,
        )
        .unwrap();
        let error = session.apply(&plan).unwrap_err();
        assert!(error.to_string().contains("edits that are not"), "{error}");
        assert_eq!((session.work.len(), session.state("source.esp")), (1, None));
    }

    #[test]
    fn unsaved_plugins_that_need_each_other_are_saved_and_dropped_in_order() {
        let mut session = Session::new();
        session.add("source.esp", &OUTFIT, &new_plugin("first.esp"));
        let second = new_plugin("second.esp");
        let (plan, summary) = session
            .copy("first.esp", &[("Body_B", "Body_C")], &second)
            .unwrap();
        assert_eq!(summary.masters, ["base.esm", "first.esp"]);
        session.apply(&plan).unwrap();
        let root = session.root().to_owned();

        // No file may depend on content that is not on disk.
        let error = session.save("second.esp").unwrap_err();
        assert!(error.to_string().contains("Save first.esp first"));
        let revision = plan.revision();
        let outside = session.fixture.out.join("second.esp");
        assert!(write_copy(&root, &plan, revision, &outside, &session.stop).is_err());
        let error = crate::discard_session_plugin(&root, "first.esp").unwrap_err();
        assert!(error.to_string().contains("second.esp is not saved"));

        session.save("first.esp").unwrap();
        crate::discard_session_plugin(&root, "second.esp").unwrap();
        assert!(crate::discard_session_plugin(&root, "second.esp").is_err());
        assert!(session_plugins(&root).unwrap().is_empty());
        assert!(inspect_plugin(&root, "second.esp", &session.stop).is_err());

        // Dropping everything leaves the files as they are.
        session.add("first.esp", &[("Skin_B", "Skin_C")], &CopyTarget::Same);
        let before = session.disk("first.esp");
        crate::discard_session(&root);
        assert_eq!(
            (session.state("first.esp"), session.disk("first.esp")),
            (None, before)
        );
    }
}
