//! The open record as a tree of named fields, ordered and nested like SSEEdit.
use super::{
    editor::asset_kind,
    labels::{field_name, record_name},
    row_edit::RowTarget,
};
use crate::language::tr;
use crate::*;
use sesp_service::{Condition, ConditionValue};
use sesp_service::{
    SchemaValue,
    draft_export::UnsavedFields,
    labels::{FieldGroup, field_groups},
};
use std::borrow::Cow;

const DELETED: u32 = 0x20;
const IGNORED: u32 = 0x1000;
const COMPRESSED: u32 = 0x4_0000;

/// One row. `field` is the subrecord that selecting the row edits.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FieldNode {
    /// Stable between records of a type, so that folding carries over.
    pub(crate) key: String,
    pub(crate) depth: usize,
    pub(crate) label: String,
    pub(crate) signature: Option<[u8; 4]>,
    pub(crate) value: String,
    /// Shown instead of the hidden children while a parent is folded.
    pub(crate) summary: String,
    pub(crate) parent: bool,
    pub(crate) field: Option<usize>,
    pub(crate) reference: Option<u32>,
    pub(crate) tag: &'static str,
    /// Differs from the file, or holds a row that does.
    pub(crate) changed: bool,
    /// The box that edits this row in place.
    pub(crate) edit: Option<RowTarget>,
    /// The value is a file path of this kind.
    pub(crate) asset: Option<sesp_service::assets::AssetKind>,
}

/// Drop a leading "Field name: " that the first column already shows.
fn without_label(summary: &str, name: &str) -> String {
    let squash = |text: &str| text.replace(' ', "").to_lowercase();
    match summary.split_once(": ") {
        Some((label, value)) if squash(label) == squash(name) => value.to_owned(),
        _ => summary.to_owned(),
    }
}

/// Mark changed fields, the values in them that differ from another version of the
/// record, and the groups above those.
fn mark_changed(nodes: &mut [FieldNode], others: &[Vec<FieldNode>]) {
    let others: Vec<std::collections::HashMap<&str, &str>> = others
        .iter()
        .map(|nodes| {
            let nodes = nodes.iter();
            nodes
                .map(|node| (node.key.as_str(), node.value.as_str()))
                .collect()
        })
        .collect();
    for node in nodes.iter_mut() {
        node.changed = !node.tag.is_empty()
            || (node.field.is_some()
                && others
                    .iter()
                    .any(|values| values.get(node.key.as_str()) != Some(&node.value.as_str())));
    }
    // Deepest depth seen with a change and not yet claimed by a parent.
    let mut below: Option<usize> = None;
    for node in nodes.iter_mut().rev() {
        if below.is_some_and(|depth| depth > node.depth) && node.parent {
            node.changed = true;
            below = None;
        }
        if node.changed && node.depth > 0 {
            below = Some(below.map_or(node.depth, |depth| depth.max(node.depth)));
        }
    }
}

/// Rows left after hiding the children of folded parents.
pub(crate) fn visible(nodes: Vec<FieldNode>, folded: &HashSet<String>) -> Vec<FieldNode> {
    let mut hidden_below = None;
    nodes
        .into_iter()
        .filter(|node| {
            if hidden_below.is_some_and(|depth| node.depth > depth) {
                return false;
            }
            hidden_below = (node.parent && folded.contains(&node.key)).then_some(node.depth);
            true
        })
        .collect()
}

/// The model path that starts a group with its information and texture lists.
fn is_model(record: [u8; 4], subrecord: [u8; 4]) -> bool {
    matches!(
        (&record, &subrecord),
        (b"ARMO", b"MOD2" | b"MOD4") | (b"ARMA", b"MOD2" | b"MOD3" | b"MOD4" | b"MOD5")
    )
}

/// Consecutive subrecords that belong in one named group.
fn run_name(record: [u8; 4], subrecord: [u8; 4]) -> Option<&'static str> {
    match (&record, &subrecord) {
        (b"ARMO", b"MODL") => Some(tr!("Armature")),
        (b"ARMA", b"MODL") => Some(tr!("Additional races")),
        (b"TES4", b"MAST" | b"DATA") => Some(tr!("Master files")),
        (b"TXST", [b'T', b'X', b'0', b'0'..=b'7']) => Some(tr!("Textures")),
        _ => None,
    }
}

fn flag_text(raw: u32, names: &[&str], unknown: u32) -> String {
    let mut parts: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    if unknown != 0 {
        parts.push(tr!(
            "unknown bits 0x{unknown}",
            unknown = format!("{:X}", unknown)
        ));
    }
    if parts.is_empty() {
        return if raw == 0 {
            tr!("None").into()
        } else {
            format!("0x{raw:X}")
        };
    }
    parts.join(", ")
}

fn record_flags(record: [u8; 4], flags: u32) -> String {
    let mut names = Vec::new();
    let mut known = DELETED | IGNORED | COMPRESSED;
    if record == *b"ARMO" {
        known |= 0x44;
        if flags & 0x4 != 0 {
            names.push("Non-Playable");
        }
        if flags & 0x40 != 0 {
            names.push("Shield");
        }
    }
    if record == *b"TES4" {
        for (bit, name) in [(0x1, "ESM"), (0x80, "Localized"), (0x200, "ESL")] {
            known |= bit;
            if flags & bit != 0 {
                names.push(name);
            }
        }
    }
    for (bit, name) in [
        (DELETED, "Deleted"),
        (IGNORED, "Ignored"),
        (COMPRESSED, "Compressed"),
    ] {
        if flags & bit != 0 {
            names.push(name);
        }
    }
    flag_text(flags, &names, flags & !known)
}

fn hex(bytes: &[u8]) -> String {
    if bytes.iter().all(|byte| *byte == 0) {
        return tr!("None").into();
    }
    let digits: Vec<_> = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    digits.join(" ")
}

/// Adds rows below one another, keeping keys unique.
struct Builder<'a> {
    app: &'a ProofOfConcept,
    record: [u8; 4],
    details: &'a sesp_service::RecordDetails,
    nodes: Vec<FieldNode>,
    /// Build from session drafts rather than the file.
    session: bool,
    /// Build what the file has instead, from how the record differs from it.
    file: Option<&'a UnsavedFields>,
}

