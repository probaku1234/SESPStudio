//! Plugins with unsaved content: new ones, and files that records were copied into.
//! Keeps the plugin list in step with the session, and shows the windows that drop one.
//! The rules live in `sesp-service`.
use super::kit::*;
use crate::language::tr;
use crate::*;
use sesp_service::{SessionPlugin, SessionState, draft_export};
use std::collections::BTreeSet;

/// How a plugin line of the start page ends while the plugin has no file.
pub(crate) const NOT_SAVED: &str = "[not saved]";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnsavedAction {
    /// One plugin.
    Drop,
    /// Every change of the session; the dialog has no plugin name.
    DropAll,
}

pub(crate) struct UnsavedDialog {
    pub(crate) name: String,
    pub(crate) action: UnsavedAction,
    state: Option<SessionState>,
    pub(crate) error: Option<String>,
    focus: gpui::FocusHandle,
}

fn list_line(new: &SessionPlugin, ending: &str) -> String {
    tr!(
        "{name}: flags 0x{flags}, {masters} masters {ending}",
        name = new.plugin.name,
        flags = format!("{:08X}", new.flags),
        masters = new.plugin.masters.len(),
        ending = ending
    )
}

impl ProofOfConcept {
    pub(crate) fn unsaved_state(&self, name: &str) -> Option<SessionState> {
        sesp_service::session_state(self.data_root.as_ref()?, name)
    }

    /// Listed plugins with content that is not in a file.
    pub(crate) fn unsaved_names(&self) -> Vec<String> {
        let names = self.plugins.iter().map(|plugin| plugin.name.clone());
        names
            .filter(|name| self.unsaved_state(name).is_some())
            .collect()
    }

    pub(crate) fn has_edits(&self, name: &str) -> bool {
        self.draft_workspace
            .all_edits()
            .iter()
            .any(|edit| edit.source().plugin.name.eq_ignore_ascii_case(name))
    }

    /// The same for one plugin.
    pub(crate) fn changes_of(&self, name: &str) -> usize {
        let edits = self.draft_workspace.all_edits().into_iter();
        let edits = edits.filter(|edit| edit.source().plugin.name.eq_ignore_ascii_case(name));
        let steps = self.draft_workspace.plugin_steps();
        let steps = steps.filter(|step| step.name.eq_ignore_ascii_case(name));
        edits.count()
            + steps
                .map(|step| 1 + step.included_edits().count())
                .sum::<usize>()
    }

    /// Edits and whole-plugin steps that would be lost without saving.
    pub(crate) fn change_count(&self) -> usize {
        let steps = self.draft_workspace.plugin_steps();
        self.draft_workspace.len()
            + steps
                .map(|step| 1 + step.included_edits().count())
                .sum::<usize>()
    }

    pub(crate) fn has_unsaved_work(&self) -> bool {
        !self.draft_workspace.is_empty() || !self.unsaved_names().is_empty()
    }

    fn set_list_line(&mut self, name: &str, line: Option<String>) {
        let at = self.lines.iter().skip(3).position(|line| {
            line.split_once(": ")
                .is_some_and(|(listed, _)| listed.eq_ignore_ascii_case(name))
        });
        match (at.map(|at| at + 3), line) {
            (Some(at), Some(line)) => self.lines[at] = line,
            (Some(at), None) => {
                self.lines.remove(at);
            }
            (None, Some(line)) => {
                // The first three lines describe the directory, not plugins.
                self.lines.resize(self.lines.len().max(3), String::new());
                self.lines.push(line);
            }
            (None, None) => {}
        }
    }

