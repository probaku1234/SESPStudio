//! The record inspector: a field tree with the selected field's editor below it.
use super::{
    field_tree::FieldNode,
    kit::*,
    labels::{field_name, record_name},
    widths::*,
};
use crate::language::tr;
use crate::*;

const FIELD_WIDTH: f32 = 320.;
const INDENT: f32 = 18.;

/// Dragging the divider above the editor. Nothing is drawn at the pointer.
struct EditorDrag;
impl Render for EditorDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

impl ProofOfConcept {
    /// Signature of the selected field, if a field is selected.
    pub(crate) fn selected_signature(&self) -> Option<[u8; 4]> {
        if let Some(field) = self.selected_added_field() {
            return Some(field);
        }
        if let Some(kind) = self.selected_run() {
            return Some(kind.entry());
        }
        let index = self.selected_subrecord?;
        let stored = self.details.as_ref()?.subrecords.get(index)?.signature;
        // A list kept as one subrecord for each entry hangs off the one before it, also
        // when it has no entry.
        match self.selected_entry_list() {
            Some(list) if stored == list.after => Some(list.entry),
            _ => Some(stored),
        }
    }

    /// The field of the selected row for something the record lacks. That row stands on
    /// the subrecord before the field's place.
    pub(crate) fn selected_added_field(&self) -> Option<[u8; 4]> {
        self.selected_subrecord?;
        let key = self.view.selected_node.as_deref()?.strip_prefix("add:")?;
        sesp_service::draft::missing_fields(&self.active_draft_source()?, self.details.as_ref()?)
            .into_iter()
            .find(|field| signature_label(*field) == key)
    }

    /// The list whose row is selected, or one in it: a head part's extra parts or an
    /// NPC's head parts.
    pub(crate) fn selected_entry_list(&self) -> Option<sesp_service::draft::EntryList> {
        let list = sesp_service::draft::entry_list(self.active_draft_source()?.signature)?;
        let key = self.view.selected_node.as_deref()?;
        let key = key.strip_prefix("group:").unwrap_or(key);
        let inside = key.strip_prefix(list.title)?.starts_with('#');
        inside.then_some(list)
    }

    /// Whether the selected NPC field is one that the exported face is made from.
    fn face_data_selected(&self) -> bool {
        self.active_draft_source()
            .is_some_and(|source| source.signature == *b"NPC_")
            && matches!(
                self.selected_signature(),
                Some(signature)
                    if [b"PNAM", b"HCLF", b"FTST", b"QNAM", b"RNAM", b"NAM7"]
                        .contains(&&signature)
            )
    }

    /// Select a field and put its current value into the edit boxes.
    pub(crate) fn select_field(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        if self.selected_subrecord != Some(row) {
            self.view.row_edit = None;
            self.view.selected_node = None;
        }
        self.selected_subrecord = Some(row);
        self.byte_offset = 0;
        let mut value = String::new();
        let mut text = String::new();
        if let (Some(source), Some(details)) = (self.active_draft_source(), self.details.as_ref()) {
            if details.subrecords.get(row).map(|item| item.signature) == Some(*b"EDID") {
                value = self.draft_workspace.get(&source).map_or_else(
                    || {
                        sesp_service::draft::editor_id_snapshot(source.clone(), details)
                            .map(|snapshot| snapshot.value)
                            .unwrap_or_default()
                    },
                    |edit| edit.value.clone(),
                );
            }
            if let Ok(snapshot) = sesp_service::draft::text_snapshot(source, row, details) {
                text = self
                    .draft_workspace
                    .get_text(&snapshot)
                    .and_then(|edit| sesp_service::draft::text_change_values(edit).ok())
                    .map_or_else(
                        || sesp_service::draft::text_snapshot_value(&snapshot).unwrap_or_default(),
                        |(_, after)| after,
                    );
            }
        }
        let numbers = self.field_numbers(row);
        if let Some(reference) = numbers.1 {
            value = reference;
        }
        self.view.edit_error = None;
        // Look for the file again: it may have been added since the last check.
        self.view.asset_status = None;
        self.view.alternate_edit_entry = None;
        self.view.input_revision = self.draft_workspace.revision();
        self.set_inputs(value, text, window, cx);
        for (slot, number) in numbers.0.into_iter().enumerate() {
            if let Some(input) = self.view.value_inputs.get(slot) {
                input.update(cx, |input, cx| input.set_value(number, window, cx));
            }
        }
    }

