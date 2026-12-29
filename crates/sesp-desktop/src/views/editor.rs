//! The edit panel: one input per value, Apply and Reset. Domain rules stay in
//! `sesp-service`; every Apply prepares and rechecks a proposal before drafting.
use super::kit::*;
use super::picker::Pick;
use crate::language::tr;
use crate::*;
use sesp_service::AlternateField;
use sesp_service::assets::AssetStatus;
use sesp_service::draft::{DraftSource, SessionEdit};
use std::rc::Rc;

/// Value boxes shared by number fields and alternate texture entries.
pub(crate) const VALUE_INPUTS: usize = 48;

const BODY_SLOTS: [&str; 32] = [
    "Head",
    "Hair",
    "Body",
    "Hands",
    "Forearms",
    "Amulet",
    "Ring",
    "Feet",
    "Calves",
    "Shield",
    "Tail",
    "Long hair",
    "Circlet",
    "Ears",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "Decapitate head",
    "Decapitate",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "Unnamed",
    "FX01",
];

/// Number fields edited with a box. Flags and choices are toggles instead.
pub(crate) fn boxed_fields(
    record: [u8; 4],
    subrecord: [u8; 4],
    fields: Vec<&'static str>,
) -> Vec<&'static str> {
    if matches!(&subrecord, b"BOD2" | b"BODT") || (record == *b"TXST" && subrecord == *b"DNAM") {
        return Vec::new();
    }
    let chosen = sesp_service::field_choices(record, subrecord);
    fields
        .into_iter()
        .filter(|field| !chosen.iter().any(|choice| choice.field == *field))
        .filter(|field| !field.ends_with("weight slider"))
        .collect()
}

pub(crate) use sesp_service::assets::asset_kind;

/// A labelled row of the edit panel.
fn labelled(label: impl Into<gpui::SharedString>) -> gpui::Div {
    bar().child(div().w(px(160.)).flex_none().child(label.into()))
}

/// Flag and choice buttons on one line of the edit panel.
const CHOICES_PER_ROW: usize = 4;

fn choice_row() -> gpui::Div {
    div().flex().items_center().gap_2()
}

impl ProofOfConcept {
    pub(crate) fn game_file_is_open(&self) -> bool {
        let name = self.inspected_name.as_deref();
        name.is_some_and(sesp_service::is_game_file)
    }

    /// Run a preparation and apply its proposal as soon as it passes its checks.
    pub(crate) fn apply_now(
        &mut self,
        cx: &mut Context<Self>,
        prepare: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        if self.loading {
            return;
        }
        self.view.edit_error = None;
        self.view.apply_now = true;
        prepare(self, cx);
        // Nothing was started, so there is nothing to apply later.
        if !self.loading {
            self.view.apply_now = false;
            self.view.edit_error = self.inspection.clone();
        }
    }

