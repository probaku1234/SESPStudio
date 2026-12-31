//! The menu of a plugin row, and the window that checks for unused masters. The rules
//! live in `sesp-service`.
use super::{GAME_FILE_NOTE, kit::*};
use crate::language::tr;
use crate::*;
use gpui::{Pixels, Point};
use sesp_service::draft_export::{MasterAnalysis, MasterUse};

/// The check of one plugin, from the first look to the cleaned plugin.
pub(crate) struct MastersDialog {
    pub(crate) plugin: String,
    /// `None` while the plugin is being read.
    pub(crate) report: Option<MasterAnalysis>,
    pub(crate) error: Option<String>,
    focus: gpui::FocusHandle,
    scroll: gpui::ScrollHandle,
}

/// What a master is used for.
fn master_use(master: &MasterUse) -> String {
    let mut parts = Vec::new();
    if master.references > 0 {
        parts.push(tr!(
            "{references} references",
            references = master.references
        ));
    }
    if master.overrides > 0 {
        parts.push(tr!(
            "{overrides} overridden records",
            overrides = master.overrides
        ));
    }
    if !master.required_by.is_empty() {
        parts.push(tr!("needed by {a}", a = master.required_by.join(", ")));
    }
    if master.removable {
        tr!("Unused, can be removed").to_owned()
    } else if parts.is_empty() {
        tr!("No use found, kept while the check is incomplete").to_owned()
    } else {
        parts.join(" · ")
    }
}

impl ProofOfConcept {
    /// Right-click on a plugin row, or Actions above its header.
    pub(crate) fn open_plugin_menu(
        &mut self,
        name: String,
        position: Point<Pixels>,
        window: &mut Window,
    ) {
        if self.loading {
            return;
        }
        self.view.picks.menu = None;
        self.view.plugin_menu = Some((position, name));
        if let Some(focus) = &self.view.picks.focus {
            focus.focus(window);
        }
    }

