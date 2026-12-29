//! Changes that someone else suggests, such as an AI app. They are checked like the
//! user's own edits, wait in an [`Inbox`], and do nothing until the user approves them.
use super::{
    At, AtomicBool, Catalog, Context, HashMap, Reader, RelativeReference, View, invalid, parse_type,
};
use crate::{
    AlternateField,
    assets::{AssetStatus, asset_kind, check_loose_asset},
    decode_schema_fields,
    draft::{
        DraftSource, DraftWorkspace, ListChange, ListKind, alternate_snapshot, editor_id_snapshot,
        link_run, list_entries, list_snapshot, numeric_snapshot, reference_targets, replaced,
        run_snapshot, text_snapshot, validate_reference_target,
    },
    editable_numeric_fields,
    game_files::{check_can_change, is_game_file},
    is_alternate_texture_layout,
    labels::{field_name, record_name, signature_label},
    resolve_relative_reference,
};
mod copies;
pub use copies::{ApprovedCopy, CheckedCopy, CopiedAs, CopiedRow, Copy};

use serde::Serialize;
use serde_json::{Value, json};
use sesp_format::RecordDetails;
use sesp_schema::Value as SchemaValue;
use std::{io, path::PathBuf};

/// Changes that may wait for the user at once.
pub const MAX_WAITING: usize = 100;
const MAX_KEPT: usize = 300;
const MAX_REASON: usize = 500;
const MAX_VALUE: usize = 1_000;
const TEXTURE_PARTS: [&str; 3] = ["3d_name", "texture_set", "3d_index"];

/// The new value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum To {
    /// A text, or a number written as text.
    Value(String),
    /// A link to a record.
    Record(RecordRef),
    AddKeyword(RecordRef),
    RemoveKeyword(RecordRef),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordRef {
    pub plugin: String,
    /// As that plugin writes it.
    pub form_id: String,
}

/// One value to change, named like `Reader::read_record` shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub record: RecordRef,
    /// The four letters of the field.
    pub field: String,
    /// Which one, from 1, when the record has several of these fields.
    pub number: usize,
    /// Which alternate texture, from 1.
    pub entry: Option<usize>,
    /// Which value of a field that has several.
    pub part: Option<String>,
    pub to: To,
}

/// A change that passed all checks, in words for the user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Checked {
    pub plugin: String,
    pub form_id: String,
    /// Record type and EditorID.
    pub record: String,
    pub field: String,
    pub before: String,
    pub after: String,
    /// Something to know that does not stop the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// Equal for changes of the same value.
    #[serde(skip)]
    place: String,
}

/// Something suggested, with what it does as the user sees it.
#[derive(Clone, Debug)]
pub enum What {
    Value(Change, Checked),
    Copy(Copy, CheckedCopy),
}

impl What {
    fn place(&self) -> String {
        match self {
            Self::Value(_, shown) => shown.place.clone(),
            Self::Copy(_, shown) => copies::place(shown),
        }
    }
    fn name(&self) -> String {
        match self {
            Self::Value(_, shown) => format!("{} of {}", shown.field, shown.record),
            Self::Copy(_, shown) => format!("the copy into {}", shown.into),
        }
    }
}

/// Approved changes, ready for the workspace they were made from.
pub struct Approved {
    revision: u64,
    trial: DraftWorkspace,
    /// The outcome of each change, in order. Only the `Ok` ones are in the trial.
    pub results: Vec<Result<(), Refused>>,
}

/// An approved suggestion that could not be carried out.
#[derive(Clone, Debug)]
pub struct Refused {
    pub problem: String,
    /// What it would do now, when that is not what the user saw.
    pub now: Option<What>,
}

impl DraftWorkspace {
    /// Make approved changes part of the session, each as its own undoable step.
    pub fn apply_approved(&mut self, approved: Approved) -> io::Result<()> {
        self.adopt(approved.trial, approved.revision)
    }
}

