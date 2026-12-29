//! Typing a value directly in its row of the field tree, with path completion
//! and file marks. Applying goes through the same steps as the edit panel.
use super::{
    editor::{asset_kind, boxed_fields},
    field_tree::FieldNode,
    kit::*,
};
use crate::language::tr;
use crate::*;
use gpui::{Bounds as Rect, Pixels, anchored, canvas, deferred};
use gpui_component::{
    Sizable,
    input::{Enter, Escape, IndentInline, MoveDown, MoveUp, SelectAll},
    tooltip::Tooltip,
};
use sesp_service::draft::ItemChange;
use sesp_service::draft::{ListKind, RunChange};
use sesp_service::{
    AlternateField,
    assets::{AssetKind, AssetStatus, AssetSuggestions},
    reference_search::{ReferenceSuggestions, ReferenceTargets, load_reference_targets},
};
use std::{cell::Cell, collections::HashMap, rc::Rc};

const MENU_HEIGHT: f32 = 240.;
/// The record list: the height of a line, the lines in view, and the whole menu.
const RECORD_LINE: f32 = 22.;
const RECORD_LINES: usize = 14;
const RECORD_MENU_HEIGHT: f32 = RECORD_LINE * RECORD_LINES as f32 + 60.;

/// The input that edits a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowTarget {
    EditorId,
    Text(Option<AssetKind>),
    /// Position among the field's number boxes.
    Number(usize),
    /// The field's name. The record is picked from a list.
    Reference(&'static str),
    /// The record or the count of the numbered recipe ingredient.
    Ingredient(usize),
    IngredientCount(usize),
    /// The record at this place of an outfit's item list.
    ListEntry(usize),
    /// A field that the record lacks; its record is picked from a list.
    Add([u8; 4]),
    /// A file path that the record lacks; it is typed like other paths.
    AddPath([u8; 4]),
    /// The record or the number of an entry of factions, spells or inventory.
    RunEntry(ListKind, usize),
    RunNumber(ListKind, usize),
    /// One value of the numbered alternate texture entry.
    AlternateName(usize),
    AlternateTexture(usize),
    AlternateIndex(usize),
}

impl RowTarget {
    /// The value is a record picked from a list.
    pub(crate) fn is_record(self) -> bool {
        matches!(
            self,
            Self::Reference(_)
                | Self::AlternateTexture(_)
                | Self::Ingredient(_)
                | Self::ListEntry(_)
                | Self::Add(_)
                | Self::RunEntry(..)
        )
    }
}

/// Where an element was last painted.
type Painted = Rc<Cell<Option<Rect<Pixels>>>>;

