//! The window that brings back an earlier version of a plugin. The rules live in
//! `sesp-service`.
use super::{kit::*, labels::record_name, save::counted_changes};
use crate::language::tr;
use crate::*;
use sesp_service::draft_export::{
    self, Backup, RestoreChanges, RestorePlan, RestoredAs, RestoredRecord,
};
use std::{ffi::OsString, time::SystemTime};

const VALUE_FIELD: f32 = 170.;

pub(crate) struct RestoreDialog {
    plugin: String,
    pub(crate) backups: Vec<Backup>,
    pub(crate) picked: Option<usize>,
    /// The picked backup once it is read and compared.
    pub(crate) plan: Option<Arc<RestorePlan>>,
    pub(crate) error: Option<String>,
    /// Stops reading a backup when another one is picked.
    stop: Arc<AtomicBool>,
    focus: gpui::FocusHandle,
    list: gpui::ScrollHandle,
    records: gpui::ScrollHandle,
}

/// Date and time on this computer's clock.
pub(crate) fn local_time(time: SystemTime) -> String {
    let time = chrono::DateTime::<chrono::Local>::from(time);
    time.format("%Y-%m-%d %H:%M:%S").to_string()
}

fn file_size(bytes: u64) -> String {
    match bytes {
        0..1024 => tr!("{bytes} bytes", bytes = bytes),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

/// What restoring does, in a few lines.
fn summary(changes: &RestoreChanges) -> Vec<String> {
    if changes.identical {
        return vec![tr!("This backup is the same as the plugin is now.").into()];
    }
    let mut lines = Vec::new();
    let records = |count: usize| match count {
        1 => tr!("1 record").to_owned(),
        _ => tr!("{count} records", count = count),
    };
    for (count, what) in [
        (changes.removed, tr!("removed: not in the backup")),
        (changes.changed, tr!("changed back")),
        (changes.added, tr!("added back: only in the backup")),
    ] {
        if count > 0 {
            lines.push(format!("{} {what}", records(count)));
        }
    }
    if changes.masters_now != changes.masters_then {
        lines.push(tr!("Masters change from {a} to {b}. Records can be listed as changed only because of that.", a = changes.masters_now.join(", "), b = changes.masters_then.join(", ")));
    } else if changes.header_differs {
        lines.push(tr!("The file header changes, for example its record count.").into());
    }
    if lines.is_empty() {
        lines.push(tr!("The records are the same; only the order or grouping differs.").into());
    }
    if changes.replaced_edits > 0 {
        lines.push(tr!(
            "Replaces your {a} in this plugin that you have not saved. Undo brings them back.",
            a = counted_changes(changes.replaced_edits)
        ));
    }
    lines
}

impl ProofOfConcept {
    /// List the backups of a plugin and compare it with the newest one.
    pub(crate) fn open_restore(
        &mut self,
        plugin: String,
        local_app_data: Option<OsString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view.plugin_menu = None;
        if self.loading {
            return;
        }
        let focus = cx.focus_handle();
        focus.focus(window);
        let found = match local_app_data {
            Some(base) => draft_export::list_backups(Path::new(&base), &plugin).map_err(|error| {
                tr!(
                    "Cannot list the backups: {error}",
                    error = crate::language::reason(&error)
                )
            }),
            None => Err(tr!("LOCALAPPDATA is unavailable, so there are no backups.").into()),
        };
        let (backups, error) = match found {
            Ok(backups) => (backups, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        let any = !backups.is_empty();
        self.view.restore = Some(RestoreDialog {
            plugin,
            backups,
            picked: None,
            plan: None,
            error,
            stop: Arc::default(),
            focus,
            list: Default::default(),
            records: Default::default(),
        });
        if any {
            self.pick_backup(0, cx);
        }
    }

    pub(crate) fn close_restore(&mut self, window: &mut Window) {
        if let Some(dialog) = self.view.restore.take() {
            dialog.stop.store(true, Ordering::Relaxed);
            self.focus_fields(window);
        }
    }

    /// Read a backup and compare it, without changing anything.
    pub(crate) fn pick_backup(&mut self, at: usize, cx: &mut Context<Self>) {
        let (Some(root), Some(dialog)) = (self.data_root.clone(), &mut self.view.restore) else {
            return;
        };
        let Some(backup) = dialog.backups.get(at).cloned() else {
            return;
        };
        dialog.stop.store(true, Ordering::Relaxed);
        dialog.stop = Arc::default();
        dialog.picked = Some(at);
        dialog.plan = None;
        dialog.error = None;
        let edits = match self.draft_workspace.session_edits() {
            Ok(edits) => edits,
            Err(error) => {
                dialog.error = Some(crate::language::reason(&error));
                return;
            }
        };
        let (stop, name) = (Arc::clone(&dialog.stop), dialog.plugin.clone());
        let cancel = Arc::clone(&stop);
        let task = cx.background_executor().spawn(async move {
            draft_export::prepare_restore(&root, &name, &backup, &edits, &cancel)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                let dialog = this.view.restore.as_mut();
                // Another backup was picked, or the window closed.
                let Some(dialog) = dialog.filter(|dialog| Arc::ptr_eq(&dialog.stop, &stop)) else {
                    return;
                };
                match result {
                    Ok(plan) => dialog.plan = Some(Arc::new(plan)),
                    Err(error) => {
                        dialog.error = Some(tr!(
                            "Cannot use this backup: {error}",
                            error = crate::language::reason(&error)
                        ))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Make the picked backup the plugin's content in this session.
    pub(crate) fn restore_picked(&mut self, cx: &mut Context<Self>) {
        let (Some(root), Some(dialog)) = (self.data_root.clone(), &mut self.view.restore) else {
            return;
        };
        let (Some(plan), Some(at), false) = (dialog.plan.clone(), dialog.picked, self.loading)
        else {
            return;
        };
        let name = dialog.plugin.clone();
        let mut note = tr!(
            "Restored {name} from the backup of {a}",
            name = name,
            a = local_time(dialog.backups[at].made)
        );
        if plan.changes.replaced_edits > 0 {
            note.push_str(&tr!(
                " (replaces {a})",
                a = counted_changes(plan.changes.replaced_edits)
            ));
        }
        match self.draft_workspace.apply_restore(&root, &plan, note) {
            Ok(_) => {
                self.leave_prepared_work();
                self.view.restore = None;
                self.sync_unsaved(Some(name.clone()), cx);
                self.inspection = Some(tr!("{name} restored. It is not saved yet.", name = name));
            }
            Err(error) => {
                dialog.error = Some(tr!(
                    "Nothing changed: {error}",
                    error = crate::language::reason(&error)
                ))
            }
        }
    }

    pub(crate) fn restore_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let dialog = self.view.restore.as_ref()?;
        let close = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            btn(id)
                .child(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_restore(window);
                    cx.notify();
                }))
        };
        let mut list = div().flex().flex_col().w_full();
        for (at, backup) in dialog.backups.iter().enumerate() {
            list = list.child(
                named(("backup", at))
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .cursor_pointer()
                    .when(dialog.picked == Some(at), |style| style.bg(rgb(SELECTED)))
                    .child(local_time(backup.made))
                    .child(note(file_size(backup.size)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pick_backup(at, cx);
                        cx.notify();
                    })),
            );
        }
        let mut side = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap_2()
            .px_5()
            .py_4();
        if dialog.backups.is_empty() {
            side = side
                .child(tr!("There are no backups of this plugin."))
                .child(note(tr!("The app makes one each time it saves over an existing file. Backups are found by filename in SESPstudio\\backups in your local app data.")));
        } else if let Some(plan) = &dialog.plan {
            side = side
                .child(
                    div()
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(tr!("What restoring does")),
                )
                .children(summary(&plan.changes))
                .child(restored_records(&plan.changes, &dialog.records));
            if plan.changes.removed > 0 {
                side = side.child(note(tr!(
                    "Other plugins that use removed records are not checked."
                )));
            }
        } else if dialog.error.is_none() {
            side = side.child(tr!("Comparing with the plugin…"));
        }
        let mut body = div().flex().flex_1().min_h_0();
        if !dialog.backups.is_empty() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(230.))
                    .min_h_0()
                    .border_r_1()
                    .border_color(rgb(LINE))
                    .child(scrolled(
                        div()
                            .id("backup-list")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&dialog.list)
                            .child(list),
                        &dialog.list,
                    )),
            );
        }
        let mut buttons = bar()
            .justify_end()
            .child(close("restore-cancel", tr!("Cancel"), cx));
        let mut message = dialog.error.clone().map(|error| (error, true));
        if dialog
            .plan
            .as_ref()
            .is_some_and(|plan| !plan.changes.identical)
        {
            message = message.or(Some((
                tr!("This changes the plugin in the list, and can be undone. No file is written until you save it.").into(),
                false,
            )));
            buttons = buttons.child(primary("restore-picked").child(tr!("Restore")).on_click(
                cx.listener(|this, _, _, cx| {
                    this.restore_picked(cx);
                    cx.notify();
                }),
            ));
        }
        Some(
            modal(
                tr!("Restore a backup of {plugin}", plugin = dialog.plugin),
                close("restore-close", "✕", cx),
                body.child(side),
                modal_foot(message, buttons),
            )
            .track_focus(&dialog.focus)
            .on_key_down(cx.listener(
                |this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_restore(window);
                        cx.notify();
                    }
                },
            )),
        )
    }
}

