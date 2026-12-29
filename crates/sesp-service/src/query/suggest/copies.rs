//! Suggested copies of records. They go through the same preparation as the copy window.
use super::{
    AtomicBool, Checker, Reader, Refused, View, What, field_name, invalid, record_name, source_of,
};
use crate::draft_export::{
    CopyItem, CopySummary, CopyTarget, ExportPlan, check_for_session, find_linked_records,
    prepare_records_copy, prepare_records_override,
};
use serde::Serialize;
use std::{collections::HashSet, io};

/// Records of one plugin to copy together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub from: String,
    pub records: Vec<CopiedAs>,
    /// The file name of the plugin that gets them. It can be `from` itself.
    pub into: String,
    /// `None` for a loaded plugin; for a new one, whether it is light.
    pub new_plugin: Option<bool>,
    /// Copy them as overrides, which keep their EditorIDs.
    pub overrides: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiedAs {
    pub form_id: String,
    pub new_editor_id: Option<String>,
}

/// A copy that passed all checks, in words for the user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CheckedCopy {
    pub from: String,
    pub into: String,
    pub new_plugin: bool,
    pub light: bool,
    pub as_overrides: bool,
    pub records: Vec<CopiedRow>,
    /// Links that lead to a new record instead of the original.
    pub links: Vec<String>,
    pub masters: Vec<String>,
    pub added_masters: Vec<String>,
    /// Things to know that do not stop the copy.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CopiedRow {
    pub r#type: String,
    pub editor_id: String,
    pub new_editor_id: String,
    pub form_id: String,
    /// As the plugin that gets the record writes it.
    pub new_form_id: String,
}

impl CheckedCopy {
    /// One line for the lists of changes and history.
    pub fn summary(&self) -> String {
        let names: Vec<_> = self
            .records
            .iter()
            .map(|record| record.new_editor_id.as_str())
            .collect();
        let mut listed = names[..names.len().min(3)].join(", ");
        if names.len() > 3 {
            listed.push_str(&format!(" and {} more", names.len() - 3));
        }
        let kind = if self.as_overrides {
            " as override"
        } else {
            ""
        };
        if self.from.eq_ignore_ascii_case(&self.into) {
            return format!("Copied inside {}: {listed}", self.from);
        }
        format!(
            "Copied{kind} from {} into {}: {listed}",
            self.from, self.into
        )
    }

    /// Whether this does what the user saw. Another copy into the same plugin can take
    /// the FormIDs and add the masters meanwhile, which changes nothing of that.
    fn is_as_seen(&self, seen: &Self) -> bool {
        let same_records = self.records.len() == seen.records.len()
            && self.records.iter().zip(&seen.records).all(|(now, then)| {
                (&now.form_id, &now.editor_id, &now.new_editor_id)
                    == (&then.form_id, &then.editor_id, &then.new_editor_id)
            });
        let mut added = self.added_masters.iter();
        same_records
            && self.links == seen.links
            && added.all(|master| seen.added_masters.contains(master))
    }
}

/// An approved copy, ready for `DraftWorkspace::apply_plan`.
#[derive(Debug)]
pub struct ApprovedCopy {
    pub plan: ExportPlan,
    pub shown: CheckedCopy,
}

impl Checker {
    /// Prepare a suggested copy in memory and say what it does.
    pub fn check_copy(
        &self,
        view: &View,
        copy: &Copy,
        cancel: &AtomicBool,
    ) -> io::Result<CheckedCopy> {
        Ok(self.prepare_copy(view, copy, cancel)?.shown)
    }

    /// Prepare a copy that the user approved. It is refused when it would not do what
    /// the user saw.
    pub fn approve_copy(
        &self,
        view: &View,
        copy: &Copy,
        seen: &CheckedCopy,
        cancel: &AtomicBool,
    ) -> io::Result<Result<ApprovedCopy, Box<Refused>>> {
        let refused = |problem: String, now| Ok(Err(Box::new(Refused { problem, now })));
        match self.prepare_copy(view, copy, cancel) {
            Ok(ready) if ready.shown.is_as_seen(seen) => Ok(Ok(ready)),
            Ok(ready) => refused(
                "The records changed after this was suggested. Look at it again.".into(),
                Some(What::Copy(copy.clone(), ready.shown)),
            ),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Err(error),
            Err(error) => refused(error.to_string(), None),
        }
    }

