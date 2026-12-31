//! The window where the user approves or rejects what an AI app suggests. Checking and
//! applying belong to `sesp-service`.
use super::kit::*;
use crate::language::tr;
use crate::*;
use sesp_ipc::{Action, SuggestedChange, SuggestedCopy};
use sesp_service::query::{
    View,
    suggest::{
        Approved, ApprovedCopy, Change, Checked, CheckedCopy, Checker, CopiedAs, Copy, Inbox,
        RecordRef, Refused, Suggestion, To, What,
    },
};
use std::sync::{Mutex, MutexGuard, PoisonError};

const NEXT: &str = "Nothing is changed yet. Tell the user to click \"Review suggestions\" at the top of SESPstudio. `list_suggestions` says what they decided.";

/// Shared with the thread that answers AI apps, which adds suggestions.
#[derive(Clone, Default)]
pub(crate) struct Suggestions {
    pub(crate) inbox: Arc<Mutex<Inbox>>,
    checker: Arc<Checker>,
}

pub(crate) struct ReviewDialog {
    error: Option<String>,
    focus: gpui::FocusHandle,
    scroll: gpui::ScrollHandle,
}

fn change(it: SuggestedChange) -> Result<Change, String> {
    let record = it.record.map(|record| RecordRef {
        plugin: record.plugin,
        form_id: record.form_id,
    });
    let to = match (it.action, it.value, record) {
        (Action::Set, Some(value), None) => To::Value(value),
        (Action::Set, None, Some(record)) => To::Record(record),
        (Action::Add, None, Some(record)) => To::AddKeyword(record),
        (Action::Remove, None, Some(record)) => To::RemoveKeyword(record),
        (Action::Set, ..) => return Err("give either `value` or `record`".into()),
        _ => return Err("adding and removing need `record` and no `value`".into()),
    };
    Ok(Change {
        record: RecordRef {
            plugin: it.plugin,
            form_id: it.form_id,
        },
        field: it.field,
        number: it.number.unwrap_or(1),
        entry: it.entry,
        part: it.part,
        to,
    })
}

/// Suggestions that are applied together: values in one go, and each copy alone, because
/// it changes the plugin that later ones are made against.
enum Step {
    Values(Vec<(u32, (Change, Checked))>),
    Copy(u32, Box<(Copy, CheckedCopy)>),
}

enum Ready {
    Values(Approved),
    Copy(Result<Box<ApprovedCopy>, Box<Refused>>),
}

fn steps(suggestions: Vec<Suggestion>) -> Vec<Step> {
    let mut steps = Vec::new();
    for it in suggestions {
        match (it.what, steps.last_mut()) {
            (What::Value(change, seen), Some(Step::Values(values))) => {
                values.push((it.id, (change, seen)));
            }
            (What::Value(change, seen), _) => {
                steps.push(Step::Values(vec![(it.id, (change, seen))]));
            }
            (What::Copy(copy, seen), _) => {
                steps.push(Step::Copy(it.id, Box::new((copy, seen))));
            }
        }
    }
    steps
}

impl Step {
    fn ids(&self) -> Vec<u32> {
        match self {
            Self::Values(values) => values.iter().map(|value| value.0).collect(),
            Self::Copy(id, ..) => vec![*id],
        }
    }

    fn prepare(
        self,
        checker: &Checker,
        view: &View,
        cancel: &AtomicBool,
    ) -> std::io::Result<Ready> {
        Ok(match self {
            Self::Values(values) => {
                let values: Vec<_> = values.into_iter().map(|value| value.1).collect();
                Ready::Values(checker.approve(view, &values, cancel)?)
            }
            Self::Copy(_, copy) => {
                let ready = checker.approve_copy(view, &copy.0, &copy.1, cancel)?;
                Ready::Copy(ready.map(Box::new))
            }
        })
    }
}

impl Suggestions {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Check what an AI app suggests and keep it for the user. Runs on its own thread.
    pub(crate) fn suggest(
        &self,
        view: &View,
        reason: &str,
        changes: Vec<SuggestedChange>,
        stop: &AtomicBool,
    ) -> std::io::Result<serde_json::Value> {
        let changes = changes.into_iter().enumerate().map(|(at, it)| {
            change(it).map_err(|error| std::io::Error::other(format!("change {}: {error}", at + 1)))
        });
        let changes = changes.collect::<std::io::Result<Vec<_>>>()?;
        let checked = self.checker.check(view, &changes, stop)?;
        let shown = serde_json::to_value(&checked)?;
        let pairs = changes.into_iter().zip(checked);
        let suggested = pairs.map(|(change, seen)| What::Value(change, seen));
        let ids = self.lock().add(&view.root, reason, suggested.collect())?;
        Ok(serde_json::json!({
            "ids": ids,
            "changes": shown,
            "next": NEXT,
        }))
    }