    /// Make the prepared plugin the current one, as one step that can be undone.
    pub(crate) fn apply_prepared(&mut self, note: String, cx: &mut Context<Self>) {
        let (Some(root), Some(plan)) = (self.data_root.clone(), self.export_plan.clone()) else {
            return;
        };
        if self.loading {
            return;
        }
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Changing {a}…", a = plan.name()));
        let (task_root, task_plan) = (root.clone(), Arc::clone(&plan));
        let task = cx
            .background_executor()
            .spawn(async move { draft_export::check_for_session(&task_root, &task_plan, &cancel) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                let result =
                    result.and_then(|()| this.draft_workspace.apply_plan(&root, &plan, note));
                match result {
                    Ok(new) => {
                        let name = new.plugin.name;
                        this.export_plan = None;
                        this.sync_unsaved(Some(name.clone()), cx);
                        this.inspection =
                            Some(tr!("{name} changed. It is not saved yet.", name = name));
                    }
                    Err(error) => {
                        let error = tr!(
                            "Nothing changed: {error}",
                            error = crate::language::reason(&error)
                        );
                        if let Some(dialog) = &mut this.view.copy {
                            dialog.error = Some(error.clone());
                        }
                        if let Some(dialog) = &mut this.view.masters {
                            dialog.error = Some(error.clone());
                        }
                        this.inspection = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Bring the plugin list and the open plugin in step with the session, after content
    /// changed, was undone, saved or dropped. `open` is shown afterwards.
    pub(crate) fn sync_unsaved(&mut self, open: Option<String>, cx: &mut Context<Self>) {
        self.sync_plugins(Vec::new(), open, cx);
    }

    /// The same when the files of `saved` were written as well.
    pub(crate) fn sync_plugins(
        &mut self,
        saved: Vec<String>,
        open: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.data_root.clone() else {
            return;
        };
        let now = sesp_service::session_versions(&root);
        let seen = std::mem::take(&mut self.view.session_seen);
        let saved: BTreeSet<String> = saved.iter().map(|name| name.to_lowercase()).collect();
        let names: BTreeSet<&String> = now.keys().chain(seen.keys()).chain(&saved).collect();
        let changed: Vec<String> = names
            .into_iter()
            .filter(|name| saved.contains(*name) || now.get(*name) != seen.get(*name))
            .cloned()
            .collect();
        self.view.session_seen = now;
        if changed.is_empty() {
            return;
        }
        let unsaved = sesp_service::session_plugins(&root).unwrap_or_default();
        for name in &changed {
            let new = unsaved
                .iter()
                .find(|new| new.plugin.name.eq_ignore_ascii_case(name));
            match new {
                Some(new) => self.list_unsaved(new.clone()),
                None => self.list_stored(&root, name),
            }
        }
        let is_changed = |name: &String| changed.contains(&name.to_lowercase());
        let shown = self.inspected_name.clone().filter(is_changed);
        if shown.is_none() && open.is_none() {
            self.refresh_trees(&changed, cx);
            return;
        }
        // Going through the history or the changes should not leave those tabs.
        let tab = matches!(self.browser, BrowserView::Drafts | BrowserView::History);
        self.view.tab_wanted = (tab && open.is_none()).then_some(self.browser);
        let record = self.open_record_id().filter(|_| open.is_none());
        self.forget_open_plugin();
        let listed = |name: &String| self.draft_source_is_selected(name);
        let next = open.or(shown).filter(listed);
        let others: Vec<String> = changed
            .into_iter()
            .filter(|name| {
                !next
                    .as_ref()
                    .is_some_and(|next| next.eq_ignore_ascii_case(name))
            })
            .collect();
        self.refresh_trees(&others, cx);
        match next {
            Some(name) => {
                self.open_plugin(name, cx);
                self.view.record_wanted = record;
            }
            None if self.targets.is_empty() => self.browser = BrowserView::Plugins,
            None => self.browser = BrowserView::Types,
        }
    }

    /// Type and FormID of the open record, to find it again.
    fn open_record_id(&self) -> Option<([u8; 4], u32)> {
        self.details.as_ref()?;
        let location = self.current_location.as_ref()?;
        let mut types = self.inspected.as_ref()?.types.iter();
        let kind = types.find(|kind| kind.records.contains(location))?;
        Some((kind.signature, location.raw_form_id))
    }

    fn list_unsaved(&mut self, new: SessionPlugin) {
        let name = new.plugin.name.clone();
        if new.state == SessionState::New {
            self.set_list_line(&name, Some(list_line(&new, NOT_SAVED)));
        }
        let mut plugins = self.plugins.iter_mut();
        match plugins.find(|plugin| plugin.name.eq_ignore_ascii_case(&name)) {
            Some(plugin) => *plugin = new.plugin,
            None => self.plugins.push(new.plugin),
        }
        if !self.draft_source_is_selected(&name)
            && let Ok(targets) =
                sesp_service::propose_target_change(&self.plugins, &self.targets, &name, true)
        {
            self.targets = targets;
        }
    }

    /// The session no longer has its own content: show the file, or nothing without one.
    fn list_stored(&mut self, root: &Path, name: &str) {
        let same = |listed: &str| listed.eq_ignore_ascii_case(name);
        let Some(at) = self.plugins.iter().position(|plugin| same(&plugin.name)) else {
            return;
        };
        let listed = self.plugins[at].name.clone();
        let stored = std::fs::File::open(root.join(&listed))
            .and_then(|file| sesp_service::read_plugin(listed.clone(), file));
        match stored {
            Ok((_, plugin)) => {
                self.plugins[at] = plugin;
                let mut lines = self.lines.iter();
                let line = lines.find(|line| {
                    line.ends_with(NOT_SAVED)
                        && line.split_once(": ").is_some_and(|(it, _)| same(it))
                });
                if let Some(line) = line.map(|line| line.replace(NOT_SAVED, "[new file]")) {
                    self.set_list_line(&listed, Some(line));
                }
            }
            Err(_) => {
                self.plugins.remove(at);
                self.targets.retain(|target| !same(target));
                self.set_list_line(&listed, None);
            }
        }
    }

    /// Ask before writing or dropping unsaved work.
    pub(crate) fn open_unsaved(
        &mut self,
        name: String,
        action: UnsavedAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view.plugin_menu = None;
        let state = self.unsaved_state(&name);
        let changed = state.is_some() || self.has_edits(&name);
        if self.loading || (!changed && action != UnsavedAction::DropAll) {
            return;
        }
        let focus = cx.focus_handle();
        focus.focus(window);
        self.view.unsaved = Some(UnsavedDialog {
            name,
            action,
            state,
            error: None,
            focus,
        });
    }

    pub(crate) fn close_unsaved(&mut self, window: &mut Window) {
        if self.view.unsaved.take().is_some() {
            self.focus_fields(window);
        }
    }

    /// Drop unsaved content for good, with its edits and undo steps.
    pub(crate) fn drop_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some(dialog)) = (self.data_root.clone(), &mut self.view.unsaved) else {
            return;
        };
        if self.loading {
            return;
        }
        let name = dialog.name.clone();
        let forgotten = match dialog.action {
            UnsavedAction::Drop => {
                if dialog.state.is_some()
                    && let Err(error) = sesp_service::discard_session_plugin(&root, &name)
                {
                    dialog.error = Some(crate::language::reason(&error));
                    return;
                }
                self.draft_workspace.forget_plugin(&name)
            }
            UnsavedAction::DropAll => {
                sesp_service::discard_session(&root);
                self.draft_workspace.discard_all()
            }
        };
        self.leave_prepared_work();
        self.view.unsaved = None;
        self.focus_fields(window);
        self.sync_unsaved(None, cx);
        self.inspection = Some(match forgotten {
            Ok(()) if name.is_empty() => tr!("All changes discarded. No file was changed.").into(),
            Ok(()) => tr!(
                "Changes to {name} dropped. No file was changed.",
                name = name
            ),
            Err(error) => tr!(
                "Edits could not be cleared: {error}",
                error = crate::language::reason(&error)
            ),
        });
    }

    /// What a plugin's unsaved content consists of, in one line per step.
    pub(crate) fn unsaved_steps(&self, name: &str) -> Vec<String> {
        let steps = self.draft_workspace.plugin_steps();
        steps
            .filter(|step| step.name.eq_ignore_ascii_case(name))
            .map(|step| match step.included_edits().count() {
                0 => step.note.clone(),
                1 => tr!("{note} (with 1 earlier edit)", note = step.note),
                count => tr!(
                    "{note} (with {count} earlier edits)",
                    note = step.note,
                    count = count
                ),
            })
            .collect()
    }

    pub(crate) fn unsaved_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let dialog = self.view.unsaved.as_ref()?;
        let name = &dialog.name;
        let is_new = dialog.state == Some(SessionState::New);
        let close = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            btn(id)
                .child(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_unsaved(window);
                    cx.notify();
                }))
        };
        let drop = |label: &'static str, cx: &mut Context<Self>| {
            primary("unsaved-drop")
                .child(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.drop_unsaved(window, cx);
                    cx.notify();
                }))
        };
        let mut body = div().flex().flex_col().gap_3().px_5().py_4();
        let mut buttons = bar().justify_end();
        let message = dialog.error.clone().map(|error| (error, true));
        let heading;
        if dialog.action == UnsavedAction::DropAll {
            heading = tr!("Discard all changes?").to_owned();
            body = body
                .child(tr!("This drops every change of this session, and cannot be undone. No file is changed."))
                .child(note(tr!("Not saved: {a}", a = self.unsaved_names().join(", "))));
            buttons = buttons
                .child(close("unsaved-cancel", tr!("Cancel"), cx))
                .child(drop(tr!("Discard all changes"), cx));
        } else {
            let (question, text, label) = if is_new {
                (
                    tr!("Remove {name}?", name = name),
                    tr!(
                        "This plugin was never saved. Removing it drops its records and edits, and cannot be undone. No file is changed."
                    ),
                    tr!("Remove"),
                )
            } else {
                (
                    tr!("Discard changes to {name}?", name = name),
                    tr!(
                        "The plugin is then as in its file again. This drops its edits and the steps below, and cannot be undone. No file is changed."
                    ),
                    tr!("Discard changes"),
                )
            };
            heading = question;
            body = body.child(text);
            if !is_new {
                body = body.children(self.unsaved_steps(name).into_iter().map(note));
            }
            buttons = buttons
                .child(close("unsaved-cancel", tr!("Cancel"), cx))
                .child(drop(label, cx));
        }
        Some(
            small_modal(
                heading,
                close("unsaved-close", "✕", cx),
                body,
                modal_foot(message, buttons),
            )
            .track_focus(&dialog.focus)
            .on_key_down(cx.listener(
                |this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_unsaved(window);
                        cx.notify();
                    }
                },
            )),
        )
    }
}