/// The values of a field that can be changed, with their current text, or `None`.
pub(super) fn parts(
    catalog: &Catalog,
    at: At,
    details: &RecordDetails,
    row: usize,
) -> Option<Value> {
    if is_game_file(&catalog.plugin.name) {
        return None;
    }
    let source = source_of(catalog, at);
    let field = details.subrecords.get(row)?.signature;
    if field == *b"EDID" {
        return editor_id_snapshot(source, details)
            .ok()
            .map(|_| true.into());
    }
    if field == *b"KWDA" {
        let list = list_snapshot(source, details).ok();
        return list.map(|_| "add or remove a keyword".into());
    }
    if is_alternate_texture_layout(source.signature, field) {
        let list = alternate_snapshot(source, row, details).ok();
        return list.map(|_| TEXTURE_PARTS.to_vec().into());
    }
    if let Some(kind) = link_run(source.signature, field) {
        let list = run_snapshot(source, kind, details).ok();
        return list.map(|_| "another record, given as `record`".into());
    }
    if let Ok(numbers) = numeric_snapshot(source.clone(), row, details) {
        if !reference_targets(source.signature, field).is_empty() {
            return Some("another record, given as `record`".into());
        }
        let names = editable_numeric_fields(source.signature, field, &numbers.bytes).ok()?;
        let values = names.into_iter().filter_map(|name| {
            let text = crate::draft::numeric_display(&numbers, &numbers.bytes, name).ok()?;
            Some((name.to_owned(), text.into()))
        });
        return Some(Value::Object(values.collect()));
    }
    text_snapshot(source, row, details)
        .ok()
        .map(|_| true.into())
}

fn source_of(catalog: &Catalog, at: At) -> DraftSource {
    DraftSource {
        plugin: catalog.plugin.clone(),
        signature: catalog.index.types[at.0].signature,
        location: catalog.location(at).clone(),
    }
}

/// Checks suggested changes and tries them on a copy of the session's edits.
#[derive(Default)]
pub struct Checker {
    /// Plugins without their edits, which is what edits are made against.
    stored: Reader,
}

/// Everything one change is checked with.
struct Target<'a> {
    context: Context<'a>,
    source: DraftSource,
    details: RecordDetails,
    row: usize,
    field: [u8; 4],
}

impl Checker {
    /// Check changes in order. Either all of them pass, or every problem is told with
    /// the position of its change.
    pub fn check(
        &self,
        view: &View,
        changes: &[Change],
        cancel: &AtomicBool,
    ) -> io::Result<Vec<Checked>> {
        if changes.is_empty() || changes.len() > MAX_WAITING {
            return Err(invalid(format!("give 1 to {MAX_WAITING} changes")));
        }
        let mut trial = DraftWorkspace::trial(&view.edits);
        let (mut checked, mut problems) = (Vec::new(), Vec::new());
        for (at, change) in changes.iter().enumerate() {
            match self.apply(view, &mut trial, change, cancel) {
                Ok(change) => checked.push(change),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
                Err(error) => problems.push(format!("change {}: {error}", at + 1)),
            }
        }
        if problems.is_empty() {
            return Ok(checked);
        }
        Err(invalid(format!(
            "Nothing was suggested. {}",
            problems.join("\n")
        )))
    }

