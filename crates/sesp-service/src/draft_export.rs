//! Prepare and explicitly publish a new plugin copy; never overwrite a file.
use crate::{
    draft::{DraftWorkspace, SessionEdit},
    open_plugin, read_plugin,
    session::missing_among,
};
use sesp_format::rewrite::{
    RecordChange, SubrecordAddition, SubrecordBlock, SubrecordChange, SubrecordInsertion,
    SubrecordRun, rewrite_records,
};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Cursor, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
const MAX_SOURCE: u64 = 64 * 1024 * 1024;
#[derive(Clone)]
pub struct ExportRequest {
    revision: u64,
    name: String,
    edits: Vec<SessionEdit>,
}
/// The edits of a session at one revision, for work that has to include them.
#[derive(Clone, Default)]
pub struct SessionEdits {
    revision: u64,
    requests: Vec<ExportRequest>,
}
/// No edits at this revision.
impl From<u64> for SessionEdits {
    fn from(revision: u64) -> Self {
        Self {
            revision,
            requests: Vec::new(),
        }
    }
}
impl SessionEdits {
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
    pub(crate) fn of(&self, name: &str) -> Option<&ExportRequest> {
        let mut requests = self.requests.iter();
        requests.find(|request| request.name.eq_ignore_ascii_case(name))
    }
    pub(crate) fn all(&self) -> impl Iterator<Item = &SessionEdit> {
        self.requests.iter().flat_map(|request| &request.edits)
    }
}
/// A plugin as it is stored, and with its edits when it has any.
struct Current {
    stored: Vec<u8>,
    edited: Option<Vec<u8>>,
}
/// The plugin's content with its edits, or `None` when it has no edits.
pub(crate) fn edited_content(
    root: &Path,
    name: &str,
    edits: &SessionEdits,
    cancel: &AtomicBool,
) -> io::Result<Option<Vec<u8>>> {
    match edits.of(name) {
        Some(_) => Ok(Current::read(root, name, edits, cancel)?.edited),
        None => Ok(None),
    }
}
impl Current {
    fn read(
        root: &Path,
        name: &str,
        edits: &SessionEdits,
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        Ok(match edits.of(name) {
            Some(request) => {
                // Without the size check: edits that are too large can still be read and
                // replaced by a backup.
                let plan = merge_edits(root, request, cancel)?;
                Self {
                    stored: plan.source,
                    edited: Some(plan.output),
                }
            }
            None => Self {
                stored: read_source(root, name, cancel)?,
                edited: None,
            },
        })
    }
    fn bytes(&self) -> &[u8] {
        self.edited.as_deref().unwrap_or(&self.stored)
    }
}
#[derive(Debug)]
pub struct ExportPlan {
    revision: u64,
    name: String,
    source_name: String,
    new_plugin: bool,
    new_plugin_masters: Vec<String>,
    count: usize,
    original_size: usize,
    output_size: usize,
    duplicated_form_id: Option<u32>,
    source: Vec<u8>,
    output: Vec<u8>,
    reference_checks: Vec<(crate::draft::DraftSource, [u8; 4], u32)>,
    additional_source: Option<(String, Vec<u8>)>,
    reference_slot_map: Vec<(String, u8, u8)>,
    added_masters: Vec<crate::Plugin>,
    checked_masters: Vec<(crate::Plugin, u32, u32)>,
    shifted_self_slot: Option<(u8, u8)>,
    removed_masters: Vec<String>,
    missing_masters: Vec<String>,
    /// Plugins whose session edits are part of the output.
    included_edits: Vec<String>,
    /// Raw FormIDs of the records that were added.
    new_records: Vec<u32>,
}
impl ExportPlan {
    /// Masters dropped by a cleanup; empty for every other kind of export.
    pub fn removed_masters(&self) -> &[String] {
        &self.removed_masters
    }
    /// Masters that were not in Data when this was prepared. The user has to be told.
    pub fn missing_masters(&self) -> &[String] {
        &self.missing_masters
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn source_name(&self) -> &str {
        &self.source_name
    }
    pub fn is_new_plugin(&self) -> bool {
        self.new_plugin
    }
    pub fn new_plugin_masters(&self) -> &[String] {
        &self.new_plugin_masters
    }
    pub fn count(&self) -> usize {
        self.count
    }
    pub fn original_size(&self) -> usize {
        self.original_size
    }
    pub fn output_size(&self) -> usize {
        self.output_size
    }
    pub fn duplicated_form_id(&self) -> Option<u32> {
        self.duplicated_form_id
    }
    pub fn is_cross_plugin_copy(&self) -> bool {
        self.additional_source.is_some()
    }
    pub fn copied_from_name(&self) -> Option<&str> {
        self.additional_source
            .as_ref()
            .map(|(name, _)| name.as_str())
    }
    pub fn reference_slot_map(&self) -> &[(String, u8, u8)] {
        &self.reference_slot_map
    }
    pub fn added_masters(&self) -> &[crate::Plugin] {
        &self.added_masters
    }
    pub fn shifted_self_slot(&self) -> Option<(u8, u8)> {
        self.shifted_self_slot
    }
}
fn bad(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "export cancelled")
}
fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(cancelled())
    } else {
        Ok(())
    }
}
impl DraftWorkspace {
    /// Every plugin's edits, for preparing copies that include them.
    pub fn session_edits(&self) -> io::Result<SessionEdits> {
        let mut names: Vec<_> = self
            .all_edits()
            .into_iter()
            .map(|edit| edit.source().plugin.name.clone())
            .collect();
        names.dedup();
        let requests = names.iter().map(|name| self.export_request(name));
        Ok(SessionEdits {
            revision: self.revision(),
            requests: requests.collect::<io::Result<_>>()?,
        })
    }
    pub fn export_request(&self, name: &str) -> io::Result<ExportRequest> {
        let edits: Vec<_> = self
            .all_edits()
            .into_iter()
            .filter(|edit| edit.source().plugin.name.eq_ignore_ascii_case(name))
            .cloned()
            .collect();
        let Some(first) = edits.first() else {
            return Err(bad("no drafts for that plugin"));
        };
        if edits
            .iter()
            .any(|edit| edit.source().plugin != first.source().plugin)
        {
            return Err(bad("draft source headers disagree"));
        }
        Ok(ExportRequest {
            revision: self.revision(),
            name: first.source().plugin.name.clone(),
            edits,
        })
    }
}
fn read_source(root: &Path, name: &str, cancel: &AtomicBool) -> io::Result<Vec<u8>> {
    check(cancel)?;
    let file = open_plugin(root, name)?;
    let before = file.metadata()?;
    if before.len() > MAX_SOURCE {
        return Err(bad("plugin exceeds the 64 MiB copy-export limit"));
    }
    let mut source = Vec::with_capacity(before.len() as usize);
    let mut reader = file.take(MAX_SOURCE + 1);
    let mut block = [0u8; 64 * 1024];
    loop {
        check(cancel)?;
        let read = reader.read(&mut block)?;
        if read == 0 {
            break;
        }
        source.extend_from_slice(&block[..read]);
        if source.len() as u64 > MAX_SOURCE {
            return Err(bad("plugin exceeds the 64 MiB copy-export limit"));
        }
    }
    let after = reader.get_ref().metadata()?;
    if before.len() != after.len()
        || before.modified()? != after.modified()?
        || source.len() as u64 != after.len()
    {
        return Err(bad("source plugin changed while reading"));
    }
    Ok(source)
}
/// `read_source` refuses anything larger, so a larger result could not be edited again.
fn check_size(output: &[u8]) -> io::Result<()> {
    if output.len() as u64 > MAX_SOURCE {
        return Err(bad(
            "this would make the plugin larger than 64 MiB, the largest size that can be edited",
        ));
    }
    Ok(())
}
/// Build and validate the entire copy before asking the user for a destination.
pub fn prepare_export(
    root: &Path,
    request: &ExportRequest,
    cancel: &AtomicBool,
) -> io::Result<ExportPlan> {
    let plan = merge_edits(root, request, cancel)?;
    check_size(&plan.output)?;
    Ok(plan)
}
fn merge_edits(
    root: &Path,
    request: &ExportRequest,
    cancel: &AtomicBool,
) -> io::Result<ExportPlan> {
    let source = read_source(root, &request.name, cancel)?;
    let (_, current) = read_plugin(request.name.clone(), Cursor::new(&source))?;
    if request
        .edits
        .iter()
        .any(|edit| edit.source().plugin != current)
    {
        return Err(bad("source master list changed; review drafts again"));
    }
    let mut records: BTreeMap<u64, RecordChange> = BTreeMap::new();
    let mut reference_checks = Vec::new();
    for edit in &request.edits {
        let source = edit.source();
        let record = records
            .entry(source.location.offset)
            .or_insert_with(|| RecordChange {
                blocks: vec![],
                additions: vec![],
                runs: vec![],
                insertions: vec![],
                offset: source.location.offset,
                signature: source.signature,
                form_id: source.location.raw_form_id,
                flags: source.location.flags,
                editor_id: None,
                subrecords: Vec::new(),
            });
        if (record.signature, record.form_id, record.flags)
            != (
                source.signature,
                source.location.raw_form_id,
                source.location.flags,
            )
        {
            return Err(bad("drafts disagree about record identity"));
        }
        match edit {
            SessionEdit::EditorId(edit) => {
                record.editor_id = Some((edit.snapshot.value.clone(), edit.value.clone()))
            }
            SessionEdit::Numeric(edit) => {
                if !crate::draft::reference_targets(source.signature, edit.snapshot.subrecord)
                    .is_empty()
                {
                    let raw = u32::from_le_bytes(
                        edit.bytes
                            .as_slice()
                            .try_into()
                            .map_err(|_| bad("invalid reference size"))?,
                    );
                    crate::draft::validate_reference_target(
                        root,
                        source,
                        edit.snapshot.subrecord,
                        raw,
                        cancel,
                    )?;
                    reference_checks.push((source.clone(), edit.snapshot.subrecord, raw));
                }
                record.subrecords.push(SubrecordChange {
                    index: edit.snapshot.subrecord_index,
                    signature: edit.snapshot.subrecord,
                    expected: edit.snapshot.bytes.clone(),
                    replacement: edit.bytes.clone(),
                });
            }
            SessionEdit::Text(edit) => record.subrecords.push(SubrecordChange {
                index: edit.snapshot.subrecord_index,
                signature: edit.snapshot.subrecord,
                expected: edit.snapshot.bytes.clone(),
                replacement: edit.bytes.clone(),
            }),
            SessionEdit::List(edit) => {
                let snapshot = &edit.snapshot;
                crate::draft::entries_of(source.signature, &edit.bytes)?;
                let field = crate::draft::list_field(source.signature)
                    .ok_or_else(|| bad("unsupported list field"))?;
                for raw in edit.added() {
                    crate::draft::validate_reference_target(root, source, field, raw, cancel)?;
                    reference_checks.push((source.clone(), field, raw));
                }
                if let Some(list) = crate::draft::entry_list(source.signature) {
                    // The subrecord before leads the block, so that it can be written with
                    // no entry at all.
                    let block = |entries: &[u8]| {
                        std::iter::once((list.after, snapshot.anchor.clone()))
                            .chain(entries.chunks_exact(4).map(|raw| (field, raw.to_vec())))
                            .collect()
                    };
                    record.blocks.push(SubrecordBlock {
                        first: snapshot.list_index,
                        expected: block(&snapshot.bytes),
                        replacement: block(&edit.bytes),
                    });
                    continue;
                }
                let count = edit.count_bytes();
                let original = (snapshot.bytes.len() / 4) as u32;
                // A swap keeps the count, and the rewrite rejects unchanged subrecords.
                if let Some(index) = snapshot.count_index
                    && count != original.to_le_bytes()
                {
                    record.subrecords.push(SubrecordChange {
                        index,
                        signature: *b"KSIZ",
                        expected: original.to_le_bytes().to_vec(),
                        replacement: count,
                    });
                }
                record.subrecords.push(SubrecordChange {
                    index: snapshot.list_index,
                    signature: field,
                    expected: snapshot.bytes.clone(),
                    replacement: edit.bytes.clone(),
                });
            }
            SessionEdit::Items(edit) => {
                let snapshot = &edit.snapshot;
                for raw in edit.added() {
                    crate::draft::validate_reference_target(root, source, *b"CNTO", raw, cancel)?;
                    reference_checks.push((source.clone(), *b"CNTO", raw));
                }
                let count = edit.count_bytes();
                let original = (snapshot.entries.len() as u32).to_le_bytes().to_vec();
                if count != original {
                    record.subrecords.push(SubrecordChange {
                        index: snapshot.count_index,
                        signature: *b"COCT",
                        expected: original,
                        replacement: count,
                    });
                }
                record.blocks.push(SubrecordBlock {
                    first: snapshot.first,
                    expected: crate::draft::encode_ingredients(&snapshot.entries),
                    replacement: crate::draft::encode_ingredients(&edit.entries),
                });
            }
            SessionEdit::Run(edit) => {
                let kind = edit.snapshot.kind;
                let before: Vec<_> = edit
                    .snapshot
                    .entries
                    .0
                    .iter()
                    .map(|one| one.form())
                    .collect();
                for entry in &edit.entries.0 {
                    let raw = entry.form();
                    if before.contains(&raw) {
                        continue;
                    }
                    crate::draft::validate_reference_target(
                        root,
                        source,
                        kind.entry(),
                        raw,
                        cancel,
                    )?;
                    reference_checks.push((source.clone(), kind.entry(), raw));
                }
                record.runs.push(SubrecordRun {
                    members: kind.members(),
                    expected: edit.snapshot.entries.encode(kind),
                    replacement: edit.entries.encode(kind),
                    before: kind.before().to_vec(),
                });
            }
            SessionEdit::Add(edit) => {
                let snapshot = &edit.snapshot;
                if let Some(raw) = edit.value.record() {
                    crate::draft::validate_reference_target(
                        root,
                        source,
                        snapshot.subrecord,
                        raw,
                        cancel,
                    )?;
                    reference_checks.push((source.clone(), snapshot.subrecord, raw));
                }
                record.additions.push(SubrecordAddition {
                    signature: snapshot.subrecord,
                    value: edit.value.bytes(),
                    before: sesp_schema::definitions::fields_after(
                        source.signature,
                        snapshot.subrecord,
                    )
                    .to_vec(),
                });
            }
            SessionEdit::Alternate(edit) => {
                let before = sesp_schema::alternate_textures(&edit.snapshot.bytes)?;
                let after = sesp_schema::alternate_textures(&edit.bytes)?;
                if !edit.structure_changed
                    && (before.len() != after.len()
                        || before.iter().zip(&after).any(|(old, new)| {
                            old.texture != new.texture
                                && !edit.checked_textures.contains(&new.texture)
                        }))
                {
                    return Err(bad("alternate texture reference coverage is incomplete"));
                }
                for raw in &edit.checked_textures {
                    if !after.iter().any(|entry| entry.texture == *raw) {
                        return Err(bad("alternate texture target tracking is stale"));
                    }
                    crate::draft::validate_reference_target(
                        root,
                        source,
                        edit.snapshot.subrecord,
                        *raw,
                        cancel,
                    )?;
                    reference_checks.push((source.clone(), edit.snapshot.subrecord, *raw));
                }
                record.subrecords.push(SubrecordChange {
                    index: edit.snapshot.subrecord_index,
                    signature: edit.snapshot.subrecord,
                    expected: edit.snapshot.bytes.clone(),
                    replacement: edit.bytes.clone(),
                });
            }
            SessionEdit::CreateAlternate(edit) => {
                let snapshot = &edit.snapshot;
                if crate::draft::read_alternate_insertion(
                    root,
                    source,
                    snapshot.model_index,
                    cancel,
                )? != *snapshot
                {
                    return Err(bad("source record changed; review drafts again"));
                }
                let entries = sesp_schema::alternate_textures(&edit.bytes)?;
                if entries.is_empty() {
                    return Err(bad("new alternate texture list is empty"));
                }
                for entry in entries {
                    let reference = (source.clone(), snapshot.signature, entry.texture);
                    if reference_checks.contains(&reference) {
                        continue;
                    }
                    crate::draft::validate_reference_target(
                        root,
                        source,
                        snapshot.signature,
                        entry.texture,
                        cancel,
                    )?;
                    reference_checks.push(reference);
                }
                let anchor = snapshot
                    .details
                    .subrecords
                    .get(snapshot.after_index)
                    .zip(snapshot.details.subrecord_bytes(snapshot.after_index))
                    .ok_or_else(|| bad("insertion anchor unavailable"))?;
                record.insertions.push(SubrecordInsertion {
                    after_index: snapshot.after_index,
                    anchor_signature: anchor.0.signature,
                    anchor_expected: anchor.1.to_vec(),
                    signature: snapshot.signature,
                    value: edit.bytes.clone(),
                });
            }
        }
    }
    let mut records: Vec<_> = records.into_values().collect();
    records.iter_mut().try_for_each(fold_into_blocks)?;
    let output = rewrite_records(&source, &records, || cancel.load(Ordering::Relaxed))?;
    let (_, output_header) = read_plugin(request.name.clone(), Cursor::new(&output))?;
    if output_header != current {
        return Err(bad("rewritten plugin master list changed"));
    }
    check(cancel)?;
    Ok(ExportPlan {
        revision: request.revision,
        name: request.name.clone(),
        source_name: request.name.clone(),
        new_plugin: false,
        new_plugin_masters: Vec::new(),
        count: request.edits.len(),
        original_size: source.len(),
        output_size: output.len(),
        duplicated_form_id: None,
        source,
        output,
        reference_checks,
        additional_source: None,
        reference_slot_map: Vec::new(),
        added_masters: Vec::new(),
        checked_masters: Vec::new(),
        shifted_self_slot: None,
        removed_masters: Vec::new(),
        missing_masters: missing_among(root, current.masters),
        included_edits: vec![request.name.clone()],
        new_records: Vec::new(),
    })
}
fn allocate_fresh_form_id(
    self_slot: u32,
    cursor: u32,
    highest: u32,
    light: bool,
) -> io::Result<(u32, u32)> {
    let max_id = if light { 0xfff } else { 0xffffff };
    // Turning a plugin into a light one often leaves a counter above the light range.
    // Then use the ID after the highest one, and leave the counter as it is.
    if light && self_slot < 254 && cursor > max_id {
        let id = highest.saturating_add(1).max(0x800);
        if id > max_id {
            return Err(bad(
                "this light plugin has no free object ID after its highest one",
            ));
        }
        return Ok(((self_slot << 24) | id, cursor));
    }
    if self_slot >= 254 || cursor <= highest || cursor < 0x800 || cursor > max_id {
        return Err(bad(
            "next object ID is stale or outside the supported allocation range",
        ));
    }
    let next_id = cursor
        .checked_add(1)
        .ok_or_else(|| bad("object ID exhausted"))?;
    Ok(((self_slot << 24) | cursor, next_id))
}

