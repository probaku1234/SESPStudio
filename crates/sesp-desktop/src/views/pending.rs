//! The prepared change that a one-step Apply turns into a session draft.
use crate::language::tr;
use crate::*;

/// Which proposal the strip applies or rejects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PendingKind {
    EditorId,
    Numeric,
    Alternate,
    Creation,
    Text,
    Keywords,
}

impl ProofOfConcept {
    /// The proposal for the open record and field, with its before/after text.
    pub(crate) fn pending_change(&self) -> Option<(PendingKind, String)> {
        let source = self.active_draft_source()?;
        let index = self.selected_subrecord?;
        if self.selected_signature() == Some(*b"EDID")
            && let Some(proposal) = self
                .draft_proposal
                .as_ref()
                .filter(|proposal| proposal.snapshot.source == source)
        {
            return Some((
                PendingKind::EditorId,
                tr!(
                    "Proposed EditorID: {before} → {after}",
                    before = proposal.before,
                    after = proposal.after
                ),
            ));
        }
        if let Some(proposal) = self.numeric_proposal.as_ref().filter(|proposal| {
            proposal.snapshot.source == source && proposal.snapshot.subrecord_index == index
        }) {
            return Some((
                PendingKind::Numeric,
                tr!(
                    "Proposed {field}: {before_display} → {after_display}",
                    field = proposal.field,
                    before_display = proposal.before_display,
                    after_display = proposal.after_display
                ),
            ));
        }
        if let Some(proposal) = self.text_proposal.as_ref().filter(|proposal| {
            proposal.snapshot.source == source && proposal.snapshot.subrecord_index == index
        }) {
            return Some((
                PendingKind::Text,
                tr!(
                    "Proposed {field}: {a} → {b}",
                    field = proposal.snapshot.field,
                    a = escaped_draft_text(&proposal.before),
                    b = escaped_draft_text(&proposal.after)
                ),
            ));
        }
        if let Some(proposal) = self.list_proposal.as_ref().filter(|proposal| {
            proposal.snapshot.source == source
                && proposal.snapshot.list_index == index
                && (sesp_service::draft::entry_list(source.signature).is_none()
                    || self.selected_entry_list().is_some())
        }) {
            let (verb, raw) = match proposal.change {
                sesp_service::draft::ListChange::Add(raw) => (tr!("add"), raw),
                sesp_service::draft::ListChange::Remove(raw) => (tr!("remove"), raw),
                sesp_service::draft::ListChange::Replace(_, raw) => (tr!("replace with"), raw),
            };
            return Some((
                PendingKind::Keywords,
                tr!(
                    "Proposed list change: {verb} {a} ({raw})",
                    verb = verb,
                    a = self.linked_label(raw),
                    raw = format!("{:08X}", raw)
                ),
            ));
        }
        let details = self.details.as_ref()?;
        if let Some(proposal) = &self.alternate_proposal
            && sesp_service::draft::alternate_snapshot(source.clone(), index, details)
                .is_ok_and(|snapshot| proposal.snapshot == snapshot)
        {
            let label = match proposal.field {
                sesp_service::AlternateField::Name => tr!("3D name"),
                sesp_service::AlternateField::Texture => tr!("texture"),
                sesp_service::AlternateField::Index => tr!("3D index"),
                sesp_service::AlternateField::Add => tr!("add (empty 3D name, index 0; texture)"),
                sesp_service::AlternateField::Remove => tr!("remove"),
            };
            return Some((
                PendingKind::Alternate,
                tr!(
                    "Proposed entry {a} {label}: {before} → {after}",
                    a = proposal.entry + 1,
                    label = label,
                    before = proposal.before,
                    after = proposal.after
                ),
            ));
        }
        let proposal = self.creation_proposal.as_ref()?;
        let snapshot =
            sesp_service::draft::alternate_insertion_snapshot(source, index, details).ok()?;
        (proposal.snapshot == snapshot).then(|| {
            (
                PendingKind::Creation,
                tr!(
                    "Proposed new alternate texture entry {a}: {before} → {after}",
                    a = proposal.entry + 1,
                    before = proposal.before,
                    after = proposal.after
                ),
            )
        })
    }

    pub(crate) fn apply_pending(&mut self, kind: PendingKind, cx: &mut Context<Self>) {
        match kind {
            PendingKind::EditorId => self.apply_draft(cx),
            PendingKind::Numeric => self.apply_numeric_draft(cx),
            PendingKind::Alternate => self.apply_alternate_draft(cx),
            PendingKind::Creation => self.apply_creation_draft(cx),
            PendingKind::Text => self.apply_text_draft(cx),
            PendingKind::Keywords => self.apply_list_draft(cx),
        }
    }

    /// Drop the previewed change without creating a draft.
    pub(crate) fn reject_pending(&mut self) {
        if self.loading {
            return;
        }
        self.draft_proposal = None;
        self.numeric_proposal = None;
        self.alternate_proposal = None;
        self.creation_proposal = None;
        self.text_proposal = None;
        self.list_proposal = None;
        self.inspection = Some(tr!("Proposal rejected; no draft applied.").into());
    }
}