    /// Session values for the number boxes, and for a reference its FormID.
    pub(crate) fn field_numbers(&self, row: usize) -> (Vec<String>, Option<String>) {
        let none = (Vec::new(), None);
        let (Some(source), Some(details)) = (self.active_draft_source(), self.details.as_ref())
        else {
            return none;
        };
        let Ok(snapshot) = sesp_service::draft::numeric_snapshot(source.clone(), row, details)
        else {
            return none;
        };
        let item = snapshot.subrecord;
        let current = self
            .draft_workspace
            .get_numeric(&snapshot)
            .map_or(snapshot.bytes.as_slice(), |edit| edit.bytes.as_slice());
        let Ok(fields) =
            sesp_service::editable_numeric_fields(source.signature, item, &snapshot.bytes)
        else {
            return none;
        };
        let show = |field: &str| {
            sesp_service::draft::numeric_display(&snapshot, current, field).unwrap_or_default()
        };
        if !sesp_service::draft::reference_targets(source.signature, item).is_empty() {
            return (Vec::new(), fields.first().map(|field| show(field)));
        }
        let boxed = super::editor::boxed_fields(source.signature, item, fields);
        (boxed.into_iter().map(show).collect(), None)
    }

    /// Refill the boxes after Apply, Undo or a discard changed the session.
    pub(crate) fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.view.input_revision == self.draft_workspace.revision() {
            return;
        }
        let Some(row) = self.selected_subrecord else {
            return;
        };
        if self.view.row_edit.take().is_some() {
            self.focus_fields(window);
        }
        let (offset, entry) = (self.byte_offset, self.view.alternate_edit_entry);
        self.select_field(row, window, cx);
        self.byte_offset = offset;
        if let Some(entry) = entry {
            self.edit_alternate_entry(entry, window, cx);
        }
    }

    /// Put a suggested path into the text box.
    pub(crate) fn set_text_value(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.text_draft_input.clone() {
            self.text_draft_value.clone_from(&text);
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    pub(crate) fn set_inputs(
        &mut self,
        value: String,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.draft_input.clone() {
            self.draft_text.clone_from(&value);
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        if let Some(input) = self.view.long_text_input.clone() {
            let text = text.clone();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        self.set_text_value(text, window, cx);
    }

    fn inspector_head(&self, type_index: usize, cx: &mut Context<Self>) -> gpui::Div {
        let kind = self
            .inspected
            .as_ref()
            .and_then(|index| index.types.get(type_index));
        let signature = kind.map_or(*b"????", |kind| kind.signature);
        if signature == *b"TES4" {
            return self.plugin_head(cx);
        }
        let id = self
            .current_location
            .as_ref()
            .map_or(0, |location| location.raw_form_id);
        let editor_id = self
            .details
            .as_ref()
            .and_then(|details| details.editor_id.as_deref())
            .map(|id| String::from_utf8_lossy(&id[..id.len().min(128)]).into_owned());
        // Nothing in the field list can show these.
        let removed = self.unsaved_fields().map(|fields| &fields.removed);
        let gone = removed
            .filter(|removed| !removed.is_empty())
            .map(|removed| {
                let mut names: Vec<_> = removed
                    .iter()
                    .map(|it| field_name(signature, *it))
                    .collect();
                names.dedup();
                tr!(
                    "Removed, but still in the saved file: {a}",
                    a = names.join(", ")
                )
            });
        let mut actions = bar().child(btn("record-actions").child(tr!("Actions ▾")).on_click(
            cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                this.open_record_actions(event.position(), window);
                cx.notify();
            }),
        ));
        if self.reference_history.is_some() {
            actions = actions.child(
                btn("overview-back-reference")
                    .child(tr!("← Back to source record"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.return_to_reference_source();
                        cx.notify();
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                bar()
                    .child(title(
                        editor_id.unwrap_or_else(|| tr!("(no EditorID)").to_owned()),
                    ))
                    .children(self.open_record_is_unsaved().then(|| {
                        note(tr!("not saved"))
                            .text_color(rgb(WARN))
                            .debug_selector(|| on_screen("record-not-saved".into()))
                    })),
            )
            .child(note(format!(
                "{} / {} ({}) / {id:08X}",
                self.inspected_name
                    .as_deref()
                    .unwrap_or(tr!("Unknown plugin")),
                record_name(signature),
                signature_label(signature),
            )))
            .children(gone.map(|gone| note(gone).text_color(rgb(WARN))))
            .child(actions)
    }

    /// The open record has changes that its file does not have, or is not in a file.
    fn open_record_is_unsaved(&self) -> bool {
        let Some(source) = self.active_draft_source() else {
            return false;
        };
        let name = source.plugin.name;
        self.unsaved_state(&name) == Some(sesp_service::SessionState::New)
            || self.changed_records().contains(&(
                name.to_lowercase(),
                source.signature,
                source.location.offset,
            ))
    }

    pub(crate) fn inspector_pane(
        &self,
        type_index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let signature = self
            .inspected
            .as_ref()
            .and_then(|index| index.types.get(type_index))
            .map_or(*b"????", |kind| kind.signature);
        let pane = div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.inspector_head(type_index, cx));
        let nodes = self.field_nodes(signature);
        let face = !self.game_file_is_open() && self.face_data_selected();
        let warning = self
            .game_file_is_open()
            .then(|| note(tr!("Read-only: this plugin belongs to the game.")));
        let parents: Vec<String> = nodes
            .iter()
            .filter(|node| node.parent && node.depth == 0)
            .map(|node| node.key.clone())
            .collect();
        let buttons = vec![
            btn("expand-fields")
                .text_size(px(12.))
                .child(tr!("Expand all"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.view.folded_fields.clear();
                    cx.notify();
                })),
            btn("collapse-fields")
                .text_size(px(12.))
                .child(tr!("Collapse all"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.view.folded_fields.extend(parents.iter().cloned());
                    cx.notify();
                })),
        ];
        let nodes = self.shown_nodes(nodes);
        let nothing_matches = nodes.is_empty() && self.view.field_filter.is_active();
        let scroll = &self.view.lists.fields;
        let shown = list_width(scroll);
        let content = self.fields_width(&nodes, window).max(shown);
        let row = div()
            .flex()
            .px_4()
            .py_1()
            .text_size(px(12.))
            .text_color(rgb(HEAD_INK))
            .bg(rgb(HEAD))
            .child(cell(FIELD_WIDTH).child(tr!("Field")))
            .child(tr!("Value"))
            // Once there are changes the user knows how to edit, and needs this instead.
            .child(if !self.draft_workspace.is_empty() {
                div().pl_3().child(
                    named("overview-toggle-values")
                        .text_color(rgb(PRIMARY))
                        .cursor_pointer()
                        .child(if self.show_session_values {
                            tr!("Showing session values · show original")
                        } else {
                            tr!("Showing original values · show session")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_session_values = !this.show_session_values;
                            this.byte_offset = 0;
                            cx.notify();
                        })),
                )
            } else if self.game_file_is_open() {
                div()
            } else {
                div().pl_3().child(
                    match self
                        .view
                        .shortcuts
                        .label(super::shortcuts::Command::EditValue)
                    {
                        Some(key) => {
                            tr!(
                                "Double-click a value to edit it, or press {key}.",
                                key = key
                            )
                        }
                        None => tr!("Double-click a value to edit it.").to_owned(),
                    },
                )
            });
        let table_head = headings(scroll, content, row).bg(rgb(HEAD));
        let list = uniform_list(
            "overview-fields",
            nodes.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                range
                    .filter_map(|position| Some((position, nodes.get(position)?)))
                    .map(|(position, node)| {
                        this.field_entry(type_index, position, node, content, window, cx)
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.view.lists.fields.clone())
        .with_horizontal_sizing_behavior(gpui::ListHorizontalSizingBehavior::Unconstrained)
        .size_full();
        let mut fields = div().flex_1().min_h_0().flex().flex_col();
        if let Some(focus) = &self.view.fields_focus {
            fields = fields.track_focus(focus).on_key_down(cx.listener(
                |this, event: &gpui::KeyDownEvent, window, cx| {
                    let edit = super::shortcuts::Command::EditValue;
                    if this.view.row_edit.is_none()
                        && this.view.shortcuts.matches(edit, &event.keystroke)
                    {
                        this.edit_selected_row(window, cx);
                        cx.notify();
                    }
                },
            ));
        }
        let mut split = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_drag_move(
                cx.listener(|this, drag: &gpui::DragMoveEvent<EditorDrag>, _, cx| {
                    let height = f32::from(drag.bounds.size.height).max(1.);
                    let below = f32::from(drag.bounds.bottom() - drag.event.position.y);
                    this.resize_editor(below / height);
                    cx.notify();
                }),
            )
            .child(
                fields
                    .child(self.field_filter_bar(warning, buttons, cx))
                    .children(self.field_filter_options(cx))
                    .child(table_head)
                    .children(nothing_matches.then(|| {
                        named("field-filter-empty")
                            .flex_none()
                            .px_4()
                            .py_2()
                            .child(note(tr!("No field matches the filter.")))
                    }))
                    .child(scrolled_both("field-bars", list, scroll, content)),
            );
        if let Some(subrecord) = self.selected_signature() {
            let strip = !self.needs_panel();
            let close = btn("back-overview-fields")
                .child(tr!("Close"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.loading {
                        this.selected_subrecord = None;
                        this.view.row_edit = None;
                        this.byte_offset = 0;
                    }
                    cx.notify();
                }));
            let head = pane_head()
                .child(div().font_weight(gpui::FontWeight::BOLD).child(format!(
                    "{}  {}",
                    field_name(signature, subrecord),
                    signature_label(subrecord)
                )))
                // It takes the space beside the buttons, on two lines if it has to.
                .children(face.then(|| {
                    div()
                        .debug_selector(|| on_screen("facegen-note".to_owned()))
                        .flex_1()
                        .min_w_0()
                        .px_3()
                        .child(note(tr!(
                            "After saving, export FaceGen again in the Creation Kit, or the face can look dark or unchanged."
                        )))
                }))
                .child(
                    bar()
                        .children(strip.then(|| self.reset_button(cx)).flatten())
                        .child(close),
                );
            let handle = divider("editor-divider")
                .h(px(5.))
                .w_full()
                .cursor_row_resize()
                .on_drag(EditorDrag, |_, _, _, cx| cx.new(|_| EditorDrag));
            let panel = div()
                .capture_any_mouse_down(cx.listener(Self::panel_pressed))
                .flex_none()
                .min_h_0()
                .flex()
                .flex_col()
                .child(head);
            let editor = self.editor_pane(type_index, cx);
            let panel = match self.editor_height() {
                Some(share) => panel.h(gpui::relative(share)).child(scrolled(
                    div()
                        .id("editor-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.view.editor_scroll)
                        .child(editor),
                    &self.view.editor_scroll,
                )),
                None => panel
                    .max_h(gpui::relative(0.4))
                    .overflow_hidden()
                    .child(editor),
            };
            split = split.child(handle).child(panel);
        }
        pane.child(split)
    }

    /// Values typed in their row need only a short strip of details.
    fn shows_strip(&self) -> bool {
        !self.needs_panel() && !self.view.raw_open
    }

    /// The panel's share of the height, or `None` for a strip that fits its text.
    pub(crate) fn editor_height(&self) -> Option<f32> {
        if self.shows_strip() {
            self.view.strip_share
        } else {
            Some(self.view.editor_share.unwrap_or(0.5))
        }
    }

    /// Dragging the divider sizes the strip and the full panel separately, so
    /// that a tall panel does not make every strip tall.
    pub(crate) fn resize_editor(&mut self, share: f32) {
        let share = share.clamp(0.15, 0.85);
        if self.shows_strip() {
            self.view.strip_share = Some(share);
        } else {
            self.view.editor_share = Some(share);
        }
    }

    /// Selecting a row can open the panel under the mouse before a double click
    /// ends. The second press then still belongs to the row.
    pub(crate) fn panel_pressed(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from_row = std::mem::take(&mut self.view.row_clicked);
        if from_row && event.click_count == 2 {
            window.prevent_default();
            cx.stop_propagation();
            self.edit_selected_row(window, cx);
            cx.notify();
        }
    }

    /// Width that shows every value in full beside its symbol, tag and link.
    fn fields_width(&self, nodes: &[FieldNode], window: &Window) -> f32 {
        // Rows with a tag or link need room for it; the others do not.
        let (mut plain, mut marked) = (Longest::default(), Longest::default());
        let mut pinned = 0f32;
        for node in nodes {
            let tag = match node.tag {
                "" => 0.,
                "changed" => 75.,
                _ => 180.,
            };
            let linked = node.field.is_some() && node.reference.is_some_and(|raw| raw != 0);
            // The check symbol and the pencil.
            let symbols = if node.edit.is_some() { 56. } else { 0. };
            let own = tag + if linked { 70. } else { 0. };
            if own > 0. {
                marked.add(&node.value);
                pinned = pinned.max(own + symbols);
            } else {
                plain.add(&node.value);
            }
        }
        let widest = (plain.width(window) + 56.).max(marked.width(window) + pinned);
        32. + FIELD_WIDTH + widest + BAR
    }

    /// One row of the field tree.
    #[allow(clippy::too_many_arguments)]
    fn field_entry(
        &self,
        type_index: usize,
        position: usize,
        node: &FieldNode,
        content: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let folded =
            !self.view.field_filter.is_active() && self.view.folded_fields.contains(&node.key);
        let mut name = cell(FIELD_WIDTH).h_full().flex().items_center();
        for _ in 0..node.depth {
            name = name.child(
                div()
                    .flex_none()
                    .w(px(INDENT))
                    .h_full()
                    .ml(px(6.))
                    .mr(px(-6.))
                    .border_l_1()
                    .border_color(rgb(LINE)),
            );
        }
        let key = node.key.clone();
        let toggle = move |this: &mut Self| {
            if !this.view.folded_fields.remove(&key) {
                this.view.folded_fields.insert(key.clone());
            }
        };
        let arrow = named(("field-arrow", position)).flex_none().w(px(INDENT));
        name = name.child(if node.parent {
            let toggle = toggle.clone();
            arrow
                .child(if folded { "▸" } else { "▾" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    toggle(this);
                    cx.notify();
                }))
        } else {
            arrow
        });
        name = name.child(div().flex().gap_2().child(node.label.clone()).children(
            node.signature.map(|signature| {
                div()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(signature_label(signature))
            }),
        ));
        let editing = self
            .view
            .row_edit
            .as_ref()
            .is_some_and(|edit| edit.is_for(node));
        let value = if editing {
            div().child(self.row_editor(window, cx))
        } else if node.parent && folded && !node.summary.is_empty() {
            div().text_color(rgb(MUTED)).child(node.summary.clone())
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().min_w_0().overflow_hidden().child(node.value.clone()))
                .children(self.path_mark(position, node))
                .children(node.edit.map(|target| {
                    let symbol = |id: gpui::Stateful<gpui::Div>| {
                        id.flex_none()
                            .px_1()
                            .text_color(rgb(MUTED))
                            .invisible()
                            .group_hover("field-row", |style| style.visible())
                    };
                    match (target.is_record(), node.field) {
                        (true, Some(row)) => {
                            let key = node.key.clone();
                            symbol(named(gpui::SharedString::from(format!(
                                "open-list {}",
                                node.label
                            ))))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(SELECTED)))
                            .child("▾")
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    if !this.loading {
                                        this.view.row_edit = None;
                                        this.select_field(row, window, cx);
                                        this.view.selected_node = Some(key.clone());
                                        this.edit_selected_row(window, cx);
                                    }
                                    cx.notify();
                                },
                            ))
                        }
                        _ => symbol(div().id(("edit-mark", position))).child("✎"),
                    }
                }))
        };
        let field = node.field;
        let selected = field.is_some() && self.selected_subrecord == field;
        // The clicked row stands out from the other rows of the same field.
        let secondary = self
            .view
            .selected_node
            .as_ref()
            .is_some_and(|key| *key != node.key);
        // The row the added field stands on belongs to another field.
        let borrowed = self.selected_added_field().is_some() || self.selected_run().is_some();
        let selected = selected && !(secondary && borrowed);
        let mut entry = div()
            .id(position)
            .debug_selector(|| on_screen(format!("field {}", node.label)))
            .group("field-row")
            .relative()
            .h(px(28.))
            .w(px(content))
            .min_w_full()
            .flex()
            .items_center()
            .px_4()
            .border_b_1()
            .border_color(rgb(ROW_LINE))
            .whitespace_nowrap()
            .overflow_hidden()
            .when(node.changed, |style| {
                style.font_weight(gpui::FontWeight::BOLD)
            })
            .when(field.is_some() || node.parent, |style| {
                style.cursor_pointer().hover(|style| style.bg(rgb(HINT)))
            })
            .when(selected, |style| {
                style.bg(rgb(if secondary { HINT } else { SELECTED }))
            })
            .child(name)
            .child(
                value
                    .flex_1()
                    .min_w_0()
                    .when(!editing, |value| value.overflow_hidden()),
            );
        // Tags and links stay at the right edge of the pane while the row scrolls.
        let scroll = &self.view.lists.fields;
        let hidden = (content - list_width(scroll) + scrolled_left(scroll)).max(0.);
        let base = match (selected, secondary) {
            (true, false) => SELECTED,
            (true, true) => HINT,
            _ => PANEL,
        };
        let mut pinned = div()
            .absolute()
            .top_0()
            .right(px(hidden))
            .h_full()
            .flex()
            .items_center()
            .pr(px(BAR))
            .bg(rgb(base))
            .group_hover("field-row", |style| style.bg(rgb(HINT)));
        let has_pinned =
            !node.tag.is_empty() || (field.is_some() && node.reference.is_some_and(|raw| raw != 0));
        if !node.tag.is_empty() {
            pinned = pinned.child(
                div()
                    .flex_none()
                    .px_2()
                    .text_size(px(12.))
                    .text_color(rgb(WARN))
                    .debug_selector(|| on_screen(format!("{} {}", node.tag, node.label)))
                    .child(crate::language::reason(node.tag)),
            );
        }
        if let (Some(raw), Some(row)) = (node.reference.filter(|raw| *raw != 0), field) {
            pinned = pinned.child(
                named(("overview-open-reference", position))
                    .flex_none()
                    .px_2()
                    .text_size(px(12.))
                    .text_color(rgb(PRIMARY))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(SELECTED)))
                    .child(tr!("Open ↗"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if !this.loading {
                            this.selected_subrecord = Some(row);
                            this.byte_offset = 0;
                            this.follow_listed_reference(type_index, Some(raw), cx);
                        }
                        cx.notify();
                    })),
            );
        }
        // They would cover the end of the box.
        if has_pinned && !editing {
            entry = entry.child(pinned);
        }
        let parent = node.parent;
        let key = node.key.clone();
        entry.on_click(
            cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                // The second click of a double click on a heading does nothing more. It is
                // not meant for the field that happens to be selected.
                let heading_again = field.is_none()
                    && parent
                    && this.view.group_clicked.as_deref() == Some(key.as_str());
                this.view.group_clicked = (field.is_none() && parent).then(|| key.clone());
                if heading_again && event.click_count() > 1 {
                    // Folded or opened by the first click.
                } else if event.click_count() > 1 && this.selected_subrecord.is_some() {
                    // The first click may have moved rows, so edit the row it was on.
                    this.edit_selected_row(window, cx);
                } else if let Some(row) = field {
                    this.select_field(row, window, cx);
                    if !this.loading {
                        this.view.selected_node = Some(key.clone());
                        this.view.row_clicked = true;
                    }
                    // The editor takes part of the list's space; keep this row in view.
                    this.view
                        .lists
                        .fields
                        .scroll_to_item(position, gpui::ScrollStrategy::Center);
                } else if parent {
                    toggle(this);
                }
                cx.notify();
            }),
        )
    }
}