/// Plan a copy of one record inside a separately saved copy of its plugin.
pub fn prepare_duplicate_export(
    root: &Path,
    source_record: &crate::draft::DraftSource,
    expected_record: &sesp_format::RecordDetails,
    new_editor_id: &str,
    revision: u64,
    cancel: &AtomicBool,
) -> io::Result<(ExportPlan, u32)> {
    let item = CopyItem {
        source: source_record.clone(),
        new_editor_id: new_editor_id.to_owned(),
    };
    let (plan, summary) = copy_records::prepare_checked_copy(
        root,
        &[item],
        &CopyTarget::Same,
        &revision.into(),
        cancel,
        Some(expected_record),
    )?;
    Ok((plan, summary.records[0].new_form_id))
}

fn valid_new_plugin_name(name: &str) -> bool {
    if name.len() > 200
        || name.len() <= 4
        || !name.is_ascii()
        || !name.to_ascii_lowercase().ends_with(".esp")
        || name.starts_with('.')
        || name.ends_with(['.', ' '])
        || name.bytes().any(|b| {
            !matches!(b, 32..=126)
                || matches!(
                    b,
                    b'/' | b'\\' | b':' | b'<' | b'>' | b'"' | b'|' | b'?' | b'*'
                )
        })
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Plan a new plugin that contains one copied record.
pub fn prepare_new_plugin_copy(
    root: &Path,
    source_record: &crate::draft::DraftSource,
    expected_record: &sesp_format::RecordDetails,
    (new_editor_id, name, light): (&str, &str, bool),
    revision: u64,
    cancel: &AtomicBool,
) -> io::Result<(ExportPlan, u32, Vec<String>)> {
    let item = CopyItem {
        source: source_record.clone(),
        new_editor_id: new_editor_id.to_owned(),
    };
    let target = CopyTarget::New {
        name: name.to_owned(),
        light,
    };
    let (plan, summary) = copy_records::prepare_checked_copy(
        root,
        &[item],
        &target,
        &revision.into(),
        cancel,
        Some(expected_record),
    )?;
    Ok((plan, summary.records[0].new_form_id, summary.masters))
}

// Skyrim.esm top-level group order. Unknown groups cannot be safely positioned.
const SKYRIM_GROUP_ORDER: &str = "GMST KYWD LCRT AACT TXST GLOB CLAS FACT HDPT HAIR EYES RACE SOUN ASPC MGEF SCPT LTEX ENCH SPEL SCRL ACTI TACT ARMO BOOK CONT DOOR INGR LIGH MISC APPA STAT SCOL MSTT PWAT GRAS TREE CLDC FLOR FURN WEAP AMMO NPC_ LVLN KEYM ALCH IDLM COBJ PROJ HAZD SLGM LVLI WTHR CLMT SPGD RFCT REGN NAVI CELL WRLD DIAL QUST IDLE PACK CSTY LSCR LVSP ANIO WATR EFSH EXPL DEBR IMGS IMAD FLST PERK BPTD ADDN AVIF CAMS CPTH VTYP MATT IPCT IPDS ARMA ECZN LCTN MESG RGDL DOBJ LGTM MUSC FSTP FSTS SMBN SMQN SMEN DLBR MUST DLVW WOOP SHOU EQUP RELA SCEN ASTP OTFT ARTO MATO MOVT SNDR DUAL SNCT SOPM COLL CLFM REVB";

fn missing_group_insertion(
    nodes: &[sesp_format::IndexedNode],
    signature: [u8; 4],
    end: usize,
) -> io::Result<usize> {
    use sesp_format::NodeHeader;
    let rank = |label: [u8; 4]| {
        SKYRIM_GROUP_ORDER
            .split_ascii_whitespace()
            .position(|item| item.as_bytes() == label)
    };
    let target = rank(signature).ok_or_else(|| bad("unknown destination group order"))?;
    let mut previous = None;
    let mut insertion = end;
    for node in nodes.iter().skip(1).filter(|node| node.depth == 0) {
        let NodeHeader::Group {
            label,
            group_type: 0,
            ..
        } = node.header
        else {
            return Err(bad("unsupported top-level destination layout"));
        };
        let current = rank(label).ok_or_else(|| bad("unknown destination group order"))?;
        if previous.is_some_and(|prior| current <= prior) {
            return Err(bad("destination groups are not in canonical order"));
        }
        previous = Some(current);
        if current > target && insertion == end {
            insertion = usize::try_from(node.offset).map_err(|_| bad("group offset overflow"))?;
        }
    }
    Ok(insertion)
}

fn read_u32(bytes: &[u8], offset: usize) -> io::Result<u32> {
    offset
        .checked_add(4)
        .and_then(|end| bytes.get(offset..end))
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| bad("reference offset is outside its field"))
}
fn translate_reference(raw: u32, slot_map: &[u8]) -> io::Result<u32> {
    if raw == 0 {
        return Ok(0);
    }
    if raw & 0x00ff_ffff == 0 {
        return Err(bad("reference object ID is zero"));
    }
    let slot = *slot_map
        .get((raw >> 24) as usize)
        .ok_or_else(|| bad("reference slot unavailable"))?;
    Ok((u32::from(slot) << 24) | (raw & 0x00ff_ffff))
}

/// Add masters only when the entire destination has verified reference coverage.
/// Top-level outfit groups and approved TES4 metadata are the initial safe scope.
struct MasterAddition {
    bytes: Vec<u8>,
    added: Vec<crate::Plugin>,
    checked: Vec<(crate::Plugin, u32, u32)>,
    shifted: Option<(u8, u8)>,
}

fn add_missing_masters(
    root: &Path,
    destination: &[u8],
    context: &crate::Plugin,
    required: &[String],
    cancel: &AtomicBool,
) -> io::Result<MasterAddition> {
    use sesp_format::{NodeHeader, RECORD_HEADER_SIZE};
    let missing: Vec<_> = required
        .iter()
        .filter(|name| {
            !context
                .masters
                .iter()
                .any(|current| current.eq_ignore_ascii_case(name))
        })
        .cloned()
        .collect();
    if missing.is_empty() {
        return Ok(MasterAddition {
            bytes: destination.to_vec(),
            added: Vec::new(),
            checked: Vec::new(),
            shifted: None,
        });
    }
    let mut final_names = context.masters.clone();
    final_names.extend(missing.iter().cloned());
    if final_names.len() >= 254 {
        return Err(bad("adding masters exceeds the supported limit"));
    }
    let mut previous = None;
    for name in required {
        let index = final_names
            .iter()
            .position(|item| item.eq_ignore_ascii_case(name))
            .ok_or_else(|| bad("master unavailable"))?;
        if previous.is_some_and(|prior| index <= prior) {
            return Err(bad(
                "missing masters cannot be appended in dependency order",
            ));
        }
        previous = Some(index);
    }
    let mut added = Vec::new();
    let mut checked = Vec::new();
    for name in &final_names {
        check(cancel)?;
        let (header, plugin) = read_plugin(name.clone(), open_plugin(root, name)?)?;
        if matches!(
            crate::resolve_relative_reference(&plugin, 1),
            crate::RelativeReference::InvalidMasters
        ) {
            return Err(bad("added master has an invalid master list"));
        }
        let position = final_names
            .iter()
            .position(|item| item.eq_ignore_ascii_case(name))
            .ok_or_else(|| bad("master unavailable"))?;
        if plugin.masters.iter().any(|dep| {
            !final_names[..position]
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(dep))
        }) {
            return Err(bad("added master has an unavailable or later dependency"));
        }
        if missing.iter().any(|item| item.eq_ignore_ascii_case(name)) {
            added.push(plugin.clone());
        }
        checked.push((plugin, header.flags, header.payload_size));
    }
    let nodes = sesp_format::index_plugin_cancellable(Cursor::new(destination), 1_000_000, || {
        cancel.load(Ordering::Relaxed)
    })?;
    let header = nodes
        .first()
        .ok_or_else(|| bad("missing destination header"))?;
    let NodeHeader::Record {
        signature,
        payload_size,
        flags,
        ..
    } = header.header
    else {
        return Err(bad("invalid destination header"));
    };
    if signature != *b"TES4" || flags & 0x0004_0000 != 0 {
        return Err(bad("unsupported destination header"));
    }
    let header_end = RECORD_HEADER_SIZE
        .checked_add(payload_size as usize)
        .filter(|end| *end <= destination.len())
        .ok_or_else(|| bad("invalid destination header size"))?;
    let details = sesp_format::read_record_details(
        &destination[RECORD_HEADER_SIZE..header_end],
        &header.header,
    )?;
    let mut awaiting_data = false;
    let mut master_section = false;
    // INTV and INCC hold no references and stay behind the masters.
    let mut tail = None;
    for (index, item) in details.subrecords.iter().enumerate() {
        let bytes = details
            .subrecord_bytes(index)
            .ok_or_else(|| bad("destination header field unavailable"))?;
        match (&item.signature, index, awaiting_data, master_section) {
            (b"HEDR", 0, false, false) if bytes.len() == 12 => {}
            (b"INTV" | b"INCC", 1.., false, _) if bytes.len() == 4 => {
                tail.get_or_insert(item.payload_offset - 6);
            }
            (b"CNAM" | b"SNAM", _, false, false) if tail.is_none() => {}
            (b"MAST", _, false, _) if tail.is_none() => {
                awaiting_data = true;
                master_section = true;
            }
            (b"DATA", _, true, true) if bytes.len() == 8 => {
                awaiting_data = false;
            }
            _ => {
                return Err(bad(
                    "adding masters requires a fully supported destination header",
                ));
            }
        }
    }
    if awaiting_data
        || details
            .subrecords
            .first()
            .is_none_or(|item| item.signature != *b"HEDR")
    {
        return Err(bad("invalid destination master header"));
    }
    let old_self = context.masters.len();
    let new_self = final_names.len();
    let mut slots: Vec<u8> = (0..=old_self as u8).collect();
    slots[old_self] = new_self as u8;
    let mut changes = Vec::new();
    let mut group = None;
    for node in nodes.iter().skip(1) {
        check(cancel)?;
        match node.header {
            NodeHeader::Group {
                label,
                group_type: 0,
                ..
            } if node.depth == 0 => {
                group = Some(label);
            }
            NodeHeader::Record {
                signature,
                payload_size,
                flags,
                form_id,
            } if node.depth == 1
                && group == Some(signature)
                && matches!(&signature, b"ARMO" | b"ARMA" | b"TXST") =>
            {
                if form_id & 0x00ff_ffff == 0 || (form_id >> 24) as usize > old_self {
                    return Err(bad("destination record FormID is invalid"));
                }
                let start =
                    usize::try_from(node.offset).map_err(|_| bad("record offset overflow"))?;
                let end = start
                    .checked_add(RECORD_HEADER_SIZE)
                    .and_then(|value| value.checked_add(payload_size as usize))
                    .ok_or_else(|| bad("record size overflow"))?;
                let payload = destination
                    .get(start + RECORD_HEADER_SIZE..end)
                    .ok_or_else(|| bad("destination record unavailable"))?;
                let record = sesp_format::read_record_details(payload, &node.header)?;
                let mut subrecords = Vec::new();
                let fields = copy_records::reference_fields(signature, &record).map_err(|field| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "adding masters is blocked by a {} field in the destination whose links cannot be checked",
                            String::from_utf8_lossy(&field)
                        ),
                    )
                })?;
                for (index, offsets) in fields {
                    let item = &record.subrecords[index];
                    let original = record
                        .subrecord_bytes(index)
                        .ok_or_else(|| bad("destination subrecord unavailable"))?;
                    let mut replacement = original.to_vec();
                    for offset in offsets {
                        let raw = read_u32(original, offset)?;
                        replacement[offset..offset + 4]
                            .copy_from_slice(&translate_reference(raw, &slots)?.to_le_bytes());
                    }
                    if replacement != original {
                        subrecords.push(SubrecordChange {
                            index,
                            signature: item.signature,
                            expected: original.to_vec(),
                            replacement,
                        });
                    }
                }
                if !subrecords.is_empty() {
                    changes.push(RecordChange {
                        blocks: vec![],
                        additions: vec![],
                        runs: vec![],
                        insertions: vec![],
                        offset: node.offset,
                        signature,
                        form_id,
                        flags,
                        editor_id: None,
                        subrecords,
                    });
                }
            }
            _ => {
                return Err(bad(
                    "adding masters requires fully supported top-level outfit records",
                ));
            }
        }
    }
    if changes.len() > 128 {
        return Err(bad(
            "too many destination records require reference translation",
        ));
    }
    let mut rewritten = if changes.is_empty() {
        destination.to_vec()
    } else {
        rewrite_records(destination, &changes, || cancel.load(Ordering::Relaxed))?
    };
    let nodes = sesp_format::index_plugin_cancellable(Cursor::new(&rewritten), 1_000_000, || {
        cancel.load(Ordering::Relaxed)
    })?;
    for node in nodes.iter().skip(1) {
        check(cancel)?;
        if let NodeHeader::Record { form_id, .. } = node.header
            && (form_id >> 24) as usize == old_self
        {
            let offset =
                usize::try_from(node.offset).map_err(|_| bad("record offset overflow"))? + 12;
            rewritten[offset..offset + 4].copy_from_slice(
                &(((new_self as u32) << 24) | (form_id & 0x00ff_ffff)).to_le_bytes(),
            );
        }
    }
    let mut additions = Vec::new();
    for plugin in &added {
        if !plugin.name.is_ascii()
            || plugin.name.len() > 254
            || plugin
                .name
                .bytes()
                .any(|byte| byte == 0 || matches!(byte, b'/' | b'\\' | b':'))
        {
            return Err(bad("added master filename is unsupported"));
        }
        additions.extend_from_slice(b"MAST");
        additions.extend_from_slice(&((plugin.name.len() + 1) as u16).to_le_bytes());
        additions.extend_from_slice(plugin.name.as_bytes());
        additions.push(0);
        additions.extend_from_slice(b"DATA\x08\x00\0\0\0\0\0\0\0\0");
    }
    let header_end = 24
        + u32::from_le_bytes(
            rewritten[4..8]
                .try_into()
                .map_err(|_| bad("header unavailable"))?,
        ) as usize;
    let new_header_size = (header_end - 24)
        .checked_add(additions.len())
        .and_then(|size| u32::try_from(size).ok())
        .ok_or_else(|| bad("header size overflow"))?;
    let mut output = Vec::with_capacity(
        rewritten
            .len()
            .checked_add(additions.len())
            .ok_or_else(|| bad("output too large"))?,
    );
    let masters_end = tail.map_or(header_end, |tail| RECORD_HEADER_SIZE + tail);
    output.extend_from_slice(&rewritten[..masters_end]);
    output.extend_from_slice(&additions);
    output.extend_from_slice(&rewritten[masters_end..]);
    output[4..8].copy_from_slice(&new_header_size.to_le_bytes());
    let (_, updated) = read_plugin(context.name.clone(), Cursor::new(&output))?;
    if updated.masters != final_names {
        return Err(bad("added masters failed verification"));
    }
    sesp_format::index_plugin_cancellable(Cursor::new(&output), 1_000_000, || {
        cancel.load(Ordering::Relaxed)
    })?;
    Ok(MasterAddition {
        bytes: output,
        added,
        checked,
        shifted: Some((old_self as u8, new_self as u8)),
    })
}

/// Plan a copy of one record inside a separately saved copy of another plugin.
pub fn prepare_existing_plugin_copy(
    root: &Path,
    source_record: &crate::draft::DraftSource,
    expected_record: &sesp_format::RecordDetails,
    new_editor_id: &str,
    destination_name: &str,
    revision: u64,
    cancel: &AtomicBool,
) -> io::Result<(ExportPlan, u32)> {
    let item = CopyItem {
        source: source_record.clone(),
        new_editor_id: new_editor_id.to_owned(),
    };
    let (plan, summary) = copy_records::prepare_checked_copy(
        root,
        &[item],
        &CopyTarget::Existing(destination_name.to_owned()),
        &revision.into(),
        cancel,
        Some(expected_record),
    )?;
    Ok((plan, summary.records[0].new_form_id))
}

