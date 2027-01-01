//! Generated layout for one area of the workbench. Domain rules stay in `sesp-service`.
use super::kit::*;
use crate::language::tr;
use crate::*;

impl ProofOfConcept {
    pub(crate) fn review_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        // What saving will do, shown once a plugin has been prepared.
        let mut root = div().flex().flex_col().gap_2().px_4().py_2();
        if self.export_plan.is_some() {
            root = root.child(tr!("Write a new copy into a directory outside Data (the filename stays the same). The original is not changed. Duplicate IDs and external references are not checked."));
        }
        if let Some(plan) = self
            .export_plan
            .as_ref()
            .filter(|plan| plan.revision() == self.draft_workspace.revision())
        {
            root = root.child(tr!(
                "Prepared copy: {a} · changed fields: {b} · {c} → {d} bytes",
                a = plan.name(),
                b = plan.count(),
                c = plan.original_size(),
                d = plan.output_size()
            ));
            if !plan.missing_masters().is_empty() {
                let text = super::save::missing_masters_text(plan.missing_masters());
                root = root
                    .child(named("copy-missing-masters").child(note(text).text_color(rgb(WARN))));
            }
            if !self.loading {
                root = root.child(
                    btn("choose-copy-destination")
                        .child(tr!("Choose new copy destination"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.choose_draft_export_destination(cx);
                            cx.notify();
                        })),
                );
            }
            if let Some(destination) = &self.export_destination {
                root = root.child(tr!("Destination: {a}", a = destination.display()));
                if !self.loading {
                    root = root.child(
                        primary("confirm-copy-export")
                            .child(tr!("Confirm and write new plugin copy"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.write_draft_export(cx);
                                cx.notify();
                            })),
                    );
                }
            }
        }
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .children(self.export_plan.is_some().then(|| {
                div()
                    .id("save-plan")
                    .flex_none()
                    .max_h(gpui::relative(0.6))
                    .overflow_y_scroll()
                    .child(root)
            }))
            .child(scrolled(self.changes_table(cx), &self.view.changes_scroll))
    }

    /// Drop one field's draft. Undo can restore it.
    pub(crate) fn discard_edit(
        &mut self,
        edit: &sesp_service::draft::SessionEdit,
        _: &mut Context<Self>,
    ) {
        use sesp_service::draft::SessionEdit;
        if self.loading {
            return;
        }
        self.draft_proposal = None;
        self.numeric_proposal = None;
        self.text_proposal = None;
        self.list_proposal = None;
        self.export_plan = None;
        self.export_destination = None;
        self.invalidate_draft_searches();
        let result = match edit {
            SessionEdit::EditorId(edit) => self.draft_workspace.discard(&edit.snapshot.source),
            SessionEdit::Numeric(edit) => self.draft_workspace.discard_numeric(&edit.snapshot),
            SessionEdit::Text(edit) => self.draft_workspace.discard_text(&edit.snapshot),
            SessionEdit::Alternate(edit) => self.draft_workspace.discard_alternate(&edit.snapshot),
            SessionEdit::CreateAlternate(edit) => {
                self.draft_workspace.discard_creation(&edit.snapshot)
            }
            SessionEdit::List(edit) => self.draft_workspace.discard_list(&edit.snapshot),
            SessionEdit::Items(edit) => self.draft_workspace.discard_items(&edit.snapshot),
            SessionEdit::Add(edit) => self.draft_workspace.discard_added(&edit.snapshot),
            SessionEdit::Run(edit) => self.draft_workspace.discard_run(&edit.snapshot),
        };
        self.inspection = Some(match result {
            Ok(true) => tr!("Draft discarded; undo can restore it.").into(),
            Ok(false) => tr!("Draft was already discarded.").into(),
            Err(error) => tr!(
                "Cannot discard draft: {error}",
                error = crate::language::reason(&error)
            ),
        });
    }
}