/// Record where the surrounding element is painted.
fn track(painted: &Painted) -> impl IntoElement {
    let painted = painted.clone();
    canvas(
        move |bounds, _, _| painted.set(Some(bounds)),
        |_, _, _, _| {},
    )
    // Without a corner it would be placed after the content before it, so a list
    // would be remembered lower than it is and a click on it would count as outside.
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub(crate) struct RowEdit {
    key: String,
    row: usize,
    /// The type of the record that is edited.
    record: Option<[u8; 4]>,
    target: RowTarget,
    /// The value before typing, which needs no Apply.
    initial: String,
    /// Apply was started and has not been answered yet.
    submitted: bool,
    /// Text that the path list below belongs to.
    asked: String,
    found: Option<AssetSuggestions>,
    /// Records a reference may point to, read when the edit starts.
    targets: Option<Result<ReferenceTargets, String>>,
    cancel: Arc<AtomicBool>,
    records: Option<ReferenceSuggestions>,
    /// Every record is still to be listed, as for a dropdown that was just opened.
    browse: bool,
    /// That list is open and untouched, so Escape ends the edit at once.
    untouched: bool,
    list: gpui::UniformListScrollHandle,
    highlighted: Option<usize>,
    task: Option<gpui::Task<()>>,
    scroll: gpui::ScrollHandle,
    select_all: Rc<Cell<bool>>,
    input_at: Painted,
    menu_at: Painted,
}

impl RowEdit {
    pub(crate) fn is_for(&self, node: &FieldNode) -> bool {
        self.key == node.key && node.field == Some(self.row)
    }

    fn count(&self) -> usize {
        match &self.records {
            Some(records) => records.matches.len(),
            None => self.choices().len(),
        }
    }

    /// Folders, then files. Empty when the only match is already typed.
    fn choices(&self) -> Vec<&String> {
        let choices: Vec<_> = self
            .found
            .iter()
            .flat_map(|found| found.folders.iter().chain(&found.paths))
            .collect();
        match choices[..] {
            [only] if only.eq_ignore_ascii_case(&self.asked) => Vec::new(),
            _ => choices,
        }
    }

    /// Scroll the open list so that the highlighted line is in view.
    fn reveal(&self, at: usize) {
        self.scroll.scroll_to_item(at);
        self.list.scroll_to_item(at, gpui::ScrollStrategy::Center);
    }

    fn close_menu(&mut self) {
        self.browse = false;
        self.untouched = false;
        self.found = None;
        self.records = None;
        self.highlighted = None;
        if !self.target.is_record() {
            self.task = None;
        }
    }

    /// The record that typed text means without a highlight: the FormID or the whole
    /// EditorID or name, if only one has it, or else the only match.
    fn typed_record(&self, text: &str) -> Option<u32> {
        let targets = self.targets.as_ref()?.as_ref().ok()?;
        let text = text.trim();
        let matches = targets.find(text).matches;
        let is = |other: &str| other.to_lowercase() == text.to_lowercase();
        let whole: Vec<_> = matches
            .iter()
            .filter(|hit| {
                is(&format!("{:08X}", hit.raw))
                    || is(&hit.editor_id)
                    || hit.name.as_deref().is_some_and(is)
            })
            .collect();
        match (&whole[..], &matches[..]) {
            ([only], _) => Some(only.raw),
            ([], [only]) if !text.is_empty() => Some(only.raw),
            _ => None,
        }
    }
}

impl Drop for RowEdit {
    fn drop(&mut self) {
        // Stop reading records for an edit that has ended.
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// File checks for the paths of the open record.
#[derive(Default)]
pub(crate) struct PathChecks {
    pub(crate) asked: Option<(PathBuf, Vec<(AssetKind, String)>)>,
    results: HashMap<(AssetKind, String), Result<AssetStatus, String>>,
}

/// Symbol, color and explanation for a stored path.
fn mark(
    kind: AssetKind,
    value: &str,
    check: Option<&Result<AssetStatus, String>>,
) -> Option<(&'static str, u32, String)> {
    if value.is_empty() {
        return None;
    }
    if !kind.has_extension(value) {
        return Some((
            "✕",
            0xb3261e,
            tr!(
                "Wrong file type: the path must end in {a}",
                a = kind.extension()
            ),
        ));
    }
    Some(match check? {
        Ok(AssetStatus::FoundLoose) => ("✓", 0x2e7d32, tr!("Found in Data").into()),
        Ok(AssetStatus::NotFoundLoose) => (
            "!",
            WARN,
            tr!("Not found in Data. It may be inside a BSA archive, which is not checked.").into(),
        ),
        Ok(AssetStatus::NotChecked) => (
            "?",
            MUTED,
            tr!("Could not check this path (redirected or inaccessible)").into(),
        ),
        Err(error) => (
            "?",
            MUTED,
            tr!(
                "Could not check this path: {error}",
                error = crate::language::reason(error)
            ),
        ),
    })
}

/// The reason in a refused Apply, without the step that reported it.
fn refusal(error: &str) -> String {
    let error = crate::language::english(error);
    let reason = error
        .rsplit_once("not applied: ")
        .or_else(|| error.split_once("draft: "))
        .map_or(error.as_str(), |(_, reason)| reason);
    let reason = crate::language::reason(reason);
    let mut letters = reason.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

impl ProofOfConcept {
    /// The EditorIDs in the open record list, and the highlighted line.
    #[cfg(test)]
    pub(crate) fn listed_records(&self) -> Option<(Vec<String>, Option<usize>)> {
        let edit = self.view.row_edit.as_ref()?;
        let records = edit.records.as_ref()?;
        let ids = records.matches.iter().map(|hit| hit.editor_id.clone());
        Some((ids.collect(), edit.highlighted))
    }

    /// The rows of a field that can be typed into: the decoded value's name and its box.
    pub(crate) fn row_targets(
        &self,
        row: usize,
        details: &sesp_service::RecordDetails,
        session: bool,
    ) -> Vec<(String, RowTarget)> {
        use sesp_service::draft;
        let (Some(source), Some(item)) = (self.active_draft_source(), details.subrecords.get(row))
        else {
            return Vec::new();
        };
        let (record, item) = (source.signature, item.signature);
        if sesp_service::is_game_file(&source.plugin.name) {
            return Vec::new();
        }
        if item == *b"EDID" {
            return draft::editor_id_snapshot(source, details)
                .map(|_| vec![(String::new(), RowTarget::EditorId)])
                .unwrap_or_default();
        }
        if matches!(&record, b"ARMO" | b"WEAP") && item == *b"DESC" {
            return Vec::new();
        }
        if sesp_service::is_alternate_texture_layout(record, item) {
            return self.alternate_targets(source, row, details, session);
        }
        if sesp_service::draft::has_ingredients(record) && item == *b"CNTO" {
            return self.ingredient_targets(source, row, details, session);
        }
        if record == *b"OTFT" && item == *b"INAM" {
            let Ok(snapshot) = draft::list_snapshot(source, details) else {
                return Vec::new();
            };
            let edit = self.draft_workspace.get_list(&snapshot);
            if edit.is_some() && !session {
                // Places in the original can mean other items in the session.
                return Vec::new();
            }
            let bytes = edit.map_or(&snapshot.bytes, |edit| &edit.bytes);
            let count = draft::list_entries(bytes).map_or(0, |list| list.len());
            return (0..count)
                .map(|at| (at.to_string(), RowTarget::ListEntry(at)))
                .collect();
        }
        let numbers = details
            .subrecord_bytes(row)
            .and_then(|bytes| sesp_service::editable_numeric_fields(record, item, bytes).ok())
            .map(|fields| boxed_fields(record, item, fields))
            .unwrap_or_default();
        if !numbers.is_empty() {
            if draft::numeric_snapshot(source, row, details).is_err() {
                return Vec::new();
            }
            if !draft::reference_targets(record, item).is_empty() {
                return numbers
                    .first()
                    .map(|name| ((*name).to_owned(), RowTarget::Reference(name)))
                    .into_iter()
                    .collect();
            }
            return numbers
                .into_iter()
                .take(super::VALUE_INPUTS)
                .enumerate()
                .map(|(slot, name)| (name.to_owned(), RowTarget::Number(slot)))
                .collect();
        }
        draft::text_snapshot(source, row, details)
            .map(|_| vec![(String::new(), RowTarget::Text(asset_kind(record, item)))])
            .unwrap_or_default()
    }

    /// The record and the count of the ingredient that this row stores.
    fn ingredient_targets(
        &self,
        source: sesp_service::draft::DraftSource,
        row: usize,
        details: &sesp_service::RecordDetails,
        session: bool,
    ) -> Vec<(String, RowTarget)> {
        let Ok(snapshot) = sesp_service::draft::items_snapshot(source, details) else {
            return Vec::new();
        };
        if self.draft_workspace.get_items(&snapshot).is_some() && !session {
            // Entries may have moved, so the file's places can mean other entries.
            return Vec::new();
        }
        let before = details.subrecords[..row].iter();
        let entry = before.filter(|item| item.signature == *b"CNTO").count();
        vec![
            ("Ingredient".to_owned(), RowTarget::Ingredient(entry)),
            ("Count".to_owned(), RowTarget::IngredientCount(entry)),
        ]
    }

    /// The values of every alternate texture entry, as `entry/value`.
    fn alternate_targets(
        &self,
        source: sesp_service::draft::DraftSource,
        row: usize,
        details: &sesp_service::RecordDetails,
        session: bool,
    ) -> Vec<(String, RowTarget)> {
        let Ok(snapshot) = sesp_service::draft::alternate_snapshot(source, row, details) else {
            return Vec::new();
        };
        let edit = self.draft_workspace.get_alternate(&snapshot);
        if edit.is_some() && !session {
            // Entries may have moved, so the original's numbers can mean other entries.
            return Vec::new();
        }
        let bytes = edit.map_or(&snapshot.bytes, |edit| &edit.bytes);
        let Ok(entries) = sesp_service::alternate_textures(bytes) else {
            return Vec::new();
        };
        let mut targets = Vec::with_capacity(entries.len() * 3);
        for (entry, value) in entries.iter().enumerate() {
            // Other names cannot be shown exactly, so typing could damage them.
            if value.name.iter().all(|byte| matches!(byte, b' '..=b'~')) {
                targets.push((format!("{entry}/name"), RowTarget::AlternateName(entry)));
            }
            targets.push((
                format!("{entry}/texture"),
                RowTarget::AlternateTexture(entry),
            ));
            targets.push((format!("{entry}/index"), RowTarget::AlternateIndex(entry)));
        }
        targets
    }

    /// The box's starting text for a value that selecting the field does not fill in:
    /// the record's name for references, or a part of an alternate texture entry.
    fn row_start(&self, target: RowTarget) -> Option<String> {
        let entry = |entry: usize| -> Option<(String, u32, i32)> {
            let bytes = self.shown_bytes_of_alternates()?;
            let entries = sesp_service::alternate_textures(&bytes).ok()?;
            let found = entries.get(entry)?;
            Some((
                String::from_utf8_lossy(found.name).into_owned(),
                found.texture,
                found.index,
            ))
        };
        match target {
            RowTarget::Reference(_)
            | RowTarget::AlternateTexture(_)
            | RowTarget::Ingredient(_)
            | RowTarget::ListEntry(_) => Some(self.linked_label(self.current_record(target)?)),
            RowTarget::RunEntry(..) => Some(self.linked_label(self.current_record(target)?)),
            RowTarget::RunNumber(kind, at) => {
                let entries = self.session_run(kind)?;
                Some(entries.0.get(at)?.number(kind)?.to_string())
            }
            // Empty until a record is chosen.
            RowTarget::Add(_) => Some(
                self.current_record(target)
                    .map_or_else(String::new, |raw| self.linked_label(raw)),
            ),
            RowTarget::IngredientCount(at) => {
                Some(self.session_ingredients()?.get(at)?.count.to_string())
            }
            // The path already given, or an empty box.
            RowTarget::AddPath(field) => Some(match self.added_value(field) {
                Some(sesp_service::draft::AddValue::Path(path)) => path,
                _ => String::new(),
            }),
            RowTarget::AlternateName(at) => Some(entry(at)?.0),
            RowTarget::AlternateIndex(at) => Some(entry(at)?.2.to_string()),
            _ => None,
        }
    }

    /// What the session gives a field that the record lacks.
    fn added_value(&self, field: [u8; 4]) -> Option<sesp_service::draft::AddValue> {
        let source = self.active_draft_source()?;
        let details = self.details.as_ref()?;
        let snapshot = sesp_service::draft::add_snapshot(source, field, details).ok()?;
        Some(self.draft_workspace.get_added(&snapshot)?.value.clone())
    }

    /// The record a reference row points to now.
    fn current_record(&self, target: RowTarget) -> Option<u32> {
        match target {
            RowTarget::Reference(_) => {
                let raw = self.field_numbers(self.selected_subrecord?).1?;
                u32::from_str_radix(&raw, 16).ok()
            }
            RowTarget::AlternateTexture(entry) => {
                let bytes = self.shown_bytes_of_alternates()?;
                let entries = sesp_service::alternate_textures(&bytes).ok()?;
                Some(entries.get(entry)?.texture)
            }
            RowTarget::Ingredient(at) => Some(self.session_ingredients()?.get(at)?.item),
            RowTarget::ListEntry(at) => {
                let source = self.active_draft_source()?;
                let details = self.details.as_ref()?;
                let snapshot = sesp_service::draft::list_snapshot(source, details).ok()?;
                let edit = self.draft_workspace.get_list(&snapshot);
                let bytes = edit.map_or(&snapshot.bytes, |edit| &edit.bytes);
                sesp_service::draft::list_entries(bytes)
                    .ok()?
                    .get(at)
                    .copied()
            }
            RowTarget::RunEntry(kind, at) => Some(self.session_run(kind)?.0.get(at)?.form()),
            RowTarget::Add(field) => self.added_value(field)?.record(),
            _ => None,
        }
    }

    /// Whether the selected field has controls that do not fit in a row.
    pub(crate) fn needs_panel(&self) -> bool {
        let (Some(source), Some(item), Some(details), Some(row)) = (
            self.active_draft_source(),
            self.selected_signature(),
            self.details.as_ref(),
            self.selected_subrecord,
        ) else {
            return false;
        };
        if sesp_service::is_game_file(&source.plugin.name) {
            return false;
        }
        let record = source.signature;
        // A list of entries brings its records to add, which a short strip would cut off.
        self.selected_run().is_some()
            || sesp_service::is_alternate_texture_layout(record, item)
            || matches!(
                (&record, &item),
                (b"ARMO", b"KWDA" | b"DESC" | b"BOD2" | b"BODT")
                    | (b"WEAP", b"KWDA" | b"DESC")
                    | (b"ARMA", b"BOD2" | b"BODT" | b"DNAM")
                    | (b"TXST", b"DNAM")
                    | (b"COBJ", b"CNTO")
                    | (b"OTFT", b"INAM")
                    | (b"HDPT", b"HNAM")
                    | (b"NPC_", b"PNAM")
            )
            || self.selected_choices().is_some()
            || sesp_service::draft::alternate_insertion_snapshot(source, row, details).is_ok()
    }

    pub(crate) fn focus_fields(&self, window: &mut Window) {
        if let Some(focus) = &self.view.fields_focus {
            focus.focus(window);
        }
    }

    fn row_input(&self, target: RowTarget) -> Option<Entity<InputState>> {
        match target {
            RowTarget::EditorId
            | RowTarget::Reference(_)
            | RowTarget::AlternateTexture(_)
            | RowTarget::Ingredient(_)
            | RowTarget::ListEntry(_)
            | RowTarget::Add(_)
            | RowTarget::RunEntry(..) => self.draft_input.clone(),
            RowTarget::RunNumber(..) => self.view.value_inputs.first().cloned(),
            RowTarget::IngredientCount(_) => self.view.value_inputs.first().cloned(),
            RowTarget::AlternateName(_) => self.view.value_inputs.first().cloned(),
            RowTarget::AlternateIndex(_) => self.view.value_inputs.get(1).cloned(),
            RowTarget::Text(_) | RowTarget::AddPath(_) => self.text_draft_input.clone(),
            RowTarget::Number(slot) => self.view.value_inputs.get(slot).cloned(),
        }
    }

    /// Whether this is a name or description in an encoding that typing cannot change.
    fn holds_other_encoding(&self, row: usize) -> bool {
        let Some(details) = &self.details else {
            return false;
        };
        let written = details
            .subrecords
            .get(row)
            .is_some_and(|item| matches!(&item.signature, b"FULL" | b"DESC"));
        written
            && !self.game_file_is_open()
            && details
                .subrecord_bytes(row)
                .is_some_and(|bytes| std::str::from_utf8(bytes).is_err())
    }

    /// Start typing in the clicked row, or in the selected field's only value.
    pub(crate) fn edit_selected_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(row), Some(source)) = (self.selected_subrecord, self.active_draft_source())
        else {
            return;
        };
        if self.loading {
            return;
        }
        let shown = self.shown_nodes(self.field_nodes(source.signature));
        let nodes: Vec<_> = shown
            .iter()
            .filter(|node| node.field == Some(row))
            .collect();
        let clicked = self.view.selected_node.as_ref();
        let node = match nodes.iter().find(|node| Some(&node.key) == clicked) {
            Some(node) => Some(*node),
            None => match nodes
                .iter()
                .copied()
                // A field to add stands on a neighbor, whose own value is meant.
                .filter(|node| {
                    !matches!(
                        node.edit,
                        None | Some(RowTarget::Add(_) | RowTarget::AddPath(_))
                    )
                })
                .collect::<Vec<_>>()[..]
            {
                [only] => Some(only),
                _ => None,
            },
        };
        let Some((key, target)) = node.and_then(|node| Some((node.key.clone(), node.edit?))) else {
            // A name in another encoding would otherwise refuse the box without a word.
            if self.holds_other_encoding(row) {
                self.inspection =
                    Some(tr!("Text that is not stored as UTF-8 cannot be changed.").into());
                cx.notify();
            }
            return;
        };
        let Some(input) = self.row_input(target) else {
            return;
        };
        // The panel that opens with the field can cover the row.
        if let Some(position) = shown.iter().position(|node| node.key == key) {
            let list = &self.view.lists.fields;
            list.scroll_to_item(position, gpui::ScrollStrategy::Center);
        }
        // The box starts at the value column, so bring that into view.
        super::widths::scroll_to_left(&self.view.lists.fields);
        // The box holds the session value, so show session values around it.
        self.show_session_values = true;
        self.select_field(row, window, cx);
        self.view.selected_node = Some(key.clone());
        let mut initial = input.read(cx).value().to_string();
        if let Some(start) = self.row_start(target) {
            initial.clone_from(&start);
            if target.is_record() {
                self.draft_text.clone_from(&start);
            } else if matches!(target, RowTarget::AddPath(_)) {
                self.text_draft_value.clone_from(&start);
            }
            input.update(cx, |input, cx| input.set_value(start, window, cx));
        }
        input.update(cx, |input, cx| input.focus(window, cx));
        self.view.row_edit = Some(RowEdit {
            key,
            row,
            record: Some(source.signature),
            target,
            asked: initial.clone(),
            initial,
            submitted: false,
            found: None,
            targets: None,
            cancel: Default::default(),
            records: None,
            browse: target.is_record(),
            untouched: false,
            list: Default::default(),
            highlighted: None,
            task: None,
            scroll: Default::default(),
            select_all: Rc::new(Cell::new(true)),
            input_at: Default::default(),
            menu_at: Default::default(),
        });
        self.load_row_targets(source, row, cx);
    }

    /// Read the records that the edited reference may point to.
    fn load_row_targets(
        &mut self,
        source: sesp_service::draft::DraftSource,
        row: usize,
        cx: &mut Context<Self>,
    ) {
        let target = self.view.row_edit.as_ref().map(|edit| edit.target);
        let subrecord = self.details.as_ref().and_then(|details| {
            let item = details.subrecords.get(row)?;
            // A list's row stands on the subrecord before it; it takes what an entry takes.
            let list = sesp_service::draft::entry_list(source.signature);
            if let Some(list) = list.filter(|list| item.signature == list.after)
                && matches!(target, Some(RowTarget::ListEntry(_)))
            {
                return Some(list.entry);
            }
            if let Some(RowTarget::Add(field)) = target {
                return Some(field);
            }
            if let Some(RowTarget::RunEntry(kind, _)) = target {
                return Some(kind.entry());
            }
            Some(item.signature)
        });
        let (Some(root), Some(subrecord), Some(edit)) =
            (self.data_root.clone(), subrecord, &mut self.view.row_edit)
        else {
            return;
        };
        if !edit.target.is_record() {
            return;
        }
        let (cancel, stopped) = (edit.cancel.clone(), edit.cancel.clone());
        let task = cx.background_executor().spawn(async move {
            load_reference_targets(&root, &source, subrecord, &cancel)
                .map_err(|error| error.to_string())
        });
        edit.task = Some(cx.spawn(async move |view, cx| {
            let targets = task.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(edit) = &mut this.view.row_edit
                    && Arc::ptr_eq(&edit.cancel, &stopped)
                {
                    edit.targets = Some(targets);
                    if edit.asked != edit.initial {
                        // List matches for what was typed in the meantime.
                        edit.asked = "\0".into();
                    }
                    cx.notify();
                }
            });
        }));
    }

    /// Stop typing and put the session value back into the box.
    pub(crate) fn cancel_row_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An Apply that is already running decides how the edit ends.
        if self.loading {
            return;
        }
        if let Some(edit) = self.view.row_edit.take() {
            self.select_field(edit.row, window, cx);
            self.focus_fields(window);
        }
    }

    /// Take a listed entry: a path goes into the box, a record is applied.
    pub(crate) fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let record = self.view.row_edit.as_ref().and_then(|edit| {
            edit.target
                .is_record()
                .then_some((edit.target, edit.records.as_ref()?.matches.get(index)?.raw))
        });
        match record {
            Some((target, raw)) => self.apply_record(target, raw, window, cx),
            None => self.pick_path(index, window, cx),
        }
    }

    fn apply_record(
        &mut self,
        target: RowTarget,
        raw: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        let wanted = format!("{raw:08X}");
        if self.current_record(target) == Some(raw) {
            self.cancel_row_edit(window, cx);
            return;
        }
        if let Some(edit) = &mut self.view.row_edit {
            edit.close_menu();
            // The FormID that replaces the text must not start another search.
            edit.asked.clone_from(&wanted);
            edit.submitted = true;
        }
        match target {
            RowTarget::Reference(name) => self.apply_now(cx, |this, cx| {
                this.preview_numeric_value(name, wanted, window, cx)
            }),
            RowTarget::AlternateTexture(entry) => {
                self.apply_alternate(false, entry, AlternateField::Texture, wanted, cx);
            }
            RowTarget::Ingredient(entry) => {
                self.change_ingredients(ItemChange::Item(entry, raw), cx);
            }
            RowTarget::ListEntry(_) => {
                if let Some(old) = self.current_record(target) {
                    let change = sesp_service::draft::ListChange::Replace(old, raw);
                    self.apply_now(cx, |this, cx| this.preview_list(change, cx));
                }
            }
            RowTarget::RunEntry(kind, at) => {
                self.change_run(kind, RunChange::Replace(at, raw), cx);
            }
            RowTarget::Add(field) => {
                self.apply_now(cx, |this, cx| this.preview_added(field, wanted, cx));
            }
            _ => {}
        }
    }

    /// Enter: take the highlighted path, or apply what was typed.
    pub(crate) fn submit_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some(edit) = &mut self.view.row_edit else {
            return;
        };
        if let Some(index) = edit.highlighted {
            self.pick(index, window, cx);
            return;
        }
        let target = edit.target;
        let unchanged = self
            .row_input(target)
            .zip(self.view.row_edit.as_ref())
            .is_some_and(|(input, edit)| input.read(cx).value().as_ref() == edit.initial);
        if unchanged {
            self.cancel_row_edit(window, cx);
            return;
        }
        if target.is_record() {
            let typed = self.draft_text.clone();
            let edit = self.view.row_edit.as_ref();
            if let Some(raw) = edit.and_then(|edit| edit.typed_record(&typed)) {
                self.apply_record(target, raw, window, cx);
            } else if edit.is_some_and(|edit| edit.targets.is_some()) {
                self.view.edit_error = Some(tr!("pick a record from the list").into());
            }
            return;
        }
        if let Some(edit) = &mut self.view.row_edit {
            edit.close_menu();
            edit.submitted = true;
        }
        match target {
            RowTarget::EditorId => self.submit_value(cx),
            RowTarget::Text(_) | RowTarget::AddPath(_) => self.submit_text(cx),
            RowTarget::Number(slot) => self.submit_box(slot, cx),
            RowTarget::AlternateName(entry) | RowTarget::AlternateIndex(entry) => {
                let field = match target {
                    RowTarget::AlternateName(_) => AlternateField::Name,
                    _ => AlternateField::Index,
                };
                let typed = self.row_input(target);
                let typed = typed.map(|input| input.read(cx).value().to_string());
                self.apply_alternate(false, entry, field, typed.unwrap_or_default(), cx);
            }
            RowTarget::RunNumber(kind, at) => {
                let typed = self.row_input(target);
                let typed = typed.map(|input| input.read(cx).value().trim().to_owned());
                match typed.and_then(|typed| typed.parse().ok()) {
                    Some(number) => self.change_run(kind, RunChange::Number(at, number), cx),
                    None => self.view.edit_error = Some(tr!("enter a whole number").into()),
                }
            }
            RowTarget::IngredientCount(entry) => {
                let typed = self.row_input(target);
                let typed = typed.map(|input| input.read(cx).value().trim().to_owned());
                match typed.and_then(|typed| typed.parse().ok()) {
                    Some(count) => self.change_ingredients(ItemChange::Count(entry, count), cx),
                    None => self.view.edit_error = Some(tr!("type a whole number").into()),
                }
            }
            RowTarget::Reference(_)
            | RowTarget::AlternateTexture(_)
            | RowTarget::Ingredient(_)
            | RowTarget::ListEntry(_)
            | RowTarget::Add(_)
            | RowTarget::RunEntry(..) => {}
        }
    }

    /// Put a listed path into the box. A folder lists its own contents next.
    pub(crate) fn pick_path(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.view.row_edit else {
            return;
        };
        let Some(path) = edit.choices().get(index).map(|path| (*path).clone()) else {
            return;
        };
        edit.close_menu();
        if !path.ends_with('\\') {
            // A complete file path needs no further list.
            edit.asked.clone_from(&path);
        }
        self.set_text_value(path, window, cx);
    }

    /// Move the highlight in the path list, opening the list if it is closed.
    pub(crate) fn move_highlight(&mut self, down: bool) {
        let Some(edit) = &mut self.view.row_edit else {
            return;
        };
        let count = edit.count();
        if count == 0 {
            let lists = edit.target.is_record()
                || matches!(
                    edit.target,
                    RowTarget::Text(Some(_)) | RowTarget::AddPath(_)
                );
            if down && lists && edit.found.is_none() {
                // Ask again for the same text.
                edit.asked = "\0".into();
                edit.browse = edit.target.is_record();
            }
            return;
        }
        let next = match (edit.highlighted, down) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
        };
        edit.untouched = false;
        edit.highlighted = Some(next);
        edit.reveal(next);
    }

    /// List every record when the box opens or is emptied, and matches once typed in.
    fn sync_record_list(&mut self) {
        let current = self.view.row_edit.as_ref().map(|edit| edit.target);
        let current = current.and_then(|target| self.current_record(target));
        let Some(edit) = &mut self.view.row_edit else {
            return;
        };
        let Some(Ok(targets)) = &edit.targets else {
            return;
        };
        if edit.submitted {
            return;
        }
        let typed = &self.draft_text;
        let asked = edit.asked != *typed;
        let opened = edit.browse && (*typed == edit.initial || typed.trim().is_empty());
        if !asked && !opened {
            return;
        }
        let whole = opened || typed.trim().is_empty();
        let records = if whole {
            targets.all()
        } else {
            targets.find(typed)
        };
        let at = current.filter(|_| whole);
        let at = at.and_then(|raw| records.matches.iter().position(|hit| hit.raw == raw));
        edit.records = Some(records);
        edit.asked.clone_from(typed);
        edit.browse = false;
        edit.untouched = opened;
        edit.highlighted = at;
        edit.reveal(at.unwrap_or(0));
    }

    /// Report a refused Apply, and list paths for newly typed text.
    pub(crate) fn sync_row_edit(&mut self, cx: &mut Context<Self>) {
        if self.selected_subrecord.is_none() || self.details.is_none() {
            self.view.row_edit = None;
        }
        let Some(edit) = &mut self.view.row_edit else {
            return;
        };
        if edit.submitted && !self.loading {
            // A successful Apply changes the session, which closes the edit first.
            edit.submitted = false;
            if self.view.edit_error.is_none() {
                self.view.edit_error = self.inspection.clone();
            }
        }
        if edit.target.is_record() {
            self.sync_record_list();
            return;
        }
        let kind = match edit.target {
            RowTarget::Text(kind) => kind,
            RowTarget::AddPath(field) => self
                .details
                .as_ref()
                .and(edit.record)
                .and_then(|record| asset_kind(record, field)),
            _ => None,
        };
        let (Some(kind), Some(root)) = (kind, self.data_root.clone()) else {
            return;
        };
        if edit.asked == self.text_draft_value || edit.submitted {
            return;
        }
        let query = self.text_draft_value.clone();
        edit.asked.clone_from(&query);
        edit.highlighted = None;
        let key = query.clone();
        let task = cx
            .background_executor()
            .spawn(async move { sesp_service::assets::suggest_loose_assets(&root, kind, &query) });
        // Replacing the task drops the answer for older text.
        edit.task = Some(cx.spawn(async move |view, cx| {
            let found = task.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(edit) = &mut this.view.row_edit
                    && edit.asked == key
                {
                    edit.found = found.ok();
                    cx.notify();
                }
            });
        }));
    }

    /// Check the open record's paths in the background when they change.
    pub(crate) fn sync_path_checks(&mut self, cx: &mut Context<Self>) {
        let record = self.active_draft_source().map(|source| source.signature);
        let (Some(root), Some(record), Some(details)) =
            (self.data_root.clone(), record, self.details.as_ref())
        else {
            self.view.path_checks = PathChecks::default();
            return;
        };
        let paths: Vec<_> = details
            .subrecords
            .iter()
            .enumerate()
            .filter_map(|(row, item)| {
                let kind = asset_kind(record, item.signature)?;
                let (bytes, _) = self
                    .shown_bytes(row, details, self.show_session_values)
                    .ok()?;
                let text = std::str::from_utf8(bytes.strip_suffix(&[0])?).ok()?;
                (!text.is_empty()).then(|| (kind, text.to_owned()))
            })
            .collect();
        let mut paths: Vec<_> = paths;
        // Paths given to fields that the record lacks are marked too.
        if let Some(source) = self.active_draft_source()
            && self.show_session_values
        {
            paths.extend(
                sesp_service::draft::missing_fields(&source, details)
                    .into_iter()
                    .filter_map(|field| match self.added_value(field)? {
                        sesp_service::draft::AddValue::Path(path) => {
                            Some((asset_kind(record, field)?, path))
                        }
                        sesp_service::draft::AddValue::Record(_) => None,
                    }),
            );
        }
        let asked = (root, paths);
        if self.view.path_checks.asked.as_ref() == Some(&asked) {
            return;
        }
        self.view.path_checks.asked = Some(asked.clone());
        let (root, paths) = asked.clone();
        let task = cx.background_executor().spawn(async move {
            paths
                .into_iter()
                .map(|(kind, path)| {
                    let status = sesp_service::assets::check_loose_asset(&root, kind, &path)
                        .map_err(|error| error.to_string());
                    ((kind, path), status)
                })
                .collect()
        });
        cx.spawn(async move |view, cx| {
            let results = task.await;
            let _ = view.update(cx, |this, cx| {
                if this.view.path_checks.asked.as_ref() == Some(&asked) {
                    this.view.path_checks.results = results;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The symbol, color and explanation for a path row.
    pub(crate) fn path_state(&self, node: &FieldNode) -> Option<(&'static str, u32, String)> {
        let kind = node.asset?;
        let check = self
            .view
            .path_checks
            .results
            .get(&(kind, node.value.clone()));
        mark(kind, &node.value, check)
    }

    pub(crate) fn path_mark(
        &self,
        position: usize,
        node: &FieldNode,
    ) -> Option<impl IntoElement + use<>> {
        let (symbol, color, reason) = self.path_state(node)?;
        Some(
            named(("path-mark", position))
                .flex_none()
                .px_1()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(color))
                .child(symbol)
                .tooltip(move |window, cx| Tooltip::new(reason.clone()).build(window, cx)),
        )
    }

    /// The box shown in place of the value, with its error or path list.
    pub(crate) fn row_editor(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let root = div().relative().w_full();
        let Some(edit) = &self.view.row_edit else {
            return root;
        };
        let Some(input) = self.row_input(edit.target) else {
            return root;
        };
        let select_all = edit.select_all.clone();
        let menu_at = edit.menu_at.clone();
        let mut root = root
            .max_w(px(match edit.target {
                RowTarget::Number(_) | RowTarget::AlternateIndex(_) => 180.,
                // Rows can be wider than the pane.
                _ => match super::widths::list_width(&self.view.lists.fields) {
                    shown if shown > 0. => (shown - 360.).clamp(120., 640.),
                    _ => 640.,
                },
            }))
            .font_weight(gpui::FontWeight::NORMAL)
            // Clicks in the box must not select the row again.
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(
                move |this, event: &gpui::MouseDownEvent, window, cx| {
                    if menu_at
                        .get()
                        .is_some_and(|menu| menu.contains(&event.position))
                    {
                        return;
                    }
                    this.cancel_row_edit(window, cx);
                    cx.notify();
                },
            ))
            .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                cx.stop_propagation();
                this.submit_row(window, cx);
                cx.notify();
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                match &mut this.view.row_edit {
                    Some(edit) if edit.count() > 0 && !edit.untouched => edit.close_menu(),
                    _ => this.cancel_row_edit(window, cx),
                }
                cx.notify();
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                let index = this
                    .view
                    .row_edit
                    .as_ref()
                    .and_then(|edit| edit.highlighted)
                    .unwrap_or(0);
                this.pick(index, window, cx);
                cx.notify();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.move_highlight(true);
                cx.notify();
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.move_highlight(false);
                cx.notify();
            }))
            .child(track(&edit.input_at))
            .child(canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    // Select the old value once the box can receive actions.
                    if select_all.take() {
                        window.defer(cx, |window, cx| {
                            window.dispatch_action(Box::new(SelectAll), cx)
                        });
                    }
                },
            ))
            .child(Input::new(&input).xsmall());
        edit.menu_at.set(None);
        // Stay inside the window to the right of the box.
        let room = edit.input_at.get().map_or(420., |at| {
            f32::from(window.viewport_size().width - at.left()) - 16.
        });
        // Records show their name, plugin and FormID on one line.
        let widest = match edit.target {
            target if target.is_record() => 620.,
            _ => 420.,
        };
        let Some(menu) = self.row_menu(edit, room.clamp(160., widest), cx) else {
            return root;
        };
        // Open upwards when the space below the row is too short.
        let above = edit.input_at.get().is_some_and(|at| {
            let below = window.viewport_size().height - at.bottom();
            let height = if edit.target.is_record() {
                RECORD_MENU_HEIGHT
            } else {
                MENU_HEIGHT
            };
            below < px(height + 16.) && at.top() > below
        });
        let mut place = div().absolute().left_0();
        place = if above {
            place.top(px(-2.))
        } else {
            place.top_full().mt(px(2.))
        };
        root = root.child(
            place.child(deferred(
                anchored()
                    .anchor(if above {
                        gpui::Corner::BottomLeft
                    } else {
                        gpui::Corner::TopLeft
                    })
                    .child(menu.child(track(&edit.menu_at))),
            )),
        );
        root
    }

    /// Why the last Apply was refused, or the paths that match the typed text.
    fn row_menu(&self, edit: &RowEdit, width: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let frame = || {
            div()
                .occlude()
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(LINE))
                .rounded_md()
                .shadow_md()
                .text_size(px(13.))
                .text_color(rgb(INK))
        };
        if let Some(error) = &self.view.edit_error {
            return Some(
                frame()
                    .px_2()
                    .py_1()
                    .w(px(width))
                    .whitespace_normal()
                    .text_color(rgb(WARN))
                    .child(refusal(error)),
            );
        }
        if edit.target.is_record() {
            return self.record_menu(edit, frame().w(px(width)), cx);
        }
        let found = edit.found.as_ref()?;
        let choices = edit.choices();
        if choices.is_empty() {
            let typed_match = !found.paths.is_empty() || !found.folders.is_empty();
            return (!typed_match).then(|| {
                frame()
                    .px_2()
                    .py_1()
                    .child(note(tr!("No matching files or folders in Data")))
            });
        }
        let mut list = choice_list(edit);
        for (index, path) in choices.into_iter().enumerate() {
            let folder = path.ends_with('\\');
            let start = path
                .trim_end_matches('\\')
                .rfind('\\')
                .map_or(0, |at| at + 1);
            list = list.child(
                self.choice(edit, index, cx)
                    .when(folder, |style| style.text_color(rgb(PRIMARY)))
                    .child(path[start..].to_owned()),
            );
        }
        let mut menu = frame().w(px(width)).child(list);
        if found.incomplete {
            menu = menu.child(
                note(tr!("Some files are not listed; type more to narrow."))
                    .px_2()
                    .py(px(2.)),
            );
        }
        Some(menu)
    }

    /// One line of a list, taken by a click.
    fn choice(
        &self,
        edit: &RowEdit,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        named(("row-choice", index))
            .flex_none()
            .px_2()
            .py(px(2.))
            .cursor_pointer()
            .when(edit.highlighted == Some(index), |style| {
                style.bg(rgb(SELECTED))
            })
            .hover(|style| style.bg(rgb(HINT)))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    // Keep typing in the box after picking.
                    window.prevent_default();
                    cx.stop_propagation();
                    this.pick(index, window, cx);
                    cx.notify();
                }),
            )
    }

    fn record_line(
        &self,
        edit: &RowEdit,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let hit = edit.records.as_ref()?.matches.get(index)?;
        let (name, place) = record_columns(hit);
        Some(
            self.choice(edit, index, cx)
                .h(px(RECORD_LINE))
                .w_full()
                .flex()
                .gap_2()
                .whitespace_nowrap()
                .overflow_hidden()
                .child(name)
                .child(place),
        )
    }

    /// Records that match the typed text, and what the list leaves out.
    fn record_menu(
        &self,
        edit: &RowEdit,
        menu: gpui::Div,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let line = |text: String| note(text).px_2().py(px(2.));
        if edit.submitted {
            return Some(menu.child(line(tr!("Checking the record…").into())));
        }
        match &edit.targets {
            None if self.draft_text != edit.initial => {
                return Some(menu.child(line(tr!("Reading records…").into())));
            }
            Some(Err(error)) => {
                return Some(menu.child(line(tr!(
                    "Could not list records: {error}",
                    error = crate::language::reason(error)
                ))));
            }
            _ => {}
        }
        let found = edit.records.as_ref()?;
        let count = found.matches.len();
        let lines = uniform_list(
            "row-records",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let Some(edit) = &this.view.row_edit else {
                    return Vec::new();
                };
                range
                    .filter_map(|index| this.record_line(edit, index, cx))
                    .collect()
            }),
        )
        .track_scroll(edit.list.clone())
        .size_full();
        let list = div()
            .flex()
            .flex_col()
            .h(px(RECORD_LINE * count.min(RECORD_LINES) as f32))
            .child(scrolled(lines, &edit.list));
        let mut menu = if found.matches.is_empty() {
            menu.child(line(
                tr!("No matching records in this plugin or its masters").into(),
            ))
        } else {
            menu.child(list)
        };
        if !found.failed_plugins.is_empty() {
            let names: Vec<_> = found
                .failed_plugins
                .iter()
                .map(|(name, _)| name.as_str())
                .collect();
            menu = menu.child(line(tr!("Could not read {a}", a = names.join(", "))));
        } else if found.skipped_records > 0 {
            menu = menu.child(line(tr!(
                "{skipped_records} unreadable records are not listed.",
                skipped_records = found.skipped_records
            )));
        } else if found.incomplete {
            menu = menu.child(line(
                tr!("Some records are not listed; type more to narrow.").into(),
            ));
        }
        if found.localized_names_skipped {
            menu = menu.child(line(
                crate::language::text(super::LOCALIZED_NAMES_NOTE).into(),
            ));
        }
        Some(menu)
    }
}