fn path_is_inside(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    {
        PathBuf::from(path.to_string_lossy().to_lowercase())
            .starts_with(PathBuf::from(root.to_string_lossy().to_lowercase()))
    }
    #[cfg(not(windows))]
    {
        path.starts_with(root)
    }
}
fn validate_destination(root: &Path, name: &str, destination: &Path) -> io::Result<PathBuf> {
    let filename = destination
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| bad("choose a destination filename"))?;
    if !filename.eq_ignore_ascii_case(name) {
        return Err(bad("copy must keep the original plugin filename"));
    }
    let parent = destination
        .parent()
        .ok_or_else(|| bad("choose an existing destination directory"))?;
    let parent = fs::canonicalize(parent)?;
    let root = fs::canonicalize(root)?;
    if path_is_inside(&parent, &root) {
        return Err(bad("choose a directory outside the game Data directory"));
    }
    Ok(parent.join(filename))
}
fn source_is_unchanged(root: &Path, plan: &ExportPlan, cancel: &AtomicBool) -> io::Result<()> {
    check_file_unchanged(root, &plan.source_name, &plan.source, cancel)?;
    if let Some((name, bytes)) = &plan.additional_source {
        check_file_unchanged(root, name, bytes, cancel)?;
    }
    for (expected, flags, payload_size) in &plan.checked_masters {
        check(cancel)?;
        let (header, current) =
            read_plugin(expected.name.clone(), open_plugin(root, &expected.name)?)?;
        if current != *expected || header.flags != *flags || header.payload_size != *payload_size {
            return Err(bad("added master header changed; prepare again"));
        }
    }
    Ok(())
}
/// Check again, right before something is written or applied, that the files and links
/// that the plan was made from are still the same.
fn check_plan(root: &Path, plan: &ExportPlan, cancel: &AtomicBool) -> io::Result<()> {
    source_is_unchanged(root, plan, cancel)?;
    for (source, subrecord, raw) in &plan.reference_checks {
        crate::draft::validate_reference_target(root, source, *subrecord, *raw, cancel)?;
    }
    Ok(())
}
fn check_file_unchanged(
    root: &Path,
    name: &str,
    expected_source: &[u8],
    cancel: &AtomicBool,
) -> io::Result<()> {
    check_unchanged(open_plugin(root, name)?, expected_source, cancel)
}
fn check_unchanged(
    mut file: crate::session::PluginFile,
    expected_source: &[u8],
    cancel: &AtomicBool,
) -> io::Result<()> {
    check(cancel)?;
    let before = file.metadata()?;
    if before.len() != expected_source.len() as u64 {
        return Err(bad("source changed after preview; prepare again"));
    }
    let mut block = [0u8; 64 * 1024];
    let mut offset = 0;
    loop {
        check(cancel)?;
        let n = file.read(&mut block)?;
        if n == 0 {
            break;
        }
        let Some(expected) = expected_source.get(offset..offset + n) else {
            return Err(bad("source changed after preview; prepare again"));
        };
        if expected != &block[..n] {
            return Err(bad("source changed after preview; prepare again"));
        }
        offset += n;
    }
    let after = file.metadata()?;
    if offset != expected_source.len()
        || before.len() != after.len()
        || before.modified()? != after.modified()?
    {
        return Err(bad("source changed after preview; prepare again"));
    }
    Ok(())
}
/// After explicit user approval, atomically publish a new file without overwriting.
/// A complete staged copy is flushed and reread before no-clobber publication.
pub fn write_copy(
    root: &Path,
    plan: &ExportPlan,
    current_revision: u64,
    destination: &Path,
    cancel: &AtomicBool,
) -> io::Result<()> {
    crate::game_files::check_can_change(&plan.name)?;
    if current_revision != plan.revision {
        return Err(bad("drafts changed after preview; prepare again"));
    }
    let destination = validate_destination(root, &plan.name, destination)?;
    crate::session::check_masters_are_saved(root, &plan.name, &plan.output)?;
    let (_, output) = read_plugin(plan.name.clone(), Cursor::new(&plan.output))?;
    let missing = missing_among(root, output.masters);
    if missing.iter().any(|it| !plan.missing_masters.contains(it)) {
        return Err(bad(
            "a master is no longer in the Data folder; prepare the copy again",
        ));
    }
    check_plan(root, plan, cancel)?;
    let parent = destination
        .parent()
        .ok_or_else(|| bad("destination directory unavailable"))?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    for chunk in plan.output.chunks(64 * 1024) {
        check(cancel)?;
        temporary.write_all(chunk)?;
    }
    temporary.flush()?;
    temporary.as_file().sync_all()?;
    temporary.as_file_mut().seek(SeekFrom::Start(0))?;
    let mut block = [0u8; 64 * 1024];
    let mut offset = 0;
    loop {
        check(cancel)?;
        let n = temporary.read(&mut block)?;
        if n == 0 {
            break;
        }
        let Some(expected) = plan.output.get(offset..offset + n) else {
            return Err(bad("staged output verification failed"));
        };
        if expected != &block[..n] {
            return Err(bad("staged output verification failed"));
        }
        offset += n;
    }
    if offset != plan.output.len() {
        return Err(bad("staged output verification failed"));
    }
    check_plan(root, plan, cancel)?;
    check(cancel)?;
    temporary
        .persist_noclobber(&destination)
        .map_err(|error| error.error)?;
    Ok(())
}

mod backups;
mod clean_masters;
mod copy_records;
mod linked_records;
mod save;
mod session;
pub use backups::{
    Backup, RestoreChanges, RestorePlan, RestoredAs, RestoredRecord, RestoredValue, UnsavedFields,
    list_backups, prepare_restore, unsaved_fields,
};
pub use clean_masters::{MasterAnalysis, MasterUse, analyze_masters, prepare_master_cleanup};
pub use copy_records::{
    CopiedLink, CopiedRecord, CopyItem, CopySummary, CopyTarget, MAX_COPIED_RECORDS,
    editor_id_problem, plugin_editor_ids, prepare_records_copy, prepare_records_override,
};
pub use linked_records::{LinkedRecord, LinkedRecords, find_linked_records};
pub use save::{Saved, save_over_original};
pub use session::{SavedPlugin, check_for_session, save_plugins, save_session_plugin};

