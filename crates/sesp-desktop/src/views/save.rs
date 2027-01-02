//! The window that saves changed plugins, also shown before the app closes with
//! unsaved work. The rules live in `sesp-service`.
use super::kit::*;
use crate::language::tr;
use crate::*;
use sesp_service::{SessionState, draft_export};
use std::ffi::OsString;

pub(crate) struct SaveRow {
    pub(crate) name: String,
    pub(crate) wanted: bool,
    is_new: bool,
    pub(crate) changes: usize,
    /// Masters that are not in Data, as shown to the user.
    missing: Vec<String>,
    pub(crate) result: Option<Result<draft_export::SavedPlugin, String>>,
}

impl SaveRow {
    fn is_saved(&self) -> bool {
        matches!(self.result, Some(Ok(_)))
    }

    fn is_ticked(&self) -> bool {
        self.wanted && !self.is_saved()
    }
}

pub(crate) struct SaveDialog {
    pub(crate) rows: Vec<SaveRow>,
    /// The app closes once everything ticked is saved.
    pub(crate) closing: bool,
    pub(crate) running: bool,
    focus: gpui::FocusHandle,
    scroll: gpui::ScrollHandle,
}

/// What the user is told about masters that are not in Data.
pub(crate) fn missing_masters_text(missing: &[String]) -> String {
    tr!(
        "Missing in Data: {masters}. The game and SSEEdit cannot load this plugin without them.",
        masters = missing.join(", ")
    )
}

/// The missing masters of each plugin. One that cannot be read says so when it is saved.
fn read_missing(root: &Path, names: &[String]) -> Vec<Vec<String>> {
    let missing = names
        .iter()
        .map(|name| sesp_service::missing_masters(root, name).unwrap_or_default());
    missing.collect()
}

pub(crate) fn counted_changes(count: usize) -> String {
    match count {
        1 => tr!("1 change").to_owned(),
        _ => tr!("{count} changes", count = count),
    }
}

impl ProofOfConcept {
    /// Every plugin with changes that are not in its file, in list order.
    pub(crate) fn changed_plugins(&self) -> Vec<String> {
        let names = self.plugins.iter().map(|plugin| plugin.name.clone());
        let mut found: Vec<String> = names
            .filter(|name| self.unsaved_state(name).is_some() || self.has_edits(name))
            .collect();
        // Edits are never left out, even when their plugin is not listed any more.
        for edit in self.draft_workspace.all_edits() {
            let name = &edit.source().plugin.name;
            if !found.iter().any(|listed| listed.eq_ignore_ascii_case(name)) {
                found.push(name.clone());
            }
        }
        found
    }

    /// Ask which plugins to save. Only `only` starts ticked when it is given.
    pub(crate) fn open_save(
        &mut self,
        only: Option<&str>,
        closing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view.plugin_menu = None;
        self.view.picks.menu = None;
        if self.view.save.as_ref().is_some_and(|dialog| dialog.running) {
            return;
        }
        let rows: Vec<_> = self
            .changed_plugins()
            .into_iter()
            .map(|name| SaveRow {
                wanted: only.is_none_or(|only| only.eq_ignore_ascii_case(&name)),
                is_new: self.unsaved_state(&name) == Some(SessionState::New),
                changes: self.changes_of(&name),
                missing: Vec::new(),
                result: None,
                name,
            })
            .collect();
        if rows.is_empty() {
            self.inspection = Some(tr!("There is nothing to save.").into());
            return;
        }
        let focus = cx.focus_handle();
        focus.focus(window);
        self.view.unsaved = None;
        self.view.save = Some(SaveDialog {
            rows,
            closing,
            running: false,
            focus,
            scroll: Default::default(),
        });
        self.find_missing_masters(cx);
    }

    fn find_missing_masters(&self, cx: &mut Context<Self>) {
        let (Some(root), Some(dialog)) = (self.data_root.clone(), &self.view.save) else {
            return;
        };
        let names: Vec<_> = dialog.rows.iter().map(|row| row.name.clone()).collect();
        let task = cx.background_executor().spawn(async move {
            let missing = read_missing(&root, &names);
            (names, missing)
        });
        cx.spawn(async move |view, cx| {
            let (names, missing) = task.await;
            let _ = view.update(cx, |this, cx| {
                this.show_missing(&names, missing);
                cx.notify();
            });
        })
        .detach();
    }

    fn show_missing(&mut self, names: &[String], missing: Vec<Vec<String>>) {
        let Some(dialog) = &mut self.view.save else {
            return;
        };
        for (name, missing) in names.iter().zip(missing) {
            if let Some(row) = dialog.rows.iter_mut().find(|row| row.name == *name) {
                row.missing = missing;
            }
        }
    }