    /// Make approved changes on a copy of the edits. One that is no longer what the user
    /// saw is left out.
    pub fn approve(
        &self,
        view: &View,
        changes: &[(Change, Checked)],
        cancel: &AtomicBool,
    ) -> io::Result<Approved> {
        let mut trial = DraftWorkspace::trial(&view.edits);
        let mut results = Vec::new();
        for (change, seen) in changes {
            let steps = trial.steps();
            let result = match self.apply(view, &mut trial, change, cancel) {
                // Added masters can make the same FormID mean another record.
                Ok(now)
                    if (&now.record, &now.before, &now.after)
                        == (&seen.record, &seen.before, &seen.after) =>
                {
                    Ok(())
                }
                Ok(now) => {
                    trial.back_to(steps)?;
                    Err(Refused {
                        problem: "The value changed after this was suggested. Look at it again."
                            .into(),
                        now: Some(What::Value(change.clone(), now)),
                    })
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
                Err(error) => Err(Refused {
                    problem: error.to_string(),
                    now: None,
                }),
            };
            results.push(result);
        }
        Ok(Approved {
            revision: view.edits.revision(),
            trial,
            results,
        })
    }

    fn apply(
        &self,
        view: &View,
        trial: &mut DraftWorkspace,
        change: &Change,
        cancel: &AtomicBool,
    ) -> io::Result<Checked> {
        let RecordRef { plugin, form_id } = &change.record;
        check_can_change(Reader::loaded(view, plugin)?)?;
        let stored = view.without_edits();
        let (catalog, at) = self.stored.record(&stored, plugin, form_id, cancel)?;
        let source = source_of(&catalog, at);
        let details = catalog.details(at)?;
        let field = parse_type(&change.field)
            .map_err(|_| invalid("a field has four letters, such as FULL or DATA"))?;
        let mut same = details.subrecords.iter().enumerate();
        let row = same
            .by_ref()
            .filter(|(_, item)| item.signature == field)
            .nth(change.number.saturating_sub(1))
            .map(|(row, _)| row)
            .ok_or_else(|| {
                invalid(format!(
                    "{} is not in the stored record. Adding a field is not possible here.",
                    signature_label(field)
                ))
            })?;
        let target = Target {
            context: Context {
                reader: &self.stored,
                view: &stored,
                catalog: &catalog,
                signature: source.signature,
                cancel,
            },
            source,
            details,
            row,
            field,
        };
        let done = target.apply(trial, change)?;
        let raw = target.source.location.raw_form_id;
        let label = catalog.label(at, cancel)?;
        Ok(Checked {
            plugin: catalog.plugin.name.clone(),
            form_id: format!("{raw:08X}"),
            record: format!(
                "{} {}",
                record_name(target.source.signature),
                label.editor_id.as_deref().unwrap_or("(no EditorID)")
            ),
            warning: target.file_warning(&change.to),
            place: format!(
                "{}/{raw:08X}/{row}/{}",
                catalog.plugin.name.to_lowercase(),
                done.place
            ),
            field: match done.part {
                Some(part) => format!("{} · {part}", field_name(target.source.signature, field)),
                None => field_name(target.source.signature, field),
            },
            before: done.before,
            after: done.after,
        })
    }
}

/// What a change does to one value.
struct Done {
    part: Option<String>,
    /// Tells this value from others of the same field.
    place: String,
    before: String,
    after: String,
}

impl Target<'_> {
    fn apply(&self, trial: &mut DraftWorkspace, change: &Change) -> io::Result<Done> {
        let (source, details, row) = (self.source.clone(), &self.details, self.row);
        let record = source.signature;
        if self.field == *b"KWDA" {
            return self.keyword(trial, &change.to);
        }
        if let Some(kind) = link_run(record, self.field) {
            return self.listed_link(trial, kind, change);
        }
        if is_alternate_texture_layout(record, self.field) {
            return self.texture(trial, change);
        }
        let whole = |before: String, after: String| Done {
            part: None,
            place: String::new(),
            before,
            after,
        };
        if self.field == *b"EDID" {
            let snapshot = editor_id_snapshot(source, details)?;
            let proposal = trial.propose(snapshot.clone(), self.value(&change.to)?.into())?;
            trial.apply(&proposal, &snapshot)?;
            return Ok(whole(proposal.before, proposal.after));
        }
        let bytes = details.subrecord_bytes(row).unwrap_or_default();
        let names = editable_numeric_fields(record, self.field, bytes)?;
        if !names.is_empty() {
            return self.number(trial, change, &names);
        }
        let snapshot = text_snapshot(source, row, details).map_err(|error| {
            invalid(format!(
                "{} cannot be changed: {error}",
                field_name(record, self.field)
            ))
        })?;
        let proposal = trial.propose_text(snapshot.clone(), self.value(&change.to)?)?;
        trial.apply_text(&proposal, &snapshot)?;
        Ok(whole(proposal.before, proposal.after))
    }