    fn prepare_copy(
        &self,
        view: &View,
        copy: &Copy,
        cancel: &AtomicBool,
    ) -> io::Result<ApprovedCopy> {
        let from = Reader::loaded(view, &copy.from)?;
        let target = match copy.new_plugin {
            Some(light) => CopyTarget::New {
                name: copy.into.trim().to_owned(),
                light,
            },
            None => CopyTarget::Existing(Reader::loaded(view, &copy.into)?.to_owned()),
        };
        let mut items = Vec::new();
        let mut asked = HashSet::new();
        let stored = view.without_edits();
        for record in &copy.records {
            let (catalog, at) = self.stored.record(&stored, from, &record.form_id, cancel)?;
            let source = source_of(&catalog, at);
            if !asked.insert(source.location.offset) {
                return Err(invalid(format!("{} is listed twice", record.form_id)));
            }
            let new_editor_id = match (&record.new_editor_id, copy.overrides) {
                (Some(name), false) => name.trim().to_owned(),
                (None, true) => String::new(),
                (None, false) => {
                    return Err(invalid(format!(
                        "{} needs a `new_editor_id`, or copy it as an override",
                        record.form_id
                    )));
                }
                (Some(_), true) => {
                    return Err(invalid(
                        "an override keeps its EditorID, so leave out `new_editor_id`",
                    ));
                }
            };
            items.push(CopyItem {
                source,
                new_editor_id,
            });
        }
        let sources: Vec<_> = items.iter().map(|item| item.source.clone()).collect();
        let (root, edits) = (&view.root, &view.edits);
        let (plan, summary) = if copy.overrides {
            prepare_records_override(root, &sources, &target, edits, cancel)?
        } else {
            prepare_records_copy(root, &items, &target, edits, cancel)?
        };
        check_for_session(root, &plan, cancel)?;
        let mut shown = describe(copy, from, &plan, &summary);
        if !copy.overrides {
            let linked = find_linked_records(root, &sources, edits, cancel)?;
            let names: Vec<_> = linked
                .records
                .iter()
                .map(|record| {
                    let kind = record_name(record.source.signature);
                    let id = record.source.location.raw_form_id;
                    format!("{kind} {} ({id:08X})", record.editor_id)
                })
                .collect();
            if !names.is_empty() {
                shown.notes.push(format!(
                    "Linked records that are not copied, so the new records use the originals: {}",
                    names.join(", ")
                ));
            }
        }
        Ok(ApprovedCopy { plan, shown })
    }
}

fn describe(copy: &Copy, from: &str, plan: &ExportPlan, summary: &CopySummary) -> CheckedCopy {
    let records = summary.records.iter().map(|record| CopiedRow {
        r#type: record_name(record.signature),
        editor_id: record.old_editor_id.clone(),
        new_editor_id: record.new_editor_id.clone(),
        form_id: format!("{:08X}", record.old_form_id),
        new_form_id: format!("{:08X}", record.new_form_id),
    });
    let links = summary.links.iter().map(|link| {
        let record = &summary.records[link.record];
        format!(
            "{} → {} ({})",
            record.new_editor_id,
            summary.records[link.target].new_editor_id,
            field_name(record.signature, link.field)
        )
    });
    let mut notes = Vec::new();
    for (record, field) in &summary.unchecked {
        let record = &summary.records[*record];
        notes.push(format!(
            "{}: links in {} could not be checked and stay as they are.",
            record.new_editor_id,
            field_name(record.signature, *field)
        ));
    }
    if let Some(counter) = summary.passed_counter {
        notes.push(format!(
            "The next object ID of this light plugin ({counter:X}) is above FFF, so the new records use the IDs after its highest record. If you deleted records from it before, check that no other plugin still uses these IDs."
        ));
    }
    if let Some((old, new)) = plan.shifted_self_slot() {
        notes.push(format!(
            "Because of the added masters, FormIDs of {} itself now start with {new:02X} instead of {old:02X}. Its links are updated.",
            plan.name()
        ));
    }
    let added = plan.added_masters().iter();
    CheckedCopy {
        from: from.to_owned(),
        into: plan.name().to_owned(),
        new_plugin: plan.is_new_plugin(),
        light: copy.new_plugin == Some(true),
        as_overrides: copy.overrides,
        records: records.collect(),
        links: links.collect(),
        masters: summary.masters.clone(),
        added_masters: added.map(|plugin| plugin.name.clone()).collect(),
        notes,
    }
}

/// The same for the same copy. Two variants of a record have different new names, so
/// both can wait.
pub(super) fn place(shown: &CheckedCopy) -> String {
    let records = shown.records.iter();
    let mut ids: Vec<_> = records
        .map(|it| format!("{}={}", it.form_id, it.new_editor_id.to_lowercase()))
        .collect();
    ids.sort_unstable();
    format!(
        "copy/{}/{}/{}/{}",
        shown.from.to_lowercase(),
        shown.into.to_lowercase(),
        shown.as_overrides,
        ids.join(",")
    )
}
