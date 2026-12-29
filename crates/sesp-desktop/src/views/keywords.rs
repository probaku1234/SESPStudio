//! Keyword lists and outfit items: named entries with Remove buttons and a search to add.
use super::kit::*;
use super::picker::Pick;
use crate::language::tr;
use crate::*;
use sesp_service::draft::{ListChange, ListSnapshot};
use std::rc::Rc;

impl ProofOfConcept {
    /// Keywords as the session currently has them.
    fn session_list(&self, snapshot: &ListSnapshot) -> Vec<u32> {
        let bytes = self
            .draft_workspace
            .get_list(snapshot)
            .map_or(&snapshot.bytes, |edit| &edit.bytes);
        sesp_service::draft::list_entries(bytes).unwrap_or_default()
    }

    /// The EditorID of a keyword, or its FormID while unresolved.
    pub(crate) fn linked_label(&self, raw: u32) -> String {
        let found = self.view.link_names.get(&raw).and_then(Option::as_ref);
        found
            .and_then(|found| found.editor_id.clone())
            .unwrap_or_else(|| format!("{raw:08X}"))
    }

    /// The EditorID and in-game name of a linked record, as SSEEdit writes them.
    pub(crate) fn link_text(&self, raw: u32) -> Option<String> {
        let found = self.view.link_names.get(&raw)?.as_ref()?;
        match (&found.editor_id, &found.name) {
            (Some(id), Some(name)) => Some(format!("{id} \"{name}\"")),
            (Some(id), None) => Some(id.clone()),
            (None, Some(name)) => Some(format!("\"{name}\"")),
            (None, None) => None,
        }
    }

    /// Every reference the open record shows, as stored and as drafted.
    fn shown_references(&self, source: &sesp_service::draft::DraftSource) -> Vec<u32> {
        let Some(details) = &self.details else {
            return Vec::new();
        };
        let mut shown = Vec::new();
        for (row, item) in details.subrecords.iter().enumerate() {
            if sesp_service::draft::reference_targets(source.signature, item.signature).is_empty() {
                continue;
            }
            let mut add = |bytes: &[u8]| {
                shown.extend(sesp_service::known_references(
                    source.signature,
                    item.signature,
                    bytes,
                ));
            };
            add(details.subrecord_bytes(row).unwrap_or_default());
            if let Ok(view) = self.draft_workspace.view_subrecord(source, row, details)
                && view.drafted
            {
                add(&view.bytes);
            }
        }
        // Added fields and list entries have no subrecord either.
        shown.extend(
            self.draft_workspace
                .all_edits()
                .into_iter()
                .flat_map(|edit| match edit {
                    sesp_service::draft::SessionEdit::Add(edit)
                        if edit.snapshot.source == *source =>
                    {
                        edit.value.record().into_iter().collect()
                    }
                    sesp_service::draft::SessionEdit::Run(edit)
                        if edit.snapshot.source == *source =>
                    {
                        edit.entries.0.iter().map(|entry| entry.form()).collect()
                    }
                    _ => Vec::new(),
                }),
        );
        if let Some(raw) = self.list_proposal.as_ref().and_then(|p| p.change.added()) {
            shown.push(raw);
        }
        // Extra parts that were added have no subrecord to be found in.
        if let Ok(snapshot) = sesp_service::draft::list_snapshot(source.clone(), details) {
            shown.extend(self.session_list(&snapshot));
        }
        let drafted = self.drafted_ingredients(details);
        shown.extend(
            drafted
                .into_iter()
                .flat_map(|(_, entries)| entries)
                .map(|entry| entry.item),
        );
        shown
    }