    pub(crate) fn plugin_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (position, name) = self.view.plugin_menu.clone()?;
        let mut menu = menu_box().on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.view.plugin_menu = None;
            cx.notify();
        }));
        if let Some(focus) = &self.view.picks.focus {
            menu = menu.track_focus(focus).on_key_down(cx.listener(
                |this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.view.plugin_menu = None;
                        this.focus_fields(window);
                        cx.notify();
                    }
                },
            ));
        }
        let state = self.unsaved_state(&name);
        if state.is_some() || self.has_edits(&name) {
            let drop = match state {
                Some(sesp_service::SessionState::New) => tr!("Remove from the list"),
                _ => tr!("Discard changes"),
            };
            let (saved, dropped) = (name.clone(), name.clone());
            menu =
                menu.child(menu_item("menu-save-plugin", tr!("Save plugin")).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.open_save(Some(&saved), false, window, cx);
                        cx.notify();
                    }),
                ))
                .child(menu_item("menu-drop-plugin", drop).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let action = super::unsaved::UnsavedAction::Drop;
                        this.open_unsaved(dropped.clone(), action, window, cx);
                        cx.notify();
                    },
                )));
        }
        if sesp_service::is_game_file(&name) {
            let menu = menu.child(
                note(crate::language::text(GAME_FILE_NOTE))
                    .max_w(px(280.))
                    .px_3()
                    .py_1(),
            );
            return Some(menu_at(position, menu));
        }
        let restored = name.clone();
        let menu = menu.child(menu_item("menu-restore", tr!("Restore a backup")).on_click(
            cx.listener(move |this, _, window, cx| {
                let base = this.view.local_app_data.clone();
                this.open_restore(restored.clone(), base, window, cx);
                cx.notify();
            }),
        ));
        let menu = menu.child(
            menu_item("menu-check-masters", tr!("Check unused masters")).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.open_masters(name.clone(), window, cx);
                    cx.notify();
                },
            )),
        );
        Some(menu_at(position, menu))
    }

    /// Open the window and start the check.
    pub(crate) fn open_masters(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view.plugin_menu = None;
        let Some(root) = self.data_root.clone() else {
            return;
        };
        if self.loading {
            return;
        }
        let focus = cx.focus_handle();
        focus.focus(window);
        self.export_plan = None;
        self.export_destination = None;
        self.view.masters = Some(MastersDialog {
            plugin: name.clone(),
            report: None,
            error: None,
            focus,
            scroll: Default::default(),
        });
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        let before = self
            .inspection
            .replace(tr!("Checking which masters are used…").into());
        let task = cx.background_executor().spawn(async move {
            sesp_service::draft_export::analyze_masters(&root, &name, &cancel)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                this.inspection = before;
                let stopped = this.cancelled.load(Ordering::Relaxed);
                if let Some(dialog) = &mut this.view.masters {
                    match result {
                        _ if stopped => dialog.error = Some(tr!("Cancelled.").into()),
                        Ok(report) => dialog.report = Some(report),
                        Err(error) => {
                            dialog.error = Some(tr!(
                                "Cannot check masters: {error}",
                                error = crate::language::reason(&error)
                            ))
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Close the window. A running step is cancelled, and nothing is written.
    pub(crate) fn close_masters(&mut self, window: &mut Window) {
        if self.view.masters.take().is_none() {
            return;
        }
        if self.loading {
            self.cancelled.store(true, Ordering::Relaxed);
        }
        if self.export_plan.take().is_some() {
            self.inspection = Some(tr!("Master check closed; nothing was written.").into());
        }
        self.export_destination = None;
        self.focus_fields(window);
    }

    /// Prepare the plugin without its unused masters, for review in the same window.
    pub(crate) fn prepare_master_cleanup(&mut self, cx: &mut Context<Self>) {
        let (Some(root), Some(dialog)) = (self.data_root.clone(), &mut self.view.masters) else {
            return;
        };
        let name = dialog.plugin.clone();
        if self.loading
            || self
                .draft_workspace
                .all_edits()
                .iter()
                .any(|edit| edit.source().plugin.name.eq_ignore_ascii_case(&name))
        {
            return;
        }
        dialog.error = None;
        let revision = self.draft_workspace.revision();
        self.export_plan = None;
        self.export_destination = None;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing and checking the plugin…").into());
        let task = cx.background_executor().spawn(async move {
            sesp_service::draft_export::prepare_master_cleanup(&root, &name, revision, &cancel)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                let stopped = this.cancelled.load(Ordering::Relaxed);
                match (&mut this.view.masters, result) {
                    (None, _) => this.inspection = Some(tr!("Cleanup cancelled.").into()),
                    (Some(dialog), _) if stopped => dialog.error = Some(tr!("Cancelled.").into()),
                    (Some(_), Ok(plan)) => {
                        this.export_plan = Some(Arc::new(plan));
                        this.inspection = Some(tr!("Prepared; nothing has changed yet.").into());
                    }
                    (Some(dialog), Err(error)) => {
                        dialog.error = Some(tr!(
                            "Cannot clean masters: {error}",
                            error = crate::language::reason(&error)
                        ));
                        this.inspection = Some(tr!("The plugin could not be prepared.").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn masters_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let dialog = self.view.masters.as_ref()?;
        let close = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            btn(id)
                .child(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_masters(window);
                    cx.notify();
                }))
        };
        let mut body = div().flex().flex_col().gap_3().px_5().py_4();
        let mut buttons = bar().justify_end();
        let mut heading = tr!("Unused masters in {plugin}", plugin = dialog.plugin);
        let mut message = dialog.error.clone().map(|error| (error, true));
        if let Some(plan) = &self.export_plan {
            heading = tr!(
                "Review: remove unused masters from {plugin}",
                plugin = dialog.plugin
            );
            body = body.child(tr!(
                "Masters to remove: {a}",
                a = plan.removed_masters().join(", ")
            ));
            for (name, old, new) in plan.reference_slot_map() {
                body = body.child(note(tr!(
                    "{name}: FormIDs that start with {old} will start with {new}.",
                    name = name,
                    old = format!("{:02X}", old),
                    new = format!("{:02X}", new)
                )));
            }
            if let Some((old, new)) = plan.shifted_self_slot() {
                body = body.child(note(tr!("This plugin's own FormIDs will start with {new} instead of {old}. Its links are updated.", new = format!("{:02X}", new), old = format!("{:02X}", old))));
            }
            body = body.child(note(
                tr!("A master can also be listed only to control load order; check that before using the result."),
            ));
            body = body.child(note(
                tr!("This changes the plugin in the list, and can be undone. No file is written until you save it."),
            ));
            if message.is_none() {
                message = self.inspection.clone().map(|text| (text, false));
            }
            if !self.loading {
                buttons = buttons
                    .child(btn("masters-back").child(tr!("Back")).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.export_plan = None;
                            this.export_destination = None;
                            cx.notify();
                        },
                    )))
                    .child(
                        primary("masters-save")
                            .child(tr!("Remove unused masters"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let plan = this.export_plan.as_ref();
                                let note = plan.map(|plan| {
                                    let removed = plan.removed_masters().join(", ");
                                    tr!(
                                        "Removed unused masters from {a}: {removed}",
                                        a = plan.name(),
                                        removed = removed
                                    )
                                });
                                this.apply_prepared(note.unwrap_or_default(), cx);
                                cx.notify();
                            })),
                    );
            }
        } else if let Some(report) = &dialog.report {
            body = body.child(master_report(report));
            buttons = buttons.child(close("masters-cancel", tr!("Close"), cx));
            if report.blockers.is_empty() && !report.removable().is_empty() {
                let unsaved = self.has_edits(&dialog.plugin);
                if self.loading {
                    message = Some((tr!("Preparing…").into(), false));
                } else if unsaved {
                    message = Some((
                        tr!("This plugin has unsaved changes, which this cannot include. Save or discard them first.")
                            .into(),
                        true,
                    ));
                }
                let mut preview = primary("masters-preview").child(tr!("Preview"));
                if self.loading || unsaved {
                    preview = preview.opacity(DISABLED).cursor_default();
                } else {
                    preview = preview.on_click(cx.listener(|this, _, _, cx| {
                        this.prepare_master_cleanup(cx);
                        cx.notify();
                    }));
                }
                buttons = buttons.child(preview);
            }
        } else {
            if message.is_none() {
                body = body.child(tr!("Checking which masters are used…"));
            }
            buttons = buttons.child(close("masters-cancel", tr!("Close"), cx));
        }
        let body = scrolled(
            div()
                .id("masters-body")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&dialog.scroll)
                .child(body),
            &dialog.scroll,
        );
        Some(
            modal(
                heading,
                close("masters-close", "✕", cx),
                body,
                modal_foot(message, buttons),
            )
            .track_focus(&dialog.focus)
            .on_key_down(cx.listener(
                |this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_masters(window);
                        cx.notify();
                    }
                },
            )),
        )
    }
}