    /// Whether the app can close now. Unsaved work opens the save window instead.
    pub(crate) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.view.save.as_ref().is_some_and(|dialog| dialog.running) {
            return false;
        }
        if !self.has_unsaved_work() {
            return true;
        }
        self.open_save(None, true, window, cx);
        cx.notify();
        false
    }

    pub(crate) fn close_save(&mut self, window: &mut Window) {
        // Files that are being written are finished first, so that the result is shown.
        if self.view.save.as_ref().is_some_and(|dialog| dialog.running) {
            return;
        }
        if self.view.save.take().is_some() {
            self.focus_fields(window);
        }
    }

    pub(crate) fn toggle_save(&mut self, at: usize) {
        if let Some(dialog) = &mut self.view.save
            && !dialog.running
            && let Some(row) = dialog.rows.get_mut(at)
            && !row.is_saved()
        {
            row.wanted = !row.wanted;
        }
    }

    /// Write the ticked plugins, each with its edits, one after the other. When a master
    /// is missing that the window did not name yet, it is named first and nothing is written.
    pub(crate) fn save_ticked(
        &mut self,
        local_app_data: Option<OsString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(root), Some(dialog)) = (self.data_root.clone(), &mut self.view.save) else {
            return;
        };
        if self.loading {
            return;
        }
        let ticked = dialog.rows.iter_mut().filter(|row| row.is_ticked());
        let (names, shown): (Vec<String>, Vec<Vec<String>>) = ticked
            .map(|row| {
                row.result = None;
                (row.name.clone(), row.missing.clone())
            })
            .unzip();
        if names.is_empty() {
            return;
        }
        let edits = match self.draft_workspace.session_edits() {
            Ok(edits) => edits,
            Err(error) => {
                self.inspection = Some(tr!(
                    "Not saved: {error}",
                    error = crate::language::reason(&error)
                ));
                return;
            }
        };
        dialog.running = true;
        self.leave_prepared_work();
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Saving…").into());
        let task = cx.background_executor().spawn(async move {
            let missing = read_missing(&root, &names);
            let mut pairs = missing.iter().zip(&shown);
            if pairs.any(|(now, shown)| now.iter().any(|it| !shown.contains(it))) {
                return Err((names, missing));
            }
            let base = local_app_data.map(PathBuf::from);
            Ok(draft_export::save_plugins(
                &root,
                &names,
                &edits,
                base.as_deref(),
                &cancel,
            ))
        });
        cx.spawn_in(window, async move |view, cx| {
            let results = task.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.loading = false;
                match results {
                    Ok(results) => this.finish_saving(results, window, cx),
                    Err((names, missing)) => {
                        this.show_missing(&names, missing);
                        if let Some(dialog) = &mut this.view.save {
                            dialog.running = false;
                        }
                        let text = tr!("Nothing was saved yet: a master is missing. Check the list, then save again.");
                        this.inspection = Some(text.into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_saving(
        &mut self,
        results: Vec<(String, std::io::Result<draft_export::SavedPlugin>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut saved = Vec::new();
        let failed = results.iter().filter(|(_, result)| result.is_err()).count();
        for (name, result) in results {
            if result.is_ok() {
                // Undo steps from before the save belong to the earlier file.
                let _ = self.draft_workspace.forget_plugin(&name);
                saved.push(name.clone());
            }
            if let Some(dialog) = &mut self.view.save
                && let Some(row) = dialog.rows.iter_mut().find(|row| row.name == name)
            {
                row.result = Some(result.map_err(crate::language::reason));
            }
        }
        let mut message = tr!("Saved: {a}", a = saved.join(", "));
        if failed > 0 {
            message = tr!(
                "{saved} saved, {failed} not saved.",
                saved = saved.len(),
                failed = failed
            );
        }
        self.sync_plugins(saved, None, cx);
        self.inspection = Some(message);
        if let Some(dialog) = &mut self.view.save {
            dialog.running = false;
            if dialog.closing && failed == 0 {
                window.remove_window();
            }
        }
    }

    pub(crate) fn save_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let dialog = self.view.save.as_ref()?;
        let ticked = dialog.rows.iter().filter(|row| row.is_ticked()).count();
        let left = dialog.rows.iter().filter(|row| !row.is_saved()).count();
        let failed = dialog
            .rows
            .iter()
            .any(|row| matches!(row.result, Some(Err(_))));
        let close = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            btn(id)
                .child(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_save(window);
                    cx.notify();
                }))
        };
        let mut list = div().flex().flex_col().w_full().pr_4();
        for (at, row) in dialog.rows.iter().enumerate() {
            list = list.child(self.save_row(at, row, cx));
        }
        let mut body = div().flex().flex_col().gap_3().px_5().py_4().min_h_0();
        if dialog.closing {
            body = body.child(tr!("These plugins have changes that are not saved. Changes in plugins that are not ticked are lost when the app closes."));
        }
        // The list is as high as its rows, until it needs the scroll bar.
        body = body.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .min_h_0()
                .max_h(px(360.))
                .child(
                    div()
                        .id("save-list")
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&dialog.scroll)
                        .child(list),
                )
                .child(
                    div().absolute().inset_0().child(
                        gpui_component::scroll::Scrollbar::vertical(&dialog.scroll)
                            .scrollbar_show(gpui_component::scroll::ScrollbarShow::Always),
                    ),
                ),
        );
        if left > 0 {
            let mut hint = String::new();
            if dialog.rows.iter().any(|row| !row.is_new && !row.is_saved()) {
                hint.push_str(tr!("Files that are replaced are first backed up to SESPstudio\\backups in your local app data. Close the game and SSEEdit first. "));
            }
            hint.push_str(tr!("Saved changes can no longer be undone."));
            body = body.child(note(hint));
        }
        if dialog.rows.iter().any(|row| row.is_new && row.is_saved()) {
            body = body.child(note(tr!("If you started the app through MO2, a new file is usually in the Overwrite folder. Move it into a mod there, and enable the plugin.")));
        }
        let mut message = failed.then(|| (tr!("Some plugins were not saved.").to_owned(), true));
        let mut waiting = dialog.rows.iter().filter(|row| row.is_ticked());
        if message.is_none() && waiting.any(|row| !row.missing.is_empty()) {
            let text =
                tr!("Masters are missing. You can still save, except for changed links to them.");
            message = Some((text.to_owned(), true));
        }
        let mut buttons = bar().justify_end();
        if self.loading {
            let text = if dialog.running {
                tr!("Saving…")
            } else {
                tr!("Please wait…")
            };
            message = Some((text.into(), false));
        } else if left == 0 {
            buttons = buttons.child(close("save-done", tr!("Done"), cx));
        } else {
            buttons = buttons.child(close("save-cancel", tr!("Cancel"), cx));
            if dialog.closing {
                buttons = buttons.child(
                    btn("close-unsaved")
                        .child(tr!("Close without saving"))
                        .on_click(cx.listener(|this, _, window, _| {
                            if !this.loading {
                                window.remove_window();
                            }
                        })),
                );
            }
            if ticked > 0 {
                let label = match (dialog.closing, ticked) {
                    (true, _) => tr!("Save and close").to_owned(),
                    (false, 1) => tr!("Save 1 plugin").to_owned(),
                    (false, _) => tr!("Save {ticked} plugins", ticked = ticked),
                };
                buttons = buttons.child(primary("save-ticked").child(label).on_click(cx.listener(
                    |this, _, window, cx| {
                        let base = this.view.local_app_data.clone();
                        this.save_ticked(base, window, cx);
                        cx.notify();
                    },
                )));
            }
        }
        let heading = match (dialog.closing, left) {
            (_, 0) => tr!("Saved"),
            (true, _) => tr!("Save before closing?"),
            (false, _) => tr!("Save changes"),
        };
        Some(
            small_modal(
                heading,
                close("save-close", "✕", cx),
                body,
                modal_foot(message, buttons),
            )
            .track_focus(&dialog.focus)
            .on_key_down(cx.listener(
                |this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_save(window);
                        cx.notify();
                    }
                },
            )),
        )
    }

    fn save_row(
        &self,
        at: usize,
        row: &SaveRow,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mark = match (row.is_saved(), row.wanted) {
            (true, _) => "✓",
            (false, true) => "☑",
            (false, false) => "☐",
        };
        let kind = if row.is_new {
            tr!("new file")
        } else {
            tr!("replaces its file")
        };
        let mut text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(row.name.clone());
        text = match &row.result {
            Some(Ok(saved)) => {
                let backup = saved.backup.as_ref();
                text.child(note(tr!("Saved to {a}", a = saved.path.display())))
                    .children(backup.map(|it| note(tr!("Previous file: {a}", a = it.display()))))
            }
            result => {
                let error = result.as_ref().and_then(|result| result.as_ref().err());
                text.child(note(format!("{} · {kind}", counted_changes(row.changes))))
                    .children(self.unsaved_steps(&row.name).into_iter().map(note))
                    .children(error.map(|error| {
                        note(tr!(
                            "Not saved: {error}",
                            error = crate::language::reason(error)
                        ))
                        .text_color(rgb(WARN))
                    }))
            }
        };
        if !row.missing.is_empty() {
            let warning = note(missing_masters_text(&row.missing)).text_color(rgb(WARN));
            text = text.child(named(("missing-masters", at)).child(warning));
        }
        named(("save-row", at))
            .flex()
            .flex_none()
            .gap_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(LINE))
            .when(!row.is_saved(), |style| style.cursor_pointer())
            .child(mark)
            .child(text)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_save(at);
                cx.notify();
            }))
    }

    /// Drop what was read from the open plugin, and windows that show it.
    pub(crate) fn forget_open_plugin(&mut self) {
        self.shelve_tree();
        self.export_plan = None;
        self.export_destination = None;
        self.invalidate_draft_searches();
        self.inspected = None;
        self.inspected_name = None;
        self.details = None;
        self.record_context = None;
        self.current_location = None;
        self.selected_subrecord = None;
        self.reference_history = None;
        self.alternate_picker_entry = None;
        self.plugin_form_results = None;
        self.override_request = None;
        self.override_results = None;
        self.override_comparison = None;
        self.override_target = None;
        self.view.masters = None;
        self.view.restore = None;
        self.forget_referrers();
        self.forget_picker();
        self.view.keyword_owner = None;
        self.view.link_names.clear();
        self.view.linked_record = None;
        self.view.copy = None;
    }
}