/// A change to a subrecord inside a rewritten run, such as the `PNAM` that leads the extra
/// parts, goes into the run's replacement.
fn fold_into_blocks(record: &mut RecordChange) -> io::Result<()> {
    for block in &mut record.blocks {
        let mut at = 0;
        while at < record.subrecords.len() {
            let change = &record.subrecords[at];
            let Some(place) = change
                .index
                .checked_sub(block.first)
                .filter(|place| *place < block.expected.len())
            else {
                at += 1;
                continue;
            };
            let kept = (change.signature, change.expected.clone());
            if block.expected[place] != kept || block.replacement.get(place) != Some(&kept) {
                return Err(bad("conflicting drafts for one subrecord"));
            }
            block.replacement[place].1 = record.subrecords.remove(at).replacement;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Plugin, RecordLocation,
        draft::{DraftSource, SessionEdit, read_editor_id},
    };
    fn fixture(root: &Path) -> (Vec<u8>, DraftSource) {
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let payload = b"UNKN\x03\x00abcEDID\x07\x00Before\x00ZZZZ\x02\x00xy";
        let mut header = [0; 24];
        header[..4].copy_from_slice(b"ARMO");
        header[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        header[12..16].copy_from_slice(&0x800u32.to_le_bytes());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(payload);
        fs::write(root.join("fixture.esp"), &bytes).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                localized: false,
                name: "fixture.esp".into(),
                masters: vec![],
            },
            signature: *b"ARMO",
            location: RecordLocation {
                raw_form_id: 0x800,
                offset: 24,
                flags: 0,
            },
        };
        (bytes, source)
    }
    fn ready(root: &Path, source: &DraftSource) -> (DraftWorkspace, ExportPlan) {
        let cancel = AtomicBool::new(false);
        let mut workspace = DraftWorkspace::default();
        let snapshot = read_editor_id(root, source, &cancel).unwrap();
        let proposal = workspace
            .propose(snapshot.clone(), "A_Longer_Name".into())
            .unwrap();
        workspace.apply(&proposal, &snapshot).unwrap();
        let request = workspace.export_request("fixture.esp").unwrap();
        let plan = prepare_export(root, &request, &cancel).unwrap();
        (workspace, plan)
    }
    proptest::proptest! {
        #[test]
        fn new_ids_are_monotonic_and_inside_the_light_range(slot in 0u32..254, cursor in 0x800u32..=0xfff, prior in 0u32..0xfff) {
            let result = allocate_fresh_form_id(slot, cursor, prior, true);
            if cursor <= prior { proptest::prop_assert!(result.is_err()); }
            else {
                let (id, next) = result.unwrap();
                proptest::prop_assert_eq!(id >> 24, slot);
                proptest::prop_assert_eq!(id & 0xffffff, cursor);
                proptest::prop_assert_eq!(next, cursor + 1);
            }
        }
        #[test]
        fn full_plugin_ids_never_wrap_or_reuse(slot in 0u32..254, cursor in 0x800u32..=0xffffff, prior in 0u32..=0xffffff) {
            let result = allocate_fresh_form_id(slot, cursor, prior, false);
            if cursor <= prior { proptest::prop_assert!(result.is_err()); }
            else {
                let (id, next) = result.unwrap();
                proptest::prop_assert_eq!(id >> 24, slot);
                proptest::prop_assert_eq!(id & 0xffffff, cursor);
                proptest::prop_assert!(next > prior);
            }
        }
        #[test]
        fn appending_source_as_master_preserves_every_existing_reference_slot(master_count in 0usize..40, selected in 0usize..40, object_id in 1u32..=0xffffff) {
            let masters: Vec<String> = (0..master_count).map(|index| format!("master{index}.esm")).collect();
            let source = Plugin { name: "source.esp".into(), masters: masters.clone(), localized: false };
            let mut target_masters = masters; target_masters.push(source.name.clone());
            let target = Plugin { name: "target.esp".into(), masters: target_masters, localized: false };
            let slot = selected % (master_count + 1);
            let raw = ((slot as u32) << 24) | object_id;
            proptest::prop_assert_eq!(crate::resolve_relative_reference(&source, raw), crate::resolve_relative_reference(&target, raw));
        }
        #[test]
        fn translating_slots_preserves_reference_identity(master_count in 1usize..40, selected in 0usize..40, shift in 0usize..40, object_id in 1u32..=0xffffff) {
            let names: Vec<String> = (0..master_count).map(|n| format!("m{n}.esm")).collect();
            let source = Plugin { name: "source.esp".into(), masters: names.clone(), localized: false };
            let mut destinations = names;
            destinations.push(source.name.clone());
            let count = destinations.len();
            destinations.rotate_left(shift % count);
            let map: Vec<u8> = source.masters.iter().chain(std::iter::once(&source.name)).map(|name| destinations.iter().position(|dest| dest == name).unwrap() as u8).collect();
            let destination = Plugin { name: "destination.esp".into(), masters: destinations, localized: false };
            let slot = selected % count;
            let original = ((slot as u32) << 24) | object_id;
            let mapped = translate_reference(original, &map).unwrap();
            proptest::prop_assert_eq!(crate::resolve_relative_reference(&source, original), crate::resolve_relative_reference(&destination, mapped));
            proptest::prop_assert_eq!(translate_reference(0, &map).unwrap(), 0);
        }
    }

    #[test]
    fn duplicates_same_plugin_record_with_monotonic_id_and_correct_group_and_header() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        bytes[4..8].copy_from_slice(&18u32.to_le_bytes());
        bytes.extend_from_slice(b"HEDR\x0c\x00");
        bytes.extend_from_slice(&1.7f32.to_le_bytes());
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend_from_slice(&0x801u32.to_le_bytes());
        let group_offset = bytes.len();
        let mut group = vec![0; 24];
        group[..4].copy_from_slice(b"GRUP");
        group[8..12].copy_from_slice(b"ARMO");
        let offset = (bytes.len() + 24) as u64;
        let payload = b"EDID\x04\x00Old\x00UNKN\x04\x00abcd";
        let mut record = vec![0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
        record[16..24].copy_from_slice(b"metadata");
        record.extend_from_slice(payload);
        group[4..8].copy_from_slice(&((24 + record.len()) as u32).to_le_bytes());
        group.extend_from_slice(&record);
        bytes.extend_from_slice(&group);
        fs::write(root.join("fixture.esp"), &bytes).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                localized: false,
                name: "fixture.esp".into(),
                masters: vec![],
            },
            signature: *b"ARMO",
            location: RecordLocation {
                raw_form_id: 0x800,
                offset,
                flags: 0,
            },
        };
        let cancel = AtomicBool::new(false);
        let header = sesp_format::read_node_header(&record[..]).unwrap();
        let expected = sesp_format::read_record_details(&record[24..], &header).unwrap();
        assert!(prepare_duplicate_export(&root, &source, &expected, "Old", 0, &cancel).is_err());
        assert!(prepare_duplicate_export(&root, &source, &expected, "", 0, &cancel).is_err());
        assert!(
            prepare_duplicate_export(&root, &source, &expected, "New", 0, &AtomicBool::new(true))
                .is_err()
        );
        let (plan, new_id) =
            prepare_duplicate_export(&root, &source, &expected, "NewArmor", 4, &cancel).unwrap();
        assert_eq!(new_id, 0x801);
        assert!(write_copy(&root, &plan, 5, &out.join("fixture.esp"), &cancel).is_err());
        write_copy(&root, &plan, 4, &out.join("fixture.esp"), &cancel).unwrap();
        let output = fs::read(out.join("fixture.esp")).unwrap();
        let nodes = sesp_format::index_plugin(Cursor::new(&output), 10).unwrap();
        assert_eq!(nodes.len(), 4);
        let header = sesp_format::read_record_details(&output[24..], &nodes[0].header).unwrap();
        let hedr = sesp_format::decode_hedr(header.subrecord_bytes(0).unwrap()).unwrap();
        assert_eq!(
            (hedr.declared_records_and_groups, hedr.next_object_id),
            (3, 0x802)
        );
        assert!(
            matches!(nodes[1].header, sesp_format::NodeHeader::Group { total_size, .. } if total_size as usize == output.len() - group_offset)
        );
        let copied = &nodes[3];
        let details = sesp_format::read_record_details(
            &output[copied.offset as usize + 24..],
            &copied.header,
        )
        .unwrap();
        assert_eq!(details.editor_id.as_deref(), Some(&b"NewArmor"[..]));
        assert_eq!(details.subrecord_bytes(1), Some(&b"abcd"[..]));
        assert_eq!(
            &output[copied.offset as usize + 16..copied.offset as usize + 24],
            b"metadata"
        );
        assert_eq!(fs::read(root.join("fixture.esp")).unwrap(), bytes);
        let mut unsupported = source.clone();
        unsupported.signature = *b"WEAP";
        assert!(
            prepare_duplicate_export(&root, &unsupported, &expected, "Other", 4, &cancel).is_err()
        );
        let mut mismatched_context = source.clone();
        mismatched_context.plugin.localized = true;
        assert!(
            prepare_duplicate_export(&root, &mismatched_context, &expected, "Other", 4, &cancel)
                .is_err()
        );
        let mut missing_record = source.clone();
        missing_record.location.offset += 1;
        assert!(
            prepare_duplicate_export(&root, &missing_record, &expected, "Other", 4, &cancel)
                .is_err()
        );
        let mut bad_identity = source.clone();
        bad_identity.location.raw_form_id += 1;
        assert!(
            prepare_duplicate_export(&root, &bad_identity, &expected, "Other", 4, &cancel).is_err()
        );
        let mut absent_hedr = bytes.clone();
        absent_hedr[24..28].copy_from_slice(b"UNKN");
        fs::write(root.join("fixture.esp"), absent_hedr).unwrap();
        assert!(prepare_duplicate_export(&root, &source, &expected, "Other", 4, &cancel).is_err());
        let mut compressed_header = bytes.clone();
        compressed_header[8..12].copy_from_slice(&0x40000u32.to_le_bytes());
        fs::write(root.join("fixture.esp"), compressed_header).unwrap();
        assert!(prepare_duplicate_export(&root, &source, &expected, "Other", 4, &cancel).is_err());
        let mut stale = bytes.clone();
        stale[38..42].copy_from_slice(&0x800u32.to_le_bytes());
        fs::write(root.join("fixture.esp"), &stale).unwrap();
        assert!(
            prepare_duplicate_export(&root, &source, &expected, "NewArmor", 4, &cancel).is_err()
        );
        let mut changed = bytes.clone();
        changed[offset as usize + 24 + 6] = b'Z';
        fs::write(root.join("fixture.esp"), &changed).unwrap();
        assert!(
            prepare_duplicate_export(&root, &source, &expected, "NewArmor", 4, &cancel)
                .unwrap_err()
                .to_string()
                .contains("contents changed")
        );
        let mut incorrect_count = bytes.clone();
        incorrect_count[34..38].copy_from_slice(&99u32.to_le_bytes());
        fs::write(root.join("fixture.esp"), incorrect_count).unwrap();
        assert!(
            prepare_duplicate_export(&root, &source, &expected, "NewArmor", 4, &cancel).is_err()
        );
        // A counter above the light range is common after converting a plugin.
        let mut light_passed = bytes.clone();
        light_passed[8..12].copy_from_slice(&0x200u32.to_le_bytes());
        light_passed[38..42].copy_from_slice(&0x1000u32.to_le_bytes());
        fs::write(root.join("fixture.esp"), light_passed).unwrap();
        let (_, id) =
            prepare_duplicate_export(&root, &source, &expected, "NewArmor", 4, &cancel).unwrap();
        assert!((0x800..=0xFFF).contains(&(id & 0x00ff_ffff)));
        assert_ne!(id, source.location.raw_form_id);
        let mut wrong_group = bytes.clone();
        wrong_group[group_offset + 12..group_offset + 16].copy_from_slice(&1i32.to_le_bytes());
        fs::write(root.join("fixture.esp"), wrong_group).unwrap();
        assert!(
            prepare_duplicate_export(&root, &source, &expected, "NewArmor", 4, &cancel).is_err()
        );
        assert!(write_copy(&root, &plan, 4, &out.join("another.esp"), &cancel).is_err());
    }

    #[test]
    fn new_plugin_record_validation_covers_outfit_field_layouts() {
        fn sub(sig: &[u8; 4], value: &[u8]) -> Vec<u8> {
            let mut out = sig.to_vec();
            out.extend_from_slice(&(value.len() as u16).to_le_bytes());
            out.extend_from_slice(value);
            out
        }
        fn parsed(signature: [u8; 4], payload: &[u8]) -> sesp_format::RecordDetails {
            let header = sesp_format::NodeHeader::Record {
                signature,
                payload_size: payload.len() as u32,
                flags: 0,
                form_id: 0x800,
            };
            sesp_format::read_record_details(payload, &header).unwrap()
        }
        for (record, fields) in [
            (
                *b"ARMO",
                vec![
                    sub(b"OBND", &[0; 12]),
                    sub(b"BOD2", &[0; 8]),
                    sub(b"DATA", &[0; 8]),
                    sub(b"DNAM", &[0; 4]),
                    sub(b"FULL", b"Armor\0"),
                    sub(b"DESC", b"Text\0"),
                    sub(b"MOD2", b"a.nif\0"),
                    sub(b"MOD4", b"b.nif\0"),
                    sub(b"MO2S", &[0; 4]),
                    sub(b"MO4S", &[0; 4]),
                    sub(b"RNAM", &0x800u32.to_le_bytes()),
                    sub(b"MODL", &0x01000801u32.to_le_bytes()),
                    sub(b"TNAM", &0u32.to_le_bytes()),
                    sub(b"KSIZ", &1u32.to_le_bytes()),
                    sub(b"KWDA", &0x801u32.to_le_bytes()),
                ],
            ),
            (
                *b"ARMA",
                vec![
                    sub(b"BOD2", &[0; 8]),
                    sub(b"DNAM", &[0; 12]),
                    sub(b"RNAM", &[0; 4]),
                    sub(b"NAM0", &[0; 4]),
                    sub(b"NAM1", &[0; 4]),
                    sub(b"MODL", &[0; 4]),
                    sub(b"MOD2", b"a.nif\0"),
                    sub(b"MOD3", b"b.nif\0"),
                    sub(b"MOD4", b"c.nif\0"),
                    sub(b"MOD5", b"d.nif\0"),
                    sub(b"MO2S", &[0; 4]),
                    sub(b"MO3S", &[0; 4]),
                    sub(b"MO4S", &[0; 4]),
                    sub(b"MO5S", &[0; 4]),
                ],
            ),
            (
                *b"TXST",
                vec![
                    sub(b"OBND", &[0; 12]),
                    sub(b"DNAM", &[0; 2]),
                    sub(b"TX00", b"a.dds\0"),
                    sub(b"TX01", b"b.dds\0"),
                    sub(b"TX02", b"c.dds\0"),
                    sub(b"TX03", b"d.dds\0"),
                    sub(b"TX04", b"e.dds\0"),
                    sub(b"TX05", b"f.dds\0"),
                    sub(b"TX06", b"g.dds\0"),
                    sub(b"TX07", b"h.dds\0"),
                ],
            ),
        ] {
            let mut payload = sub(b"EDID", b"Example\0");
            for field in fields {
                payload.extend(field);
            }
            assert!(copy_records::reference_fields(record, &parsed(record, &payload)).is_ok());
        }
        let alternate = [
            1u32.to_le_bytes().as_slice(),
            3u32.to_le_bytes().as_slice(),
            b"abc",
            0x01000801u32.to_le_bytes().as_slice(),
            7i32.to_le_bytes().as_slice(),
        ]
        .concat();
        for (record, signature) in [
            (*b"ARMO", *b"MO2S"),
            (*b"ARMO", *b"MO4S"),
            (*b"ARMA", *b"MO2S"),
            (*b"ARMA", *b"MO3S"),
            (*b"ARMA", *b"MO4S"),
            (*b"ARMA", *b"MO5S"),
        ] {
            let payload = [sub(b"EDID", b"Example\0"), sub(&signature, &alternate)].concat();
            assert_eq!(
                copy_records::reference_fields(record, &parsed(record, &payload)).unwrap(),
                [(1, vec![11])]
            );
        }
        for payload in [
            [sub(b"EDID", b"Example\0"), sub(b"KWDA", &[0; 3])].concat(),
            [sub(b"EDID", b"Example\0"), sub(b"MO2S", &[1; 4])].concat(),
            [sub(b"EDID", b"Example\0"), sub(b"MO3S", &[0; 4])].concat(),
        ] {
            assert!(copy_records::reference_fields(*b"ARMO", &parsed(*b"ARMO", &payload)).is_err());
        }
    }

    #[test]
    fn new_plugin_copy_preserves_master_slots_and_rejects_unknown_fields() {
        fn sub(sig: &[u8; 4], value: &[u8]) -> Vec<u8> {
            let mut out = sig.to_vec();
            out.extend_from_slice(&(value.len() as u16).to_le_bytes());
            out.extend_from_slice(value);
            out
        }
        fn rec(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let mut out = vec![0; 24];
            out[..4].copy_from_slice(sig);
            out[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            out[12..16].copy_from_slice(&id.to_le_bytes());
            out.extend_from_slice(payload);
            out
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let mut hedr = 1.7f32.to_le_bytes().to_vec();
        hedr.extend_from_slice(&2u32.to_le_bytes());
        hedr.extend_from_slice(&0x802u32.to_le_bytes());
        let mut bytes = rec(
            b"TES4",
            0,
            &[
                sub(b"HEDR", &hedr),
                sub(b"MAST", b"master.esm\0"),
                sub(b"DATA", &[0; 8]),
            ]
            .concat(),
        );
        let alternate = [
            2u32.to_le_bytes().as_slice(),
            4u32.to_le_bytes().as_slice(),
            b"body",
            0x01000803u32.to_le_bytes().as_slice(),
            0i32.to_le_bytes().as_slice(),
            4u32.to_le_bytes().as_slice(),
            b"shoe",
            0x00000804u32.to_le_bytes().as_slice(),
            (-1i32).to_le_bytes().as_slice(),
        ]
        .concat();
        let payload = [
            sub(b"EDID", b"OldArmor\0"),
            sub(b"FULL", b"Old Armor\0"),
            sub(b"BOD2", &[4, 0, 0, 0, 2, 0, 0, 0]),
            sub(b"MODL", &0x01000801u32.to_le_bytes()),
            sub(b"RNAM", &0x00000802u32.to_le_bytes()),
            sub(b"MO2S", &alternate),
            sub(b"KSIZ", &3u32.to_le_bytes()),
            sub(
                b"KWDA",
                &[
                    0x00000805u32.to_le_bytes(),
                    0x01000806u32.to_le_bytes(),
                    0u32.to_le_bytes(),
                ]
                .concat(),
            ),
        ]
        .concat();
        let record = rec(b"ARMO", 0x01000800, &payload);
        let offset = (bytes.len() + 24) as u64;
        let mut group = vec![0; 24];
        group[..4].copy_from_slice(b"GRUP");
        group[4..8].copy_from_slice(&((24 + record.len()) as u32).to_le_bytes());
        group[8..12].copy_from_slice(b"ARMO");
        group.extend_from_slice(&record);
        bytes.extend_from_slice(&group);
        fs::write(root.join("source.esp"), &bytes).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                localized: false,
                name: "source.esp".into(),
                masters: vec!["master.esm".into()],
            },
            signature: *b"ARMO",
            location: RecordLocation {
                raw_form_id: 0x01000800,
                offset,
                flags: 0,
            },
        };
        let node = sesp_format::read_node_header(&record[..]).unwrap();
        let expected = sesp_format::read_record_details(&record[24..], &node).unwrap();
        let cancel = AtomicBool::new(false);
        let (plan, id, masters) = prepare_new_plugin_copy(
            &root,
            &source,
            &expected,
            ("NewArmor", "new.esp", true),
            3,
            &cancel,
        )
        .unwrap();
        assert_eq!(id, 0x02000800);
        assert_eq!(masters, ["master.esm", "source.esp"]);
        assert_eq!(plan.source_name(), "source.esp");
        assert!(plan.is_new_plugin());
        write_copy(&root, &plan, 3, &out.join("new.esp"), &cancel).unwrap();
        let output = fs::read(out.join("new.esp")).unwrap();
        let (header, metadata) = read_plugin("new.esp".into(), Cursor::new(&output)).unwrap();
        assert_eq!(header.flags & 0x200, 0x200);
        assert_eq!(metadata.masters, masters);
        let (ordinary, ordinary_id, _) = prepare_new_plugin_copy(
            &root,
            &source,
            &expected,
            ("OtherArmor", "ordinary.esp", false),
            3,
            &cancel,
        )
        .unwrap();
        assert_eq!(ordinary_id, id);
        let (ordinary_header, _) =
            read_plugin("ordinary.esp".into(), Cursor::new(&ordinary.output)).unwrap();
        assert_eq!(ordinary_header.flags & 0x200, 0);
        let mut changed_source = bytes.clone();
        changed_source[8] |= 0x80;
        fs::write(root.join("source.esp"), &changed_source).unwrap();
        let mut actual_localized = source.clone();
        actual_localized.plugin.localized = true;
        assert!(
            prepare_new_plugin_copy(
                &root,
                &actual_localized,
                &expected,
                ("OtherArmor", "other.esp", false),
                3,
                &cancel
            )
            .is_err()
        );
        let another_output = tempfile::tempdir().unwrap();
        assert!(
            write_copy(
                &root,
                &ordinary,
                3,
                &another_output.path().join("ordinary.esp"),
                &cancel
            )
            .is_err()
        );
        assert!(!another_output.path().join("ordinary.esp").exists());
        fs::write(root.join("source.esp"), &bytes).unwrap();
        let nodes = sesp_format::index_plugin(Cursor::new(&output), 10).unwrap();
        let copied = sesp_format::read_record_details(
            &output[nodes[2].offset as usize + 24..],
            &nodes[2].header,
        )
        .unwrap();
        assert_eq!(copied.editor_id.as_deref(), Some(&b"NewArmor"[..]));
        assert_eq!(
            copied.subrecord_bytes(3),
            Some(&0x01000801u32.to_le_bytes()[..])
        );
        assert_eq!(
            copied.subrecord_bytes(4),
            Some(&0x00000802u32.to_le_bytes()[..])
        );
        assert_eq!(copied.subrecord_bytes(5), Some(alternate.as_slice()));
        let entries = sesp_schema::alternate_textures(copied.subrecord_bytes(5).unwrap()).unwrap();
        let destination = Plugin {
            name: "new.esp".into(),
            masters: masters.clone(),
            localized: false,
        };
        for entry in entries {
            assert_eq!(
                crate::resolve_relative_reference(&source.plugin, entry.texture),
                crate::resolve_relative_reference(&destination, entry.texture)
            );
        }
        // Insert an unrelated master before both source slots; existing target
        // semantics must be retained for scalars, arrays and alternate textures.
        let header_len = u32::from_le_bytes(output[4..8].try_into().unwrap()) as usize;
        let header_end = 24 + header_len;
        let mut reordered = output[..42].to_vec();
        reordered.extend(sub(b"MAST", b"extra.esm\0"));
        reordered.extend(sub(b"DATA", &[0; 8]));
        reordered.extend_from_slice(&output[42..header_end]);
        let new_len = (reordered.len() - 24) as u32;
        reordered[4..8].copy_from_slice(&new_len.to_le_bytes());
        reordered[34..38].copy_from_slice(&0u32.to_le_bytes());
        reordered[38..42].copy_from_slice(&0x800u32.to_le_bytes());
        fs::write(root.join("reordered.esp"), &reordered).unwrap();
        let (mapped_plan, mapped_id) = prepare_existing_plugin_copy(
            &root,
            &source,
            &expected,
            "RemappedArmor",
            "reordered.esp",
            3,
            &cancel,
        )
        .unwrap();
        assert_eq!(mapped_id, 0x03000800);
        assert_eq!(
            mapped_plan.reference_slot_map(),
            &[("master.esm".into(), 0, 1), ("source.esp".into(), 1, 2)]
        );
        let mapped_nodes = sesp_format::index_plugin(Cursor::new(&mapped_plan.output), 10).unwrap();
        let mapped_node = mapped_nodes.last().unwrap();
        let mapped = sesp_format::read_record_details(
            &mapped_plan.output[mapped_node.offset as usize + 24..],
            &mapped_node.header,
        )
        .unwrap();
        assert_eq!(mapped.subrecord_bytes(1), expected.subrecord_bytes(1));
        assert_eq!(mapped.subrecord_bytes(2), expected.subrecord_bytes(2));
        assert_eq!(
            mapped.subrecord_bytes(3),
            Some(&0x02000801u32.to_le_bytes()[..])
        );
        assert_eq!(
            mapped.subrecord_bytes(4),
            Some(&0x01000802u32.to_le_bytes()[..])
        );
        let textures = sesp_schema::alternate_textures(mapped.subrecord_bytes(5).unwrap()).unwrap();
        assert_eq!(
            (textures[0].name, textures[0].texture, textures[0].index),
            (&b"body"[..], 0x02000803, 0)
        );
        assert_eq!(
            (textures[1].name, textures[1].texture, textures[1].index),
            (&b"shoe"[..], 0x01000804, -1)
        );
        assert_eq!(
            mapped.subrecord_bytes(7),
            Some(
                &[
                    0x01000805u32.to_le_bytes(),
                    0x02000806u32.to_le_bytes(),
                    0u32.to_le_bytes()
                ]
                .concat()[..]
            )
        );
        assert_eq!(fs::read(root.join("reordered.esp")).unwrap(), reordered);
        assert_eq!(fs::read(root.join("source.esp")).unwrap(), bytes);
        for bad_name in [
            "../bad.esp",
            "CON.esp",
            "source.esp",
            "master.esm",
            "bad/name.esp",
            "new.esl",
        ] {
            assert!(
                prepare_new_plugin_copy(
                    &root,
                    &source,
                    &expected,
                    ("Other", bad_name, false),
                    0,
                    &cancel
                )
                .is_err(),
                "{bad_name}"
            );
        }
        assert!(
            prepare_new_plugin_copy(
                &root,
                &source,
                &expected,
                ("OldArmor", "other.esp", false),
                0,
                &cancel
            )
            .is_err()
        );
        fs::write(root.join("exists.esp"), b"existing").unwrap();
        assert!(
            prepare_new_plugin_copy(
                &root,
                &source,
                &expected,
                ("Other", "exists.esp", false),
                0,
                &cancel
            )
            .is_err()
        );
        let mut localized = source.clone();
        localized.plugin.localized = true;
        assert!(
            prepare_new_plugin_copy(
                &root,
                &localized,
                &expected,
                ("Other", "other.esp", false),
                0,
                &cancel
            )
            .is_err()
        );
        // Compressed input must use the same remapping without losing data.
        let mut compressor =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        compressor.write_all(&payload).unwrap();
        let compressed = compressor.finish().unwrap();
        let mut compressed_payload = (payload.len() as u32).to_le_bytes().to_vec();
        compressed_payload.extend(compressed);
        let mut compressed_record = rec(b"ARMO", 0x01000800, &compressed_payload);
        compressed_record[8..12].copy_from_slice(&0x0004_0000u32.to_le_bytes());
        let group_start = offset as usize - 24;
        let mut compressed_file = bytes[..group_start].to_vec();
        let mut compressed_group = vec![0; 24];
        compressed_group[..4].copy_from_slice(b"GRUP");
        compressed_group[4..8]
            .copy_from_slice(&((24 + compressed_record.len()) as u32).to_le_bytes());
        compressed_group[8..12].copy_from_slice(b"ARMO");
        compressed_file.extend(compressed_group);
        compressed_file.extend(compressed_record);
        fs::write(root.join("source.esp"), &compressed_file).unwrap();
        let mut compressed_source = source.clone();
        compressed_source.location.flags = 0x0004_0000;
        let compressed_details =
            crate::inspect_record(&root, "source.esp", *b"ARMO", &compressed_source.location)
                .unwrap();
        let (compressed_plan, _) = prepare_existing_plugin_copy(
            &root,
            &compressed_source,
            &compressed_details,
            "CompressedArmor",
            "reordered.esp",
            3,
            &cancel,
        )
        .unwrap();
        let nodes = sesp_format::index_plugin(Cursor::new(&compressed_plan.output), 10).unwrap();
        let node = nodes.last().unwrap();
        let details = sesp_format::read_record_details(
            &compressed_plan.output[node.offset as usize + 24..],
            &node.header,
        )
        .unwrap();
        assert_eq!(
            details.subrecord_bytes(3),
            Some(&0x02000801u32.to_le_bytes()[..])
        );
        assert_eq!(
            sesp_schema::alternate_textures(details.subrecord_bytes(5).unwrap()).unwrap()[1]
                .texture,
            0x01000804
        );
        assert_eq!(details.subrecord_bytes(1), Some(&b"Old Armor\0"[..]));
    }

    #[test]
    fn copies_into_existing_plugin_without_changing_either_source() {
        fn sub(sig: &[u8; 4], data: &[u8]) -> Vec<u8> {
            let mut result = sig.to_vec();
            result.extend_from_slice(&(data.len() as u16).to_le_bytes());
            result.extend_from_slice(data);
            result
        }
        fn group(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let mut record = vec![0; 24];
            record[..4].copy_from_slice(sig);
            record[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            record[12..16].copy_from_slice(&id.to_le_bytes());
            record.extend_from_slice(payload);
            let mut group = vec![0; 24];
            group[..4].copy_from_slice(b"GRUP");
            group[4..8].copy_from_slice(&((24 + record.len()) as u32).to_le_bytes());
            group[8..12].copy_from_slice(sig);
            group.extend(record);
            group
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let mut hedr = 1.7f32.to_le_bytes().to_vec();
        hedr.extend_from_slice(&6u32.to_le_bytes());
        hedr.extend_from_slice(&0x803u32.to_le_bytes());
        let header = sub(b"HEDR", &hedr);
        let mut source = vec![0; 24];
        source[..4].copy_from_slice(b"TES4");
        source[4..8].copy_from_slice(&(header.len() as u32).to_le_bytes());
        source.extend(header);
        source.extend(group(
            b"ARMO",
            0x800,
            &[
                sub(b"EDID", b"Armor\0"),
                sub(b"MODL", &0x801u32.to_le_bytes()),
            ]
            .concat(),
        ));
        source.extend(group(
            b"ARMA",
            0x801,
            &[sub(b"EDID", b"Addon\0"), sub(b"MOD3", b"armor.nif\0")].concat(),
        ));
        source.extend(group(b"TXST", 0x802, &sub(b"EDID", b"Texture\0")));
        fs::write(root.join("source.esp"), &source).unwrap();
        let cancel = AtomicBool::new(false);
        let index = crate::inspect_plugin(&root, "source.esp", &cancel).unwrap();
        let get_source = |sig| DraftSource {
            plugin: Plugin {
                name: "source.esp".into(),
                masters: vec![],
                localized: false,
            },
            signature: sig,
            location: index
                .types
                .iter()
                .find(|kind| kind.signature == sig)
                .unwrap()
                .records[0]
                .clone(),
        };
        let armor = get_source(*b"ARMO");
        let addon = get_source(*b"ARMA");
        let texture = get_source(*b"TXST");
        let armor_details =
            crate::inspect_record(&root, "source.esp", *b"ARMO", &armor.location).unwrap();
        let addon_details =
            crate::inspect_record(&root, "source.esp", *b"ARMA", &addon.location).unwrap();
        let texture_details =
            crate::inspect_record(&root, "source.esp", *b"TXST", &texture.location).unwrap();
        let (initial, _, _) = prepare_new_plugin_copy(
            &root,
            &armor,
            &armor_details,
            ("NewArmor", "dest.esp", true),
            0,
            &cancel,
        )
        .unwrap();
        fs::write(root.join("dest.esp"), &initial.output).unwrap();
        let destination = initial.output.clone();
        assert!(
            prepare_existing_plugin_copy(
                &root,
                &armor,
                &armor_details,
                "NewArmor",
                "dest.esp",
                0,
                &cancel
            )
            .is_err()
        );
        let (same_group, id) = prepare_existing_plugin_copy(
            &root,
            &armor,
            &armor_details,
            "AnotherArmor",
            "dest.esp",
            0,
            &cancel,
        )
        .unwrap();
        assert_eq!(id, 0x01000801);
        let indexed = sesp_format::index_plugin(Cursor::new(&same_group.output), 20).unwrap();
        assert_eq!(indexed.len(), 4);
        let copied_armor = indexed.last().unwrap();
        let copied_details = sesp_format::read_record_details(
            &same_group.output[copied_armor.offset as usize + 24..],
            &copied_armor.header,
        )
        .unwrap();
        assert_eq!(
            copied_details.editor_id.as_deref(),
            Some(&b"AnotherArmor"[..])
        );
        assert_eq!(
            copied_details.subrecord_bytes(1),
            Some(&0x801u32.to_le_bytes()[..])
        );
        assert_eq!(same_group.copied_from_name(), Some("source.esp"));
        let (new_group, id) = prepare_existing_plugin_copy(
            &root,
            &addon,
            &addon_details,
            "NewAddon",
            "dest.esp",
            0,
            &cancel,
        )
        .unwrap();
        assert_eq!(id, 0x01000801);
        assert!(new_group.is_cross_plugin_copy());
        let indexed = sesp_format::index_plugin(Cursor::new(&new_group.output), 20).unwrap();
        assert_eq!(indexed.len(), 5);
        let copied = indexed.last().unwrap();
        let details = sesp_format::read_record_details(
            &new_group.output[copied.offset as usize + 24..],
            &copied.header,
        )
        .unwrap();
        assert_eq!(details.editor_id.as_deref(), Some(&b"NewAddon"[..]));
        assert_eq!(details.subrecord_bytes(1), Some(&b"armor.nif\0"[..]));
        let (texture_group, _) = prepare_existing_plugin_copy(
            &root,
            &texture,
            &texture_details,
            "NewTexture",
            "dest.esp",
            0,
            &cancel,
        )
        .unwrap();
        let ordered = sesp_format::index_plugin(Cursor::new(&texture_group.output), 20).unwrap();
        assert!(
            matches!(ordered[1].header, sesp_format::NodeHeader::Group { label, .. } if label == *b"TXST")
        );
        assert!(
            matches!(ordered[3].header, sesp_format::NodeHeader::Group { label, .. } if label == *b"ARMO")
        );
        let mut changed = source.clone();
        changed[8] = 1;
        fs::write(root.join("source.esp"), &changed).unwrap();
        assert!(write_copy(&root, &new_group, 0, &out.join("dest.esp"), &cancel).is_err());
        fs::write(root.join("source.esp"), &source).unwrap();
        let mut changed = destination.clone();
        changed[8] ^= 1;
        fs::write(root.join("dest.esp"), &changed).unwrap();
        assert!(write_copy(&root, &new_group, 0, &out.join("dest.esp"), &cancel).is_err());
        fs::write(root.join("dest.esp"), &destination).unwrap();
        write_copy(&root, &new_group, 0, &out.join("dest.esp"), &cancel).unwrap();
        assert_eq!(fs::read(root.join("source.esp")).unwrap(), source);
        assert_eq!(fs::read(root.join("dest.esp")).unwrap(), destination);
        let mut bad_masters = destination.clone();
        let pos = bad_masters
            .windows(b"source.esp".len())
            .position(|w| w == b"source.esp")
            .unwrap();
        bad_masters[pos] = b'x';
        fs::write(root.join("dest.esp"), &bad_masters).unwrap();
        assert!(
            prepare_existing_plugin_copy(
                &root,
                &armor,
                &armor_details,
                "AnotherArmor",
                "dest.esp",
                0,
                &cancel
            )
            .is_err()
        );
        fs::write(root.join("dest.esp"), &destination).unwrap();
        let mut exhausted = destination.clone();
        exhausted[38..42].copy_from_slice(&0x7ffu32.to_le_bytes());
        fs::write(root.join("dest.esp"), &exhausted).unwrap();
        assert!(
            prepare_existing_plugin_copy(
                &root,
                &addon,
                &addon_details,
                "NewAddon",
                "dest.esp",
                0,
                &cancel
            )
            .is_err()
        );
        let mut invalid_id = destination.clone();
        let original_nodes = sesp_format::index_plugin(Cursor::new(&destination), 10).unwrap();
        let offset = original_nodes.last().unwrap().offset as usize + 12;
        invalid_id[offset..offset + 4].copy_from_slice(&0x03000800u32.to_le_bytes());
        fs::write(root.join("dest.esp"), invalid_id).unwrap();
        assert!(
            prepare_existing_plugin_copy(
                &root,
                &addon,
                &addon_details,
                "NewAddon",
                "dest.esp",
                0,
                &cancel
            )
            .is_err()
        );
    }

    #[test]
    fn new_groups_follow_known_order_and_reject_ambiguous_layouts() {
        use sesp_format::{IndexedNode, NodeHeader};
        fn header() -> IndexedNode {
            IndexedNode {
                offset: 0,
                depth: 0,
                header: NodeHeader::Record {
                    signature: *b"TES4",
                    payload_size: 0,
                    flags: 0,
                    form_id: 0,
                },
            }
        }
        fn group(sig: [u8; 4], offset: u64) -> IndexedNode {
            IndexedNode {
                offset,
                depth: 0,
                header: NodeHeader::Group {
                    label: sig,
                    group_type: 0,
                    total_size: 24,
                },
            }
        }
        assert_eq!(
            missing_group_insertion(
                &[header(), group(*b"ARMO", 24), group(*b"ARMA", 48)],
                *b"TXST",
                72
            )
            .unwrap(),
            24
        );
        assert_eq!(
            missing_group_insertion(&[header(), group(*b"TXST", 24)], *b"ARMO", 48).unwrap(),
            48
        );
        assert!(
            missing_group_insertion(
                &[header(), group(*b"ARMA", 24), group(*b"ARMO", 48)],
                *b"TXST",
                72
            )
            .is_err()
        );
        assert!(missing_group_insertion(&[header(), group(*b"ZZZZ", 24)], *b"TXST", 48).is_err());
        assert!(missing_group_insertion(&[header()], *b"ZZZZ", 24).is_err());
    }

    #[test]
    fn adds_missing_masters_and_remaps_existing_destination_self_references() {
        fn sub(sig: &[u8; 4], value: &[u8]) -> Vec<u8> {
            let mut bytes = sig.to_vec();
            bytes.extend_from_slice(&(value.len() as u16).to_le_bytes());
            bytes.extend_from_slice(value);
            bytes
        }
        fn record(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let mut bytes = vec![0; 24];
            bytes[..4].copy_from_slice(sig);
            bytes[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            bytes[12..16].copy_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(payload);
            bytes
        }
        fn group(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let record = record(sig, id, payload);
            let mut bytes = vec![0; 24];
            bytes[..4].copy_from_slice(b"GRUP");
            bytes[4..8].copy_from_slice(&((24 + record.len()) as u32).to_le_bytes());
            bytes[8..12].copy_from_slice(sig);
            bytes.extend(record);
            bytes
        }
        fn hedr(count: u32, next: u32) -> Vec<u8> {
            [
                1.7f32.to_le_bytes(),
                count.to_le_bytes(),
                next.to_le_bytes(),
            ]
            .concat()
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let base = record(b"TES4", 0, &sub(b"HEDR", &hedr(0, 0x800)));
        fs::write(root.join("base.esm"), &base).unwrap();
        let source_header = [
            sub(b"HEDR", &hedr(2, 0x801)),
            sub(b"MAST", b"base.esm\0"),
            sub(b"DATA", &[0; 8]),
        ]
        .concat();
        let mut source_bytes = record(b"TES4", 0, &source_header);
        source_bytes.extend(group(
            b"ARMA",
            0x01000800,
            &[
                sub(b"EDID", b"SourceAddon\0"),
                sub(b"RNAM", &0x00000888u32.to_le_bytes()),
                // Keeps the source plugin needed as a master.
                sub(b"NAM0", &0x01000801u32.to_le_bytes()),
            ]
            .concat(),
        ));
        fs::write(root.join("source.esp"), &source_bytes).unwrap();
        let alternate = [
            1u32.to_le_bytes().as_slice(),
            4u32.to_le_bytes().as_slice(),
            b"body",
            0x802u32.to_le_bytes().as_slice(),
            0i32.to_le_bytes().as_slice(),
        ]
        .concat();
        let mut dest = record(b"TES4", 0, &sub(b"HEDR", &hedr(6, 0x803)));
        dest.extend(group(b"TXST", 0x802, &sub(b"EDID", b"DestTexture\0")));
        dest.extend(group(
            b"ARMO",
            0x800,
            &[
                sub(b"EDID", b"DestArmor\0"),
                sub(b"MODL", &0x801u32.to_le_bytes()),
                sub(b"MO2S", &alternate),
            ]
            .concat(),
        ));
        dest.extend(group(b"ARMA", 0x801, &sub(b"EDID", b"DestAddon\0")));
        fs::write(root.join("dest.esp"), &dest).unwrap();
        let cancel = AtomicBool::new(false);
        let source_index = crate::inspect_plugin(&root, "source.esp", &cancel).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                name: "source.esp".into(),
                masters: vec!["base.esm".into()],
                localized: false,
            },
            signature: *b"ARMA",
            location: source_index
                .types
                .iter()
                .find(|kind| kind.signature == *b"ARMA")
                .unwrap()
                .records[0]
                .clone(),
        };
        let expected =
            crate::inspect_record(&root, "source.esp", *b"ARMA", &source.location).unwrap();
        let (plan, id) = prepare_existing_plugin_copy(
            &root,
            &source,
            &expected,
            "CopiedAddon",
            "dest.esp",
            0,
            &cancel,
        )
        .unwrap();
        assert_eq!(id, 0x02000803);
        assert_eq!(
            plan.added_masters()
                .iter()
                .map(|plugin| plugin.name.as_str())
                .collect::<Vec<_>>(),
            ["base.esm", "source.esp"]
        );
        assert_eq!(plan.shifted_self_slot(), Some((0, 2)));
        let (_, context) = read_plugin("dest.esp".into(), Cursor::new(&plan.output)).unwrap();
        assert_eq!(context.masters, ["base.esm", "source.esp"]);
        let nodes = sesp_format::index_plugin(Cursor::new(&plan.output), 20).unwrap();
        let find = |id| {
            nodes.iter().find(|node| matches!(node.header, sesp_format::NodeHeader::Record { form_id, .. } if form_id == id)).unwrap()
        };
        let armor = find(0x02000800);
        let armor_details = sesp_format::read_record_details(
            &plan.output[armor.offset as usize + 24..],
            &armor.header,
        )
        .unwrap();
        assert_eq!(
            armor_details.subrecord_bytes(1),
            Some(&0x02000801u32.to_le_bytes()[..])
        );
        assert_eq!(
            sesp_schema::alternate_textures(armor_details.subrecord_bytes(2).unwrap()).unwrap()[0]
                .texture,
            0x02000802
        );
        assert!(
            matches!(find(0x02000802).header, sesp_format::NodeHeader::Record { signature, .. } if signature == *b"TXST")
        );
        assert!(
            matches!(find(0x02000801).header, sesp_format::NodeHeader::Record { signature, .. } if signature == *b"ARMA")
        );
        let copied = find(id);
        let copied_details = sesp_format::read_record_details(
            &plan.output[copied.offset as usize + 24..],
            &copied.header,
        )
        .unwrap();
        assert_eq!(
            copied_details.subrecord_bytes(1),
            Some(&0x00000888u32.to_le_bytes()[..])
        );
        let mut changed_base = base.clone();
        changed_base[9] = 0x02;
        fs::write(root.join("base.esm"), changed_base).unwrap();
        assert!(write_copy(&root, &plan, 0, &out.join("dest.esp"), &cancel).is_err());
        assert!(!out.join("dest.esp").exists());
        fs::write(root.join("base.esm"), &base).unwrap();
        write_copy(&root, &plan, 0, &out.join("dest.esp"), &cancel).unwrap();
        assert_eq!(fs::read(root.join("dest.esp")).unwrap(), dest);
        assert_eq!(fs::read(root.join("source.esp")).unwrap(), source_bytes);

        // A reference-bearing or unrecognized destination subrecord blocks the
        // global slot shift rather than being guessed or silently preserved.
        let mut unknown_field = dest.clone();
        let offset = unknown_field
            .windows(4)
            .position(|bytes| bytes == b"MO2S")
            .unwrap();
        unknown_field[offset..offset + 4].copy_from_slice(b"UNKN");
        fs::write(root.join("dest.esp"), &unknown_field).unwrap();
        assert!(
            prepare_existing_plugin_copy(
                &root,
                &source,
                &expected,
                "OtherAddon",
                "dest.esp",
                0,
                &cancel
            )
            .is_err()
        );

        // Unknown header fields such as override lists are not safe to shift.
        let header_end = 24 + u32::from_le_bytes(dest[4..8].try_into().unwrap()) as usize;
        let onam = sub(b"ONAM", &0x800u32.to_le_bytes());
        let mut unknown_header = dest[..header_end].to_vec();
        unknown_header.extend_from_slice(&onam);
        unknown_header.extend_from_slice(&dest[header_end..]);
        let header_len = (header_end - 24 + onam.len()) as u32;
        unknown_header[4..8].copy_from_slice(&header_len.to_le_bytes());
        fs::write(root.join("dest.esp"), &unknown_header).unwrap();
        assert!(
            prepare_existing_plugin_copy(
                &root,
                &source,
                &expected,
                "OtherAddon",
                "dest.esp",
                0,
                &cancel
            )
            .is_err()
        );

        // An already listed source whose own missing master would be appended
        // after it cannot be made valid by this append-only operation.
        let mut wrong_order = dest[..header_end].to_vec();
        wrong_order.extend(sub(b"MAST", b"source.esp\0"));
        wrong_order.extend(sub(b"DATA", &[0; 8]));
        let header_len = (wrong_order.len() - 24) as u32;
        wrong_order[4..8].copy_from_slice(&header_len.to_le_bytes());
        wrong_order.extend_from_slice(&dest[header_end..]);
        fs::write(root.join("dest.esp"), &wrong_order).unwrap();
        assert!(
            prepare_existing_plugin_copy(
                &root,
                &source,
                &expected,
                "OtherAddon",
                "dest.esp",
                0,
                &cancel
            )
            .is_err()
        );
        fs::write(root.join("dest.esp"), &dest).unwrap();
        fs::remove_file(root.join("base.esm")).unwrap();
        assert!(
            prepare_existing_plugin_copy(
                &root,
                &source,
                &expected,
                "OtherAddon",
                "dest.esp",
                0,
                &cancel
            )
            .is_err()
        );
        fs::write(root.join("base.esm"), &base).unwrap();

        let index = sesp_format::index_plugin(Cursor::new(&dest), 20).unwrap();
        let armor_group = index.iter().find(|node| matches!(node.header, sesp_format::NodeHeader::Group { label, .. } if label == *b"ARMO")).unwrap();
        let armor_record = index.iter().find(|node| matches!(node.header, sesp_format::NodeHeader::Record { signature, .. } if signature == *b"ARMO")).unwrap();
        let sesp_format::NodeHeader::Record { payload_size, .. } = armor_record.header else {
            unreachable!()
        };
        let start = armor_record.offset as usize;
        let end = start + 24 + payload_size as usize;
        let mut compressor =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        compressor.write_all(&dest[start + 24..end]).unwrap();
        let compressed = compressor.finish().unwrap();
        let mut compressed_record = dest[start..start + 24].to_vec();
        compressed_record[4..8].copy_from_slice(&((4 + compressed.len()) as u32).to_le_bytes());
        compressed_record[8..12].copy_from_slice(&0x0004_0000u32.to_le_bytes());
        compressed_record.extend_from_slice(&payload_size.to_le_bytes());
        compressed_record.extend(compressed);
        let mut compressed_dest = dest[..start].to_vec();
        compressed_dest.extend_from_slice(&compressed_record);
        compressed_dest.extend_from_slice(&dest[end..]);
        let group_offset = armor_group.offset as usize;
        compressed_dest[group_offset + 4..group_offset + 8]
            .copy_from_slice(&((24 + compressed_record.len()) as u32).to_le_bytes());
        fs::write(root.join("dest.esp"), &compressed_dest).unwrap();
        let (compressed_plan, _) = prepare_existing_plugin_copy(
            &root,
            &source,
            &expected,
            "CompressedCopy",
            "dest.esp",
            0,
            &cancel,
        )
        .unwrap();
        let nodes = sesp_format::index_plugin(Cursor::new(&compressed_plan.output), 20).unwrap();
        let armor = nodes.iter().find(|node| matches!(node.header, sesp_format::NodeHeader::Record { form_id: 0x02000800, flags, .. } if flags & 0x0004_0000 != 0)).unwrap();
        let details = sesp_format::read_record_details(
            &compressed_plan.output[armor.offset as usize + 24..],
            &armor.header,
        )
        .unwrap();
        assert_eq!(
            details.subrecord_bytes(1),
            Some(&0x02000801u32.to_le_bytes()[..])
        );
        assert_eq!(
            sesp_schema::alternate_textures(details.subrecord_bytes(2).unwrap()).unwrap()[0]
                .texture,
            0x02000802
        );
    }

    #[test]
    fn duplicates_compressed_light_record_with_master_slot() {
        use flate2::{Compression, write::ZlibEncoder};
        let dir = tempfile::tempdir().unwrap();
        let mut header_payload = b"HEDR\x0c\x00".to_vec();
        header_payload.extend_from_slice(&1.7f32.to_le_bytes());
        header_payload.extend_from_slice(&2u32.to_le_bytes());
        header_payload.extend_from_slice(&0x801u32.to_le_bytes());
        header_payload.extend_from_slice(b"MAST\x0b\x00master.esm\0");
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        bytes[4..8].copy_from_slice(&(header_payload.len() as u32).to_le_bytes());
        bytes[8..12].copy_from_slice(&0x200u32.to_le_bytes());
        bytes.extend_from_slice(&header_payload);
        let payload = b"EDID\x04\x00Old\x00UNKN\x04\x00data";
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(payload).unwrap();
        let compressed = encoder.finish().unwrap();
        let mut record = vec![0; 24];
        record[..4].copy_from_slice(b"TXST");
        record[4..8].copy_from_slice(&((compressed.len() + 4) as u32).to_le_bytes());
        record[8..12].copy_from_slice(&0x40000u32.to_le_bytes());
        record[12..16].copy_from_slice(&0x01000800u32.to_le_bytes());
        record.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        record.extend_from_slice(&compressed);
        let offset = (bytes.len() + 24) as u64;
        let mut group = vec![0; 24];
        group[..4].copy_from_slice(b"GRUP");
        group[4..8].copy_from_slice(&((24 + record.len()) as u32).to_le_bytes());
        group[8..12].copy_from_slice(b"TXST");
        group.extend_from_slice(&record);
        bytes.extend_from_slice(&group);
        fs::write(dir.path().join("fixture.esp"), &bytes).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                localized: false,
                name: "fixture.esp".into(),
                masters: vec!["master.esm".into()],
            },
            signature: *b"TXST",
            location: RecordLocation {
                raw_form_id: 0x01000800,
                offset,
                flags: 0x40000,
            },
        };
        let header = sesp_format::read_node_header(&record[..]).unwrap();
        let expected = sesp_format::read_record_details(&record[24..], &header).unwrap();
        let (plan, id) = prepare_duplicate_export(
            dir.path(),
            &source,
            &expected,
            "NewTexture",
            0,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(id, 0x01000801);
        let nodes = sesp_format::index_plugin(Cursor::new(&plan.output), 10).unwrap();
        let copied = nodes.last().unwrap();
        let details = sesp_format::read_record_details(
            &plan.output[copied.offset as usize + 24..],
            &copied.header,
        )
        .unwrap();
        assert_eq!(details.editor_id.as_deref(), Some(&b"NewTexture"[..]));
        assert_eq!(details.subrecord_bytes(1), Some(&b"data"[..]));
    }

    #[test]
    fn exports_validated_copy_without_changing_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let (original, source) = fixture(&root);
        let (workspace, plan) = ready(&root, &source);
        let cancel = AtomicBool::new(false);
        assert_eq!(plan.name(), "fixture.esp");
        assert_eq!(plan.count(), 1);
        assert_eq!(plan.revision(), workspace.revision());
        assert_eq!(plan.original_size(), original.len());
        assert_eq!(plan.output_size(), plan.output.len());
        assert!(plan.output_size > plan.original_size);
        write_copy(
            &root,
            &plan,
            workspace.revision(),
            &out.join("fixture.esp"),
            &cancel,
        )
        .unwrap();
        let copy = fs::read(out.join("fixture.esp")).unwrap();
        let header = sesp_format::read_node_header(&copy[24..]).unwrap();
        let details = sesp_format::read_record_details(&copy[48..], &header).unwrap();
        assert_eq!(details.editor_id.as_deref(), Some(&b"A_Longer_Name"[..]));
        assert_eq!(details.subrecord_bytes(0), Some(&b"abc"[..]));
        assert_eq!(details.subrecord_bytes(2), Some(&b"xy"[..]));
        assert_eq!(fs::read(root.join("fixture.esp")).unwrap(), original);
        assert!(
            write_copy(
                &root,
                &plan,
                workspace.revision(),
                &out.join("fixture.esp"),
                &cancel
            )
            .is_err()
        );
        assert_eq!(fs::read(out.join("fixture.esp")).unwrap(), copy);
    }
    #[test]
    fn exports_all_approved_drafts_for_one_plugin() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let (mut bytes, first) = fixture(&root);
        let second_offset = bytes.len() as u64;
        let mut second = [0; 24];
        second[..4].copy_from_slice(b"MISC");
        second[4..8].copy_from_slice(&13u32.to_le_bytes());
        second[12..16].copy_from_slice(&0x801u32.to_le_bytes());
        bytes.extend_from_slice(&second);
        bytes.extend_from_slice(b"EDID\x07\x00Second\x00");
        fs::write(root.join("fixture.esp"), &bytes).unwrap();
        let second = DraftSource {
            plugin: first.plugin.clone(),
            signature: *b"MISC",
            location: RecordLocation {
                raw_form_id: 0x801,
                offset: second_offset,
                flags: 0,
            },
        };
        let cancel = AtomicBool::new(false);
        let mut workspace = DraftWorkspace::default();
        for (source, value) in [(first, "FirstExtended"), (second, "S")] {
            let snapshot = read_editor_id(&root, &source, &cancel).unwrap();
            let proposal = workspace.propose(snapshot.clone(), value.into()).unwrap();
            workspace.apply(&proposal, &snapshot).unwrap();
        }
        let request = workspace.export_request("fixture.esp").unwrap();
        let plan = prepare_export(&root, &request, &cancel).unwrap();
        assert_eq!(plan.count(), 2);
        write_copy(
            &root,
            &plan,
            workspace.revision(),
            &out.join("fixture.esp"),
            &cancel,
        )
        .unwrap();
        let output = fs::read(out.join("fixture.esp")).unwrap();
        let nodes = sesp_format::index_plugin(Cursor::new(&output), 10).unwrap();
        let ids: Vec<_> = nodes
            .iter()
            .skip(1)
            .map(|node| {
                let offset = node.offset as usize;
                sesp_format::read_record_details(&output[offset + 24..], &node.header)
                    .unwrap()
                    .editor_id
                    .unwrap()
            })
            .collect();
        assert_eq!(ids, [b"FirstExtended".to_vec(), b"S".to_vec()]);
        assert_eq!(fs::read(root.join("fixture.esp")).unwrap(), bytes);
    }

    #[test]
    fn exports_editor_id_and_multiple_numeric_fields_from_the_same_record() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let (mut bytes, source) = fixture(&root);
        let payload_len = u32::from_le_bytes(bytes[28..32].try_into().unwrap());
        bytes[28..32].copy_from_slice(&(payload_len + 14).to_le_bytes());
        bytes.extend_from_slice(b"DATA\x08\x00");
        bytes.extend_from_slice(&10i32.to_le_bytes());
        bytes.extend_from_slice(&1.5f32.to_le_bytes());
        fs::write(root.join("fixture.esp"), &bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let mut workspace = DraftWorkspace::default();
        let original = read_editor_id(&root, &source, &cancel).unwrap();
        let proposal = workspace
            .propose(original.clone(), "Renamed".into())
            .unwrap();
        workspace.apply(&proposal, &original).unwrap();
        let snapshot = crate::draft::read_numeric(&root, &source, 3, &cancel).unwrap();
        for (field, text) in [("Value", "42"), ("Weight", "2.75")] {
            let proposal = workspace
                .propose_numeric(snapshot.clone(), field, text)
                .unwrap();
            workspace.apply_numeric(&proposal, &snapshot).unwrap();
        }
        let numeric = workspace.numeric_edits()[0].clone();
        assert_eq!(
            crate::draft::open_numeric_draft(&root, &numeric, &cancel)
                .unwrap()
                .name,
            "fixture.esp"
        );
        let request = workspace.export_request("fixture.esp").unwrap();
        let plan = prepare_export(&root, &request, &cancel).unwrap();
        assert_eq!(plan.count(), 2);
        write_copy(
            &root,
            &plan,
            workspace.revision(),
            &out.join("fixture.esp"),
            &cancel,
        )
        .unwrap();
        let output = fs::read(out.join("fixture.esp")).unwrap();
        let header = sesp_format::read_node_header(&output[24..]).unwrap();
        let details = sesp_format::read_record_details(&output[48..], &header).unwrap();
        assert_eq!(details.editor_id.as_deref(), Some(&b"Renamed"[..]));
        assert_eq!(details.subrecord_bytes(0), Some(&b"abc"[..]));
        let data = details.subrecord_bytes(3).unwrap();
        assert_eq!(i32::from_le_bytes(data[..4].try_into().unwrap()), 42);
        assert_eq!(f32::from_le_bytes(data[4..8].try_into().unwrap()), 2.75);
        assert_eq!(fs::read(root.join("fixture.esp")).unwrap(), bytes);
    }

    #[test]
    fn exports_a_numeric_only_draft_without_an_editor_id() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&14u32.to_le_bytes());
        record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
        bytes.extend_from_slice(&record);
        bytes.extend_from_slice(b"DATA\x08\x00");
        bytes.extend_from_slice(&10i32.to_le_bytes());
        bytes.extend_from_slice(&1.5f32.to_le_bytes());
        fs::write(root.join("fixture.esp"), &bytes).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                localized: false,
                name: "fixture.esp".into(),
                masters: vec![],
            },
            signature: *b"ARMO",
            location: RecordLocation {
                raw_form_id: 0x800,
                offset: 24,
                flags: 0,
            },
        };
        let cancel = AtomicBool::new(false);
        let mut workspace = DraftWorkspace::default();
        let snapshot = crate::draft::read_numeric(&root, &source, 0, &cancel).unwrap();
        let proposal = workspace
            .propose_numeric(snapshot.clone(), "Weight", "4.5")
            .unwrap();
        workspace.apply_numeric(&proposal, &snapshot).unwrap();
        let request = workspace.export_request("fixture.esp").unwrap();
        let plan = prepare_export(&root, &request, &cancel).unwrap();
        assert_eq!(plan.count(), 1);
        write_copy(
            &root,
            &plan,
            workspace.revision(),
            &out.join("fixture.esp"),
            &cancel,
        )
        .unwrap();
        let output = fs::read(out.join("fixture.esp")).unwrap();
        let header = sesp_format::read_node_header(&output[24..]).unwrap();
        let details = sesp_format::read_record_details(&output[48..], &header).unwrap();
        assert!(details.editor_id.is_none());
        let data = details.subrecord_bytes(0).unwrap();
        assert_eq!(i32::from_le_bytes(data[..4].try_into().unwrap()), 10);
        assert_eq!(f32::from_le_bytes(data[4..8].try_into().unwrap()), 4.5);
        assert_eq!(fs::read(root.join("fixture.esp")).unwrap(), bytes);
    }

    #[test]
    fn texture_flag_draft_undo_redo_and_export_preserve_other_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let mut bytes = vec![0; 24];
        bytes[..4].copy_from_slice(b"TES4");
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"TXST");
        record[4..8].copy_from_slice(&17u32.to_le_bytes());
        record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
        bytes.extend_from_slice(&record);
        bytes.extend_from_slice(b"DNAM\x02\x00\x05\x80UNKN\x03\x00abc");
        fs::write(root.join("fixture.esp"), &bytes).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                localized: false,
                name: "fixture.esp".into(),
                masters: vec![],
            },
            signature: *b"TXST",
            location: RecordLocation {
                raw_form_id: 0x800,
                offset: 24,
                flags: 0,
            },
        };
        let cancel = AtomicBool::new(false);
        let mut workspace = DraftWorkspace::default();
        let snapshot = crate::draft::read_numeric(&root, &source, 0, &cancel).unwrap();
        let proposal = workspace
            .propose_numeric(snapshot.clone(), "Texture flags", "32774")
            .unwrap();
        workspace.apply_numeric(&proposal, &snapshot).unwrap();
        workspace.undo().unwrap();
        assert!(workspace.numeric_edits().is_empty());
        workspace.redo().unwrap();
        let plan = prepare_export(
            &root,
            &workspace.export_request("fixture.esp").unwrap(),
            &cancel,
        )
        .unwrap();
        write_copy(
            &root,
            &plan,
            workspace.revision(),
            &out.join("fixture.esp"),
            &cancel,
        )
        .unwrap();
        let output = fs::read(out.join("fixture.esp")).unwrap();
        let header = sesp_format::read_node_header(&output[24..]).unwrap();
        let details = sesp_format::read_record_details(&output[48..], &header).unwrap();
        assert_eq!(details.subrecord_bytes(0), Some(&[6, 128][..]));
        assert_eq!(details.subrecord_bytes(1), Some(&b"abc"[..]));
        assert_eq!(fs::read(root.join("fixture.esp")).unwrap(), bytes);
    }

    #[test]
    fn long_alternate_texture_lists_are_edited_and_saved() {
        let sub = |sig: &[u8; 4], payload: &[u8]| {
            let mut out = sig.to_vec();
            out.extend((payload.len() as u16).to_le_bytes());
            out.extend(payload);
            out
        };
        let rec = |sig: &[u8; 4], id: u32, payload: &[u8]| {
            let mut out = vec![0; 24];
            out[..4].copy_from_slice(sig);
            out[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            out[12..16].copy_from_slice(&id.to_le_bytes());
            out.extend(payload);
            out
        };
        let mut list = 40u32.to_le_bytes().to_vec();
        for entry in 0..40i32 {
            list.extend(8u32.to_le_bytes());
            list.extend(format!("Shape {entry:02}").as_bytes());
            list.extend(0x810u32.to_le_bytes());
            list.extend(entry.to_le_bytes());
        }
        let dir = tempfile::tempdir().unwrap();
        let (root, out) = (dir.path().join("Data"), dir.path().join("Output"));
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let mut bytes = rec(b"TES4", 0, &[]);
        let offset = bytes.len() as u64;
        let body = [sub(b"EDID", b"Addon\0"), sub(b"MO3S", &list)].concat();
        bytes.extend(rec(b"ARMA", 0x800, &body));
        bytes.extend(rec(b"TXST", 0x810, &sub(b"EDID", b"First\0")));
        fs::write(root.join("long.esp"), &bytes).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                name: "long.esp".into(),
                masters: vec![],
                localized: false,
            },
            signature: *b"ARMA",
            location: RecordLocation {
                raw_form_id: 0x800,
                offset,
                flags: 0,
            },
        };
        let cancel = AtomicBool::new(false);
        let snapshot = crate::draft::read_alternate(&root, &source, 1, &cancel).unwrap();
        let mut workspace = DraftWorkspace::default();
        let field = sesp_schema::AlternateField::Name;
        let proposal = workspace
            .propose_alternate(snapshot.clone(), 39, field, "Renamed shape")
            .unwrap();
        workspace.apply_alternate(&proposal, &snapshot).unwrap();
        let request = workspace.export_request("long.esp").unwrap();
        let plan = prepare_export(&root, &request, &cancel).unwrap();
        let copy = out.join("long.esp");
        write_copy(&root, &plan, workspace.revision(), &copy, &cancel).unwrap();
        let (saved, _) =
            crate::inspect_record_with_context(&out, "long.esp", *b"ARMA", &source.location)
                .unwrap();
        let entries = sesp_schema::alternate_textures(saved.subrecord_bytes(1).unwrap()).unwrap();
        assert_eq!(entries.len(), 40);
        assert_eq!(entries[39].name, b"Renamed shape");
        assert_eq!((entries[39].texture, entries[39].index), (0x810, 39));
        let before = sesp_schema::alternate_textures(&list).unwrap();
        assert_eq!(entries[..39], before[..39]);
        assert_eq!(fs::read(root.join("long.esp")).unwrap(), bytes);
    }

    #[test]
    fn alternate_texture_drafts_validate_targets_and_export_all_entry_edits() {
        fn sub(sig: &[u8; 4], payload: &[u8]) -> Vec<u8> {
            let mut out = sig.to_vec();
            out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
            out.extend_from_slice(payload);
            out
        }
        fn rec(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let mut out = vec![0; 24];
            out[..4].copy_from_slice(sig);
            out[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            out[12..16].copy_from_slice(&id.to_le_bytes());
            out.extend_from_slice(payload);
            out
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let mut master = rec(b"TES4", 0, &[]);
        master.extend(rec(b"TXST", 0x800, &sub(b"EDID", b"First\0")));
        master.extend(rec(b"TXST", 0x801, &sub(b"EDID", b"Second\0")));
        master.extend(rec(b"ARMO", 0x802, &[]));
        fs::write(root.join("master.esm"), &master).unwrap();
        let alternate = [
            2u32.to_le_bytes().as_slice(),
            3u32.to_le_bytes().as_slice(),
            b"one",
            0x800u32.to_le_bytes().as_slice(),
            1i32.to_le_bytes().as_slice(),
            3u32.to_le_bytes().as_slice(),
            b"two",
            0x800u32.to_le_bytes().as_slice(),
            2i32.to_le_bytes().as_slice(),
        ]
        .concat();
        let header = [sub(b"MAST", b"master.esm\0"), sub(b"DATA", &[0; 8])].concat();
        let mut bytes = rec(b"TES4", 0, &header);
        let offset = bytes.len() as u64;
        bytes.extend(rec(
            b"ARMA",
            0x01000800,
            &[
                sub(b"EDID", b"Addon\0"),
                sub(b"MO3S", &alternate),
                sub(b"UNKN", b"preserve"),
                sub(b"MO5S", &0u32.to_le_bytes()),
            ]
            .concat(),
        ));
        fs::write(root.join("fixture.esp"), &bytes).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                name: "fixture.esp".into(),
                masters: vec!["master.esm".into()],
                localized: false,
            },
            signature: *b"ARMA",
            location: RecordLocation {
                raw_form_id: 0x01000800,
                offset,
                flags: 0,
            },
        };
        let cancel = AtomicBool::new(false);
        let snapshot = crate::draft::read_alternate(&root, &source, 1, &cancel).unwrap();
        let mut workspace = DraftWorkspace::default();
        let mut unsupported = snapshot.clone();
        unsupported.subrecord = *b"UNKN";
        assert!(
            workspace
                .propose_alternate(unsupported, 0, sesp_schema::AlternateField::Name, "shape")
                .is_err()
        );
        let proposal = workspace
            .propose_alternate(
                snapshot.clone(),
                0,
                sesp_schema::AlternateField::Name,
                "longer shape",
            )
            .unwrap();
        let mut tampered = proposal.clone();
        tampered.after = "tampered".into();
        assert!(workspace.apply_alternate(&tampered, &snapshot).is_err());
        let mut stale = snapshot.clone();
        stale.bytes[8] ^= 1;
        assert!(workspace.apply_alternate(&proposal, &stale).is_err());
        assert!(workspace.is_empty());
        // A remove followed by an add can keep the same count and FormIDs;
        // the newly chosen target still needs revalidation before publication.
        let remove = workspace
            .propose_alternate(snapshot.clone(), 0, sesp_schema::AlternateField::Remove, "")
            .unwrap();
        workspace.apply_alternate(&remove, &snapshot).unwrap();
        let add = workspace
            .propose_alternate(
                snapshot.clone(),
                1,
                sesp_schema::AlternateField::Add,
                "00000800",
            )
            .unwrap();
        workspace.apply_alternate(&add, &snapshot).unwrap();
        let same_count_plan = prepare_export(
            &root,
            &workspace.export_request("fixture.esp").unwrap(),
            &cancel,
        )
        .unwrap();
        let without_first = [
            rec(b"TES4", 0, &[]),
            rec(b"TXST", 0x801, &sub(b"EDID", b"Second\0")),
            rec(b"ARMO", 0x802, &[]),
        ]
        .concat();
        fs::write(root.join("master.esm"), without_first).unwrap();
        assert!(
            write_copy(
                &root,
                &same_count_plan,
                workspace.revision(),
                &out.join("fixture.esp"),
                &cancel
            )
            .is_err()
        );
        fs::write(root.join("master.esm"), &master).unwrap();
        workspace.discard_all().unwrap();
        for (index, field, value) in [
            (0, sesp_schema::AlternateField::Name, "longer shape"),
            (1, sesp_schema::AlternateField::Index, "-7"),
            (1, sesp_schema::AlternateField::Texture, "00000801"),
        ] {
            let proposal = workspace
                .propose_alternate(snapshot.clone(), index, field, value)
                .unwrap();
            workspace.apply_alternate(&proposal, &snapshot).unwrap();
        }
        let edit = workspace.get_alternate(&snapshot).unwrap();
        assert_eq!(crate::draft::alternate_changes(edit).unwrap().len(), 3);
        let add = workspace
            .propose_alternate(
                snapshot.clone(),
                2,
                sesp_schema::AlternateField::Add,
                "00000801",
            )
            .unwrap();
        workspace.apply_alternate(&add, &snapshot).unwrap();
        let remove = workspace
            .propose_alternate(snapshot.clone(), 0, sesp_schema::AlternateField::Remove, "")
            .unwrap();
        workspace.apply_alternate(&remove, &snapshot).unwrap();
        let changes =
            crate::draft::alternate_changes(workspace.get_alternate(&snapshot).unwrap()).unwrap();
        assert_eq!(changes.len(), 1);
        assert!(!changes[0].1.contains("longer shape"));
        assert!(changes[0].2.contains("two"));
        assert!(
            workspace
                .propose_alternate(
                    snapshot.clone(),
                    1,
                    sesp_schema::AlternateField::Texture,
                    "02000801"
                )
                .is_err()
        );
        assert!(
            crate::draft::validate_reference_target(&root, &source, *b"MO3S", 0x802, &cancel)
                .is_err()
        );
        assert!(workspace.undo().unwrap());
        assert!(workspace.redo().unwrap());
        let empty_snapshot = crate::draft::read_alternate(&root, &source, 3, &cancel).unwrap();
        let add_to_empty = workspace
            .propose_alternate(
                empty_snapshot.clone(),
                0,
                sesp_schema::AlternateField::Add,
                "00000800",
            )
            .unwrap();
        workspace
            .apply_alternate(&add_to_empty, &empty_snapshot)
            .unwrap();
        let plan = prepare_export(
            &root,
            &workspace.export_request("fixture.esp").unwrap(),
            &cancel,
        )
        .unwrap();
        let mut changed_master = master.clone();
        changed_master.truncate(
            changed_master.len()
                - rec(b"ARMO", 0x802, &[]).len()
                - rec(b"TXST", 0x801, &sub(b"EDID", b"Second\0")).len(),
        );
        fs::write(root.join("master.esm"), changed_master).unwrap();
        assert!(
            write_copy(
                &root,
                &plan,
                workspace.revision(),
                &out.join("fixture.esp"),
                &cancel
            )
            .is_err()
        );
        fs::write(root.join("master.esm"), &master).unwrap();
        write_copy(
            &root,
            &plan,
            workspace.revision(),
            &out.join("fixture.esp"),
            &cancel,
        )
        .unwrap();
        let result = fs::read(out.join("fixture.esp")).unwrap();
        let nodes = sesp_format::index_plugin(Cursor::new(&result), 10).unwrap();
        let node = nodes.last().unwrap();
        let details =
            sesp_format::read_record_details(&result[node.offset as usize + 24..], &node.header)
                .unwrap();
        let entries = sesp_schema::alternate_textures(details.subrecord_bytes(1).unwrap()).unwrap();
        assert_eq!(
            (entries[0].name, entries[0].texture, entries[0].index),
            (&b"two"[..], 0x801, -7)
        );
        assert_eq!(
            (entries[1].name, entries[1].texture, entries[1].index),
            (&b""[..], 0x801, 0)
        );
        assert_eq!(details.subrecord_bytes(2), Some(&b"preserve"[..]));
        assert_eq!(
            sesp_schema::alternate_textures(details.subrecord_bytes(3).unwrap()).unwrap()[0]
                .texture,
            0x800
        );
        assert_eq!(fs::read(root.join("fixture.esp")).unwrap(), bytes);
    }

    #[test]
    fn outfit_reference_drafts_require_a_live_typed_target_through_export() {
        fn record(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let mut bytes = vec![0; 24];
            bytes[..4].copy_from_slice(sig);
            bytes[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            bytes[12..16].copy_from_slice(&id.to_le_bytes());
            bytes.extend(payload);
            bytes
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let mut master = record(b"TES4", 0, &[]);
        master.extend(record(b"ARMA", 0x801, &[]));
        master.extend(record(b"ARMA", 0x802, &[]));
        master.extend(record(b"MISC", 0x803, &[]));
        fs::write(root.join("master.esm"), &master).unwrap();
        let mut source_bytes = record(
            b"TES4",
            0,
            b"MAST\x0b\x00master.esm\0DATA\x08\x00\0\0\0\0\0\0\0\0",
        );
        source_bytes.extend(record(
            b"ARMO",
            0x01000800,
            b"MODL\x04\x00\x01\x08\x00\x00UNKN\x03\x00abc",
        ));
        fs::write(root.join("source.esp"), &source_bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let index = crate::inspect_plugin(&root, "source.esp", &cancel).unwrap();
        let location = index
            .types
            .iter()
            .find(|t| t.signature == *b"ARMO")
            .unwrap()
            .records[0]
            .clone();
        let source = DraftSource {
            plugin: Plugin {
                name: "source.esp".into(),
                masters: vec!["master.esm".into()],
                localized: false,
            },
            signature: *b"ARMO",
            location,
        };
        let kind = crate::draft::ListKind::Armature;
        let (details, _) = crate::inspect_record_with_context(
            &root,
            "source.esp",
            source.signature,
            &source.location,
        )
        .unwrap();
        let snapshot = crate::draft::run_snapshot(source.clone(), kind, &details).unwrap();
        let mut deleted = master.clone();
        deleted[56] = 0x20;
        fs::write(root.join("master.esm"), &deleted).unwrap();
        assert!(
            crate::draft::validate_reference_target(&root, &source, *b"MODL", 0x802, &cancel)
                .is_err()
        );
        fs::write(root.join("master.esm"), &master).unwrap();
        let mut workspace = DraftWorkspace::default();
        for value in [0, 0x02000802] {
            let change = crate::draft::RunChange::Replace(0, value);
            assert!(crate::draft::preview_run(&root, 0, &snapshot, None, change, &cancel).is_err());
        }
        for raw in [0x803, 0x804, 0x02000802] {
            assert!(
                crate::draft::validate_reference_target(&root, &source, *b"MODL", raw, &cancel)
                    .is_err()
            );
        }
        assert!(
            crate::draft::validate_reference_target(&root, &source, *b"UNKN", 0x802, &cancel)
                .is_err()
        );
        assert!(
            crate::draft::validate_reference_target(
                &root,
                &source,
                *b"MODL",
                0x802,
                &AtomicBool::new(true)
            )
            .is_err()
        );
        let mut ambiguous = master.clone();
        ambiguous.extend(record(b"ARMA", 0x802, &[]));
        fs::write(root.join("master.esm"), &ambiguous).unwrap();
        assert!(
            crate::draft::validate_reference_target(&root, &source, *b"MODL", 0x802, &cancel)
                .is_err()
        );
        fs::write(root.join("master.esm"), &master).unwrap();
        crate::draft::validate_reference_target(&root, &source, *b"MODL", 0x802, &cancel).unwrap();
        let change = crate::draft::RunChange::Replace(0, 0x802);
        let proposal =
            crate::draft::preview_run(&root, 0, &snapshot, None, change, &cancel).unwrap();
        workspace.set_run(proposal).unwrap();
        workspace.undo().unwrap();
        workspace.redo().unwrap();
        let plan = prepare_export(
            &root,
            &workspace.export_request("source.esp").unwrap(),
            &cancel,
        )
        .unwrap();
        let mut changed = master.clone();
        changed[48..52].copy_from_slice(b"MISC");
        fs::write(root.join("master.esm"), &changed).unwrap();
        assert!(
            write_copy(
                &root,
                &plan,
                workspace.revision(),
                &out.join("source.esp"),
                &cancel
            )
            .is_err()
        );
        assert!(!out.join("source.esp").exists());
        fs::write(root.join("master.esm"), &master).unwrap();
        write_copy(
            &root,
            &plan,
            workspace.revision(),
            &out.join("source.esp"),
            &cancel,
        )
        .unwrap();
        let output = fs::read(out.join("source.esp")).unwrap();
        let nodes = sesp_format::index_plugin(Cursor::new(&output), 10).unwrap();
        let node = nodes.last().unwrap();
        let details =
            sesp_format::read_record_details(&output[node.offset as usize + 24..], &node.header)
                .unwrap();
        assert_eq!(
            details.subrecord_bytes(0),
            Some(&0x802u32.to_le_bytes()[..])
        );
        assert_eq!(details.subrecord_bytes(1), Some(&b"abc"[..]));
        assert_eq!(fs::read(root.join("source.esp")).unwrap(), source_bytes);
    }

    #[test]
    fn exports_header_and_texture_text_with_editor_id_in_one_copy() {
        fn sub(sig: &[u8; 4], value: &[u8]) -> Vec<u8> {
            let mut bytes = sig.to_vec();
            bytes.extend_from_slice(&(value.len() as u16).to_le_bytes());
            bytes.extend_from_slice(value);
            bytes
        }
        fn record(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let mut bytes = vec![0; 24];
            bytes[..4].copy_from_slice(sig);
            bytes[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            bytes[12..16].copy_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(payload);
            bytes
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let header = [
            sub(b"CNAM", b"Old author\0"),
            sub(b"SNAM", b"Old description\0"),
        ]
        .concat();
        let mut bytes = record(b"TES4", 0, &header);
        let body = [
            sub(b"EDID", b"OldId\0"),
            sub(b"TX00", b"old.dds\0"),
            sub(b"TX01", b"second.dds\0"),
            sub(b"UNKN", b"preserve"),
        ]
        .concat();
        let txst = record(b"TXST", 0x800, &body);
        let mut group = vec![0; 24];
        group[..4].copy_from_slice(b"GRUP");
        group[4..8].copy_from_slice(&((24 + txst.len()) as u32).to_le_bytes());
        group[8..12].copy_from_slice(b"TXST");
        let txst_offset = (bytes.len() + 24) as u64;
        group.extend(txst);
        bytes.extend(group);
        let arma_offset = bytes.len() as u64;
        bytes.extend(record(
            b"ARMA",
            0x801,
            &[
                sub(b"MOD3", b"old.nif\0"),
                sub(b"MO3T", b"unknown-model-data"),
                sub(b"BOD2", &[4, 0, 0, 128, 2, 0, 0, 0]),
                sub(
                    b"DNAM",
                    &[
                        10, 20, 0x81, 0x40, 0xa1, 0xa2, 7, 0xa3, 0, 0, 0, 0, 0xf1, 0xf2,
                    ],
                ),
            ]
            .concat(),
        ));
        let armor_offset = bytes.len() as u64;
        bytes.extend(record(
            b"ARMO",
            0x802,
            &[
                sub(b"MOD2", b"ground.nif\0"),
                sub(b"BOD2", &[4, 0, 0, 0, 1, 0, 0, 0]),
                sub(b"FULL", b"Old Armor\0"),
            ]
            .concat(),
        ));
        fs::write(root.join("fixture.esp"), &bytes).unwrap();
        let plugin = Plugin {
            localized: false,
            name: "fixture.esp".into(),
            masters: vec![],
        };
        let header_source = DraftSource {
            plugin: plugin.clone(),
            signature: *b"TES4",
            location: RecordLocation {
                raw_form_id: 0,
                offset: 0,
                flags: 0,
            },
        };
        let model_source = DraftSource {
            plugin: plugin.clone(),
            signature: *b"ARMA",
            location: RecordLocation {
                raw_form_id: 0x801,
                offset: arma_offset,
                flags: 0,
            },
        };
        let armor_source = DraftSource {
            plugin: plugin.clone(),
            signature: *b"ARMO",
            location: RecordLocation {
                raw_form_id: 0x802,
                offset: armor_offset,
                flags: 0,
            },
        };
        let texture_source = DraftSource {
            plugin,
            signature: *b"TXST",
            location: RecordLocation {
                raw_form_id: 0x800,
                offset: txst_offset,
                flags: 0,
            },
        };
        let cancel = AtomicBool::new(false);
        let mut workspace = DraftWorkspace::default();
        for (source, index, value) in [
            (&header_source, 0, "A much longer author"),
            (&header_source, 1, "line one\nline two"),
            (&texture_source, 1, "textures\\new\\diffuse.dds"),
            (&texture_source, 2, "x.dds"),
            (&model_source, 0, "armor\\new\\body.nif"),
            (&armor_source, 0, "armor\\new\\ground.nif"),
            (&armor_source, 2, "New Outfit Name"),
        ] {
            let snapshot = crate::draft::read_text(&root, source, index, &cancel).unwrap();
            let proposal = workspace.propose_text(snapshot.clone(), value).unwrap();
            workspace.apply_text(&proposal, &snapshot).unwrap();
        }
        for (source, index, new_mask) in
            [(&model_source, 2, "2147483664"), (&armor_source, 1, "128")]
        {
            let snapshot = crate::draft::read_numeric(&root, source, index, &cancel).unwrap();
            let proposal = workspace
                .propose_numeric(snapshot.clone(), "Body slots", new_mask)
                .unwrap();
            workspace.apply_numeric(&proposal, &snapshot).unwrap();
        }
        for (source, index, field, value) in [
            (&model_source, 2, "Armor type", "0"),
            (&armor_source, 1, "Armor type", "2"),
            (&model_source, 3, "Male priority", "40"),
            (&model_source, 3, "Male weight slider", "131"),
            (&model_source, 3, "Weapon adjust", "-1.5"),
        ] {
            let snapshot = crate::draft::read_numeric(&root, source, index, &cancel).unwrap();
            let proposal = workspace
                .propose_numeric(snapshot.clone(), field, value)
                .unwrap();
            workspace.apply_numeric(&proposal, &snapshot).unwrap();
        }
        assert!(workspace.undo().unwrap());
        assert!(workspace.redo().unwrap());
        let stale = crate::draft::read_text(&root, &model_source, 0, &cancel).unwrap();
        let proposal = workspace
            .propose_text(stale.clone(), "another.nif")
            .unwrap();
        let mut changed = stale.clone();
        changed.bytes[0] ^= 1;
        assert!(workspace.apply_text(&proposal, &changed).is_err());
        let editor = read_editor_id(&root, &texture_source, &cancel).unwrap();
        let proposal = workspace.propose(editor.clone(), "NewId".into()).unwrap();
        workspace.apply(&proposal, &editor).unwrap();
        let request = workspace.export_request("fixture.esp").unwrap();
        let mut localized_bytes = bytes.clone();
        localized_bytes[8..12].copy_from_slice(&0x80u32.to_le_bytes());
        fs::write(root.join("fixture.esp"), &localized_bytes).unwrap();
        assert!(crate::draft::read_text(&root, &armor_source, 2, &cancel).is_err());
        assert!(prepare_export(&root, &request, &cancel).is_err());
        let mut localized_source = armor_source.clone();
        localized_source.plugin.localized = true;
        assert!(crate::draft::read_text(&root, &localized_source, 2, &cancel).is_err());
        fs::write(root.join("fixture.esp"), &bytes).unwrap();
        let plan = prepare_export(&root, &request, &cancel).unwrap();
        assert_eq!(plan.count(), 11);
        write_copy(
            &root,
            &plan,
            workspace.revision(),
            &out.join("fixture.esp"),
            &cancel,
        )
        .unwrap();
        let output = fs::read(out.join("fixture.esp")).unwrap();
        let nodes = sesp_format::index_plugin(Cursor::new(&output), 10).unwrap();
        let header = sesp_format::read_record_details(&output[24..], &nodes[0].header).unwrap();
        assert_eq!(
            header.subrecord_bytes(0),
            Some(&b"A much longer author\0"[..])
        );
        assert_eq!(
            header.subrecord_bytes(1),
            Some(&b"line one\nline two\0"[..])
        );
        let offset = nodes[2].offset as usize;
        let texture =
            sesp_format::read_record_details(&output[offset + 24..], &nodes[2].header).unwrap();
        assert_eq!(texture.editor_id.as_deref(), Some(&b"NewId"[..]));
        assert_eq!(
            texture.subrecord_bytes(1),
            Some(&b"textures\\new\\diffuse.dds\0"[..])
        );
        assert_eq!(texture.subrecord_bytes(2), Some(&b"x.dds\0"[..]));
        assert_eq!(texture.subrecord_bytes(3), Some(&b"preserve"[..]));
        let arma_node = nodes.iter().find(|node| matches!(node.header, sesp_format::NodeHeader::Record { signature, .. } if signature == *b"ARMA")).unwrap();
        let arma = sesp_format::read_record_details(
            &output[arma_node.offset as usize + 24..],
            &arma_node.header,
        )
        .unwrap();
        assert_eq!(
            arma.subrecord_bytes(0),
            Some(&b"armor\\new\\body.nif\0"[..])
        );
        assert_eq!(arma.subrecord_bytes(1), Some(&b"unknown-model-data"[..]));
        assert_eq!(
            arma.subrecord_bytes(2),
            Some(&[16, 0, 0, 128, 0, 0, 0, 0][..])
        );
        let dnam = arma.subrecord_bytes(3).unwrap();
        assert_eq!(&dnam[..8], &[40, 20, 0x83, 0x40, 0xa1, 0xa2, 7, 0xa3]);
        assert_eq!(&dnam[8..12], &(-1.5f32).to_le_bytes());
        assert_eq!(&dnam[12..], &[0xf1, 0xf2]);
        let armor_node = nodes.iter().find(|node| matches!(node.header, sesp_format::NodeHeader::Record { signature, .. } if signature == *b"ARMO")).unwrap();
        let armor = sesp_format::read_record_details(
            &output[armor_node.offset as usize + 24..],
            &armor_node.header,
        )
        .unwrap();
        assert_eq!(
            armor.subrecord_bytes(0),
            Some(&b"armor\\new\\ground.nif\0"[..])
        );
        assert_eq!(
            armor.subrecord_bytes(1),
            Some(&[128, 0, 0, 0, 2, 0, 0, 0][..])
        );
        assert_eq!(armor.subrecord_bytes(2), Some(&b"New Outfit Name\0"[..]));
        assert_eq!(fs::read(root.join("fixture.esp")).unwrap(), bytes);
    }

    #[test]
    fn export_request_refuses_inconsistent_master_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let (_, source) = fixture(dir.path());
        let cancel = AtomicBool::new(false);
        let mut workspace = DraftWorkspace::default();
        let first = read_editor_id(dir.path(), &source, &cancel).unwrap();
        let proposal = workspace.propose(first.clone(), "One".into()).unwrap();
        workspace.apply(&proposal, &first).unwrap();
        let mut second = first;
        second.source.location.offset += 1;
        second.source.plugin.masters.push("other.esm".into());
        let proposal = workspace.propose(second.clone(), "Two".into()).unwrap();
        workspace.apply(&proposal, &second).unwrap();
        assert!(
            workspace
                .export_request("fixture.esp")
                .err()
                .unwrap()
                .to_string()
                .contains("headers disagree")
        );
    }

    #[test]
    fn rejects_stale_sources_invalid_paths_and_cancelled_exports() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let (mut original, source) = fixture(&root);
        let (workspace, plan) = ready(&root, &source);
        let cancel = AtomicBool::new(false);
        assert!(
            write_copy(
                &root,
                &plan,
                workspace.revision() + 1,
                &out.join("fixture.esp"),
                &cancel
            )
            .is_err()
        );
        assert!(
            write_copy(
                &root,
                &plan,
                workspace.revision(),
                &out.join("renamed.esp"),
                &cancel
            )
            .is_err()
        );
        assert!(
            write_copy(
                &root,
                &plan,
                workspace.revision(),
                &root.join("fixture.esp"),
                &cancel
            )
            .is_err()
        );
        let nested = root.join("nested");
        fs::create_dir(&nested).unwrap();
        assert!(
            write_copy(
                &root,
                &plan,
                workspace.revision(),
                &nested.join("fixture.esp"),
                &cancel
            )
            .is_err()
        );
        assert_eq!(
            write_copy(
                &root,
                &plan,
                workspace.revision(),
                &out.join("fixture.esp"),
                &AtomicBool::new(true)
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::Interrupted
        );
        let source_file = root.join("fixture.esp");
        let mut longer = original.clone();
        longer.push(0);
        fs::write(&source_file, longer).unwrap();
        assert!(
            write_copy(
                &root,
                &plan,
                workspace.revision(),
                &out.join("fixture.esp"),
                &cancel
            )
            .is_err()
        );
        assert!(!out.join("fixture.esp").exists());
        let last = original.len() - 1;
        original[last] ^= 1;
        fs::write(root.join("fixture.esp"), original).unwrap();
        assert!(
            write_copy(
                &root,
                &plan,
                workspace.revision(),
                &out.join("fixture.esp"),
                &cancel
            )
            .unwrap_err()
            .to_string()
            .contains("source changed")
        );
        assert!(!out.join("fixture.esp").exists());
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    }
    #[test]
    fn prepare_refuses_missing_invalid_or_changed_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let (mut bytes, source) = fixture(dir.path());
        let cancel = AtomicBool::new(false);
        let (workspace, _) = ready(dir.path(), &source);
        assert!(workspace.export_request("other.esp").is_err());
        let request = workspace.export_request("FIXTURE.ESP").unwrap();
        assert_eq!(
            prepare_export(dir.path(), &request, &AtomicBool::new(true))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::Interrupted
        );
        let edid = bytes.windows(4).position(|w| w == b"EDID").unwrap();
        bytes[edid + 6] = b'X';
        fs::write(dir.path().join("fixture.esp"), bytes).unwrap();
        assert!(prepare_export(dir.path(), &request, &cancel).is_err());
        let file = fs::OpenOptions::new()
            .write(true)
            .open(dir.path().join("fixture.esp"))
            .unwrap();
        file.set_len(MAX_SOURCE + 1).unwrap();
        assert!(
            prepare_export(dir.path(), &request, &cancel)
                .unwrap_err()
                .to_string()
                .contains("64 MiB")
        );
    }

    #[test]
    fn new_alternate_texture_list_is_drafted_undone_and_exported() {
        use sesp_schema::AlternateField::{Add, Index, Name, Remove};
        fn sub(sig: &[u8; 4], payload: &[u8]) -> Vec<u8> {
            let mut out = sig.to_vec();
            out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
            out.extend_from_slice(payload);
            out
        }
        fn rec(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
            let mut out = vec![0; 24];
            out[..4].copy_from_slice(sig);
            out[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            out[12..16].copy_from_slice(&id.to_le_bytes());
            out.extend_from_slice(payload);
            out
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Data");
        let out = dir.path().join("Output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&out).unwrap();
        let mut master = rec(b"TES4", 0, &[]);
        master.extend(rec(b"TXST", 0x800, &sub(b"EDID", b"First\0")));
        master.extend(rec(b"ARMO", 0x802, &[]));
        fs::write(root.join("master.esm"), &master).unwrap();
        let header = [sub(b"MAST", b"master.esm\0"), sub(b"DATA", &[0; 8])].concat();
        let mut bytes = rec(b"TES4", 0, &header);
        let offset = bytes.len() as u64;
        bytes.extend(rec(
            b"ARMA",
            0x01000800,
            &[
                sub(b"EDID", b"Addon\0"),
                sub(b"MOD2", b"old.nif\0"),
                sub(b"MOD3", b"female.nif\0"),
                sub(b"MO3T", b"hash"),
                sub(b"UNKN", b"preserve"),
            ]
            .concat(),
        ));
        fs::write(root.join("fixture.esp"), &bytes).unwrap();
        let source = DraftSource {
            plugin: Plugin {
                name: "fixture.esp".into(),
                masters: vec!["master.esm".into()],
                localized: false,
            },
            signature: *b"ARMA",
            location: RecordLocation {
                raw_form_id: 0x01000800,
                offset,
                flags: 0,
            },
        };
        let cancel = AtomicBool::new(false);
        let male = crate::draft::read_alternate_insertion(&root, &source, 1, &cancel).unwrap();
        let female = crate::draft::read_alternate_insertion(&root, &source, 2, &cancel).unwrap();
        assert_eq!((male.signature, male.after_index), (*b"MO2S", 1));
        assert_eq!((female.signature, female.after_index), (*b"MO3S", 3));
        let cancelled = AtomicBool::new(true);
        assert!(crate::draft::read_alternate_insertion(&root, &source, 1, &cancelled).is_err());
        let mut renamed = source.clone();
        renamed.plugin.masters.clear();
        assert!(crate::draft::read_alternate_insertion(&root, &renamed, 1, &cancel).is_err());

        let mut workspace = DraftWorkspace::default();
        // Only an addition can start a list; bad or unresolvable references are refused.
        for (entry, field, value) in [
            (0, Name, "shape"),
            (0, Remove, ""),
            (1, Add, "00000800"),
            (0, Add, "00000000"),
            (0, Add, "05000800"),
            (0, Add, "zz"),
        ] {
            assert!(
                workspace
                    .propose_creation(male.clone(), entry, field, value)
                    .is_err()
            );
        }
        let mut unsupported = male.clone();
        unsupported.signature = *b"UNKN";
        assert!(
            workspace
                .propose_creation(unsupported, 0, Add, "00000800")
                .is_err()
        );
        assert!(workspace.is_empty());

        // The model path draft and its new texture list are independent.
        let path = crate::draft::read_text(&root, &source, 1, &cancel).unwrap();
        let change = workspace.propose_text(path.clone(), "new.nif").unwrap();
        workspace.apply_text(&change, &path).unwrap();
        let add = workspace
            .propose_creation(male.clone(), 0, Add, "00000800")
            .unwrap();
        assert_eq!(add.before, "<new entry>");
        let mut tampered = add.clone();
        tampered.after = "00000801".into();
        assert!(workspace.apply_creation(&tampered, &male).is_err());
        assert!(workspace.apply_creation(&add, &female).is_err());
        workspace.apply_creation(&add, &male).unwrap();
        assert!(workspace.apply_creation(&add, &male).is_err());
        let mut stale = male.clone();
        stale.model_index = 1;
        stale.after_index = 2;
        assert!(workspace.propose_creation(stale, 0, Index, "1").is_err());
        assert!(
            workspace
                .propose_creation(male.clone(), 0, Index, "0")
                .is_err()
        );
        for (field, value) in [(Name, "body"), (Index, "-2")] {
            let change = workspace
                .propose_creation(male.clone(), 0, field, value)
                .unwrap();
            workspace.apply_creation(&change, &male).unwrap();
        }
        let expected = [
            1u32.to_le_bytes().as_slice(),
            4u32.to_le_bytes().as_slice(),
            b"body",
            0x800u32.to_le_bytes().as_slice(),
            (-2i32).to_le_bytes().as_slice(),
        ]
        .concat();
        assert_eq!(workspace.get_creation(&male).unwrap().bytes, expected);
        assert!(workspace.get_creation(&female).is_none());

        // Removing the only entry drops the draft, and undo restores it.
        let remove = workspace
            .propose_creation(male.clone(), 0, Remove, "")
            .unwrap();
        assert_eq!(remove.before, "1: \"body\", 00000800, -2");
        workspace.apply_creation(&remove, &male).unwrap();
        assert!(workspace.get_creation(&male).is_none());
        assert!(workspace.undo().unwrap());
        assert_eq!(workspace.get_creation(&male).unwrap().bytes, expected);
        assert!(workspace.discard_creation(&male).unwrap());
        assert!(!workspace.discard_creation(&male).unwrap());
        assert!(workspace.undo().unwrap());

        let second = workspace
            .propose_creation(female.clone(), 0, Add, "00000800")
            .unwrap();
        workspace.apply_creation(&second, &female).unwrap();
        assert_eq!(workspace.len(), 3);
        assert!(matches!(workspace.all_edits()[0], SessionEdit::Text(_)));
        let reopened = crate::draft::open_alternate_creation_draft(
            &root,
            workspace.get_creation(&male).unwrap(),
            &cancel,
        )
        .unwrap();
        assert_eq!(reopened.name, "fixture.esp");
        assert!(
            crate::draft::open_alternate_creation_draft(
                &root,
                workspace.get_creation(&male).unwrap(),
                &cancelled,
            )
            .is_err()
        );
        let overlays =
            crate::draft::overlays_for_record(&workspace.snapshot(), &source, &male.details)
                .unwrap();
        assert_eq!(overlays.len(), 1);

        let request = workspace.export_request("fixture.esp").unwrap();
        let plan = prepare_export(&root, &request, &cancel).unwrap();
        let destination = out.join("fixture.esp");

        let without_texture = [rec(b"TES4", 0, &[]), rec(b"ARMO", 0x802, &[])].concat();
        fs::write(root.join("master.esm"), without_texture).unwrap();
        assert!(prepare_export(&root, &request, &cancel).is_err());
        assert!(write_copy(&root, &plan, workspace.revision(), &destination, &cancel).is_err());
        fs::write(root.join("master.esm"), &master).unwrap();

        write_copy(&root, &plan, workspace.revision(), &destination, &cancel).unwrap();
        assert_eq!(fs::read(root.join("fixture.esp")).unwrap(), bytes);
        let written = fs::read(&destination).unwrap();
        let header = sesp_format::NodeHeader::Record {
            signature: *b"ARMA",
            payload_size: (written.len() - offset as usize - 24) as u32,
            flags: 0,
            form_id: 0x01000800,
        };
        let details =
            sesp_format::read_record_details(&written[offset as usize + 24..], &header).unwrap();
        let signatures: Vec<_> = details.subrecords.iter().map(|sub| sub.signature).collect();
        assert_eq!(
            signatures,
            [
                *b"EDID", *b"MOD2", *b"MO2S", *b"MOD3", *b"MO3T", *b"MO3S", *b"UNKN"
            ]
        );
        assert_eq!(details.subrecord_bytes(1), Some(&b"new.nif\0"[..]));
        assert_eq!(details.subrecord_bytes(2), Some(expected.as_slice()));
        assert_eq!(details.subrecord_bytes(6), Some(&b"preserve"[..]));

        // A record that changed after drafting is refused.
        let mut changed = bytes.clone();
        let last = changed.len() - 1;
        changed[last] ^= 1;
        fs::write(root.join("fixture.esp"), changed).unwrap();
        assert!(prepare_export(&root, &request, &cancel).is_err());
        assert!(
            crate::draft::open_alternate_creation_draft(
                &root,
                workspace.get_creation(&male).unwrap(),
                &cancel,
            )
            .is_err()
        );
    }
}