    /// The same for copying records.
    pub(crate) fn suggest_copy(
        &self,
        view: &View,
        reason: &str,
        copy: SuggestedCopy,
        stop: &AtomicBool,
    ) -> std::io::Result<serde_json::Value> {
        let records = copy.records.into_iter();
        let copy = Copy {
            from: copy.from,
            records: records
                .map(|(form_id, new_editor_id)| CopiedAs {
                    form_id,
                    new_editor_id,
                })
                .collect(),
            into: copy.into,
            new_plugin: copy.new_plugin.then_some(copy.light),
            overrides: copy.overrides,
        };
        let checked = self.checker.check_copy(view, &copy, stop)?;
        let shown = serde_json::to_value(&checked)?;
        let suggested = vec![What::Copy(copy, checked)];
        let ids = self.lock().add(&view.root, reason, suggested)?;
        Ok(serde_json::json!({ "ids": ids, "copy": shown, "next": NEXT }))
    }
}

impl ProofOfConcept {
    /// Suggestions belong to the Data directory they were made for.
    pub(crate) fn sync_suggestions(&mut self) {
        let root = self.data_root.clone().unwrap_or_default();
        self.view.suggestions.lock().open(&root);
    }

    pub(crate) fn open_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let focus = cx.focus_handle();
        focus.focus(window);
        self.view.review = Some(ReviewDialog {
            error: None,
            focus,
            scroll: Default::default(),
        });
    }

    /// Whatever was not decided keeps waiting.
    pub(crate) fn close_review(&mut self, window: &mut Window) {
        if !self.loading && self.view.review.take().is_some() {
            self.focus_fields(window);
        }
    }

    pub(crate) fn reject_suggestions(&mut self, ids: &[u32]) {
        if self.loading {
            return;
        }
        let mut inbox = self.view.suggestions.lock();
        for id in ids {
            inbox.reject(*id);
        }
    }

    /// Check the shown suggestions once more and make them part of the session, in order.
    pub(crate) fn approve_suggestions(&mut self, shown: Vec<Suggestion>, cx: &mut Context<Self>) {
        if self.loading || shown.is_empty() {
            return;
        }
        self.leave_prepared_work();
        self.review_error(None);
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Checking the approved suggestions…").into());
        let checker = Arc::clone(&self.view.suggestions.checker);
        cx.spawn(async move |view, cx| {
            let mut counts = (0, 0);
            for step in steps(shown) {
                // Each step starts from what the one before it left.
                let Ok(now) = view.update(cx, |this, _| this.view_for_approval()) else {
                    return;
                };
                let ids = step.ids();
                let done = match now {
                    Ok(now) => {
                        let (checker, cancel) = (Arc::clone(&checker), Arc::clone(&cancel));
                        let task = cx
                            .background_executor()
                            .spawn(async move { step.prepare(&checker, &now, &cancel) });
                        task.await
                    }
                    Err(error) => Err(error),
                };
                let Ok(count) = view.update(cx, |this, _| this.finish_step(&ids, done)) else {
                    return;
                };
                counts.0 += count;
                counts.1 += ids.len();
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
            }
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                this.inspection = Some(match counts.0 {
                    0 => tr!("No suggestion was applied.").into(),
                    1 => tr!("Approved 1 suggestion, not saved yet. Undo can take it back.").into(),
                    done => {
                        tr!(
                            "Approved {done} suggestions, not saved yet. Undo can take them back.",
                            done = done
                        )
                    }
                });
                if counts.0 < counts.1
                    && let Some(dialog) = &mut this.view.review
                {
                    let error = tr!("Some suggestions could not be applied.");
                    dialog.error.get_or_insert_with(|| error.into());
                }
                let status = this.inspection.clone();
                this.sync_unsaved(None, cx);
                // Reading a changed plugin again would replace the message.
                if !this.loading {
                    this.inspection = status;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The session as it is now, with plugins that an earlier step made.
    fn view_for_approval(&self) -> std::io::Result<View> {
        let root = self.data_root.clone().unwrap_or_default();
        let plugins = self.open_plugins().plugins.into_iter();
        let mut plugins: Vec<_> = plugins.map(|plugin| plugin.name).collect();
        for new in sesp_service::session_plugins(&root)? {
            if !plugins.contains(&new.plugin.name) {
                plugins.push(new.plugin.name);
            }
        }
        Ok(View {
            root,
            plugins,
            edits: self.draft_workspace.session_edits()?,
        })
    }

    /// Take over a prepared step and return how many of its suggestions were applied.
    fn finish_step(&mut self, ids: &[u32], ready: std::io::Result<Ready>) -> usize {
        let root = self.data_root.clone().unwrap_or_default();
        let applied = ready.and_then(|ready| match ready {
            Ready::Values(mut approved) => {
                let results = std::mem::take(&mut approved.results);
                self.draft_workspace.apply_approved(approved)?;
                let mut inbox = self.view.suggestions.lock();
                for (id, result) in ids.iter().zip(&results) {
                    inbox.settle(*id, result);
                }
                Ok(results.iter().filter(|result| result.is_ok()).count())
            }
            Ready::Copy(Ok(copy)) => {
                let note = copy.shown.summary();
                self.draft_workspace.apply_plan(&root, &copy.plan, note)?;
                self.view.suggestions.lock().copied(ids[0], copy.shown);
                Ok(1)
            }
            Ready::Copy(Err(refused)) => {
                let mut inbox = self.view.suggestions.lock();
                inbox.settle(ids[0], &Err(*refused));
                Ok(0)
            }
        });
        applied.unwrap_or_else(|error| {
            self.review_error(Some(crate::language::reason(&error)));
            0
        })
    }

    fn review_error(&mut self, error: Option<String>) {
        if let Some(dialog) = &mut self.view.review {
            dialog.error = error;
        }
    }

    /// Shown in the top bar while something waits.
    pub(crate) fn review_badge(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        let waiting = self.view.suggestions.lock().waiting().count();
        (waiting > 0).then(|| {
            named("review-suggestions")
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgb(ATTENTION))
                .text_size(px(12.))
                .text_color(rgb(INK))
                .font_weight(gpui::FontWeight::BOLD)
                .cursor_pointer()
                .child(tr!("Review suggestions ({waiting})", waiting = waiting))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_review(window, cx);
                    cx.notify();
                }))
        })
    }

    pub(crate) fn review_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let dialog = self.view.review.as_ref()?;
        let waiting: Vec<_> = self.view.suggestions.lock().waiting().cloned().collect();
        let close = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            btn(id)
                .child(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_review(window);
                    cx.notify();
                }))
        };
        let mut list = div().flex().flex_col().w_full().px_5().py_3();
        if waiting.is_empty() {
            list = list.child(
                tr!("Nothing is left to review. Approved changes are in the Changes tab, where you can check, undo and save them."),
            );
        } else {
            list = list.child(note(
                tr!("An AI app suggests this. Nothing changes until you approve it, and nothing is saved until you save it."),
            ));
        }
        let mut batch = None;
        for item in &waiting {
            if batch != Some(item.batch) {
                batch = Some(item.batch);
                list = list.child(
                    div()
                        .mt_3()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(rgb(HINT))
                        .child(note(tr!("Reason given by the AI app")))
                        .child(visible(&item.reason)),
                );
            }
            list = list.child(self.suggestion_row(item, cx));
        }
        let mut message = dialog.error.clone().map(|error| (error, true));
        let mut buttons = bar().justify_end();
        if self.loading {
            message = Some((tr!("Checking…").into(), false));
        } else if waiting.is_empty() {
            buttons = buttons.child(close("review-done", tr!("Close"), cx));
        } else {
            let ids: Vec<_> = waiting.iter().map(|it| it.id).collect();
            let count = waiting.len();
            buttons = buttons
                .child(close("review-later", tr!("Decide later"), cx))
                .child(
                    btn("reject-all")
                        .child(tr!("Reject all"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.reject_suggestions(&ids);
                            cx.notify();
                        })),
                )
                .child(
                    primary("approve-all")
                        .child(tr!("Approve all ({count})", count = count))
                        // Only what is on screen now, not what may arrive meanwhile.
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.approve_suggestions(waiting.clone(), cx);
                            cx.notify();
                        })),
                );
        }
        let body = div().flex_1().min_h_0().flex().flex_col().child(scrolled(
            div()
                .id("review-list")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&dialog.scroll)
                .child(list),
            &dialog.scroll,
        ));
        Some(
            modal(
                tr!("Review suggestions"),
                close("review-close", "✕", cx),
                body,
                modal_foot(message, buttons),
            )
            .track_focus(&dialog.focus)
            .on_key_down(cx.listener(
                |this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_review(window);
                        cx.notify();
                    }
                },
            )),
        )
    }

    fn suggestion_row(&self, item: &Suggestion, cx: &mut Context<Self>) -> gpui::Div {
        let id = item.id;
        let text = match &item.what {
            What::Value(_, shown) => value_text(shown),
            What::Copy(_, shown) => copy_text(shown),
        }
        .children(item.problem.clone().map(warn_note));
        let approved = item.clone();
        let mut buttons = bar().flex_none();
        if !self.loading {
            buttons = buttons
                .child(
                    btn(("reject", id as usize))
                        .child(tr!("Reject"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.reject_suggestions(&[id]);
                            cx.notify();
                        })),
                )
                .child(
                    primary(("approve", id as usize))
                        .child(tr!("Approve"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.approve_suggestions(vec![approved.clone()], cx);
                            cx.notify();
                        })),
                );
        }
        div()
            .flex()
            .items_center()
            .gap_4()
            .py_3()
            .border_b_1()
            .border_color(rgb(ROW_LINE))
            .child(text)
            .child(buttons)
    }
}