    /// One of an armor's addons or an addon's extra races, led to another record. The
    /// change is to the list, which may already have entries added or removed.
    fn listed_link(
        &self,
        trial: &mut DraftWorkspace,
        kind: ListKind,
        change: &Change,
    ) -> io::Result<Done> {
        let snapshot = run_snapshot(self.source.clone(), kind, &self.details)?;
        let before = self.details.subrecords[..self.row].iter();
        let stored_at = before.filter(|item| item.signature == self.field).count();
        let current = trial
            .get_run(&snapshot)
            .map_or_else(|| snapshot.entries.clone(), |edit| edit.entries.clone());
        // With entries added or removed, the file's place can mean another entry.
        let at = if current.0.len() == snapshot.entries.0.len() {
            Some(stored_at)
        } else {
            let form = snapshot.entries.0.get(stored_at).map(|entry| entry.form());
            current
                .0
                .iter()
                .position(|entry| Some(entry.form()) == form)
        };
        let at = at.ok_or_else(|| invalid("this entry is no longer in the list"))?;
        let raw = self.link(&change.to)?;
        let old = current.0.get(at).map(|entry| entry.form());
        let old = old.ok_or_else(|| invalid("this entry is no longer in the list"))?;
        if old == raw {
            return Err(invalid("the proposed value is unchanged"));
        }
        let proposal = replaced(trial.revision(), snapshot, &current, at, raw)?;
        trial.set_run(proposal)?;
        Ok(Done {
            part: None,
            place: String::new(),
            before: self.label(old)?,
            after: self.label(raw)?,
        })
    }

