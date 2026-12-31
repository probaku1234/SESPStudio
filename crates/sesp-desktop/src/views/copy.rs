//! The window that copies selected records, as new ones or as overrides. The rules live in `sesp-service`.
use super::{kit::*, labels::field_name, record_menu::RecordAt};
use crate::language::tr;
use crate::*;
use sesp_service::{
    draft::DraftSource,
    draft_export::{
        CopyItem, CopySummary, CopyTarget, LinkedRecords, MAX_COPIED_RECORDS, editor_id_problem,
        find_linked_records, plugin_editor_ids, prepare_records_copy, prepare_records_override,
    },
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyPlace {
    Same,
    Existing,
    New,
}

struct CopyRow {
    source: DraftSource,
    old: String,
    input: Entity<InputState>,
    /// Rows that link to this one. Empty for a selected record.
    from: Vec<usize>,
    /// Whether the user wants a linked record copied.
    wanted: bool,
    _change: Subscription,
}

/// The records found by "Also copy linked records".
enum Links {
    Off,
    /// Set to stop the search when the window closes or the box is cleared.
    Finding(Arc<AtomicBool>),
    /// Found once; the box then only shows or hides their rows.
    Found {
        shown: bool,
        skipped: Vec<String>,
    },
}

pub(crate) struct CopyDialog {
    plugin: sesp_service::Plugin,
    /// Copy the records as overrides, which keep their FormIDs and EditorIDs.
    overrides: bool,
    /// Keeps Escape working when no input is focused or shown.
    focus: gpui::FocusHandle,
    /// The selected records, then the linked ones.
    rows: Vec<CopyRow>,
    links: Links,
    pub(crate) place: CopyPlace,
    /// The chosen plugin for `CopyPlace::Existing`.
    pub(crate) existing: Option<String>,
    pub(crate) light: bool,
    pub(crate) file_name: Entity<InputState>,
    pub(crate) before: Entity<InputState>,
    pub(crate) after: Entity<InputState>,
    /// The affixes that the names were last filled with.
    affixes: (String, String),
    /// Lowercase EditorIDs by plugin, `None` while they are being read.
    used: HashMap<String, Option<HashSet<String>>>,
    /// The prepared copy shown for review.
    pub(crate) summary: Option<CopySummary>,
    pub(crate) error: Option<String>,
    scroll: gpui::ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl CopyDialog {
    /// Which rows are copied: the selected records, and linked ones that are wanted and
    /// that another copied record still points to.
    fn copied(&self) -> Vec<bool> {
        let shown = matches!(self.links, Links::Found { shown: true, .. });
        let mut copied: Vec<_> = self.rows.iter().map(|row| row.from.is_empty()).collect();
        loop {
            let more: Vec<_> = (0..self.rows.len())
                .filter(|at| {
                    let row = &self.rows[*at];
                    shown && !copied[*at] && row.wanted && row.from.iter().any(|from| copied[*from])
                })
                .collect();
            if more.is_empty() {
                return copied;
            }
            for at in more {
                copied[at] = true;
            }
        }
    }

    fn copied_rows(&self) -> Vec<&CopyRow> {
        let copied = self.copied();
        let rows = self.rows.iter().zip(copied);
        rows.filter_map(|(row, copied)| copied.then_some(row))
            .collect()
    }

    fn names(&self, cx: &gpui::App) -> Vec<String> {
        self.copied_rows()
            .iter()
            .map(|row| row.input.read(cx).value().to_string())
            .collect()
    }

    /// What is wrong with the new name of each copied row, as far as is known while typing.
    pub(crate) fn name_problems(&self, cx: &gpui::App) -> Vec<Option<String>> {
        if self.overrides {
            return Vec::new();
        }
        let names = self.names(cx);
        let mut count: HashMap<String, usize> = HashMap::new();
        for name in &names {
            *count.entry(name.to_lowercase()).or_default() += 1;
        }
        let mut plugins = vec![self.plugin.name.as_str()];
        if self.place == CopyPlace::Existing {
            plugins.extend(self.existing.as_deref());
        }
        names
            .iter()
            .map(|name| {
                let key = name.to_lowercase();
                if let Some(reason) = editor_id_problem(name) {
                    return Some(reason.to_owned());
                }
                if count[&key] > 1 {
                    return Some(tr!("used twice in this list").to_owned());
                }
                plugins.iter().find_map(|plugin| {
                    let used = self.used.get(&plugin.to_lowercase())?.as_ref()?;
                    used.contains(&key)
                        .then(|| tr!("already used in {plugin}", plugin = plugin))
                })
            })
            .collect()
    }
}

impl ProofOfConcept {
    /// Whether every record is of a type that can be copied.
    pub(crate) fn can_copy(&self, records: &[RecordAt]) -> bool {
        let Some(index) = &self.inspected else {
            return false;
        };
        !records.is_empty()
            && records.len() <= MAX_COPIED_RECORDS
            && records.iter().all(|(kind, _)| {
                index.types.get(*kind).is_some_and(|kind| {
                    super::record_menu::EDITABLE_TYPES.contains(&kind.signature)
                })
            })
    }

    /// Open the window that copies these records of the shown plugin as new ones.
    pub(crate) fn open_copy(
        &mut self,
        records: &[RecordAt],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_copy_window(records, false, window, cx);
    }

    /// Open the window that copies these records of the shown plugin as overrides.
    pub(crate) fn open_override(
        &mut self,
        records: &[RecordAt],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_copy_window(records, true, window, cx);
        if self.copy_destinations().is_empty() {
            self.choose_copy_place(CopyPlace::New, None, cx);
        }
    }

    fn open_copy_window(
        &mut self,
        records: &[RecordAt],
        overrides: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view.picks.menu = None;
        if self.loading || !self.can_copy(records) {
            return;
        }
        let (Some(index), Some(name)) = (self.inspected.clone(), self.inspected_name.clone())
        else {
            return;
        };
        let Some(plugin) = self
            .plugins
            .iter()
            .find(|plugin| plugin.name.eq_ignore_ascii_case(&name))
            .cloned()
        else {
            return;
        };
        let mut subscriptions = Vec::new();
        let mut input = |value: &str, hint: &'static str, cx: &mut Context<Self>| {
            let value = value.to_owned();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        let affixes = (String::new(), "_Copy".to_owned());
        let before = input("", tr!("e.g. My_"), cx);
        let after = input(&affixes.1, "e.g. _B", cx);
        let file_name = input("", "MyOutfit.esp", cx);
        let rows: Vec<_> = records
            .iter()
            .filter_map(|(kind, row)| {
                let item = index.types.get(*kind)?;
                let source = DraftSource {
                    plugin: plugin.clone(),
                    signature: item.signature,
                    location: item.records.get(*row)?.clone(),
                };
                let edited = self.draft_workspace.get(&source);
                let old = edited
                    .map(|edit| edit.value.clone())
                    .or_else(|| self.stored_editor_id(*kind, *row))
                    .unwrap_or_default();
                Some(copy_row(source, old, Vec::new(), &affixes, window, cx))
            })
            .collect();
        for affix in [&before, &after] {
            subscriptions.push(cx.subscribe_in(
                affix,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.fill_copy_names(window, cx);
                    }
                },
            ));
        }
        subscriptions.push(clear_error_on_change(&file_name, cx));
        // Start behind the suffix, so that typing goes on from it.
        let focus = cx.focus_handle();
        if overrides {
            focus.focus(window);
        } else {
            after.update(cx, |input, cx| {
                let end = gpui_component::input::Position::new(0, affixes.1.len() as u32);
                input.set_cursor_position(end, window, cx);
            });
        }
        self.export_plan = None;
        self.export_destination = None;
        let game_file = sesp_service::is_game_file(&plugin.name);
        self.view.copy = Some(CopyDialog {
            plugin,
            overrides,
            focus,
            rows,
            links: Links::Off,
            place: if overrides || game_file {
                CopyPlace::Existing
            } else {
                CopyPlace::Same
            },
            existing: None,
            light: true,
            file_name,
            before,
            after,
            affixes,
            used: HashMap::new(),
            summary: None,
            error: None,
            scroll: Default::default(),
            _subscriptions: subscriptions,
        });
        if !overrides && !game_file {
            self.load_copy_names(name, cx);
        }
    }

    /// Close the window. A running step is cancelled, and nothing is written.
    pub(crate) fn close_copy(&mut self, window: &mut Window) {
        let Some(dialog) = self.view.copy.take() else {
            return;
        };
        if let Links::Finding(stop) = &dialog.links {
            stop.store(true, Ordering::Relaxed);
        }
        if self.loading {
            self.cancelled.store(true, Ordering::Relaxed);
        }
        if self.export_plan.take().is_some() {
            self.inspection = Some(tr!("Copy window closed; nothing else was written.").into());
        }
        self.export_destination = None;
        self.focus_fields(window);
    }

    /// Put the added text around every name that was not typed by hand.
    pub(crate) fn fill_copy_names(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.view.copy else {
            return;
        };
        let affixes = (
            dialog.before.read(cx).value().to_string(),
            dialog.after.read(cx).value().to_string(),
        );
        let old = std::mem::replace(&mut dialog.affixes, affixes.clone());
        dialog.error = None;
        let changes: Vec<_> = dialog
            .rows
            .iter()
            .filter(|row| {
                let filled = format!("{}{}{}", old.0, row.old, old.1);
                row.input.read(cx).value().as_ref() == filled
            })
            .map(|row| {
                (
                    row.input.clone(),
                    format!("{}{}{}", affixes.0, row.old, affixes.1),
                )
            })
            .collect();
        for (input, value) in changes {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        cx.notify();
    }

    /// Tick or clear "Also copy linked records". The first tick searches the plugin.
    pub(crate) fn toggle_linked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some(dialog)) = (self.data_root.clone(), &mut self.view.copy) else {
            return;
        };
        dialog.error = None;
        match &mut dialog.links {
            Links::Found { shown, .. } => {
                *shown = !*shown;
                return;
            }
            Links::Finding(stop) => {
                stop.store(true, Ordering::Relaxed);
                dialog.links = Links::Off;
                return;
            }
            Links::Off => {}
        }
        let stop = Arc::new(AtomicBool::new(false));
        dialog.links = Links::Finding(Arc::clone(&stop));
        let sources: Vec<_> = dialog.rows.iter().map(|row| row.source.clone()).collect();
        let edits = match self.draft_workspace.session_edits() {
            Ok(edits) => edits,
            Err(error) => {
                dialog.links = Links::Off;
                dialog.error = Some(crate::language::reason(&error));
                return;
            }
        };
        let cancel = Arc::clone(&stop);
        let task = cx
            .background_executor()
            .spawn(async move { find_linked_records(&root, &sources, &edits, &cancel) });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |this, window, cx| {
                // The box was cleared or the window closed, and perhaps opened again.
                if !stop.load(Ordering::Relaxed) {
                    this.show_linked(result, window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn show_linked(
        &mut self,
        result: std::io::Result<LinkedRecords>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.view.copy else {
            return;
        };
        match result {
            Ok(found) => {
                for record in found.records {
                    dialog.rows.push(copy_row(
                        record.source,
                        record.editor_id,
                        record.from,
                        &dialog.affixes,
                        window,
                        cx,
                    ));
                }
                dialog.links = Links::Found {
                    shown: true,
                    skipped: found.skipped,
                };
            }
            Err(error) => {
                dialog.links = Links::Off;
                dialog.error = Some(tr!(
                    "Linked records were not added: {error}",
                    error = crate::language::reason(&error)
                ));
            }
        }
    }

    /// Copy a linked record, or keep the link to the original.
    pub(crate) fn toggle_linked_row(&mut self, at: usize) {
        if let Some(dialog) = &mut self.view.copy
            && let Some(row) = dialog.rows.get_mut(at)
        {
            row.wanted = !row.wanted;
            dialog.error = None;
        }
    }

    /// Loaded plugins that records can be copied into, apart from their own.
    pub(crate) fn copy_destinations(&self) -> Vec<String> {
        let own = self.view.copy.as_ref().map(|dialog| &dialog.plugin.name);
        sesp_service::selection_closure(&self.plugins, &self.targets)
            .unwrap_or_default()
            .into_iter()
            .map(|index| self.plugins[index].name.clone())
            .filter(|name| {
                name.to_ascii_lowercase().ends_with(".esp")
                    && own.is_none_or(|own| !own.eq_ignore_ascii_case(name))
            })
            .collect()
    }

    pub(crate) fn choose_copy_place(
        &mut self,
        place: CopyPlace,
        existing: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.view.copy else {
            return;
        };
        dialog.place = place;
        dialog.error = None;
        if let Some(name) = existing {
            dialog.existing = Some(name.clone());
            if !dialog.overrides {
                self.load_copy_names(name, cx);
            }
        }
    }

    /// Read a plugin's EditorIDs once, so that names can be checked while typing.
    fn load_copy_names(&mut self, name: String, cx: &mut Context<Self>) {
        let (Some(root), Some(dialog)) = (self.data_root.clone(), &mut self.view.copy) else {
            return;
        };
        let key = name.to_lowercase();
        if dialog.used.contains_key(&key) {
            return;
        }
        dialog.used.insert(key.clone(), None);
        let edits = self.draft_workspace.session_edits().unwrap_or_default();
        let task = cx
            .background_executor()
            .spawn(async move { plugin_editor_ids(&root, &name, &edits, &AtomicBool::new(false)) });
        cx.spawn(async move |view, cx| {
            // A plugin that cannot be read is reported by the preview.
            let ids = task.await.ok();
            let _ = view.update(cx, |this, cx| {
                if let Some(dialog) = &mut this.view.copy {
                    dialog.used.insert(key, ids);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Why the preview cannot be made yet.
    pub(crate) fn copy_blocker(&self, cx: &gpui::App) -> Option<String> {
        let dialog = self.view.copy.as_ref()?;
        if dialog.place == CopyPlace::Existing && dialog.existing.is_none() {
            return Some(tr!("Choose the plugin to copy into.").into());
        }
        if dialog.place == CopyPlace::New && dialog.file_name.read(cx).value().trim().is_empty() {
            return Some(tr!("Enter a filename for the new plugin.").into());
        }
        if matches!(dialog.links, Links::Finding(_)) {
            return Some(tr!("Finding linked records…").into());
        }
        let wrong = dialog.name_problems(cx).iter().flatten().count();
        (wrong > 0).then(|| match wrong {
            1 => tr!("One new EditorID needs a change.").to_owned(),
            _ => tr!("{wrong} new EditorIDs need a change.", wrong = wrong),
        })
    }

    /// Prepare and check the copy in memory, then show what it will contain.
    pub(crate) fn preview_copy(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.copy_blocker(cx).is_some() {
            return;
        }
        let (Some(root), Some(dialog)) = (self.data_root.clone(), &self.view.copy) else {
            return;
        };
        let items: Vec<_> = dialog
            .copied_rows()
            .into_iter()
            .zip(dialog.names(cx))
            .map(|(row, new_editor_id)| CopyItem {
                source: row.source.clone(),
                new_editor_id,
            })
            .collect();
        let target = match (dialog.place, &dialog.existing) {
            (CopyPlace::Existing, Some(name)) => CopyTarget::Existing(name.clone()),
            (CopyPlace::New, _) => {
                let typed = dialog.file_name.read(cx).value().trim().to_owned();
                let complete = typed.to_ascii_lowercase().ends_with(".esp");
                CopyTarget::New {
                    name: if complete {
                        typed
                    } else {
                        format!("{typed}.esp")
                    },
                    light: dialog.light,
                }
            }
            _ => CopyTarget::Same,
        };
        let source = dialog.plugin.name.clone();
        let overrides = dialog.overrides;
        let revision = self.draft_workspace.revision();
        let edits = match self.draft_workspace.session_edits() {
            Ok(edits) => edits,
            Err(error) => {
                if let Some(dialog) = &mut self.view.copy {
                    dialog.error = Some(crate::language::reason(&error));
                }
                return;
            }
        };
        self.export_plan = None;
        self.export_destination = None;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing the copy and checking its links…").into());
        let stop = Arc::clone(&cancel);
        let task = cx.background_executor().spawn(async move {
            if overrides {
                let sources: Vec<_> = items.into_iter().map(|item| item.source).collect();
                prepare_records_override(&root, &sources, &target, &edits, &cancel)
            } else {
                prepare_records_copy(&root, &items, &target, &edits, &cancel)
            }
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                let current = this.draft_workspace.revision() == revision
                    && this.draft_source_is_selected(&source);
                match (&mut this.view.copy, result) {
                    (Some(dialog), _) if stop.load(Ordering::Relaxed) => {
                        dialog.error = Some(tr!("Cancelled.").into());
                    }
                    (Some(dialog), Ok((plan, summary))) if current => {
                        dialog.summary = Some(summary);
                        dialog.scroll = Default::default();
                        this.export_plan = Some(Arc::new(plan));
                        this.inspection =
                            Some(tr!("Copy prepared; nothing has changed yet.").into());
                    }
                    (Some(dialog), Ok(_)) => {
                        dialog.error = Some(tr!("The selection changed; preview again.").into());
                    }
                    (Some(dialog), Err(error)) => {
                        dialog.error = Some(crate::language::reason(&error));
                        this.inspection = Some(tr!("The copy could not be prepared.").into());
                    }
                    (None, _) => this.inspection = Some(tr!("Copy cancelled.").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The prepared copy in one line, for the Changes and History tabs.
    pub(crate) fn copy_note(&self) -> String {
        let (Some(dialog), Some(plan)) = (&self.view.copy, &self.export_plan) else {
            return String::new();
        };
        let records = dialog.summary.iter().flat_map(|summary| &summary.records);
        let names: Vec<_> = records.map(|it| it.new_editor_id.as_str()).collect();
        let mut listed = names[..names.len().min(3)].join(", ");
        if names.len() > 3 {
            listed.push_str(&tr!(" and {a} more", a = names.len() - 3));
        }
        let kind = if dialog.overrides {
            tr!(" as override")
        } else {
            ""
        };
        let from = &dialog.plugin.name;
        if from.eq_ignore_ascii_case(plan.name()) {
            return tr!(
                "Copied inside {from}: {listed}",
                from = from,
                listed = listed
            );
        }
        tr!(
            "Copied{kind} from {from} into {a}: {listed}",
            kind = kind,
            from = from,
            a = plan.name(),
            listed = listed
        )
    }

    /// Return from the review to the names.
    pub(crate) fn edit_copy(&mut self) {
        if self.loading {
            return;
        }
        self.export_plan = None;
        self.export_destination = None;
        if let Some(dialog) = &mut self.view.copy {
            dialog.summary = None;
            dialog.error = None;
        }
    }

    pub(crate) fn copy_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let dialog = self.view.copy.as_ref()?;
        let count = match dialog.copied_rows().len() {
            1 => tr!("1 record").to_owned(),
            count => tr!("{count} records", count = count),
        };
        let kind = if dialog.overrides {
            tr!("as override")
        } else {
            tr!("as new")
        };
        let close = btn("copy-close")
            .child("✕")
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_copy(window);
                cx.notify();
            }));
        let mut foot = bar().justify_end();
        let mut body = div().flex().flex_col().gap_3().px_5().py_4();
        let heading;
        let mut message = dialog.error.clone().map(|error| (error, true));
        if let Some(summary) = &dialog.summary {
            heading = tr!("Review: copy {count} {kind}", count = count, kind = kind);
            body = self.copy_review(body, dialog, summary);
            if message.is_none() {
                message = self.inspection.clone().map(|text| (text, false));
            }
            foot = foot.child(btn("copy-back").child(tr!("Back")).on_click(cx.listener(
                |this, _, _, cx| {
                    this.edit_copy();
                    cx.notify();
                },
            )));
            if !self.loading {
                let label = match &self.export_plan {
                    Some(plan) if !plan.is_new_plugin() => tr!("Add to {a}", a = plan.name()),
                    _ => tr!("Add to plugin list").to_owned(),
                };
                foot = foot.child(primary("copy-save").child(label).on_click(cx.listener(
                    |this, _, _, cx| {
                        let note = this.copy_note();
                        this.apply_prepared(note, cx);
                        cx.notify();
                    },
                )));
            }
        } else {
            heading = tr!("Copy {count} {kind}", count = count, kind = kind);
            body = self.copy_form(body, dialog, cx);
            let blocker = self.copy_blocker(cx);
            if self.loading {
                message = Some((tr!("Preparing the copy…").into(), false));
            } else if message.is_none() {
                message = blocker.clone().map(|text| (text, true));
            }
            foot = foot.child(
                btn("copy-cancel")
                    .child(tr!("Cancel"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_copy(window);
                        cx.notify();
                    })),
            );
            let mut preview = primary("copy-preview").child(tr!("Preview"));
            if blocker.is_some() || self.loading {
                preview = preview.opacity(DISABLED).cursor_default();
            } else {
                preview = preview.on_click(cx.listener(|this, _, window, cx| {
                    // The inputs are not shown in the review, but Escape still closes it.
                    if let Some(dialog) = &this.view.copy {
                        dialog.focus.focus(window);
                    }
                    this.preview_copy(cx);
                    cx.notify();
                }));
            }
            foot = foot.child(preview);
        }
        let foot = modal_foot(message, foot);
        let body = scrolled(
            div()
                .id("copy-body")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&dialog.scroll)
                .child(body),
            &dialog.scroll,
        );
        Some(
            modal(heading, close, body, foot)
                .track_focus(&dialog.focus)
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_copy(window);
                        cx.notify();
                    }
                }))
                .capture_action(cx.listener(
                    |this, _: &gpui_component::input::Escape, window, cx| {
                        cx.stop_propagation();
                        this.close_copy(window);
                        cx.notify();
                    },
                )),
        )
    }

    /// Where to copy to, and the new names.
    fn copy_form(
        &self,
        mut body: gpui::Div,
        dialog: &CopyDialog,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let choice = |place: CopyPlace, id: &'static str, label: String, cx: &mut Context<Self>| {
            let chosen = dialog.place == place;
            named(id)
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(15.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(if chosen { PRIMARY } else { MUTED }))
                        .children(
                            chosen.then(|| div().size(px(7.)).rounded_full().bg(rgb(PRIMARY))),
                        ),
                )
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose_copy_place(place, None, cx);
                    cx.notify();
                }))
        };
        let game_file = sesp_service::is_game_file(&dialog.plugin.name);
        body = body
            .child(
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(tr!("Copy to")),
            )
            .children((!dialog.overrides && !game_file).then(|| {
                choice(
                    CopyPlace::Same,
                    "copy-to-same",
                    tr!("This plugin ({name})", name = dialog.plugin.name),
                    cx,
                )
            }))
            .child(choice(
                CopyPlace::Existing,
                "copy-to-existing",
                tr!("Another loaded plugin").into(),
                cx,
            ));
        if dialog.place == CopyPlace::Existing {
            let names = self.copy_destinations();
            let mut list = div()
                .id("copy-destinations")
                .ml_6()
                .max_w(px(520.))
                .max_h(px(140.))
                .overflow_y_scroll()
                .border_1()
                .border_color(rgb(LINE))
                .rounded_md();
            if names.is_empty() {
                list = list.child(
                    note(tr!(
                        "No other .esp plugin is loaded. Tick it on the Plugins screen first."
                    ))
                    .p_2(),
                );
            }
            for (row, name) in names.into_iter().enumerate() {
                let chosen = dialog.existing.as_deref() == Some(name.as_str());
                let value = name.clone();
                list = list.child(
                    named(("copy-destination", row))
                        .px_3()
                        .py_1()
                        .cursor_pointer()
                        .when(chosen, |style| style.bg(rgb(SELECTED)))
                        .when(!chosen, |style| style.hover(|style| style.bg(rgb(HINT))))
                        .child(name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_copy_place(CopyPlace::Existing, Some(value.clone()), cx);
                            cx.notify();
                        })),
                );
            }
            body = body.child(list);
        }
        body = body.child(choice(
            CopyPlace::New,
            "copy-to-new",
            tr!("A new plugin").into(),
            cx,
        ));
        if dialog.place == CopyPlace::New {
            body = body.child(
                bar()
                    .ml_6()
                    .child(
                        div()
                            .debug_selector(|| on_screen("new-file-name".into()))
                            .w(px(320.))
                            .child(Input::new(&dialog.file_name)),
                    )
                    .child(
                        btn("copy-light")
                            .child(if dialog.light {
                                tr!("☑ Light plugin (ESL flag)")
                            } else {
                                tr!("☐ Light plugin (ESL flag)")
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(dialog) = &mut this.view.copy {
                                    dialog.light = !dialog.light;
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        if dialog.overrides {
            let mut table = copy_table(copy_head(&[tr!("EditorID")]).child(copy_id(tr!("FormID"))));
            for row in &dialog.rows {
                table = table.child(
                    copy_line(row.source.signature)
                        .child(copy_cell(row.old.clone()))
                        .child(copy_id(format!("{:08X}", row.source.location.raw_form_id))),
                );
            }
            return body
                .child(note(tr!("The records keep their EditorIDs and stay the same records. The game uses the version from the plugin that loads last, so the destination has to load after {name}.", name = dialog.plugin.name)))
                .child(table);
        }
        body = body.child(
            bar()
                .pt_2()
                .child(tr!("Add before names"))
                .child(div().w(px(150.)).child(Input::new(&dialog.before)))
                .child(div().w(px(12.)))
                .child(tr!("Add after names"))
                .child(
                    div()
                        .debug_selector(|| on_screen("after-names".into()))
                        .w(px(150.))
                        .child(Input::new(&dialog.after)),
                ),
        );
        body = body.child(self.linked_choice(dialog, cx));
        let mut problems = dialog.name_problems(cx).into_iter();
        let mut table = copy_table(copy_head(&[tr!("Current EditorID"), tr!("New EditorID")]));
        let shown = matches!(dialog.links, Links::Found { shown: true, .. });
        for ((at, row), copied) in dialog.rows.iter().enumerate().zip(dialog.copied()) {
            let linked = !row.from.is_empty();
            if linked && !shown {
                continue;
            }
            let old = if linked {
                let users = row.from.iter().map(|from| dialog.rows[*from].old.as_str());
                let mut used_by = users.take(3).collect::<Vec<_>>().join(", ");
                if row.from.len() > 3 {
                    used_by.push_str(&tr!(" and {a} more", a = row.from.len() - 3));
                }
                let mark = if row.wanted { "☑" } else { "☐" };
                div().flex_1().min_w_0().overflow_hidden().child(
                    named(("copy-linked", at))
                        .cursor_pointer()
                        .child(format!("{mark} {}", row.old))
                        .child(note(tr!("used by {used_by}", used_by = used_by)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_linked_row(at);
                            cx.notify();
                        })),
                )
            } else {
                copy_cell(row.old.clone())
            };
            let mut new = div().flex_1().min_w_0();
            if copied {
                new = new.child(Input::new(&row.input)).children(
                    problems
                        .next()
                        .flatten()
                        .map(|text| note(text).text_color(rgb(WARN))),
                );
            } else {
                new = new.child(note(if row.wanted {
                    tr!("Not needed: nothing that is copied uses it.")
                } else {
                    tr!("Not copied: the new records use the original.")
                }));
            }
            table = table.child(copy_line(row.source.signature).child(old).child(new));
        }
        body.child(table)
    }

    /// The box that adds linked records, and what the search found.
    fn linked_choice(&self, dialog: &CopyDialog, cx: &mut Context<Self>) -> gpui::Div {
        let ticked = !matches!(dialog.links, Links::Off | Links::Found { shown: false, .. });
        let mut choice = div().flex().flex_col().gap_1().child(
            bar().child(
                btn("copy-linked-records")
                    .child(if ticked {
                        tr!("☑ Also copy linked records")
                    } else {
                        tr!("☐ Also copy linked records")
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_linked(window, cx);
                        cx.notify();
                    })),
            ),
        );
        choice = match &dialog.links {
            Links::Finding(_) => choice.child(note(tr!("Finding linked records…"))),
            Links::Found {
                shown: true,
                skipped,
            } => {
                if dialog.rows.iter().all(|row| row.from.is_empty()) {
                    choice = choice.child(note(tr!(
                        "No other armor addons or texture sets of this plugin are linked."
                    )));
                }
                choice.children(skipped.iter().map(|text| {
                    note(tr!(
                        "Not added, the link stays as it is: {text}",
                        text = text
                    ))
                    .text_color(rgb(WARN))
                }))
            }
            _ => choice.child(note(tr!(
                "Adds the armor addons and texture sets from {name} that these records use.",
                name = dialog.plugin.name
            ))),
        };
        choice
    }

    /// The prepared copy: its records, the links between them and its masters.
    fn copy_review(
        &self,
        mut body: gpui::Div,
        dialog: &CopyDialog,
        summary: &CopySummary,
    ) -> gpui::Div {
        let Some(plan) = &self.export_plan else {
            return body.child(tr!("The prepared copy is gone; go back and preview again."));
        };
        let heading = |text: &'static str| div().font_weight(gpui::FontWeight::BOLD).child(text);
        let columns: &[_] = if dialog.overrides {
            &[tr!("Record")]
        } else {
            &[tr!("Original"), tr!("New record")]
        };
        let id = if dialog.overrides {
            tr!("FormID there")
        } else {
            tr!("New FormID")
        };
        let mut table = copy_table(copy_head(columns).child(copy_id(id)));
        for record in &summary.records {
            let mut line =
                copy_line(record.signature).child(copy_cell(record.old_editor_id.clone()));
            if !dialog.overrides {
                line = line.child(copy_cell(record.new_editor_id.clone()));
            }
            table = table.child(line.child(copy_id(format!("{:08X}", record.new_form_id))));
        }
        body = body.child(tr!("Into {a}", a = plan.name())).child(table);
        if dialog.overrides {
            body = body.child(note(tr!("These are the same records as in {name}, and their links point to the same records as before. The first two digits of a FormID are the place in the master list, so they can differ. Let {a} load after {name}.", name = dialog.plugin.name, a = plan.name())));
        } else {
            body = body.child(heading(tr!("Links between the new records")));
            if summary.links.is_empty() {
                body = body.child(note(tr!(
                    "None. Links to records that are not copied stay as they are."
                )));
            }
        }
        for link in &summary.links {
            let record = &summary.records[link.record];
            body = body.child(format!(
                "{} → {}  ({})",
                record.new_editor_id,
                summary.records[link.target].new_editor_id,
                field_name(record.signature, link.field)
            ));
        }
        for (record, field) in &summary.unchecked {
            body = body.child(note(tr!(
                "{new_editor_id}: links in {a} could not be checked and stay as they are.",
                new_editor_id = summary.records[*record].new_editor_id,
                a = signature_label(*field)
            )));
        }
        if let Some(counter) = summary.passed_counter {
            body = body.child(note(tr!("This light plugin's next object ID ({counter}) is above FFF, so the new records use the IDs after its highest record. If you deleted records from this plugin before, check that no other plugin still uses these IDs.", counter = format!("{:X}", counter))));
        }
        body = body
            .child(heading(tr!("Masters")))
            .child(if summary.masters.is_empty() {
                tr!("None").to_owned()
            } else {
                summary.masters.join(", ")
            });
        let added: Vec<_> = plan
            .added_masters()
            .iter()
            .map(|plugin| plugin.name.as_str())
            .collect();
        if !added.is_empty() {
            body = body.child(note(tr!("Added: {a}", a = added.join(", "))));
        }
        if let Some((old, new)) = plan.shifted_self_slot() {
            body = body.child(note(tr!("Because of the added masters, this plugin's own FormIDs now start with {new} instead of {old}. Its links are updated.", new = format!("{:02X}", new), old = format!("{:02X}", old))));
        }
        body = body.child(note(
            tr!("No file is written yet. The plugin list shows the result, where you can open, edit, undo and save it."),
        ));
        body
    }
}

/// A row with its name filled in. Typing in it clears the last error.
fn copy_row(
    source: DraftSource,
    old: String,
    from: Vec<usize>,
    affixes: &(String, String),
    window: &mut Window,
    cx: &mut Context<ProofOfConcept>,
) -> CopyRow {
    let value = format!("{}{old}{}", affixes.0, affixes.1);
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(tr!("New EditorID"))
            .default_value(value)
    });
    CopyRow {
        _change: clear_error_on_change(&input, cx),
        source,
        old,
        input,
        from,
        wanted: true,
    }
}