/// The first subrecord that a group of rows shows.
fn first_row(groups: &[FieldGroup]) -> Option<usize> {
    groups.iter().find_map(|group| match group {
        FieldGroup::One(row) => Some(*row),
        FieldGroup::Group { children, .. } => first_row(children),
    })
}

impl Builder<'_> {
    fn leaf(&mut self, key: String, depth: usize, label: impl Into<String>, value: String) {
        self.nodes.push(FieldNode {
            key,
            depth,
            label: label.into(),
            value,
            ..FieldNode::default()
        });
    }

    fn reference(&self, targets: &[[u8; 4]], raw: u32) -> String {
        if raw == 0 {
            return tr!("None").into();
        }
        let found = self.app.view.link_names.get(&raw).and_then(Option::as_ref);
        // A record of another type than the field takes is not what the field means.
        let wrong =
            found.is_some_and(|found| !targets.is_empty() && !targets.contains(&found.signature));
        let only = match targets {
            [only] => Some(*only),
            _ => None,
        };
        let id = only.or(found.map(|found| found.signature)).map_or_else(
            || format!("[{raw:08X}]"),
            |kind| format!("[{}:{raw:08X}]", signature_label(kind)),
        );
        match self.app.link_text(raw) {
            Some(name) if !wrong => format!("{name} {id}"),
            _ => id,
        }
    }

    fn header(&mut self) {
        let Some(location) = &self.app.current_location else {
            return;
        };
        let id = format!(
            "[{}:{:08X}]",
            signature_label(self.record),
            location.raw_form_id
        );
        let editor_id = self
            .details
            .editor_id
            .as_deref()
            .map(|id| String::from_utf8_lossy(&id[..id.len().min(128)]).into_owned());
        self.nodes.push(FieldNode {
            key: "header".into(),
            label: tr!("Record header").into(),
            summary: id.clone(),
            parent: true,
            ..FieldNode::default()
        });
        let info = self
            .app
            .view
            .header
            .as_ref()
            .and_then(|(_, header)| *header);
        let read = |text: &dyn Fn(sesp_service::RecordHeaderInfo) -> String| {
            info.map_or_else(|| "…".to_owned(), text)
        };
        let rows = [
            (
                tr!("Signature"),
                format!(
                    "{} - {}",
                    signature_label(self.record),
                    record_name(self.record)
                ),
            ),
            (tr!("Data size"), read(&|info| info.data_size.to_string())),
            (
                tr!("Record flags"),
                record_flags(self.record, location.flags),
            ),
            (
                tr!("FormID"),
                editor_id.map_or(id.clone(), |name| format!("{name} {id}")),
            ),
            (
                tr!("Version control info 1"),
                read(&|info| hex(&info.version.version_control)),
            ),
            (
                tr!("Form version"),
                read(&|info| info.version.form_version.to_string()),
            ),
            (
                tr!("Version control info 2"),
                read(&|info| hex(&info.version.version_control_2)),
            ),
        ];
        for (label, value) in rows {
            self.leaf(format!("header/{label}"), 1, label, value);
        }
    }

    /// One subrecord and everything decoded inside it.
    fn field(&mut self, row: usize, key: String, depth: usize, label: String) {
        let start = self.nodes.len();
        let signature = self.details.subrecords[row].signature;
        self.nodes.push(FieldNode {
            key: key.clone(),
            depth,
            label: label.clone(),
            signature: Some(signature),
            ..FieldNode::default()
        });
        if let Some(file) = self.file {
            let bytes = match file.rows.get(&row) {
                Some(place) => place.as_deref(),
                None => self.details.subrecord_bytes(row),
            };
            match bytes {
                Some(bytes) => self.contents(row, start, signature, bytes, &key, &label),
                None => self.nodes[start].value = tr!("(not in the file)").into(),
            }
            for node in &mut self.nodes[start..] {
                node.field = Some(row);
            }
            return;
        }
        match self.app.shown_bytes(row, self.details, self.session) {
            Ok((bytes, tag)) => {
                self.nodes[start].tag = tag;
                self.contents(row, start, signature, &bytes, &key, &label);
                self.nodes[start].asset = asset_kind(self.record, signature);
                let targets = self.app.row_targets(row, self.details, self.session);
                if !self.nodes[start].parent {
                    self.nodes[start].edit = targets.first().map(|(_, target)| *target);
                } else if !targets.is_empty() {
                    let targets: std::collections::HashMap<_, _> = targets.into_iter().collect();
                    for node in &mut self.nodes[start + 1..] {
                        let own = node.key.strip_prefix(&key);
                        node.edit = own
                            .and_then(|own| own.strip_prefix('/'))
                            .and_then(|own| targets.get(own).copied());
                    }
                }
            }
            Err(reason) => {
                self.nodes[start].value = reason.into();
                self.nodes[start].tag = tr!("draft unavailable");
            }
        }
        for node in &mut self.nodes[start..] {
            node.field = Some(row);
        }
    }

    fn contents(
        &mut self,
        row: usize,
        start: usize,
        signature: [u8; 4],
        bytes: &[u8],
        key: &str,
        label: &str,
    ) {
        if signature == *b"CTDA"
            && let Some(condition) = sesp_service::condition(bytes)
        {
            self.condition(row, start, &condition, key);
            return;
        }
        let depth = self.nodes[start].depth;
        let target = sesp_service::draft::reference_targets(self.record, signature);
        if let Some(text) = self.string_file_text(signature, bytes) {
            self.nodes[start].value = text;
            return;
        }
        let summary = |app: &ProofOfConcept| {
            let localized = app.record_context.as_ref().map(|context| context.localized);
            without_label(
                &inspector_field_summary(self.record, signature, bytes, localized),
                label,
            )
        };
        if sesp_service::draft::has_keywords(self.record)
            && signature == *b"KWDA"
            && let Ok(list) = sesp_service::draft::list_entries(bytes)
        {
            let names: Vec<_> = list.iter().map(|raw| self.app.linked_label(*raw)).collect();
            self.nodes[start].parent = !list.is_empty();
            self.nodes[start].summary = names.join(", ");
            for (index, raw) in list.into_iter().enumerate() {
                let value = self.reference(target, raw);
                self.leaf(format!("{key}/{index}"), depth + 1, tr!("Keyword"), value);
                self.nodes.last_mut().expect("just added").reference = Some(raw);
            }
            return;
        }
        if sesp_service::is_alternate_texture_layout(self.record, signature) {
            let Ok(entries) = sesp_service::alternate_textures(bytes) else {
                self.nodes[start].value = summary(self.app);
                return;
            };
            self.nodes[start].parent = !entries.is_empty();
            self.nodes[start].summary = match entries.len() {
                1 => tr!("1 entry").into(),
                count => tr!("{count} entries", count = count),
            };
            for (index, entry) in entries.iter().enumerate() {
                let key = format!("{key}/{index}");
                let name = String::from_utf8_lossy(&entry.name[..entry.name.len().min(256)]);
                self.nodes.push(FieldNode {
                    key: key.clone(),
                    depth: depth + 1,
                    label: tr!("Alternate texture").into(),
                    summary: name.clone().into_owned(),
                    parent: true,
                    ..FieldNode::default()
                });
                self.leaf(
                    format!("{key}/name"),
                    depth + 2,
                    tr!("3D name"),
                    name.into_owned(),
                );
                let texture = self.reference(target, entry.texture);
                self.leaf(
                    format!("{key}/texture"),
                    depth + 2,
                    tr!("New texture"),
                    texture,
                );
                self.nodes.last_mut().expect("just added").reference = Some(entry.texture);
                self.leaf(
                    format!("{key}/index"),
                    depth + 2,
                    tr!("3D index"),
                    entry.index.to_string(),
                );
            }
            return;
        }
        if self.record == *b"TES4" && matches!(&signature, b"DATA" | b"INTV") && bytes.len() <= 16 {
            let digits: Vec<_> = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
            self.nodes[start].value = digits.join(" ");
            return;
        }
        if self.record != *b"ARMO"
            && self.record != *b"ARMA"
            && let Some(links) = sesp_service::link_list(self.record, signature, bytes)
        {
            self.nodes[start].parent = true;
            self.nodes[start].summary = match links.len() {
                1 => tr!("1 entry").into(),
                count => tr!("{count} entries", count = count),
            };
            let depth = self.nodes[start].depth;
            for (index, raw) in links.into_iter().enumerate() {
                let value = self.reference(target, raw);
                self.leaf(
                    format!("{key}/{index}"),
                    depth + 1,
                    format!("#{}", index + 1),
                    value,
                );
                self.nodes.last_mut().expect("just added").reference = Some(raw);
            }
            return;
        }
        let decoded = sesp_service::decode_schema_fields(self.record, signature, bytes)
            .ok()
            .flatten();
        match decoded {
            Some(decoded) if decoded.fields.len() > 1 => {
                self.nodes[start].parent = true;
                self.nodes[start].summary = summary(self.app);
                for field in &decoded.fields {
                    self.decoded(
                        format!("{key}/{}", field.name),
                        depth + 1,
                        &crate::language::reason(
                            // With "PC Level Mult" on, the number means something else.
                            if field.name == "Level"
                                && sesp_service::by_player_level(self.record, signature, bytes)
                            {
                                "Level Mult"
                            } else {
                                field.name
                            },
                        ),
                        &field.value,
                        target,
                    );
                }
            }
            Some(decoded) if decoded.fields.len() == 1 => match &decoded.fields[0].value {
                SchemaValue::FormId(raw) => {
                    self.nodes[start].value = self.reference(target, *raw);
                    self.nodes[start].reference = Some(*raw);
                }
                value => self.nodes[start].value = value_text(value),
            },
            None if sesp_service::labels::field_name(self.record, signature)
                == "Model information" =>
            {
                self.nodes[start].value = tr!("{bytes} bytes", bytes = bytes.len());
            }
            _ => self.nodes[start].value = summary(self.app),
        }
    }

    /// The name or description that a localized plugin keeps in its string files.
    fn string_file_text(&self, signature: [u8; 4], bytes: &[u8]) -> Option<String> {
        let plugin = self.app.record_context.as_ref()?;
        if !plugin.localized || !matches!(&signature, b"FULL" | b"DESC") {
            return None;
        }
        let id = u32::from_le_bytes(bytes.try_into().ok()?);
        let root = self.app.data_root.as_ref()?;
        let found = sesp_service::localized_text(root, &plugin.name, self.record, signature, bytes);
        Some(match found {
            _ if id == 0 => String::new(),
            Some(text) => text,
            None => {
                let id = format!("{id:08X}");
                match sesp_service::refused_string_file(
                    root,
                    &plugin.name,
                    self.record,
                    signature,
                    bytes,
                ) {
                    Some(file) => tr!(
                        "String {id} · {file} has too much text and was not used",
                        id = id,
                        file = file
                    ),
                    None => tr!("String {id} · no string file found", id = id),
                }
            }
        })
    }

    /// One decoded value; several flags get a row each.
    fn decoded(
        &mut self,
        key: String,
        depth: usize,
        label: &str,
        value: &SchemaValue,
        target: &[[u8; 4]],
    ) {
        if let SchemaValue::FormId(raw) = value {
            let text = self.reference(target, *raw);
            self.leaf(key, depth, label, text);
            self.nodes.last_mut().expect("just added").reference = Some(*raw);
            return;
        }
        self.leaf(key.clone(), depth, label, value_text(value));
        if let SchemaValue::Flags { names, .. } = value
            && names.len() > 1
        {
            self.nodes.last_mut().expect("just added").parent = true;
            for name in names {
                self.leaf(format!("{key}/{name}"), depth + 1, *name, tr!("Set").into());
            }
        }
    }

    fn body(&mut self) {
        let signatures: Vec<_> = self
            .details
            .subrecords
            .iter()
            .map(|item| item.signature)
            .collect();
        // These four have their own layout, which editing in the rows is built around.
        if !matches!(&self.record, b"ARMO" | b"ARMA" | b"TES4" | b"TXST") {
            let groups = field_groups(self.record, &signatures);
            self.groups(&groups, &signatures, "", 0);
            return;
        }
        let mut seen: std::collections::HashMap<[u8; 4], usize> = Default::default();
        let lists = self.run_kinds();
        let mut row = 0;
        while row < signatures.len() {
            let signature = signatures[row];
            // Lists that may be missing have rows of their own.
            if lists.iter().any(|kind| kind.members().contains(&signature)) {
                row += 1;
                continue;
            }
            let count = seen.entry(signature).or_default();
            *count += 1;
            let key = format!("{}#{count}", signature_label(signature));
            let end = if is_model(self.record, signature) {
                // MOD2 is followed by its own MO2T and MO2S.
                let own = |item: &[u8; 4]| {
                    item.starts_with(b"MO")
                        && item[2] == signature[3]
                        && matches!(item[3], b'T' | b'S')
                };
                row + 1
                    + signatures[row + 1..]
                        .iter()
                        .take_while(|item| own(item))
                        .count()
            } else if run_name(self.record, signature).is_some() {
                let name = run_name(self.record, signature);
                row + signatures[row..]
                    .iter()
                    .take_while(|item| run_name(self.record, **item) == name)
                    .count()
            } else {
                self.field(row, key, 0, field_name(self.record, signature));
                row += 1;
                continue;
            };
            let model = is_model(self.record, signature);
            let start = self.nodes.len();
            self.nodes.push(FieldNode {
                key: format!("group:{key}"),
                label: run_name(self.record, signature).map_or_else(
                    || field_name(self.record, signature),
                    crate::language::reason,
                ),
                parent: true,
                ..FieldNode::default()
            });
            for (index, &own) in signatures.iter().enumerate().take(end).skip(row) {
                let label = if model && index == row {
                    tr!("Model filename").to_owned()
                } else if model && own[3] == b'S' {
                    tr!("Alternate textures").to_owned()
                } else {
                    field_name(self.record, own)
                };
                self.field(
                    index,
                    format!("{key}/{}#{}", signature_label(own), index - row),
                    1,
                    label,
                );
            }
            self.nodes[start].summary = if model {
                self.nodes[start + 1].value.clone()
            } else if self.record == *b"TES4" {
                let masters = self.nodes[start + 1..]
                    .iter()
                    .filter(|node| node.signature == Some(*b"MAST"));
                let names: Vec<_> = masters.map(|node| node.value.as_str()).collect();
                names.join(", ")
            } else {
                match end - row {
                    1 => tr!("1 entry").into(),
                    count => tr!("{count} entries", count = count),
                }
            };
            row = end;
        }
    }
}