    fn number(
        &self,
        trial: &mut DraftWorkspace,
        change: &Change,
        names: &[&'static str],
    ) -> io::Result<Done> {
        let name = match (&change.part, names) {
            (None, [only]) => only,
            (part, _) => names
                .iter()
                .find(|name| {
                    let part = part.as_deref().unwrap_or_default();
                    name.eq_ignore_ascii_case(part.trim())
                })
                .ok_or_else(|| invalid(format!("`part` has to be one of: {}", names.join(", "))))?,
        };
        let snapshot = numeric_snapshot(self.source.clone(), self.row, &self.details)?;
        let text = if !reference_targets(self.source.signature, self.field).is_empty() {
            format!("{:08X}", self.link(&change.to)?)
        } else {
            self.value(&change.to)?.to_owned()
        };
        let proposal = trial.propose_numeric(snapshot.clone(), name, &text)?;
        let current = trial.get_numeric(&snapshot);
        let before = self.shown(current.map_or(&snapshot.bytes, |edit| &edit.bytes), name)?;
        trial.apply_numeric(&proposal, &snapshot)?;
        // An edit that returns to the file's value is dropped.
        let current = trial.get_numeric(&snapshot);
        let after = self.shown(current.map_or(&snapshot.bytes, |edit| &edit.bytes), name)?;
        Ok(Done {
            part: (names.len() > 1).then(|| (*name).to_owned()),
            place: (*name).to_owned(),
            before,
            after,
        })
    }

    /// A decoded value in words: flags by name, and links by where they lead.
    fn shown(&self, bytes: &[u8], name: &str) -> io::Result<String> {
        let decoded = decode_schema_fields(self.source.signature, self.field, bytes)?;
        let fields = decoded.map(|decoded| decoded.fields).unwrap_or_default();
        let value = fields.into_iter().find(|field| field.name == name);
        let value = value
            .ok_or_else(|| invalid("the value cannot be read"))?
            .value;
        let text = match self.context.schema_value(&value)? {
            Value::String(text) => text,
            Value::Array(names) => {
                let names = names.iter().filter_map(Value::as_str);
                names.collect::<Vec<_>>().join(", ")
            }
            other => other.to_string(),
        };
        Ok(match value {
            SchemaValue::FormId(raw) => self.label(raw)?,
            SchemaValue::Flags { raw, .. } if text.is_empty() => format!("none ({raw})"),
            SchemaValue::Flags { raw, .. } | SchemaValue::Enum { raw, .. } => {
                format!("{text} ({raw})")
            }
            _ => text,
        })
    }

    fn keyword(&self, trial: &mut DraftWorkspace, to: &To) -> io::Result<Done> {
        let (word, add) = match to {
            To::AddKeyword(word) => (word, true),
            To::RemoveKeyword(word) => (word, false),
            _ => {
                return Err(invalid(
                    "keywords are changed one at a time: use the action \"add\" or \"remove\" with `record`",
                ));
            }
        };
        let snapshot = list_snapshot(self.source.clone(), &self.details)?;
        let raw = if add {
            self.link_to(word)?
        } else {
            self.listed_keyword(trial, word)?
        };
        let change = match add {
            true => ListChange::Add(raw),
            false => ListChange::Remove(raw),
        };
        let proposal = trial.propose_list(snapshot.clone(), change)?;
        trial.apply_list(&proposal, &snapshot)?;
        let label = self.label(raw)?;
        let (before, after) = match add {
            true => ("(not in the list)".into(), label),
            false => (label, "(removed)".into()),
        };
        Ok(Done {
            part: Some(if add { "add" } else { "remove" }.into()),
            place: format!("{raw:08X}"),
            before,
            after,
        })
    }

    /// How the armor writes a keyword, also one whose record does not exist.
    fn listed_keyword(&self, trial: &DraftWorkspace, word: &RecordRef) -> io::Result<u32> {
        if let Ok(raw) = self.raw_of(word) {
            return Ok(raw);
        }
        let snapshot = list_snapshot(self.source.clone(), &self.details)?;
        let edit = trial.get_list(&snapshot);
        let listed = list_entries(edit.map_or(&snapshot.bytes, |edit| &edit.bytes))?;
        let wanted = crate::parse_raw_form_id(&word.form_id).ok().flatten();
        let plugin = &self.source.plugin;
        listed
            .into_iter()
            .find(|raw| match resolve_relative_reference(plugin, *raw) {
                RelativeReference::Slot {
                    plugin: owner,
                    object_id,
                } => {
                    owner.eq_ignore_ascii_case(word.plugin.trim())
                        && wanted.is_some_and(|wanted| wanted & 0xFF_FFFF == object_id)
                }
                _ => false,
            })
            .ok_or_else(|| invalid("the armor does not have this keyword"))
    }

    fn texture(&self, trial: &mut DraftWorkspace, change: &Change) -> io::Result<Done> {
        let part = change.part.as_deref().unwrap_or_default().trim();
        let snapshot = alternate_snapshot(self.source.clone(), self.row, &self.details)?;
        let entry = change
            .entry
            .and_then(|entry| entry.checked_sub(1))
            .ok_or_else(|| invalid("`entry` has to say which alternate texture, from 1"))?;
        let (field, value) = match part {
            "3d_name" => (AlternateField::Name, self.value(&change.to)?.to_owned()),
            "3d_index" => (AlternateField::Index, self.value(&change.to)?.to_owned()),
            "texture_set" => {
                let raw = self.link(&change.to)?;
                (AlternateField::Texture, format!("{raw:08X}"))
            }
            _ => {
                return Err(invalid(format!(
                    "`part` has to be one of: {}",
                    TEXTURE_PARTS.join(", ")
                )));
            }
        };
        let proposal = trial.propose_alternate(snapshot.clone(), entry, field, &value)?;
        trial.apply_alternate(&proposal, &snapshot)?;
        let shown = |text: &str| match (field, u32::from_str_radix(text, 16)) {
            (AlternateField::Texture, Ok(raw)) => self.label(raw),
            _ => Ok(text.to_owned()),
        };
        Ok(Done {
            part: Some(format!("entry {} · {}", entry + 1, part.replace('_', " "))),
            place: format!("{entry}/{part}"),
            before: shown(&proposal.before)?,
            after: shown(&proposal.after)?,
        })
    }

    fn value<'a>(&self, to: &'a To) -> io::Result<&'a str> {
        match to {
            To::Value(text) if text.len() <= MAX_VALUE => Ok(text),
            To::Value(_) => Err(invalid("the value is too long")),
            _ => Err(invalid("this field takes `value`, not `record`")),
        }
    }

    fn link(&self, to: &To) -> io::Result<u32> {
        match to {
            To::Record(record) => self.link_to(record),
            _ => Err(invalid(
                "this field leads to a record: use `record` with its plugin and FormID",
            )),
        }
    }

    /// Check a record that the field is to lead to, and write it as this plugin does.
    fn link_to(&self, record: &RecordRef) -> io::Result<u32> {
        let raw = self.raw_of(record)?;
        let Context { view, cancel, .. } = self.context;
        validate_reference_target(&view.root, &self.source, self.field, raw, cancel)?;
        Ok(raw)
    }

    fn raw_of(&self, record: &RecordRef) -> io::Result<u32> {
        let Context {
            reader,
            view,
            catalog,
            cancel,
            ..
        } = self.context;
        let (target, at) = reader.record(view, &record.plugin, &record.form_id, cancel)?;
        let raw = target.location(at).raw_form_id;
        let RelativeReference::Slot { plugin, object_id } =
            resolve_relative_reference(&target.plugin, raw)
        else {
            return Err(invalid("that record's FormID cannot be used"));
        };
        catalog.raw_of(plugin, object_id).ok_or_else(|| {
            invalid(format!(
                "{plugin} is not a master of {}, and a suggestion cannot add one",
                catalog.plugin.name
            ))
        })
    }

    fn label(&self, raw: u32) -> io::Result<String> {
        let link = self.context.link(raw)?;
        let text = |key: &str| link[key].as_str();
        let Some(plugin) = text("plugin") else {
            return Ok(match raw {
                0 => "(none)".into(),
                _ => format!("{raw:08X} (unknown record)"),
            });
        };
        let id = text("form_id").or(text("object_id")).unwrap_or_default();
        Ok(match text("problem") {
            Some(problem) => format!("{id} in {plugin} ({problem})"),
            None => format!(
                "{} · {id} in {plugin}",
                text("editor_id").unwrap_or("(no EditorID)")
            ),
        })
    }

    /// Says when a new path has no loose file.
    fn file_warning(&self, to: &To) -> Option<String> {
        let (kind, To::Value(path)) = (asset_kind(self.source.signature, self.field)?, to) else {
            return None;
        };
        let found = check_loose_asset(&self.context.view.root, kind, path);
        (!path.is_empty() && !matches!(found, Ok(AssetStatus::FoundLoose))).then(|| {
            "This file was not found in Data. It can still be in a BSA archive, which is not checked."
                .into()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Waiting,
    Approved,
    Rejected,
    /// A newer suggestion for the same value took its place.
    Replaced,
}

#[derive(Clone, Debug)]
pub struct Suggestion {
    pub id: u32,
    /// Suggestions made together have the same number and reason.
    pub batch: u32,
    pub reason: String,
    pub what: What,
    pub state: State,
    /// Why approving it did not work.
    pub problem: Option<String>,
}

/// Suggestions of this run of the app.
#[derive(Default)]
pub struct Inbox {
    root: PathBuf,
    items: Vec<Suggestion>,
    last_id: u32,
    last_batch: u32,
    version: u64,
}

impl Inbox {
    /// Drop everything when another Data directory is opened.
    pub fn open(&mut self, root: &PathBuf) {
        if self.root != *root {
            self.root.clone_from(root);
            self.items.clear();
            self.version += 1;
        }
    }

    /// Changes with every change to the inbox.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn waiting(&self) -> impl Iterator<Item = &Suggestion> {
        self.items.iter().filter(|it| it.state == State::Waiting)
    }

    /// Add checked suggestions and return their numbers. One that waits for the same
    /// value, or the same copy, is replaced.
    pub fn add(
        &mut self,
        root: &PathBuf,
        reason: &str,
        suggested: Vec<What>,
    ) -> io::Result<Vec<u32>> {
        if self.root != *root {
            return Err(invalid("another Data directory was opened meanwhile"));
        }
        let reason = reason.trim();
        if reason.is_empty() || reason.chars().count() > MAX_REASON {
            return Err(invalid(format!(
                "give a reason of 1 to {MAX_REASON} characters for the user"
            )));
        }
        let mut places = HashMap::new();
        for what in &suggested {
            if places.insert(what.place(), ()).is_some() {
                return Err(invalid(format!("{} is suggested twice", what.name())));
            }
        }
        let staying = self
            .waiting()
            .filter(|it| !places.contains_key(&it.what.place()));
        if staying.count() + suggested.len() > MAX_WAITING {
            return Err(invalid(format!(
                "at most {MAX_WAITING} suggestions can wait; ask the user to review them first"
            )));
        }
        for old in &mut self.items {
            if old.state == State::Waiting && places.contains_key(&old.what.place()) {
                old.state = State::Replaced;
            }
        }
        self.last_batch += 1;
        self.version += 1;
        let mut ids = Vec::new();
        for what in suggested {
            self.last_id += 1;
            ids.push(self.last_id);
            self.items.push(Suggestion {
                id: self.last_id,
                batch: self.last_batch,
                reason: reason.to_owned(),
                what,
                state: State::Waiting,
                problem: None,
            });
        }
        let mut extra = self.items.len().saturating_sub(MAX_KEPT);
        self.items.retain(|it| {
            let drop = extra > 0 && it.state != State::Waiting;
            extra -= usize::from(drop);
            !drop
        });
        Ok(ids)
    }

    fn change(&mut self, id: u32, change: impl FnOnce(&mut Suggestion)) {
        let mut items = self.items.iter_mut();
        if let Some(item) = items.find(|it| it.id == id && it.state == State::Waiting) {
            change(item);
            self.version += 1;
        }
    }

    pub fn reject(&mut self, id: u32) {
        self.change(id, |item| item.state = State::Rejected);
    }

    /// Note what became of a change that the user approved.
    pub fn settle(&mut self, id: u32, result: &Result<(), Refused>) {
        self.change(id, |item| match result {
            Ok(()) => {
                item.state = State::Approved;
                item.problem = None;
            }
            Err(refused) => {
                item.problem = Some(refused.problem.clone());
                if let Some(now) = &refused.now {
                    item.what = now.clone();
                }
            }
        });
    }

    /// Note a copy that was made, with its final FormIDs.
    pub fn copied(&mut self, id: u32, made: CheckedCopy) {
        self.change(id, |item| {
            if let What::Copy(_, shown) = &mut item.what {
                *shown = made;
            }
            item.state = State::Approved;
            item.problem = None;
        });
    }

    /// For the one who suggested them, oldest first.
    pub fn list(&self) -> Value {
        let items = self.items.iter().map(|it| {
            let mut item = match &it.what {
                What::Value(_, shown) => json!({
                    "plugin": shown.plugin,
                    "form_id": shown.form_id,
                    "record": shown.record,
                    "field": shown.field,
                    "before": shown.before,
                    "after": shown.after,
                }),
                What::Copy(_, shown) => json!({ "copy": shown }),
            };
            item["id"] = it.id.into();
            item["state"] = json!(it.state);
            if let Some(problem) = &it.problem {
                item["problem"] = problem.as_str().into();
            }
            item
        });
        json!({
            "suggestions": items.collect::<Vec<_>>(),
            "notes": ["Approved changes and copies are in the session but not saved. The user can still undo them."],
        })
    }
}

#[cfg(test)]
mod tests;