fn clear_error_on_change(
    input: &Entity<InputState>,
    cx: &mut Context<ProofOfConcept>,
) -> Subscription {
    cx.subscribe(input, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change)
            && let Some(dialog) = &mut this.view.copy
        {
            dialog.error = None;
            cx.notify();
        }
    })
}

fn copy_line(signature: [u8; 4]) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py_1()
        .border_t_1()
        .border_color(rgb(ROW_LINE))
        .child(
            div()
                .flex_none()
                .w(px(48.))
                .text_size(px(11.))
                .text_color(rgb(MUTED))
                .child(signature_label(signature)),
        )
}

fn copy_cell(text: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .child(text.into())
}

/// A FormID column: fixed, so that the names get the rest of the width.
fn copy_id(text: impl Into<gpui::SharedString>) -> gpui::Div {
    div().flex_none().w(px(90.)).child(text.into())
}

fn copy_table(head: gpui::Div) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .border_1()
        .border_color(rgb(LINE))
        .rounded_md()
        .child(head)
}

fn copy_head(columns: &[&'static str]) -> gpui::Div {
    let mut head = div()
        .flex()
        .gap_3()
        .px_3()
        .py_1()
        .bg(rgb(HEAD))
        .text_size(px(12.))
        .text_color(rgb(MUTED))
        .child(div().flex_none().w(px(48.)).child(tr!("Type")));
    for column in columns {
        head = head.child(copy_cell(*column));
    }
    head
}

#[cfg(test)]
impl CopyDialog {
    pub(crate) fn type_names(&self, names: &[&str], window: &mut Window, cx: &mut gpui::App) {
        for (row, name) in self.rows.iter().zip(names) {
            row.input.update(cx, |input, cx| {
                input.set_value((*name).to_owned(), window, cx);
            });
        }
    }

    pub(crate) fn typed_names(&self, cx: &gpui::App) -> Vec<String> {
        self.names(cx)
    }
}