fn bold(text: impl Into<gpui::SharedString>) -> gpui::Div {
    div().font_weight(gpui::FontWeight::BOLD).child(text.into())
}

fn text_column() -> gpui::Div {
    div().flex_1().min_w_0().flex().flex_col().gap_1()
}

fn value_text(shown: &Checked) -> gpui::Div {
    let line = |label: &'static str, value: &str| {
        div()
            .flex()
            .gap_2()
            .child(div().w(px(40.)).flex_none().pt(px(2.)).child(note(label)))
            .child(div().flex_1().min_w_0().child(match value {
                "" => tr!("(empty)").to_owned(),
                value => visible(value),
            }))
    };
    text_column()
        .child(
            bar()
                .child(bold(shown.record.clone()))
                .child(note(format!("{} · {}", shown.plugin, shown.form_id))),
        )
        .child(shown.field.clone())
        .child(line(tr!("Now"), &shown.before))
        .child(line(tr!("New"), &shown.after).font_weight(gpui::FontWeight::BOLD))
        .children(shown.warning.clone().map(warn_note))
}

/// What is copied where, as the copy window's preview shows it.
fn copy_text(shown: &CheckedCopy) -> gpui::Div {
    let kind = match (shown.new_plugin, shown.light) {
        (true, true) => tr!("new light plugin"),
        (true, false) => tr!("new plugin"),
        (false, _) => tr!("loaded plugin"),
    };
    let what = match (shown.records.len(), shown.as_overrides) {
        (1, false) => tr!("Copy 1 record as a new one").to_owned(),
        (1, true) => tr!("Copy 1 record as an override").to_owned(),
        (count, false) => tr!("Copy {count} records as new ones", count = count),
        (count, true) => tr!("Copy {count} records as overrides", count = count),
    };
    let records = shown.records.iter().map(|record| {
        let name = match shown.as_overrides {
            true => record.editor_id.clone(),
            false => format!("{} → {}", record.editor_id, record.new_editor_id),
        };
        div()
            .flex()
            .gap_2()
            .child(
                div()
                    .w(px(100.))
                    .flex_none()
                    .pt(px(2.))
                    .child(note(record.r#type.clone())),
            )
            .child(div().flex_1().min_w_0().child(name))
    });
    let links = shown.links.iter().map(|link| note(link.clone()));
    let masters = match shown.masters.join(", ") {
        none if none.is_empty() => tr!("Masters: none").to_owned(),
        masters => tr!("Masters: {masters}", masters = masters),
    };
    let added = (!shown.added_masters.is_empty())
        .then(|| warn_note(tr!("Adds masters: {a}", a = shown.added_masters.join(", "))));
    text_column()
        .child(bold(what))
        .child(tr!("From {from}", from = shown.from))
        .child(tr!("Into {into} ({kind})", into = shown.into, kind = kind))
        .children(records)
        .children((!shown.links.is_empty()).then(|| note(tr!("Links between the new records:"))))
        .children(links)
        .child(note(masters))
        .children(added)
        .children(shown.notes.iter().map(|it| warn_note(it.clone())))
}

fn warn_note(text: String) -> gpui::Div {
    note(text).text_color(rgb(WARN))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_shown_as_they_are_without_hidden_characters() {
        let plain = "Body · a\\b.nif 의상";
        assert_eq!(visible(plain), plain);
        assert_eq!(visible("a\n\u{202e}b"), "a\\n\\u{202e}b");
    }
}