impl Builder<'_> {
    /// Rows for arranged subrecords: a list gets one row, with its entries below.
    fn groups(
        &mut self,
        groups: &[FieldGroup],
        signatures: &[[u8; 4]],
        prefix: &str,
        depth: usize,
    ) {
        let mut seen: std::collections::HashMap<String, usize> = Default::default();
        let mut count = |name: &str| {
            let count = seen.entry(name.to_owned()).or_default();
            *count += 1;
            format!("{prefix}{name}#{count}")
        };
        let mut at = 0;
        while at < groups.len() {
            // Lists that may be missing have rows of their own.
            if self.in_run(&groups[at], signatures) {
                at += 1;
                continue;
            }
            match &groups[at] {
                FieldGroup::One(row) => {
                    let signature = signatures[*row];
                    let key = count(&signature_label(signature));
                    self.field(*row, key, depth, field_name(self.record, signature));
                    if sesp_service::draft::entry_list(self.record)
                        .is_some_and(|list| list.after == signature)
                    {
                        self.entry_parts(*row, depth);
                    }
                    at += 1;
                }
                FieldGroup::Group {
                    name,
                    repeats: false,
                    children,
                } => {
                    let key = count(name);
                    match children.as_slice() {
                        // A group of one would only add a line.
                        [FieldGroup::One(row)] => {
                            let label = field_name(self.record, signatures[*row]);
                            self.field(*row, key, depth, label);
                        }
                        _ => {
                            let start = self.open_group(&key, depth, name);
                            self.groups(children, signatures, &format!("{key}/"), depth + 1);
                            self.nodes[start].summary = self.first_value(start);
                        }
                    }
                    at += 1;
                }
                FieldGroup::Group { name, .. } => {
                    let key = count(name);
                    let entries: Vec<_> = groups[at..]
                        .iter()
                        .map_while(|group| match group {
                            FieldGroup::Group {
                                name: next,
                                repeats: true,
                                children,
                            } if next == name => Some(children),
                            _ => None,
                        })
                        .collect();
                    at += entries.len();
                    // Already listed after the row it follows, also with no entry.
                    if sesp_service::draft::entry_list(self.record)
                        .is_some_and(|list| list.title == *name)
                        && self.lists_entry_parts()
                    {
                        continue;
                    }
                    let start = self.open_group(&key, depth, name);
                    if self.record == *b"COBJ" && *name == "Items" && self.ingredients(&key, start)
                    {
                        continue;
                    }
                    self.nodes[start].summary = match entries.len() {
                        1 => tr!("1 entry").into(),
                        count => tr!("{count} entries", count = count),
                    };
                    for (index, children) in entries.into_iter().enumerate() {
                        let entry = format!("{key}/{index}");
                        let mut label = format!("#{}", index + 1);
                        // One group that is the whole entry would only add a line. Its name
                        // goes on the entry: it says which kind of entry this is.
                        let children = match children.as_slice() {
                            [
                                FieldGroup::Group {
                                    name,
                                    repeats: false,
                                    children,
                                },
                            ] => {
                                label = format!("{label} {name}");
                                children
                            }
                            _ => children,
                        };
                        match children.as_slice() {
                            [FieldGroup::One(row)] => {
                                let start = self.nodes.len();
                                self.field(*row, entry, depth + 1, label);
                                if self.nodes[start].parent {
                                    self.nodes[start].summary = self.parts(start);
                                }
                            }
                            _ => {
                                let start = self.open_group(&entry, depth + 1, &label);
                                let below = format!("{entry}/");
                                self.groups(children, signatures, &below, depth + 2);
                                self.nodes[start].summary = self.first_value(start);
                            }
                        }
                    }
                }
            }
        }
    }

    /// The text that stands in for a parameter: `CIS1` or `CIS2` after the condition.
    fn parameter_text(&self, row: usize, signature: [u8; 4]) -> Option<String> {
        let after = self.details.subrecords.iter().enumerate().skip(row + 1);
        let mut own = after.take_while(|(_, it)| matches!(&it.signature, b"CIS1" | b"CIS2"));
        let (at, _) = own.find(|(_, it)| it.signature == signature)?;
        let bytes = self.details.subrecord_bytes(at)?;
        let text = &bytes[..bytes.len().min(128)];
        let text = text.split(|byte| *byte == 0).next().unwrap_or_default();
        Some(format!("\"{}\"", String::from_utf8_lossy(text)))
    }

    /// A condition as one line, with its parts below.
    fn condition(&mut self, row: usize, start: usize, condition: &Condition, key: &str) {
        // What the line says for a value, and the link to follow for its full name.
        let told = |value: ConditionValue| match value {
            ConditionValue::None => (String::new(), None),
            ConditionValue::Link(0) => (tr!("None").to_string(), None),
            ConditionValue::Link(raw) => (self.app.linked_label(raw), Some(raw)),
            ConditionValue::Float(number) => (number.to_string(), None),
            ConditionValue::Number(number) => (number.to_string(), None),
            ConditionValue::Name(name) => (name.to_owned(), None),
            ConditionValue::Bytes(bytes) => (hex(&bytes), None),
        };
        let function = condition
            .name
            .map_or_else(|| format!("#{}", condition.function), str::to_owned);
        let parameters: Vec<_> = [*b"CIS1", *b"CIS2"]
            .into_iter()
            .zip(condition.parameters)
            .map(
                |(signature, value)| match self.parameter_text(row, signature) {
                    Some(text) => (text, None),
                    None => told(value),
                },
            )
            .collect();
        let given: Vec<_> = parameters
            .iter()
            .filter(|(text, _)| !text.is_empty())
            .map(|(text, _)| text.as_str())
            .collect();
        let run_on = condition
            .run_on_name()
            .map_or_else(|| condition.run_on.to_string(), crate::language::reason);
        let (comparison, global) = told(condition.comparison);
        let mut line = format!(
            "{function}({}) {} {comparison}",
            given.join(", "),
            condition.operator
        );
        if condition.run_on != 0 {
            line = format!("{run_on}: {line}");
        }
        if condition.or {
            line.push_str(" OR");
        }
        let depth = self.nodes[start].depth + 1;
        self.nodes[start].parent = true;
        self.nodes[start].value.clone_from(&line);
        self.nodes[start].summary = line;
        let mut parts = vec![(tr!("Function"), function, None)];
        let link = |text: String, raw: Option<u32>| match raw {
            Some(raw) => (self.reference(&[], raw), Some(raw)),
            None => (text, None),
        };
        let (comparison, global) = link(comparison, global);
        let comparison = format!("{} {comparison}", condition.operator);
        parts.push((tr!("Comparison"), comparison, global));
        let labels = [tr!("Parameter #1"), tr!("Parameter #2")];
        for (label, (text, raw)) in labels.into_iter().zip(parameters) {
            if !text.is_empty() {
                let (text, raw) = link(text, raw);
                parts.push((label, text, raw));
            }
        }
        parts.push((tr!("Run on"), run_on, None));
        if let Some(raw) = condition.reference {
            parts.push((tr!("Reference"), self.reference(&[], raw), Some(raw)));
        }
        if condition.swap_subject_and_target {
            parts.push((tr!("Swap subject and target"), tr!("Yes").into(), None));
        }
        let next = if condition.or { "OR" } else { "AND" };
        parts.push((tr!("Next condition"), next.to_owned(), None));
        for (index, (label, value, raw)) in parts.into_iter().enumerate() {
            self.leaf(format!("{key}/{index}"), depth, label, value);
            self.nodes.last_mut().expect("just added").reference = raw;
        }
    }

    /// A row that only holds others. Returns where it is.
    fn open_group(&mut self, key: &str, depth: usize, name: &str) -> usize {
        self.nodes.push(FieldNode {
            key: format!("group:{key}"),
            depth,
            label: crate::language::reason(name),
            parent: true,
            ..FieldNode::default()
        });
        self.nodes.len() - 1
    }

    /// What the first field below a row says, to show while the row is folded.
    fn first_value(&self, start: usize) -> String {
        let below = &self.nodes[start + 1..];
        let Some(first) = below.iter().position(|node| node.signature.is_some()) else {
            return String::new();
        };
        self.parts(start + 1 + first)
    }

    fn lists_entry_parts(&self) -> bool {
        self.app
            .active_draft_source()
            .is_some_and(|source| sesp_service::draft::list_snapshot(source, self.details).is_ok())
    }

    /// A head part's extra parts or an NPC's head parts, whose number may differ from the
    /// file's subrecords. The group is there also with no entry, so that the first one can
    /// be added from it.
    fn entry_parts(&mut self, anchor: usize, depth: usize) {
        let Some(list) = sesp_service::draft::entry_list(self.record) else {
            return;
        };
        let Some(source) = self.app.active_draft_source() else {
            return;
        };
        let editable = !sesp_service::is_game_file(&source.plugin.name);
        let Ok(snapshot) = sesp_service::draft::list_snapshot(source, self.details) else {
            return;
        };
        let original = sesp_service::draft::entries_of(self.record, &snapshot.bytes);
        let mut entries = original.unwrap_or_default();
        if !editable && entries.is_empty() {
            return;
        }
        let mut tag = "";
        if let Some(file) = self.file {
            // What the file holds, where it is not what was read.
            let rows = (anchor + 1..).take(entries.len());
            for (entry, row) in entries.iter_mut().zip(rows) {
                if let Some(Some(bytes)) = file.rows.get(&row)
                    && let Ok(bytes) = <[u8; 4]>::try_from(bytes.as_slice())
                {
                    *entry = u32::from_le_bytes(bytes);
                }
            }
        } else if let Some(edit) = self.app.draft_workspace.get_list(&snapshot) {
            if self.session {
                let drafted = sesp_service::draft::entries_of(self.record, &edit.bytes);
                entries = drafted.unwrap_or_default();
                tag = "changed";
            } else {
                tag = tr!("changed · showing original");
            }
        }
        // Places in the original can mean other parts in the session.
        let typed = editable && tag != tr!("changed · showing original");
        let key = format!("{}#1", list.title);
        let start = self.open_group(&key, depth, list.title);
        let node = &mut self.nodes[start];
        node.signature = Some(list.entry);
        node.field = Some(anchor);
        node.tag = tag;
        node.summary = match entries.len() {
            1 => tr!("1 entry").into(),
            count => tr!("{count} entries", count = count),
        };
        node.parent = !entries.is_empty();
        if entries.is_empty() {
            node.value = tr!("None").into();
        }
        let targets = sesp_service::draft::reference_targets(self.record, list.entry);
        for (index, raw) in entries.into_iter().enumerate() {
            let value = self.reference(targets, raw);
            self.nodes.push(FieldNode {
                key: format!("{key}/{index}"),
                depth: depth + 1,
                label: format!("#{}", index + 1),
                signature: Some(list.entry),
                value,
                reference: Some(raw),
                field: Some(anchor),
                edit: typed.then_some(RowTarget::ListEntry(index)),
                ..FieldNode::default()
            });
        }
    }

    /// Rows for the fields that the record lacks and that can be added to it, each
    /// where its field belongs.
    fn missing(&mut self) {
        let Some(source) = self.app.active_draft_source() else {
            return;
        };
        if sesp_service::is_game_file(&source.plugin.name) {
            return;
        }
        let rows = &self.details.subrecords;
        for field in sesp_service::draft::missing_fields(&source, self.details) {
            let later = sesp_service::draft::fields_after(self.record, field);
            let place = rows
                .iter()
                .position(|item| later.contains(&item.signature))
                .unwrap_or(rows.len());
            // The row stands on the subrecord before it, which typing needs.
            let Some(anchor) = place.checked_sub(1) else {
                continue;
            };
            let Ok(snapshot) =
                sesp_service::draft::add_snapshot(source.clone(), field, self.details)
            else {
                continue;
            };
            // The saved file has none of it, which is what a change is compared with.
            let in_file = self.file.is_some();
            let added = self.app.draft_workspace.get_added(&snapshot);
            let drafted = added.filter(|_| !in_file);
            let targets = sesp_service::draft::reference_targets(self.record, field);
            let mut node = FieldNode {
                key: format!("add:{}", signature_label(field)),
                label: field_name(self.record, field),
                signature: Some(field),
                value: tr!("None").into(),
                field: Some(anchor),
                edit: (!in_file).then_some(RowTarget::Add(field)),
                ..FieldNode::default()
            };
            let path_kind = asset_kind(self.record, field);
            if path_kind.is_some() && !in_file {
                node.edit = Some(RowTarget::AddPath(field));
            }
            if let Some(edit) = drafted {
                if self.session {
                    match &edit.value {
                        sesp_service::draft::AddValue::Record(raw) => {
                            node.value = self.reference(targets, *raw);
                            node.reference = Some(*raw);
                        }
                        sesp_service::draft::AddValue::Path(path) => {
                            node.value.clone_from(path);
                            // Only a path is checked; "None" is not one.
                            node.asset = path_kind;
                        }
                    }
                    node.tag = "changed";
                } else {
                    node.tag = tr!("changed · showing original");
                    node.edit = None;
                }
            }
            // A missing texture goes into the group of textures, in its slot's order.
            let group = self.nodes.iter().position(|other| {
                run_name(self.record, field)
                    .is_some_and(|name| other.parent && other.depth == 0 && other.label == name)
            });
            if let Some(group) = group {
                let end = self.nodes[group + 1..]
                    .iter()
                    .position(|other| other.depth == 0)
                    .map_or(self.nodes.len(), |found| group + 1 + found);
                let at = self.nodes[group + 1..end]
                    .iter()
                    .position(|other| other.signature.is_some_and(|other| later.contains(&other)))
                    .map_or(end, |found| group + 1 + found);
                node.depth = 1;
                self.nodes.insert(at, node);
                continue;
            }
            // Before the first top row that stands on a later subrecord.
            let at = self
                .nodes
                .iter()
                .position(|other| other.depth == 0 && other.field.is_some_and(|row| row >= place))
                .unwrap_or(self.nodes.len());
            self.nodes.insert(at, node);
        }
    }

    /// The lists of this record that are shown apart from its other rows.
    fn run_kinds(&self) -> Vec<sesp_service::draft::ListKind> {
        let Some(source) = self.app.active_draft_source() else {
            return Vec::new();
        };
        if sesp_service::is_game_file(&source.plugin.name) {
            return Vec::new();
        }
        let kinds = sesp_service::draft::lists_of(self.record).iter();
        kinds
            .copied()
            .filter(|kind| {
                sesp_service::draft::run_snapshot(source.clone(), *kind, self.details).is_ok()
            })
            .collect()
    }

    /// Whether these rows all belong to such a list or its count.
    fn in_run(&self, group: &FieldGroup, signatures: &[[u8; 4]]) -> bool {
        let first = match group {
            FieldGroup::One(row) => Some(*row),
            FieldGroup::Group { children, .. } => first_row(children),
        };
        let Some(signature) = first.map(|row| signatures[row]) else {
            return false;
        };
        self.run_kinds()
            .iter()
            .any(|kind| kind.members().contains(&signature))
    }

    /// One row for each list, where it belongs, also when the record has none of it.
    fn runs(&mut self) {
        for kind in self.run_kinds() {
            self.run(kind);
        }
    }

    fn run(&mut self, kind: sesp_service::draft::ListKind) {
        use sesp_service::draft::{Run, RunEntry};
        let Some(source) = self.app.active_draft_source() else {
            return;
        };
        let Ok(snapshot) = sesp_service::draft::run_snapshot(source, kind, self.details) else {
            return;
        };
        let rows = &self.details.subrecords;
        let members = kind.members();
        let own = rows
            .iter()
            .position(|item| members.contains(&item.signature));
        let place = own.unwrap_or_else(|| {
            let later = kind.before();
            let found = rows.iter().position(|item| later.contains(&item.signature));
            found.unwrap_or(rows.len())
        });
        // The rows stand on a subrecord, which typing needs.
        let Some(anchor) = own.or_else(|| place.checked_sub(1)) else {
            return;
        };
        let drafted = self.app.draft_workspace.get_run(&snapshot);
        let mut entries = snapshot.entries.clone();
        let mut tag = "";
        let mut typed = true;
        if let Some(file) = self.file {
            // What the saved file has, which restoring or copying may have changed.
            let stored = rows.iter().enumerate().filter_map(|(row, item)| {
                if item.signature != kind.entry() {
                    return None;
                }
                let bytes = match file.rows.get(&row) {
                    Some(place) => place.clone(),
                    None => self.details.subrecord_bytes(row).map(<[u8]>::to_vec),
                };
                bytes.map(|bytes| RunEntry { bytes, extra: None })
            });
            entries = Run(stored.collect());
        } else if let Some(edit) = drafted {
            if self.session {
                entries = edit.entries.clone();
                tag = "changed";
            } else {
                tag = tr!("changed · showing original");
                typed = false;
            }
        }
        let key = format!("run:{}", signature_label(kind.entry()));
        let count = entries.0.len();
        let mut nodes = vec![FieldNode {
            key: key.clone(),
            label: crate::language::reason(super::runs::run_title(kind)),
            signature: Some(kind.entry()),
            summary: match count {
                1 => tr!("1 entry").into(),
                count => tr!("{count} entries", count = count),
            },
            value: if count == 0 {
                tr!("None").into()
            } else {
                String::new()
            },
            parent: count > 0,
            field: Some(anchor),
            tag,
            ..FieldNode::default()
        }];
        let targets = sesp_service::draft::reference_targets(self.record, kind.entry());
        for (index, entry) in entries.0.iter().enumerate() {
            let entry_key = format!("{key}/{index}");
            let name = self.reference(targets, entry.form());
            let number = entry.number(kind);
            nodes.push(FieldNode {
                key: entry_key.clone(),
                depth: 1,
                label: format!("#{}", index + 1),
                signature: Some(kind.entry()),
                value: name,
                reference: Some(entry.form()),
                field: Some(anchor),
                edit: typed.then_some(RowTarget::RunEntry(kind, index)),
                parent: number.is_some(),
                summary: number.map_or_else(String::new, |number| {
                    format!("{} · {number}", self.app.linked_label(entry.form()))
                }),
                ..FieldNode::default()
            });
            if let Some(number) = number {
                let title = super::runs::run_number_title(kind);
                nodes.push(FieldNode {
                    key: format!("{entry_key}/{title}"),
                    depth: 2,
                    label: crate::language::reason(title),
                    value: number.to_string(),
                    field: Some(anchor),
                    edit: typed.then_some(RowTarget::RunNumber(kind, index)),
                    ..FieldNode::default()
                });
            }
        }
        // Before the first top row that stands on a later subrecord.
        let at = self
            .nodes
            .iter()
            .position(|other| other.depth == 0 && other.field.is_some_and(|row| row >= place))
            .unwrap_or(self.nodes.len());
        self.nodes.splice(at..at, nodes);
    }

    /// A drafted ingredient list, whose entries may not match the file's subrecords.
    fn ingredients(&mut self, key: &str, start: usize) -> bool {
        // The file's rows are what was read; only the session's view shows the draft.
        if !self.session || self.file.is_some() {
            return false;
        }
        let Some((snapshot, entries)) = self.app.drafted_ingredients(self.details) else {
            return false;
        };
        let depth = self.nodes[start].depth;
        let field = Some(snapshot.first);
        self.nodes[start].summary = match entries.len() {
            1 => tr!("1 entry").into(),
            count => tr!("{count} entries", count = count),
        };
        self.nodes[start].tag = "changed";
        let targets = sesp_service::draft::reference_targets(self.record, *b"CNTO");
        for (index, entry) in entries.iter().enumerate() {
            let entry_key = format!("{key}/{index}");
            let item = self.reference(targets, entry.item);
            self.nodes.push(FieldNode {
                key: entry_key.clone(),
                depth: depth + 1,
                label: format!("#{}", index + 1),
                summary: format!("{item} · {}", entry.count),
                signature: Some(*b"CNTO"),
                parent: true,
                field,
                ..FieldNode::default()
            });
            self.nodes.push(FieldNode {
                key: format!("{entry_key}/Ingredient"),
                depth: depth + 2,
                label: crate::language::reason("Ingredient"),
                value: item,
                reference: Some(entry.item),
                field,
                edit: Some(RowTarget::Ingredient(index)),
                ..FieldNode::default()
            });
            self.nodes.push(FieldNode {
                key: format!("{entry_key}/Count"),
                depth: depth + 2,
                label: crate::language::reason("Count"),
                value: entry.count.to_string(),
                field,
                edit: Some(RowTarget::IngredientCount(index)),
                ..FieldNode::default()
            });
        }
        true
    }

    /// A field's value, or the first values inside it.
    fn parts(&self, at: usize) -> String {
        let node = &self.nodes[at];
        if !node.parent {
            return node.value.clone();
        }
        let parts = self.nodes[at + 1..]
            .iter()
            .take_while(|part| part.depth > node.depth)
            .filter(|part| part.depth == node.depth + 1)
            .take(3);
        let values: Vec<_> = parts.map(|part| part.value.as_str()).collect();
        values.join(" · ")
    }
}

