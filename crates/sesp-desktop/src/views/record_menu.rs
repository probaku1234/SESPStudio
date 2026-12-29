//! Selecting several records in the explorer, and the menu for the selection.
use super::save::counted_changes;
use super::{kit::*, tree::TreeRow};
use crate::language::tr;
use crate::*;
use gpui::{ClipboardItem, MouseButton, Pixels, Point};

/// Record types that can be copied and edited.
pub(crate) const EDITABLE_TYPES: [[u8; 4]; 3] = [*b"ARMO", *b"ARMA", *b"TXST"];

/// Type index and row of a record in the open plugin.
pub(crate) type RecordAt = (usize, usize);

/// Something the menu does with one record after opening it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecordAction {
    Matches,
    Referrers,
}

#[derive(Default)]
pub(crate) struct RecordPicks {
    pub(crate) picked: HashSet<RecordAt>,
    /// Where a Shift range starts.
    pub(crate) anchor: Option<RecordAt>,
    /// The open record that the selection already follows.
    pub(crate) seen: Option<sesp_service::RecordLocation>,
    pub(crate) menu: Option<Point<Pixels>>,
    pub(crate) waiting: Option<(RecordAt, RecordAction)>,
    pub(crate) focus: Option<gpui::FocusHandle>,
}

impl ProofOfConcept {
    fn location_at(&self, (kind, row): RecordAt) -> Option<&sesp_service::RecordLocation> {
        self.inspected.as_ref()?.types.get(kind)?.records.get(row)
    }

    /// The open record's place in the explorer.
    fn open_record(&self) -> Option<RecordAt> {
        self.details.as_ref()?;
        let location = self.current_location.as_ref()?;
        let index = self.inspected.as_ref()?;
        index.types.iter().enumerate().find_map(|(kind, item)| {
            let row = item.records.iter().position(|other| other == location)?;
            Some((kind, row))
        })
    }

    /// Selected records in the order shown. Rows hidden by a filter or a folded
    /// group are left out, so nothing happens to records that cannot be seen.
    pub(crate) fn picked_records(&self) -> Vec<RecordAt> {
        if self.view.picks.picked.is_empty() {
            return Vec::new();
        }
        self.tree_rows()
            .into_iter()
            .filter_map(|row| match row {
                TreeRow::Record(kind, row) => Some((kind, row)),
                _ => None,
            })
            .filter(|at| self.view.picks.picked.contains(at))
            .collect()
    }

    /// Select the open record when it was opened from somewhere else.
    pub(crate) fn sync_picks(&mut self) {
        let open = self
            .current_location
            .clone()
            .filter(|_| self.details.is_some());
        if self.view.picks.seen == open {
            return;
        }
        self.view.picks.seen = open;
        if let Some(at) = self.open_record()
            && !self.view.picks.picked.contains(&at)
        {
            self.pick_only(at);
        }
    }

    fn pick_only(&mut self, at: RecordAt) {
        self.view.picks.picked = HashSet::from([at]);
        self.view.picks.anchor = Some(at);
    }