    /// Read names for the open record's links in the background, once each.
    pub(crate) fn sync_reference_names(&mut self, cx: &mut Context<Self>) {
        let (Some(source), Some(root)) = (self.active_draft_source(), self.data_root.clone())
        else {
            return;
        };
        let owner = (root.clone(), source.plugin.clone());
        if self.view.keyword_owner.as_ref() != Some(&owner) {
            self.view.keyword_owner = Some(owner.clone());
            self.view.link_names.clear();
            self.view.linked_record = None;
        }
        let mut shown = self.shown_references(&source);
        // The rows of a record say which other links it has; once is enough.
        if self.view.linked_record != Some(source.location.offset) && self.details.is_some() {
            self.view.linked_record = Some(source.location.offset);
            let rows = self.field_nodes(source.signature);
            shown.extend(rows.iter().filter_map(|row| row.reference));
        }
        let mut wanted = Vec::new();
        for raw in shown {
            // Mark it as requested so that repeated renders do not start more reads.
            if raw != 0 && !self.view.link_names.contains_key(&raw) {
                self.view.link_names.insert(raw, None);
                wanted.push(raw);
            }
        }
        if wanted.is_empty() {
            return;
        }
        let reader = Arc::clone(&self.view.link_reader);
        let language = crate::language::current();
        let task = cx.background_executor().spawn(async move {
            reader.link_labels(&root, &source.plugin, &wanted, &AtomicBool::new(false))
        });
        cx.spawn(async move |view, cx| {
            let found = task.await;
            let _ = view.update(cx, |this, cx| {
                // Names in an earlier language are asked for again.
                let current = this.view.keyword_owner.as_ref() == Some(&owner)
                    && language == crate::language::current();
                if let Ok(found) = found
                    && current
                {
                    let found = found.into_iter().map(|(raw, link)| (raw, Some(link)));
                    this.view.link_names.extend(found);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Check the change against the files, then show it for review.
    /// Give a field that the record lacks its record, after checking it.
    pub(crate) fn preview_added(&mut self, field: [u8; 4], value: String, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(source), Some(details)) = (
            self.data_root.clone(),
            self.active_draft_source(),
            self.details.as_ref(),
        ) else {
            return;
        };
        if !self.draft_source_is_selected(&source.plugin.name) {
            self.inspection = Some(tr!("Select the source plugin before drafting.").into());
            return;
        }
        let Ok(snapshot) = sesp_service::draft::add_snapshot(source.clone(), field, details) else {
            return;
        };
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing the change…").into());
        let revision = self.draft_workspace.revision();
        let task = cx.background_executor().spawn(async move {
            sesp_service::draft::preview_add(&root, revision, &snapshot, &value, &cancel)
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
                    let applied = result.and_then(|proposal| {
                        this.draft_workspace.set_added(
                            &proposal.snapshot,
                            proposal.value,
                            proposal.revision,
                        )
                    });
                    this.inspection = Some(match applied {
                        Ok(()) => tr!("Change applied for this session.").into(),
                        Err(error) => tr!(
                            "Change not applied: {error}",
                            error = crate::language::reason(&error)
                        ),
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn preview_list(&mut self, change: ListChange, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(source)) = (self.data_root.clone(), self.active_draft_source())
        else {
            return;
        };
        if !self.draft_source_is_selected(&source.plugin.name) {
            self.inspection = Some(tr!("Select the source plugin before drafting.").into());
            return;
        }
        self.list_proposal = None;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Preparing the list change…").into());
        let task_source = source.clone();
        let task = cx.background_executor().spawn(async move {
            let snapshot = sesp_service::draft::read_list(&root, &task_source, &cancel)?;
            if let Some((raw, field)) = change
                .added()
                .zip(sesp_service::draft::list_field(task_source.signature))
            {
                sesp_service::draft::validate_reference_target(
                    &root,
                    &task_source,
                    field,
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
                    this.inspection = Some(tr!("List change cancelled.").into());
                } else if this.active_draft_source().as_ref() != Some(&source) {
                    this.inspection = Some(tr!("Record changed; preview again.").into());
                } else {
                    match result
                        .and_then(|snapshot| this.draft_workspace.propose_list(snapshot, change))
                    {
                        Ok(proposal) => {
                            this.list_proposal = Some(proposal);
                            this.inspection =
                                Some(tr!("Review the list change before applying it.").into());
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Cannot prepare the list change: {error}",
                                error = crate::language::reason(&error)
                            ))
                        }
                    }
                }
                this.finish_preview(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn apply_list_draft(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let (Some(root), Some(proposal)) = (self.data_root.clone(), self.list_proposal.clone())
        else {
            return;
        };
        let source = proposal.snapshot.source.clone();
        if self.active_draft_source().as_ref() != Some(&source)
            || !self.draft_source_is_selected(&source.plugin.name)
        {
            self.list_proposal = None;
            self.inspection = Some(tr!("Record or selection changed; preview again.").into());
            return;
        }
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Rechecking the list change…").into());
        let task_source = source.clone();
        let change = proposal.change;
        let task = cx.background_executor().spawn(async move {
            let fresh = sesp_service::draft::read_list(&root, &task_source, &cancel)?;
            if let Some((raw, field)) = change
                .added()
                .zip(sesp_service::draft::list_field(task_source.signature))
            {
                sesp_service::draft::validate_reference_target(
                    &root,
                    &task_source,
                    field,
                    raw,
                    &cancel,
                )?;
            }
            Ok::<_, std::io::Error>(fresh)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Draft application cancelled.").into());
                } else if this.list_proposal.as_ref() != Some(&proposal)
                    || this.active_draft_source().as_ref() != Some(&source)
                {
                    this.inspection = Some(tr!("Draft inputs changed; no change applied.").into());
                } else {
                    let applied =
                        result.and_then(|fresh| this.draft_workspace.apply_list(&proposal, &fresh));
                    this.inspection = Some(match applied {
                        Ok(()) => {
                            this.export_plan = None;
                            this.export_destination = None;
                            this.invalidate_draft_searches();
                            tr!("List changed in this session; no file was saved.").into()
                        }
                        Err(error) => tr!(
                            "Cannot apply the list change: {error}",
                            error = crate::language::reason(&error)
                        ),
                    });
                    this.list_proposal = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Current keywords with Remove buttons, and an EditorID search to add more.
    pub(crate) fn list_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut panel = div().flex().flex_col().gap_2();
        let snapshot = match self.active_draft_source().zip(self.details.as_ref()) {
            Some((source, details)) => {
                sesp_service::draft::list_snapshot(source, details).map_err(|e| e.to_string())
            }
            None => return panel,
        };
        // Outfits list items, head parts extra parts, NPCs head parts, armor and weapons
        // keywords.
        let record = self.active_draft_source().map(|source| source.signature);
        let items = record == Some(*b"OTFT");
        let parts = record == Some(*b"HDPT");
        let heads = record == Some(*b"NPC_");
        let snapshot = match snapshot {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let error = crate::language::reason(&error);
                return panel.child(if heads {
                    tr!("Head parts cannot be changed here: {error}", error = error)
                } else if parts {
                    tr!("Extra parts cannot be changed here: {error}", error = error)
                } else if items {
                    tr!("Items cannot be changed here: {error}", error = error)
                } else {
                    tr!("Keyword editing unavailable: {error}", error = error)
                });
            }
        };
        let keywords = self.session_list(&snapshot);
        panel = panel.child(if heads {
            tr!("Head parts ({count})", count = keywords.len())
        } else if parts {
            tr!("Extra parts ({count})", count = keywords.len())
        } else if items {
            tr!("Items ({count})", count = keywords.len())
        } else {
            tr!("Keywords ({keywords})", keywords = keywords.len())
        });
        for (row, raw) in keywords.iter().copied().enumerate() {
            panel = panel.child(
                bar()
                    .child(
                        div()
                            .min_w(px(320.))
                            .child(format!("{} · {raw:08X}", self.linked_label(raw))),
                    )
                    .child(btn(("remove-keyword", row)).child(tr!("Remove")).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.apply_now(cx, |this, cx| {
                                this.preview_list(ListChange::Remove(raw), cx)
                            });
                            cx.notify();
                        }),
                    )),
            );
        }
        panel = panel.child(note(if heads {
            tr!("Add a head part: find it by EditorID, name or FormID")
        } else if parts {
            tr!("Add an extra part: find a head part by EditorID, name or FormID")
        } else if items {
            tr!("Add an item: find armor or a leveled list by EditorID, name or FormID")
        } else {
            tr!("Add a keyword: find it by EditorID or FormID")
        }));
        let pick: Pick = Rc::new(|this, raw, cx| {
            this.apply_now(cx, |this, cx| this.preview_list(ListChange::Add(raw), cx));
        });
        panel = panel.child(self.record_picker("add-keyword", keywords, pick, cx));
        panel
    }
}