/// What changes inside a record: each value now, and after restoring.
fn restored_values(record: &RestoredRecord) -> Vec<gpui::Div> {
    let row = || {
        div()
            .flex()
            .flex_none()
            .items_start()
            .gap_3()
            .pl_4()
            .py_1()
            .border_b_1()
            .border_color(rgb(ROW_LINE))
            .text_size(px(13.))
    };
    let wide = || div().flex_1().min_w_0();
    if record.values.is_empty() && record.more_values == 0 {
        return vec![row().child(note(tr!(
            "The same values; only the way they are stored in the file differs."
        )))];
    }
    let mut rows = Vec::new();
    if !record.values.is_empty() {
        rows.push(
            row()
                .bg(rgb(HINT))
                .text_color(rgb(MUTED))
                .child(cell(VALUE_FIELD).child(tr!("Field")))
                .child(wide().child(tr!("Now")))
                .child(wide().child(tr!("After restoring"))),
        );
    }
    rows.extend(record.values.iter().map(|value| {
        let (now, then) = (visible(&value.now), visible(&value.then));
        let name = tr!(
            "restores {field}: {now} → {then}",
            field = value.field,
            now = now,
            then = then
        );
        row()
            .debug_selector(move || on_screen(name))
            .child(cell(VALUE_FIELD).child(crate::language::reason(&value.field)))
            .child(wide().text_color(rgb(MUTED)).child(now))
            .child(wide().child(then))
    }));
    if record.more_values > 0 {
        let more = match record.more_values {
            1 => tr!("… and 1 more value").to_owned(),
            count => tr!("… and {count} more values", count = count),
        };
        rows.push(row().child(note(more)));
    }
    rows
}