fn value_text(value: &SchemaValue) -> String {
    match value {
        SchemaValue::Flags {
            raw,
            names,
            unknown,
        } => flag_text(*raw, names, *unknown),
        SchemaValue::Enum {
            name: Some(name), ..
        } => (*name).to_owned(),
        value => schema_value_label(value),
    }
}

impl ProofOfConcept {
    /// The bytes a field row shows, and its session status.
    pub(crate) fn shown_bytes<'a>(
        &'a self,
        row: usize,
        details: &'a sesp_service::RecordDetails,
        session: bool,
    ) -> Result<(Cow<'a, [u8]>, &'static str), &'static str> {
        let original = details
            .subrecord_bytes(row)
            .ok_or(tr!("Bytes unavailable"))?;
        let Some(source) = self.active_draft_source() else {
            return Ok((original.into(), ""));
        };
        match self.draft_workspace.view_subrecord(&source, row, details) {
            Err(_) => Err(tr!("Draft unavailable; select to inspect")),
            Ok(view) if !view.drafted => Ok((original.into(), "")),
            Ok(view) if session => Ok((view.bytes.into_owned().into(), "changed")),
            Ok(_) => Ok((original.into(), tr!("changed · showing original"))),
        }
    }

    /// Every row of the open record, before folding.
    pub(crate) fn field_nodes(&self, record: [u8; 4]) -> Vec<FieldNode> {
        let mut nodes = self.build_nodes(record, self.show_session_values, None);
        let mut others = Vec::new();
        if nodes.iter().any(|node| !node.tag.is_empty()) {
            others.push(self.build_nodes(record, !self.show_session_values, None));
        }
        // Restored, copied and approved content is no edit, but not in the file either.
        if let Some(file) = self.unsaved_fields().filter(|file| !file.rows.is_empty()) {
            for node in &mut nodes {
                // A field to add only stands on that row; it holds nothing of it.
                let own = !node.key.starts_with("add:");
                let changed = own && node.field.is_some_and(|row| file.rows.contains_key(&row));
                if changed && node.signature.is_some() && node.tag.is_empty() {
                    node.tag = "changed";
                }
            }
            others.push(self.build_nodes(record, false, Some(file)));
        }
        if !others.is_empty() {
            mark_changed(&mut nodes, &others);
        }
        nodes
    }

    fn build_nodes(
        &self,
        record: [u8; 4],
        session: bool,
        file: Option<&UnsavedFields>,
    ) -> Vec<FieldNode> {
        let Some(details) = &self.details else {
            return Vec::new();
        };
        let mut builder = Builder {
            app: self,
            record,
            details,
            nodes: Vec::new(),
            session,
            file,
        };
        builder.header();
        builder.body();
        builder.missing();
        builder.runs();
        builder.nodes
    }

    /// How the open record differs from its file, apart from edits.
    pub(crate) fn unsaved_fields(&self) -> Option<&UnsavedFields> {
        let (key, fields) = self.view.unsaved_fields.as_ref()?;
        fields
            .as_ref()
            .filter(|_| self.unsaved_key().as_ref() == Some(key))
    }

    fn unsaved_key(&self) -> Option<super::tree::UnsavedKey> {
        let source = self.active_draft_source()?;
        let name = source.plugin.name;
        let version = *self.view.session_seen.get(&name.to_lowercase())?;
        Some(((self.data_root.clone()?, name, source.location), version))
    }

    /// Compare the open record with its file once for each state of its plugin.
    pub(crate) fn sync_unsaved_fields(&mut self, cx: &mut Context<Self>) {
        let (Some(key), Some(source)) = (self.unsaved_key(), self.active_draft_source()) else {
            self.view.unsaved_fields = None;
            return;
        };
        if matches!(&self.view.unsaved_fields, Some((shown, _)) if *shown == key) {
            return;
        }
        self.view.unsaved_fields = Some((key.clone(), None));
        let root = key.0.0.clone();
        let task = cx.background_executor().spawn(async move {
            sesp_service::draft_export::unsaved_fields(
                &root,
                &source.plugin.name,
                source.signature,
                &source.location,
                &AtomicBool::new(false),
            )
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                if let Some((shown, fields)) = &mut this.view.unsaved_fields
                    && *shown == key
                {
                    *fields = result.ok().flatten();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Read the open record's header once, and start its field list at the top.
    pub(crate) fn sync_record_header(&mut self, cx: &mut Context<Self>) {
        let (Some(root), Some(source)) = (self.data_root.clone(), self.active_draft_source())
        else {
            self.view.header = None;
            return;
        };
        let key = (
            root.clone(),
            source.plugin.name.clone(),
            source.location.clone(),
        );
        if self
            .view
            .header
            .as_ref()
            .is_some_and(|(shown, _)| *shown == key)
        {
            return;
        }
        self.view.header = Some((key.clone(), None));
        self.view
            .lists
            .fields
            .scroll_to_item(0, gpui::ScrollStrategy::Top);
        super::widths::scroll_to_left(&self.view.lists.fields);
        let task = cx.background_executor().spawn(async move {
            sesp_service::record_header_info(
                &root,
                &source.plugin.name,
                source.signature,
                &source.location,
            )
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                if let Some((shown, header)) = &mut this.view.header
                    && *shown == key
                {
                    *header = result.ok();
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_drops_only_a_matching_field_label() {
        assert_eq!(without_label("EditorID: Iron", "Editor ID"), "Iron");
        assert_eq!(without_label("Race: 19", "Race"), "19");
        assert_eq!(
            without_label("Male priority: 1", "Priority and weight"),
            "Male priority: 1"
        );
        assert_eq!(without_label("opaque", "DATA"), "opaque");
    }

    #[test]
    fn folding_hides_every_descendant_and_nothing_else() {
        let node = |key: &str, depth, parent| FieldNode {
            key: key.into(),
            depth,
            parent,
            ..FieldNode::default()
        };
        let nodes = vec![
            node("a", 0, true),
            node("a/b", 1, true),
            node("a/b/c", 2, false),
            node("d", 0, true),
            node("d/e", 1, false),
        ];
        let shown = |folded: &[&str]| {
            let folded = folded.iter().map(|key| (*key).to_owned()).collect();
            visible(nodes.clone(), &folded)
                .into_iter()
                .map(|node| node.key)
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(&[]).len(), 5);
        assert_eq!(shown(&["a"]), ["a", "d", "d/e"]);
        assert_eq!(shown(&["a", "a/b"]), ["a", "d", "d/e"]);
        assert_eq!(shown(&["a/b"]), ["a", "a/b", "d", "d/e"]);
    }

    #[test]
    fn flags_are_named_and_unknown_bits_stay_visible() {
        assert_eq!(record_flags(*b"ARMO", 0), "None");
        assert_eq!(
            record_flags(*b"ARMO", 0x4_0064),
            "Non-Playable, Shield, Deleted, Compressed"
        );
        assert_eq!(record_flags(*b"ARMA", 0x1004), "Ignored, unknown bits 0x4");
        assert_eq!(record_flags(*b"TES4", 0x281), "ESM, Localized, ESL");
        assert_eq!(hex(&[0, 0]), "None");
        assert_eq!(hex(&[1, 0xAB]), "01 AB");
    }
}