/// Every master with its use, and what follows from it.
fn master_report(report: &MasterAnalysis) -> gpui::Div {
    let body = div().flex().flex_col().gap_3();
    if report.masters.is_empty() {
        return body.child(tr!("This plugin has no masters."));
    }
    let result = if !report.blockers.is_empty() {
        tr!("Nothing can be removed: some references cannot be checked.").to_owned()
    } else {
        match report.removable().len() {
            0 => tr!("Every master is needed.").to_owned(),
            1 => tr!("1 master is unused.").to_owned(),
            count => tr!("{count} masters are unused.", count = count),
        }
    };
    let line = || div().flex().gap_3().px_3().py_1();
    let mut table = div()
        .flex()
        .flex_col()
        .border_1()
        .border_color(rgb(LINE))
        .rounded_md()
        .child(
            line()
                .bg(rgb(HEAD))
                .text_size(px(12.))
                .text_color(rgb(MUTED))
                .child(div().flex_1().min_w_0().child(tr!("Master")))
                .child(div().flex_1().min_w_0().child(tr!("Used for"))),
        );
    for master in &report.masters {
        table = table.child(
            line()
                .border_t_1()
                .border_color(rgb(ROW_LINE))
                .child(div().flex_1().min_w_0().child(master.name.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(master.removable, |text| text.text_color(rgb(WARN)))
                        .child(master_use(master)),
                ),
        );
    }
    body.child(div().font_weight(gpui::FontWeight::BOLD).child(result))
        .child(table)
        .children(report.blockers.iter().map(|blocker| {
            note(tr!(
                "Cannot be checked: {blocker}",
                blocker = crate::language::reason(blocker)
            ))
        }))
}
