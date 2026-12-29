//! Recipe ingredients: changed from their rows, added and removed below them.
use super::kit::*;
use super::picker::Pick;
use crate::language::tr;
use crate::*;
use sesp_service::draft::{Ingredient, ItemChange, ItemsSnapshot};
use std::rc::Rc;

impl ProofOfConcept {
    /// The open recipe's ingredients as the file has them.
    fn ingredient_snapshot(
        &self,
        details: &sesp_service::RecordDetails,
    ) -> Option<std::io::Result<ItemsSnapshot>> {
        let source = self.active_draft_source()?;
        sesp_service::draft::has_ingredients(source.signature)
            .then(|| sesp_service::draft::items_snapshot(source, details))
    }

    /// The list as drafted, or `None` while nothing was changed.
    pub(crate) fn drafted_ingredients(
        &self,
        details: &sesp_service::RecordDetails,
    ) -> Option<(ItemsSnapshot, Vec<Ingredient>)> {
        let snapshot = self.ingredient_snapshot(details)?.ok()?;
        let entries = self.draft_workspace.get_items(&snapshot)?.entries.clone();
        Some((snapshot, entries))
    }

    /// The list as the session currently has it.
    pub(crate) fn session_ingredients(&self) -> Option<Vec<Ingredient>> {
        let snapshot = self.ingredient_snapshot(self.details.as_ref()?)?.ok()?;
        let drafted = self.draft_workspace.get_items(&snapshot);
        Some(drafted.map_or_else(|| snapshot.entries.clone(), |edit| edit.entries.clone()))
    }

    /// An ingredient as a line: the record, then how many of it.
    pub(crate) fn ingredient_label(&self, raw: u32, count: i32) -> String {
        format!("{} × {count}", self.linked_label(raw))
    }

    /// Check the change against the files, then put it into the session.
    pub(crate) fn change_ingredients(&mut self, change: ItemChange, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.view.edit_error = None;
        let (Some(root), Some(source)) = (self.data_root.clone(), self.active_draft_source())
        else {
            return;
        };
        if !self.draft_source_is_selected(&source.plugin.name) {
            self.inspection = Some(tr!("Select the source plugin before drafting.").into());
            self.view.edit_error = self.inspection.clone();
            return;
        }
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Checking the ingredient change…").into());
        let revision = self.draft_workspace.revision();
        let task_source = source.clone();
        let task = cx.background_executor().spawn(async move {
            let snapshot = sesp_service::draft::read_items(&root, &task_source, &cancel)?;
            if let ItemChange::Add(raw) | ItemChange::Item(_, raw) = change {
                sesp_service::draft::validate_reference_target(
                    &root,
                    &task_source,
                    *b"CNTO",
                    raw,
                    &cancel,
                )?;
            }
            Ok::<_, std::io::Error>(snapshot)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Draft application cancelled.").into());
                } else if this.active_draft_source().as_ref() != Some(&source) {
                    this.inspection = Some(tr!("Draft inputs changed; no change applied.").into());
                } else {
                    let applied = result.and_then(|snapshot| {
                        this.draft_workspace
                            .change_items(&snapshot, change, revision)
                    });
                    match applied {
                        Ok(()) => {
                            this.export_plan = None;
                            this.export_destination = None;
                            this.invalidate_draft_searches();
                            this.inspection = Some(
                                tr!("Ingredients changed in this session; no file was saved.")
                                    .into(),
                            );
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Cannot change the ingredients: {error}",
                                error = crate::language::reason(&error)
                            ));
                            this.view.edit_error = this.inspection.clone();
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The ingredients with Remove buttons, and a search to add more.
    pub(crate) fn ingredient_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut panel = div().flex().flex_col().gap_2();
        let Some(details) = &self.details else {
            return panel;
        };
        match self.ingredient_snapshot(details) {
            Some(Ok(_)) => {}
            Some(Err(error)) => {
                return panel.child(tr!(
                    "Ingredients cannot be changed here: {error}",
                    error = crate::language::reason(&error)
                ));
            }
            None => return panel,
        }
        let entries = self.session_ingredients().unwrap_or_default();
        panel = panel.child(tr!("Ingredients ({count})", count = entries.len()));
        for (row, entry) in entries.iter().enumerate() {
            panel = panel.child(
                bar()
                    .child(
                        div()
                            .min_w(px(320.))
                            .child(self.ingredient_label(entry.item, entry.count)),
                    )
                    .child(
                        btn(("remove-ingredient", row))
                            .child(tr!("Remove"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change_ingredients(ItemChange::Remove(row), cx);
                                cx.notify();
                            })),
                    ),
            );
        }
        panel = panel.child(note(tr!(
            "Add an ingredient: find the item by EditorID, name or FormID"
        )));
        let taken = entries.iter().map(|entry| entry.item).collect();
        let pick: Pick = Rc::new(|this, raw, cx| {
            this.change_ingredients(ItemChange::Add(raw), cx);
        });
        panel = panel.child(self.record_picker("add-ingredient", taken, pick, cx));
        panel
    }
}