    /// Called when a preparation finishes, with or without a proposal.
    pub(crate) fn finish_preview(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.view.apply_now) {
            return;
        }
        match self.pending_change() {
            Some((kind, _)) => self.apply_pending(kind, cx),
            None => self.view.edit_error = self.inspection.clone(),
        }
    }

    /// The session draft of the selected field, if there is one.
    pub(crate) fn field_draft(&self) -> Option<SessionEdit> {
        let source = self.active_draft_source()?;
        let index = self.selected_subrecord?;
        let signature = self.selected_signature()?;
        self.draft_workspace
            .all_edits()
            .into_iter()
            .find(|edit| {
                edit.source().location == source.location
                    && edit.source().plugin.name == source.plugin.name
                    && match edit {
                        SessionEdit::EditorId(_) => signature == *b"EDID",
                        SessionEdit::Numeric(edit) => {
                            edit.snapshot.subrecord_index == index
                                && signature == edit.snapshot.subrecord
                        }
                        SessionEdit::Text(edit) => edit.snapshot.subrecord_index == index,
                        SessionEdit::Alternate(edit) => edit.snapshot.subrecord_index == index,
                        SessionEdit::CreateAlternate(edit) => edit.snapshot.model_index == index,
                        SessionEdit::List(edit) => {
                            edit.snapshot.list_index == index
                                && sesp_service::draft::entry_list(source.signature)
                                    .is_none_or(|list| signature == list.entry)
                        }
                        // Any ingredient row holds the one draft of the list.
                        SessionEdit::Items(_) => signature == *b"CNTO",
                        SessionEdit::Add(edit) => signature == edit.snapshot.subrecord,
                        SessionEdit::Run(edit) => signature == edit.snapshot.kind.entry(),
                    }
            })
            .cloned()
    }

    /// Put the selected field back to the file's value.
    pub(crate) fn reset_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.reject_pending();
        if let Some(edit) = self.field_draft() {
            self.discard_edit(&edit, cx);
        }
        if let Some(row) = self.selected_subrecord {
            self.select_field(row, window, cx);
        }
    }

    /// Apply the number box in `slot` to the named field.
    pub(crate) fn apply_value(&mut self, slot: usize, field: &str, cx: &mut Context<Self>) {
        let Some(input) = self.view.value_inputs.get(slot) else {
            return;
        };
        let value = input.read(cx).value().to_string();
        self.draft_text = value;
        self.apply_now(cx, |this, cx| {
            this.prepare_numeric_draft(field.to_owned(), cx)
        });
    }

    /// Apply one part of an alternate texture entry, whether or not the model
    /// had a list before this session.
    pub(crate) fn apply_alternate(
        &mut self,
        creating: bool,
        entry: usize,
        field: AlternateField,
        value: String,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        self.draft_text = value;
        self.apply_now(cx, |this, cx| {
            if creating {
                this.prepare_creation_draft(entry, field, cx);
            } else {
                this.prepare_alternate_draft(entry, field, cx);
            }
        });
    }

    /// Enter in the main value box of the selected field.
    pub(crate) fn submit_value(&mut self, cx: &mut Context<Self>) {
        match self.selected_signature() {
            Some(signature) if signature == *b"EDID" => {
                self.apply_now(cx, |this, cx| this.prepare_draft(cx));
            }
            Some(_) if self.active_draft_source().is_some() => {
                let field = self.active_draft_source().and_then(|source| {
                    let item = self.selected_signature()?;
                    if sesp_service::draft::reference_targets(source.signature, item).is_empty() {
                        return None;
                    }
                    let bytes = self
                        .details
                        .as_ref()?
                        .subrecord_bytes(self.selected_subrecord?)?;
                    sesp_service::editable_numeric_fields(source.signature, item, bytes)
                        .ok()?
                        .first()
                        .copied()
                });
                if let Some(field) = field {
                    self.apply_now(cx, |this, cx| {
                        this.prepare_numeric_draft(field.to_owned(), cx)
                    });
                }
            }
            _ => {}
        }
    }

    /// Enter in a number box or an alternate texture name or index box.
    pub(crate) fn submit_box(&mut self, slot: usize, cx: &mut Context<Self>) {
        let (Some(source), Some(item)) = (self.active_draft_source(), self.selected_signature())
        else {
            return;
        };
        if let Some(entry) = self.view.alternate_edit_entry {
            let field = match slot {
                0 => AlternateField::Name,
                1 => AlternateField::Index,
                _ => return,
            };
            let Some(input) = self.view.value_inputs.get(slot) else {
                return;
            };
            let value = input.read(cx).value().to_string();
            let creating = self.details.as_ref().is_some_and(|details| {
                self.selected_subrecord.is_some_and(|index| {
                    sesp_service::draft::alternate_insertion_snapshot(
                        source.clone(),
                        index,
                        details,
                    )
                    .is_ok()
                })
            });
            self.apply_alternate(creating, entry, field, value, cx);
            return;
        }
        let name = self.selected_original_bytes().and_then(|bytes| {
            let fields =
                sesp_service::editable_numeric_fields(source.signature, item, bytes).ok()?;
            boxed_fields(source.signature, item, fields)
                .get(slot)
                .copied()
        });
        if let Some(name) = name {
            self.apply_value(slot, name, cx);
        }
    }

    fn selected_original_bytes(&self) -> Option<&[u8]> {
        self.details
            .as_ref()?
            .subrecord_bytes(self.selected_subrecord?)
    }

    /// Apply the text box of the selected field.
    pub(crate) fn submit_text(&mut self, cx: &mut Context<Self>) {
        // A path for a field that the record lacks adds the field.
        let added = self.selected_added_field();
        self.apply_now(cx, |this, cx| match added {
            Some(field) => this.preview_added(field, this.text_draft_value.clone(), cx),
            None => this.prepare_text_draft(cx),
        });
    }

    /// Check the typed asset path in the background whenever it changes.
    pub(crate) fn sync_asset_status(&mut self, cx: &mut Context<Self>) {
        let kind = self
            .active_draft_source()
            .zip(self.selected_signature())
            .and_then(|(source, item)| asset_kind(source.signature, item));
        let (Some(kind), Some(root)) = (kind, self.data_root.clone()) else {
            return;
        };
        let key = (kind, root.clone(), self.text_draft_value.clone());
        if self
            .view
            .asset_status
            .as_ref()
            .is_some_and(|(current, _)| *current == key)
        {
            return;
        }
        self.view.asset_status = Some((key.clone(), None));
        if key.2.is_empty() {
            return;
        }
        let value = key.2.clone();
        let task = cx.background_executor().spawn(async move {
            sesp_service::assets::check_loose_asset(&root, kind, &value)
                .map_err(crate::language::reason)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                if let Some((current, status)) = &mut this.view.asset_status
                    && *current == key
                {
                    *status = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The line under an asset path box.
    pub(crate) fn asset_note(&self) -> Option<(String, bool)> {
        let status = self.view.asset_status.as_ref()?.1.as_ref()?;
        Some(match status {
            Ok(AssetStatus::FoundLoose) => (tr!("✓ Found in Data").into(), false),
            Ok(AssetStatus::NotFoundLoose) => (
                tr!("⚠ Not found in Data. Archives (BSA) are not checked.").into(),
                true,
            ),
            Ok(AssetStatus::NotChecked) => (
                tr!("⚠ Could not check this path (redirected or inaccessible).").into(),
                true,
            ),
            // Half of a path is not a mistake yet.
            Err(_) if self.view.row_edit.is_some() => return None,
            Err(error) => (format!("⚠ {error}"), true),
        })
    }

    /// Offered when the selected field has a change.
    pub(crate) fn reset_button(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        self.field_draft()?;
        Some(
            btn("reset-field")
                .child(tr!("Reset"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.reset_field(window, cx);
                    cx.notify();
                })),
        )
    }

    /// Why the last Apply did nothing, and Reset when the field has a change.
    fn edit_footer(
        &self,
        root: gpui::Div,
        apply: Option<gpui::Stateful<gpui::Div>>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut controls = bar().children(apply);
        // The short strip shows Reset in its title line instead.
        if self.needs_panel() {
            controls = controls.children(self.reset_button(cx));
        }
        // While a row is being edited, its error is shown under its box.
        root.child(controls).children(
            self.view
                .edit_error
                .clone()
                .filter(|_| self.view.row_edit.is_none())
                .map(|error| div().text_color(rgb(WARN)).child(error)),
        )
    }

    pub(crate) fn editor_pane(&self, type_index: usize, cx: &mut Context<Self>) -> gpui::Div {
        let mut root = div().flex().flex_col();
        root = if self.needs_panel() {
            root.gap_3().p_4()
        } else {
            root.gap_1().px_4().py_2()
        };
        let Some((item, original)) = self.details.as_ref().and_then(|details| {
            let index = self.selected_subrecord?;
            Some((
                details.subrecords.get(index)?.clone(),
                details.subrecord_bytes(index)?.to_vec(),
            ))
        }) else {
            return root;
        };
        // Such a list stands on the row before it, but is edited as its entries.
        let item = self.selected_signature().unwrap_or(item.signature);
        let record = self
            .inspected
            .as_ref()
            .and_then(|index| index.types.get(type_index))
            .map(|record| record.signature);
        let source = self.active_draft_source();
        let index = self.selected_subrecord.unwrap_or_default();
        let mut bytes = original.clone();
        if let (Some(source), Some(details)) = (&source, &self.details) {
            match self.draft_workspace.view_subrecord(source, index, details) {
                Ok(view) if self.show_session_values => bytes = view.bytes.to_vec(),
                Ok(_) => {}
                Err(error) => {
                    root = root.child(tr!(
                        "Session draft unavailable: {error}",
                        error = crate::language::reason(&error)
                    ))
                }
            }
        }
        // An added field has nothing in the file: the bytes here are a neighbor's.
        if self.selected_added_field().is_some() {
            return root;
        }
        // A list has its own controls, also when the record has none of it yet.
        if let Some(kind) = self.selected_run()
            && !self.game_file_is_open()
        {
            let panel = self.run_panel(kind, cx);
            return self.edit_footer(root.child(panel), None, cx);
        }
        if self.game_file_is_open() {
            root = root.child(note(crate::language::text(super::GAME_FILE_NOTE)));
        } else if let Some(source) = source {
            root = self.value_editor(root, source, index, item, &original, cx);
        }
        // Such a list has no bytes of its own to show under that row.
        if self.selected_entry_list().is_some() {
            return root;
        }
        self.advanced_section(root, record, item, &bytes, cx)
    }

    /// The controls that change the selected field.
    fn value_editor(
        &self,
        mut root: gpui::Div,
        source: DraftSource,
        index: usize,
        item: [u8; 4],
        original: &[u8],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let Some(details) = &self.details else {
            return root;
        };
        let record = source.signature;
        if item == *b"EDID" {
            if let Some(edit) = self.draft_workspace.get(&source) {
                root = root.child(note(tr!("Was: {value}", value = edit.snapshot.value)));
            }
            return self.edit_footer(root, None, cx);
        }
        if item == *b"COCT" && sesp_service::draft::has_ingredients(record) {
            return root.child(tr!(
                "Updated automatically when you add or remove ingredients."
            ));
        }
        if item == *b"KSIZ" {
            return root.child(tr!(
                "Updated automatically when you edit the Keywords field."
            ));
        }
        if sesp_service::draft::list_field(record) == Some(item) {
            let panel = self.list_panel(cx);
            return self.edit_footer(root.child(panel), None, cx);
        }
        if sesp_service::draft::has_ingredients(record) && item == *b"CNTO" {
            let panel = self.ingredient_panel(cx);
            return self.edit_footer(root.child(panel), None, cx);
        }
        if let Ok(snapshot) =
            sesp_service::draft::alternate_snapshot(source.clone(), index, details)
        {
            let edit = self.draft_workspace.get_alternate(&snapshot);
            if edit.is_some_and(|edit| edit.snapshot != snapshot) {
                return root.child(tr!("This change is out of date. Reset it before editing."));
            }
            let current = edit.map_or(snapshot.bytes.as_slice(), |edit| edit.bytes.as_slice());
            root = self.alternate_editor(root, current, false, cx);
            return self.edit_footer(root, None, cx);
        }
        if let Ok(snapshot) =
            sesp_service::draft::alternate_insertion_snapshot(source.clone(), index, details)
        {
            // A model field can have both a path and, before this session, no list.
            let edit = self.draft_workspace.get_creation(&snapshot);
            if edit.is_some_and(|edit| edit.snapshot != snapshot) {
                return root.child(tr!("This change is out of date. Reset it before editing."));
            }
            let current = edit.map_or_else(|| 0u32.to_le_bytes().to_vec(), |e| e.bytes.clone());
            root = self.text_editor(root, &source, index, item, cx);
            root = root.child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(ROW_LINE))
                    .child(tr!("Alternate textures for this model")),
            );
            return self.alternate_editor(root, &current, true, cx);
        }
        if sesp_service::is_alternate_texture_layout(record, item)
            && let Err(error) =
                sesp_service::draft::alternate_snapshot(source.clone(), index, details)
        {
            return root.child(tr!(
                "Alternate textures can't be edited: {error}",
                error = crate::language::reason(&error)
            ));
        }
        if let Ok(snapshot) = sesp_service::draft::numeric_snapshot(source.clone(), index, details)
        {
            return self.number_editor(root, &source, &snapshot, cx);
        }
        if sesp_service::is_editable_text_layout(record, item)
            && let Err(error) = sesp_service::editable_text_field(record, item, original)
        {
            return root.child(tr!(
                "Text editing unavailable: {error}",
                error = crate::language::reason(&error)
            ));
        }
        if matches!(&record, b"ARMO" | b"WEAP" | b"HDPT")
            && matches!(&item, b"FULL" | b"DESC")
            && source.plugin.localized
        {
            return root.child(tr!(
                "Localized text uses a string table; editing is not supported."
            ));
        }
        if sesp_service::draft::text_snapshot(source.clone(), index, details).is_ok() {
            return self.text_editor(root, &source, index, item, cx);
        }
        root.child(tr!("This field can't be edited yet."))
    }

    /// A box for long text. Short text and paths are typed in their row, so only
    /// the file check, the old value and Reset are shown for them.
    fn text_editor(
        &self,
        mut root: gpui::Div,
        source: &DraftSource,
        index: usize,
        item: [u8; 4],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let Some(snapshot) = self.details.as_ref().and_then(|details| {
            sesp_service::draft::text_snapshot(source.clone(), index, details).ok()
        }) else {
            return root;
        };
        let edit = self.draft_workspace.get_text(&snapshot);
        if edit.is_some_and(|edit| edit.snapshot != snapshot) {
            return root.child(tr!("This change is out of date. Reset it before editing."));
        }
        let kind = asset_kind(source.signature, item);
        let long = item == *b"DESC";
        if let Some(input) = self.view.long_text_input.as_ref().filter(|_| long) {
            root = root.child(field("long-text", input));
        }
        if let Some((text, warn)) = kind.and_then(|_| self.asset_note()) {
            root = root.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(if warn { WARN } else { MUTED }))
                    .child(text),
            );
        }
        if let Some(edit) = edit
            && let Ok((before, _)) = sesp_service::draft::text_change_values(edit)
        {
            root = root.child(note(tr!("Was: {before}", before = before)));
        }
        let apply = long.then(|| {
            primary("apply-text")
                .child(tr!("Apply"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.submit_text(cx);
                    cx.notify();
                }))
        });
        self.edit_footer(root, apply, cx)
    }

    /// Toggles for flags, a target search for references and boxes for numbers.
    fn number_editor(
        &self,
        mut root: gpui::Div,
        source: &DraftSource,
        snapshot: &sesp_service::draft::NumericSnapshot,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let item = snapshot.subrecord;
        let edit = self.draft_workspace.get_numeric(snapshot);
        if edit.is_some_and(|edit| edit.snapshot != *snapshot) {
            return root.child(tr!("This change is out of date. Reset it before editing."));
        }
        let current = edit.map_or(snapshot.bytes.as_slice(), |edit| edit.bytes.as_slice());
        if matches!(&item, b"BOD2" | b"BODT") {
            // The older body template keeps general flags before the armor type.
            let type_at = if item == *b"BODT" { 8 } else { 4 };
            root = self.body_toggles(root, current, type_at, cx);
        }
        if let Some(choice) = self.selected_choices() {
            root = self.choice_toggles(root, choice, current, cx);
        }
        if source.signature == *b"TXST" && item == *b"DNAM" {
            let flags = u16::from_le_bytes(current.try_into().expect("validated texture flags"));
            let mut choices = bar();
            for (bit, label) in [
                (1u16, tr!("No Specular Map")),
                (2, tr!("Facegen Textures")),
                (4, tr!("Has Model Space Normal Map")),
            ] {
                choices = choices.child(self.toggle_button(
                    ("texture-flag", bit as usize),
                    flags & bit != 0,
                    label,
                    "Texture flags",
                    (flags ^ bit).to_string(),
                    cx,
                ));
            }
            root = root.child(choices);
        }
        if source.signature == *b"ARMA" && item == *b"DNAM" {
            let mut sliders = labelled(tr!("Weight slider"));
            for (offset, label, name) in [
                (2usize, tr!("Male"), "Male weight slider"),
                (3, tr!("Female"), "Female weight slider"),
            ] {
                let flag = current[offset];
                sliders = sliders.child(self.toggle_button(
                    ("weight-slider", offset),
                    flag & 2 != 0,
                    label,
                    name,
                    (flag ^ 2).to_string(),
                    cx,
                ));
            }
            root = root.child(sliders);
        }
        if let Some(edit) = edit
            && let Ok(changes) = sesp_service::draft::numeric_changes(edit)
        {
            let reference =
                !sesp_service::draft::reference_targets(source.signature, item).is_empty();
            for (name, before, _) in changes {
                // References are easier to recognize by name than by number.
                let before = match u32::from_str_radix(&before, 16) {
                    Ok(raw) if reference => match self.linked_label(raw) {
                        label if label != before => format!("{label} [{before}]"),
                        _ => before,
                    },
                    _ => before,
                };
                root = root.child(note(tr!(
                    "{name} was: {before}",
                    name = name,
                    before = before
                )));
            }
        }
        self.edit_footer(root, None, cx)
    }

    /// A checkbox-like button that applies its new value at once.
    fn toggle_button(
        &self,
        id: (&'static str, usize),
        checked: bool,
        label: &str,
        name: &'static str,
        value: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        btn(id)
            .child(format!("{} {label}", if checked { "☑" } else { "☐" }))
            .on_click(cx.listener(move |this, _, window, cx| {
                let value = value.clone();
                this.apply_now(cx, |this, cx| {
                    this.preview_numeric_value(name, value, window, cx)
                });
                cx.notify();
            }))
    }

    /// Buttons for the flags, or for the one choice, that the field's description lists.
    /// The choices of the selected row: a subrecord with one value, or one value of many.
    pub(crate) fn selected_choices(&self) -> Option<sesp_service::Choices> {
        let (source, item) = (self.active_draft_source()?, self.selected_signature()?);
        let mut choices = sesp_service::field_choices(source.signature, item);
        if choices.len() == 1 && choices[0].offset == 0 && source.signature == *b"HDPT" {
            return choices.pop();
        }
        let key = self.view.selected_node.as_deref()?;
        let (_, name) = key.split_once('/')?;
        choices.into_iter().find(|choice| choice.field == name)
    }

    fn choice_toggles(
        &self,
        mut root: gpui::Div,
        found: sesp_service::Choices,
        current: &[u8],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut raw = [0u8; 4];
        let Some(stored) = current.get(found.offset..found.offset + found.width) else {
            return root;
        };
        raw[..found.width].copy_from_slice(stored);
        let raw = u32::from_le_bytes(raw);
        let field = found.field;
        // The panel scrolls sideways, where a wrapping row is squeezed to one button a
        // line. So the rows are cut here, short enough to stay in view.
        let mut row = choice_row();
        for (index, (value, name)) in found.names.iter().copied().enumerate() {
            if index > 0 && index % CHOICES_PER_ROW == 0 {
                root = root.child(std::mem::replace(&mut row, choice_row()));
            }
            let label = crate::language::reason(name);
            row = row.child(if found.flags {
                self.toggle_button(
                    ("flag-choice", value as usize),
                    raw & value != 0,
                    &label,
                    field,
                    (raw ^ value).to_string(),
                    cx,
                )
            } else {
                btn(("value-choice", value as usize))
                    .child(format!("{} {label}", if raw == value { "●" } else { "○" }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if raw != value {
                            this.apply_now(cx, |this, cx| {
                                this.preview_numeric_value(field, value.to_string(), window, cx)
                            });
                        }
                        cx.notify();
                    }))
            });
        }
        root.child(row)
    }

    fn body_toggles(
        &self,
        mut root: gpui::Div,
        current: &[u8],
        type_at: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mask = u32::from_le_bytes(current[..4].try_into().expect("validated body size"));
        let armor_type = current
            .get(type_at..type_at + 4)
            .map(|raw| u32::from_le_bytes(raw.try_into().expect("four bytes")));
        let mut choices = labelled(tr!("Armor type"));
        for (value, name) in [
            (0u32, tr!("Light Armor")),
            (1, tr!("Heavy Armor")),
            (2, tr!("Clothing")),
        ] {
            choices = choices.child(
                btn(("armor-type", value as usize))
                    .child(format!(
                        "{} {name}",
                        if armor_type == Some(value) {
                            "●"
                        } else {
                            "○"
                        }
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if armor_type != Some(value) {
                            this.apply_now(cx, |this, cx| {
                                this.preview_numeric_value(
                                    "Armor type",
                                    value.to_string(),
                                    window,
                                    cx,
                                )
                            });
                        }
                        cx.notify();
                    })),
            );
        }
        if armor_type.is_some() {
            root = root.child(choices);
        }
        root = root.child(tr!("Body slots"));
        for start in (0..32).step_by(8) {
            let mut slots = bar();
            for (bit, name) in BODY_SLOTS.iter().enumerate().skip(start).take(8) {
                let flag = 1u32 << bit;
                slots = slots.child(self.toggle_button(
                    ("body-slot", bit),
                    mask & flag != 0,
                    &format!("{} {name}", bit + 30),
                    "Body slots",
                    (mask ^ flag).to_string(),
                    cx,
                ));
            }
            root = root.child(slots);
        }
        root
    }

    /// One line per entry, with a small form for the entry being changed.
    fn alternate_editor(
        &self,
        mut root: gpui::Div,
        current: &[u8],
        creating: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let Ok(entries) = sesp_service::alternate_textures(current) else {
            return root;
        };
        for (entry_index, entry) in entries.iter().enumerate() {
            let name = String::from_utf8_lossy(entry.name).into_owned();
            let editing = self.view.alternate_edit_entry == Some(entry_index);
            root = root.child(
                bar()
                    .child(div().min_w(px(420.)).child(format!(
                        "{}.  {}  →  {}  ·  index {}",
                        entry_index + 1,
                        if name.is_empty() {
                            tr!("(no 3D name)")
                        } else {
                            &name
                        },
                        self.linked_label(entry.texture),
                        entry.index
                    )))
                    // Stored lists have rows for these values. A new list has none yet.
                    .children(creating.then(|| {
                        btn(("choose-alternate-texture", entry_index))
                            .child(tr!("Change texture"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.loading {
                                    this.alternate_picker_entry = Some(entry_index);
                                }
                                cx.notify();
                            }))
                    }))
                    .children(creating.then(|| {
                        btn(("edit-alternate-entry", entry_index))
                            .child(tr!("Name and index"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_alternate_entry(entry_index, window, cx);
                                cx.notify();
                            }))
                    }))
                    .child(
                        btn(("remove-alternate-entry", entry_index))
                            .child(tr!("Remove"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.apply_alternate(
                                    creating,
                                    entry_index,
                                    AlternateField::Remove,
                                    String::new(),
                                    cx,
                                );
                                cx.notify();
                            })),
                    ),
            );
            if editing {
                for (slot, field, label) in [
                    (0, AlternateField::Name, tr!("3D name")),
                    (1, AlternateField::Index, tr!("3D index")),
                ] {
                    let Some(input) = self.view.value_inputs.get(slot) else {
                        continue;
                    };
                    root = root.child(
                        labelled(label)
                            .child(
                                div()
                                    .debug_selector(|| on_screen(format!("alternate-value-{slot}")))
                                    .w(px(320.))
                                    .child(Input::new(input)),
                            )
                            .child(btn(("apply-alternate", slot)).child(tr!("Apply")).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let Some(input) = this.view.value_inputs.get(slot) else {
                                        return;
                                    };
                                    let value = input.read(cx).value().to_string();
                                    this.apply_alternate(creating, entry_index, field, value, cx);
                                    cx.notify();
                                }),
                            )),
                    );
                }
            }
        }
        let next = entries.len();
        root = root.child(
            bar().child(
                btn("choose-new-alternate-texture")
                    .child(tr!("+ Add entry"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.loading {
                            this.alternate_picker_entry = Some(next);
                        }
                        cx.notify();
                    })),
            ),
        );
        let Some(entry) = self.alternate_picker_entry.filter(|entry| *entry <= next) else {
            return root;
        };
        let adding = entry == next;
        let label = if adding {
            tr!("Find a texture set for the new entry").to_owned()
        } else {
            tr!("Find a texture set for entry {a}", a = entry + 1)
        };
        let pick: Pick = Rc::new(move |this, raw, cx| {
            let field = if adding {
                AlternateField::Add
            } else {
                AlternateField::Texture
            };
            this.apply_alternate(creating, entry, field, format!("{raw:08X}"), cx);
            this.alternate_picker_entry = None;
        });
        root.child(note(label)).child(self.record_picker(
            "alternate-texture-suggestion",
            Vec::new(),
            pick,
            cx,
        ))
    }

    /// Open the name and index boxes of one entry, filled with its values.
    pub(crate) fn edit_alternate_entry(
        &mut self,
        entry: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        let Some(values) = self.shown_bytes_of_alternates().and_then(|bytes| {
            let entries = sesp_service::alternate_textures(&bytes).ok()?;
            let found = entries.get(entry)?;
            Some([
                String::from_utf8_lossy(found.name).into_owned(),
                found.index.to_string(),
            ])
        }) else {
            return;
        };
        self.view.alternate_edit_entry = Some(entry);
        for (slot, value) in values.into_iter().enumerate() {
            if let Some(input) = self.view.value_inputs.get(slot) {
                input.update(cx, |input, cx| input.set_value(value, window, cx));
            }
        }
    }

    /// The alternate texture list the selected field edits, with session changes.
    pub(crate) fn shown_bytes_of_alternates(&self) -> Option<Vec<u8>> {
        match self.field_draft() {
            Some(SessionEdit::Alternate(edit)) => Some(edit.bytes),
            Some(SessionEdit::CreateAlternate(edit)) => Some(edit.bytes),
            _ => Some(
                self.details
                    .as_ref()?
                    .subrecord_bytes(self.selected_subrecord?)?
                    .to_vec(),
            ),
        }
    }

    /// What the reference means and the stored bytes, folded away by default.
    fn advanced_section(
        &self,
        mut root: gpui::Div,
        record: Option<[u8; 4]>,
        item: [u8; 4],
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let open = self.view.raw_open;
        root = root.child(
            bar().child(
                named("toggle-raw-bytes")
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .child(if open {
                        tr!("▾ Advanced")
                    } else {
                        tr!("▸ Advanced")
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.view.raw_open = !this.view.raw_open;
                        cx.notify();
                    })),
            ),
        );
        if !open {
            return root;
        }
        if let (Some(record), Some(context)) = (record, self.record_context.as_ref())
            && let Some(label) = reference_context_label(record, item, bytes, context)
        {
            root = root.child(note(label));
        }
        let page = byte_page(bytes.len(), self.byte_offset);
        let shown = &bytes[page.clone()];
        let length = bytes.len();
        root = root.child(tr!(
            "{a} — raw bytes: offsets {start}..{end} of {length} (end exclusive)",
            a = signature_label(item),
            start = page.start,
            end = page.end,
            length = length
        ));
        let mut controls = bar();
        if page.start > 0 {
            controls = controls.child(btn("previous-bytes").child(tr!("Previous bytes")).on_click(
                cx.listener(|this, _, _, cx| {
                    this.byte_offset = this.byte_offset.saturating_sub(BYTE_PAGE_SIZE);
                    cx.notify();
                }),
            ));
        }
        if page.end < length {
            controls = controls.child(btn("next-bytes").child(tr!("Next bytes")).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.byte_offset = byte_page(length, this.byte_offset).end;
                    cx.notify();
                }),
            ));
        }
        root = root.child(controls);
        if shown.is_empty() {
            root = root.child(tr!("(empty payload)"));
        }
        for (row, chunk) in shown.chunks(16).enumerate() {
            root = root.child(format_hex_row(page.start + row * 16, chunk));
        }
        root
    }
}