fn restored_records(changes: &RestoreChanges, scroll: &gpui::ScrollHandle) -> gpui::Div {
    let mut table = div().flex().flex_col().w_full().pr_4();
    for record in &changes.records {
        let (what, color) = match record.what {
            RestoredAs::Removed => (tr!("Removed"), WARN),
            RestoredAs::Changed => (tr!("Changed"), INK),
            RestoredAs::Added => (tr!("Added"), PRIMARY),
        };
        table = table.child(
            div()
                .flex()
                .flex_none()
                .gap_2()
                .py_1()
                .border_b_1()
                .border_color(rgb(LINE))
                .child(cell(74.).text_color(rgb(color)).child(what))
                .child(cell(110.).child(record_name(record.signature)))
                .child(cell(74.).child(format!("{:08X}", record.form_id)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(record.editor_id.clone().unwrap_or_default()),
                ),
        );
        if record.what == RestoredAs::Changed {
            table = table.children(restored_values(record));
        }
    }
    let hidden = changes.removed + changes.changed + changes.added - changes.records.len();
    if hidden > 0 {
        table = table.child(note(tr!("… and {hidden} more", hidden = hidden)));
    }
    // Fills the space that is left, as the only part that can get long.
    div().flex().flex_col().flex_1().min_h_0().child(scrolled(
        div()
            .id("restored-records")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .child(table),
        scroll,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences_and_sizes_are_told_in_words() {
        assert_eq!(file_size(1023), "1023 bytes");
        assert_eq!(file_size(4201), "4.1 KB");
        assert_eq!(file_size(5 * 1_048_576), "5.0 MB");
        let mut changes = RestoreChanges {
            identical: false,
            header_differs: false,
            masters_now: vec!["a.esm".into()],
            masters_then: vec!["b.esm".into()],
            removed: 1,
            changed: 0,
            added: 2,
            records: vec![],
            replaced_edits: 1,
        };
        let lines = summary(&changes);
        assert_eq!(lines[0], "1 record removed: not in the backup");
        assert_eq!(lines[1], "2 records added back: only in the backup");
        assert!(lines[2].contains("from a.esm to b.esm"));
        assert!(lines[3].contains("your 1 change "));
        (changes.removed, changes.added, changes.replaced_edits) = (0, 0, 0);
        changes.masters_then.clone_from(&changes.masters_now);
        assert!(summary(&changes)[0].contains("order or grouping"));
        changes.header_differs = true;
        assert!(summary(&changes)[0].contains("file header"));
    }
}