    /// A click on a record: alone it opens the record, with Ctrl it adds or removes
    /// it, and with Shift it selects everything from the last clicked record.
    pub(crate) fn click_record(
        &mut self,
        at: RecordAt,
        toggle: bool,
        range: bool,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            return;
        }
        self.view.tree_kept = true;
        if range && let Some(anchor) = self.view.picks.anchor {
            let rows = self.tree_rows();
            let place = |wanted: RecordAt| {
                rows.iter()
                    .position(|row| *row == TreeRow::Record(wanted.0, wanted.1))
            };
            if let (Some(from), Some(to)) = (place(anchor), place(at)) {
                let records =
                    rows[from.min(to)..=from.max(to)]
                        .iter()
                        .filter_map(|row| match row {
                            TreeRow::Record(kind, row) => Some((*kind, *row)),
                            _ => None,
                        });
                if !toggle {
                    self.view.picks.picked.clear();
                }
                self.view.picks.picked.extend(records);
                return;
            }
        }
        if toggle {
            if !self.view.picks.picked.remove(&at) {
                self.view.picks.picked.insert(at);
            }
            self.view.picks.anchor = Some(at);
            return;
        }
        self.pick_only(at);
        self.inspect_record(at.0, at.1, cx);
    }

    /// Right-click: keep a selection that contains the record, else select only it.
    pub(crate) fn open_record_menu(
        &mut self,
        at: RecordAt,
        position: Point<Pixels>,
        window: &mut Window,
    ) {
        if self.loading {
            return;
        }
        if !self.view.picks.picked.contains(&at) {
            self.pick_only(at);
        }
        self.view.plugin_menu = None;
        self.view.picks.menu = Some(position);
        if let Some(focus) = &self.view.picks.focus {
            focus.focus(window);
        }
    }

    /// The same menu for the open record, from the button above its fields.
    pub(crate) fn open_record_actions(&mut self, position: Point<Pixels>, window: &mut Window) {
        if let Some(at) = self.open_record() {
            if !self.loading {
                self.pick_only(at);
            }
            self.open_record_menu(at, position, window);
        }
    }

    /// Do something with one record, opening it first if needed.
    pub(crate) fn start_record_action(
        &mut self,
        at: RecordAt,
        action: RecordAction,
        cx: &mut Context<Self>,
    ) {
        self.view.picks.menu = None;
        if self.loading {
            return;
        }
        self.view.picks.waiting = Some((at, action));
        if self.open_record() != Some(at) {
            self.inspect_record(at.0, at.1, cx);
        }
    }

    /// Continue a menu action once its record is open.
    pub(crate) fn sync_record_action(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some((at, action)) = self.view.picks.waiting.take() else {
            return;
        };
        // Reading the record failed or was cancelled; the status bar says why.
        if self.open_record() != Some(at) {
            return;
        }
        match action {
            RecordAction::Matches => self.find_record_overrides(at.0, cx),
            RecordAction::Referrers => self.open_tab(BrowserView::Referrers, cx),
        }
    }

    /// Unsaved changes of these records.
    fn edits_of(&self, records: &[RecordAt]) -> Vec<sesp_service::draft::SessionEdit> {
        let Some(name) = &self.inspected_name else {
            return Vec::new();
        };
        let locations: Vec<_> = records
            .iter()
            .filter_map(|at| self.location_at(*at))
            .collect();
        self.draft_workspace
            .all_edits()
            .into_iter()
            .filter(|edit| {
                let source = edit.source();
                source.plugin.name.eq_ignore_ascii_case(name)
                    && locations.contains(&&source.location)
            })
            .cloned()
            .collect()
    }

    /// Drop every unsaved change of these records. Undo can restore them.
    pub(crate) fn discard_records(&mut self, records: &[RecordAt], cx: &mut Context<Self>) {
        self.view.picks.menu = None;
        let edits = self.edits_of(records);
        if self.loading || edits.is_empty() {
            return;
        }
        for edit in &edits {
            self.discard_edit(edit, cx);
        }
        self.inspection = Some(tr!(
            "Discarded {a}; Undo can restore them.",
            a = counted_changes(edits.len())
        ));
    }

    /// One line per record: its EditorID, or its FormID when it has none or it is asked for.
    pub(crate) fn record_ids(&self, records: &[RecordAt], form_ids: bool) -> String {
        records
            .iter()
            .filter_map(|at| {
                let form_id = format!("{:08X}", self.location_at(*at)?.raw_form_id);
                let editor_id = self.record_label(at.0, at.1).filter(|id| !id.is_empty());
                Some(match editor_id {
                    Some(id) if !form_ids => id,
                    _ => form_id,
                })
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(crate) fn picks_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let position = self.view.picks.menu?;
        let records = self.picked_records();
        let first = *records.first()?;
        let many = records.len() > 1;
        let line = || div().my_1().h(px(1.)).bg(rgb(LINE));
        let item = |id: &'static str, label: String| menu_item(id, label);
        let mut menu = menu_box().on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.view.picks.menu = None;
            cx.notify();
        }));
        if let Some(focus) = &self.view.picks.focus {
            menu = menu.track_focus(focus).on_key_down(cx.listener(
                |this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.view.picks.menu = None;
                        this.focus_fields(window);
                        cx.notify();
                    }
                },
            ));
        }
        let action = |menu: gpui::Div, id, label: &str, action, cx: &mut Context<Self>| {
            menu.child(
                item(id, label.to_owned()).on_click(cx.listener(move |this, _, _, cx| {
                    this.start_record_action(first, action, cx);
                    cx.notify();
                })),
            )
        };
        if many {
            menu = menu.child(
                div()
                    .px_3()
                    .py_1()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(tr!("{records} records selected", records = records.len())),
            );
        }
        if self.can_copy(&records) {
            let copied = records.clone();
            let overridden = records.clone();
            menu = menu
                .child(
                    item("menu-copy", tr!("Copy as new record into").into()).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.open_copy(&copied, window, cx);
                            cx.notify();
                        },
                    )),
                )
                .child(
                    item("menu-override", tr!("Copy as override into").into()).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.open_override(&overridden, window, cx);
                            cx.notify();
                        }),
                    ),
                )
                .child(line());
        } else if many {
            menu = menu
                .child(
                    note(tr!(
                        "Only up to 128 armor, armor addon and texture set records can be copied."
                    ))
                    .max_w(px(260.))
                    .px_3()
                    .pb_1(),
                )
                .child(line());
        }
        if !many {
            menu = action(
                menu,
                "menu-matches",
                tr!("Find matching records"),
                RecordAction::Matches,
                cx,
            );
            menu = action(
                menu,
                "menu-referrers",
                tr!("Referenced by"),
                RecordAction::Referrers,
                cx,
            )
            .child(line());
        }
        let plural = if many { "s" } else { "" };
        for (id, label, form_ids) in [
            (
                "menu-editor-id",
                tr!("Copy EditorID{plural}", plural = plural),
                false,
            ),
            (
                "menu-form-id",
                tr!("Copy FormID{plural}", plural = plural),
                true,
            ),
        ] {
            let text = self.record_ids(&records, form_ids);
            menu = menu.child(item(id, label).on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                this.view.picks.menu = None;
                cx.notify();
            })));
        }
        let edits = self.edits_of(&records).len();
        if edits > 0 {
            let label = tr!("Discard {a}", a = counted_changes(edits));
            menu = menu
                .child(line())
                .child(
                    item("menu-discard", label).on_click(cx.listener(move |this, _, _, cx| {
                        this.discard_records(&records, cx);
                        cx.notify();
                    })),
                );
        }
        Some(menu_at(position, menu))
    }
}

/// Listeners shared by every record row of the explorer.
pub(crate) fn record_clicks(
    entry: gpui::Stateful<gpui::Div>,
    // The plugin, when it is not the one being worked on.
    other: Option<String>,
    at: RecordAt,
    cx: &mut Context<ProofOfConcept>,
) -> gpui::Stateful<gpui::Div> {
    let menu = other.clone();
    entry
        .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
            let keys = event.modifiers();
            let (toggle, range) = (keys.secondary(), keys.shift);
            match &other {
                Some(name) => this.click_other_record(name, at, !toggle && !range, cx),
                None => this.click_record(at, toggle, range, cx),
            }
            cx.notify();
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                match &menu {
                    Some(name) => this.open_other_record_menu(name, at, event.position, window, cx),
                    None => this.open_record_menu(at, event.position, window),
                }
                cx.stop_propagation();
                cx.notify();
            }),
        )
}