/// A record in a list: its EditorID and name, and where it is from.
pub(super) fn record_columns(
    hit: &sesp_service::reference_search::ReferenceSuggestion,
) -> (gpui::Div, gpui::Div) {
    let id = if hit.editor_id.is_empty() {
        tr!("(no EditorID)")
    } else {
        &hit.editor_id
    };
    let name = hit.name.as_ref().map(|name| format!("“{name}”"));
    let record = div()
        .flex_1()
        .min_w_0()
        .flex()
        .gap_2()
        .overflow_hidden()
        .child(id.to_owned())
        .children(name.map(|name| div().text_color(rgb(MUTED)).child(name)));
    let place = div()
        .flex_none()
        // The scroll bar lies over the right edge.
        .pr(px(super::widths::BAR))
        .text_size(px(11.))
        .text_color(rgb(MUTED))
        .child(format!("{} · {:08X}", hit.plugin, hit.raw));
    (record, place)
}

/// The scrolling part of a path list under or above the box.
fn choice_list(edit: &RowEdit) -> gpui::Stateful<gpui::Div> {
    div()
        .id("row-choices")
        .flex()
        .flex_col()
        .max_h(px(MENU_HEIGHT - 60.))
        .overflow_y_scroll()
        .track_scroll(&edit.scroll)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_shows_only_its_reason() {
        assert_eq!(
            refusal("Cannot preview text draft: not applied: a path must end in .dds"),
            "A path must end in .dds"
        );
        assert_eq!(refusal("Cannot preview draft: bad: x"), "Bad: x");
        assert_eq!(refusal("select a plugin"), "Select a plugin");
        assert_eq!(refusal(""), "");
    }

    #[test]
    fn path_marks_tell_every_result_apart() {
        let symbol = |value: &str, check: Option<Result<AssetStatus, String>>| {
            mark(AssetKind::Texture, value, check.as_ref()).map(|(symbol, _, _)| symbol)
        };
        assert_eq!(symbol("", None), None);
        assert_eq!(symbol("a.dds", None), None);
        assert_eq!(symbol("a.png", None), Some("✕"));
        assert_eq!(
            symbol("a.dds", Some(Ok(AssetStatus::FoundLoose))),
            Some("✓")
        );
        assert_eq!(
            symbol("a.DDS", Some(Ok(AssetStatus::NotFoundLoose))),
            Some("!")
        );
        assert_eq!(
            symbol("a.dds", Some(Ok(AssetStatus::NotChecked))),
            Some("?")
        );
        assert_eq!(symbol("..\\a.dds", Some(Err("bad".into()))), Some("?"));
    }
}
