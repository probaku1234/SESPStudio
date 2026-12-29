//! Lists such as an NPC's inventory or an armor's addons: changed in their rows, added and
//! removed below.
use super::kit::*;
use super::picker::Pick;
use crate::language::tr;
use crate::*;
use sesp_service::draft::{ListKind, Run, RunChange, RunSnapshot};
use std::rc::Rc;

/// The name of a list in the field table and above its panel.
pub(crate) fn run_title(kind: ListKind) -> &'static str {
    match kind {
        ListKind::Factions => "Factions",
        ListKind::Spells => "Actor Effects",
        ListKind::Items => "Inventory",
        ListKind::Armature => "Armature",
        ListKind::Races => "Additional Races",
    }
}

/// The name of the number that each entry has.
pub(crate) fn run_number_title(kind: ListKind) -> &'static str {
    match kind {
        ListKind::Factions => "Rank",
        _ => "Count",
    }
}

impl ProofOfConcept {
    /// The open record's list as the file has it.
    pub(crate) fn run_snapshot_of(&self, kind: ListKind) -> Option<std::io::Result<RunSnapshot>> {
        let source = self.active_draft_source()?;
        let details = self.details.as_ref()?;
        sesp_service::draft::lists_of(source.signature)
            .contains(&kind)
            .then(|| sesp_service::draft::run_snapshot(source, kind, details))
    }

    /// The list as the session currently has it.
    pub(crate) fn session_run(&self, kind: ListKind) -> Option<Run> {
        let snapshot = self.run_snapshot_of(kind)?.ok()?;
        let drafted = self.draft_workspace.get_run(&snapshot);
        Some(drafted.map_or_else(|| snapshot.entries.clone(), |edit| edit.entries.clone()))
    }

    /// The list whose row, or one of whose entries, is selected.
    pub(crate) fn selected_run(&self) -> Option<ListKind> {
        self.selected_subrecord?;
        let key = self.view.selected_node.as_deref()?;
        let key = key.strip_prefix("group:").unwrap_or(key);
        let key = key.strip_prefix("run:")?;
        sesp_service::draft::lists_of(self.active_draft_source()?.signature)
            .iter()
            .copied()
            .find(|kind| key.starts_with(&signature_label(kind.entry())))
    }

    /// Check the change against the files, then put it into the session.
    pub(crate) fn change_run(&mut self, kind: ListKind, change: RunChange, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.view.edit_error = None;
        let (Some(root), Some(source), Some(Ok(snapshot))) = (
            self.data_root.clone(),
            self.active_draft_source(),
            self.run_snapshot_of(kind),
        ) else {
            return;
        };
        if !self.draft_source_is_selected(&source.plugin.name) {
            self.inspection = Some(tr!("Select the source plugin before drafting.").into());
            self.view.edit_error = self.inspection.clone();
            return;
        }
        let drafted = self
            .draft_workspace
            .get_run(&snapshot)
            .map(|edit| edit.entries.clone());
        let revision = self.draft_workspace.revision();
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing the change…").into());
        let task = cx.background_executor().spawn(async move {
            sesp_service::draft::preview_run(&root, revision, &snapshot, drafted, change, &cancel)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Change cancelled.").into());
                } else if this.active_draft_source().as_ref() != Some(&source) {
                    this.inspection = Some(tr!("Record changed; preview again.").into());
                } else {
                    match result.and_then(|proposal| this.draft_workspace.set_run(proposal)) {
                        Ok(()) => {
                            this.export_plan = None;
                            this.export_destination = None;
                            this.invalidate_draft_searches();
                            this.inspection = Some(tr!("Change applied for this session.").into());
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Change not applied: {error}",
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

    /// The entries with Remove buttons, and a search to add more.
    pub(crate) fn run_panel(&self, kind: ListKind, cx: &mut Context<Self>) -> gpui::Div {
        let mut panel = div().flex().flex_col().gap_2();
        match self.run_snapshot_of(kind) {
            Some(Ok(_)) => {}
            Some(Err(error)) => {
                return panel.child(tr!(
                    "This list cannot be changed here: {error}",
                    error = crate::language::reason(&error)
                ));
            }
            None => return panel,
        }
        let entries = self.session_run(kind).unwrap_or(Run(Vec::new())).0;
        panel = panel.child(format!(
            "{} ({})",
            crate::language::reason(run_title(kind)),
            entries.len()
        ));
        for (row, entry) in entries.iter().enumerate() {
            let mut text = self.linked_label(entry.form());
            if let Some(number) = entry.number(kind) {
                let name = crate::language::reason(run_number_title(kind));
                text = format!("{text} · {name} {number}");
            }
            panel = panel.child(
                bar().child(div().min_w(px(320.)).child(text)).child(
                    btn(("remove-entry", row))
                        .child(tr!("Remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change_run(kind, RunChange::Remove(row), cx);
                            cx.notify();
                        })),
                ),
            );
        }
        panel = panel.child(note(tr!(
            "Add an entry: find the record by EditorID, name or FormID"
        )));
        let taken = entries.iter().map(|entry| entry.form()).collect();
        let pick: Pick = Rc::new(move |this, raw, cx| {
            this.change_run(kind, RunChange::Add(raw), cx);
        });
        panel = panel.child(self.record_picker("add-entry", taken, pick, cx));
        panel
    }
}
