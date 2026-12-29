//! The Changes and History tabs: what will be saved, and how it got that way.
use super::{
    kit::*,
    labels::{field_name, record_name},
};
use crate::language::tr;
use crate::*;
use sesp_service::draft::{self, SessionEdit};

const FIELD_WIDTH: f32 = 170.;
const ACTION_WIDTH: f32 = 96.;

/// One value a draft replaces: what the file holds and what will be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ValueChange {
    pub(crate) field: String,
    pub(crate) before: String,
    pub(crate) after: String,
}

fn shown(value: String) -> String {
    if value.is_empty() {
        tr!("(empty)").into()
    } else {
        value
    }
}

/// The values one draft changes from the file.
fn draft_values(edit: &SessionEdit, name_of: &dyn Fn(u32) -> String) -> Vec<ValueChange> {
    let record = edit.source().signature;
    let change = |field: String, before: String, after: String| ValueChange {
        field,
        before: shown(before),
        after: shown(after),
    };
    let unreadable = |field: String| {
        vec![change(
            field,
            tr!("unavailable").into(),
            tr!("unavailable").into(),
        )]
    };
    // A subfield is named only when it says more than the field's own name.
    let detailed = |signature: [u8; 4], part: &str| {
        let name = field_name(record, signature);
        if part.eq_ignore_ascii_case(&sesp_service::labels::field_name(record, signature)) {
            name
        } else {
            format!("{name} · {}", crate::language::reason(part))
        }
    };
    match edit {
        SessionEdit::EditorId(edit) => vec![change(
            tr!("Editor ID").into(),
            edit.snapshot.value.clone(),
            edit.value.clone(),
        )],
        SessionEdit::Numeric(edit) => {
            let signature = edit.snapshot.subrecord;
            let reference = !draft::reference_targets(record, signature).is_empty();
            let value = |raw: String| match u32::from_str_radix(&raw, 16) {
                Ok(id) if reference => name_of(id),
                _ => raw,
            };
            match draft::numeric_changes(edit) {
                Ok(items) => items
                    .into_iter()
                    .map(|(part, before, after)| {
                        let field = if reference {
                            field_name(record, signature)
                        } else {
                            detailed(signature, &part)
                        };
                        change(field, value(before), value(after))
                    })
                    .collect(),
                Err(_) => unreadable(field_name(record, signature)),
            }
        }
        SessionEdit::Text(edit) => {
            let field = field_name(record, edit.snapshot.subrecord);
            match draft::text_change_values(edit) {
                Ok((before, after)) => vec![change(field, before, after)],
                Err(_) => unreadable(field),
            }
        }
        SessionEdit::Alternate(edit) => {
            let signature = edit.snapshot.subrecord;
            match draft::alternate_changes(edit) {
                Ok(items) => items
                    .into_iter()
                    .map(|(part, before, after)| change(detailed(signature, &part), before, after))
                    .collect(),
                Err(_) => unreadable(field_name(record, signature)),
            }
        }
        SessionEdit::CreateAlternate(edit) => {
            let field = field_name(record, edit.snapshot.signature);
            match draft::alternate_list(&edit.bytes) {
                Ok(entries) => vec![change(field, tr!("(none)").into(), entries)],
                Err(_) => unreadable(field),
            }
        }
        SessionEdit::Run(edit) => {
            let kind = edit.snapshot.kind;
            let list = |entries: &draft::Run| {
                if entries.0.is_empty() {
                    return tr!("(none)").into();
                }
                let lines = entries.0.iter().map(|entry| {
                    let name = name_of(entry.form());
                    match entry.number(kind) {
                        Some(number) => format!("{name} × {number}"),
                        None => name,
                    }
                });
                lines.collect::<Vec<_>>().join(", ")
            };
            vec![change(
                crate::language::reason(super::runs::run_title(kind)),
                list(&edit.snapshot.entries),
                list(&edit.entries),
            )]
        }
        SessionEdit::Add(edit) => vec![change(
            field_name(record, edit.snapshot.subrecord),
            tr!("(none)").into(),
            match &edit.value {
                draft::AddValue::Record(raw) => name_of(*raw),
                draft::AddValue::Path(path) => path.clone(),
            },
        )],
        SessionEdit::Items(edit) => {
            let list = |entries: &[draft::Ingredient]| {
                entries
                    .iter()
                    .map(|entry| format!("{} × {}", name_of(entry.item), entry.count))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            vec![change(
                tr!("Ingredients").into(),
                list(&edit.snapshot.entries),
                list(&edit.entries),
            )]
        }
        SessionEdit::List(edit) => {
            let list = |bytes: &[u8]| {
                draft::list_entries(bytes)
                    .unwrap_or_default()
                    .into_iter()
                    .map(name_of)
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            vec![change(
                if edit.snapshot.source.signature == *b"HDPT" {
                    tr!("Extra parts").into()
                } else if edit.snapshot.source.signature == *b"OTFT" {
                    tr!("Items").into()
                } else {
                    tr!("Keywords").into()
                },
                list(&edit.snapshot.bytes),
                list(&edit.bytes),
            )]
        }
    }
}

/// What one history step did: the difference between the drafts on each side of it.
pub(crate) fn step_values(
    before: Option<&SessionEdit>,
    after: Option<&SessionEdit>,
    name_of: &dyn Fn(u32) -> String,
) -> Vec<ValueChange> {
    let old = before.map_or_else(Vec::new, |edit| draft_values(edit, name_of));
    let new = after.map_or_else(Vec::new, |edit| draft_values(edit, name_of));
    let find =
        |list: &[ValueChange], field: &str| list.iter().find(|item| item.field == field).cloned();
    let mut result: Vec<ValueChange> = new
        .iter()
        .map(|item| ValueChange {
            field: item.field.clone(),
            before: find(&old, &item.field)
                .map_or_else(|| item.before.clone(), |earlier| earlier.after),
            after: item.after.clone(),
        })
        .collect();
    // Values that went back to what the file holds.
    result.extend(
        old.iter()
            .filter(|item| find(&new, &item.field).is_none())
            .map(|item| ValueChange {
                field: item.field.clone(),
                before: item.after.clone(),
                after: item.before.clone(),
            }),
    );
    result.retain(|item| item.before != item.after);
    result
}

impl ProofOfConcept {
    /// A referenced record's EditorID when it has been read, otherwise its FormID.
    fn change_target_name(&self, raw: u32) -> String {
        match self.link_text(raw) {
            Some(name) => format!("{name} [{raw:08X}]"),
            None => format!("{raw:08X}"),
        }
    }

    fn change_record_label(&self, edit: &SessionEdit) -> String {
        let source = edit.source();
        let editor_id = match edit {
            SessionEdit::EditorId(edit) => Some(edit.value.clone()),
            _ => self.record_editor_id(source),
        };
        let id = source.location.raw_form_id;
        editor_id.map_or_else(
            || format!("{} {id:08X}", record_name(source.signature)),
            |name| format!("{name} [{id:08X}]"),
        )
    }

    /// Drafts grouped by plugin, with one row per changed value.
    pub(crate) fn changes_table(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let edits: Vec<SessionEdit> = self
            .draft_workspace
            .all_edits()
            .into_iter()
            .cloned()
            .collect();
        let mut table = div().flex().flex_col().w_full();
        let mut plugin = String::new();
        let mut row = 0usize;
        // Plugins with whole-plugin steps come first, with the edits each step took in.
        for (at, name) in self.unsaved_names().into_iter().enumerate() {
            table = table.child(self.change_group(&name, usize::MAX - at, cx));
            let steps = self.draft_workspace.plugin_steps();
            for step in steps.filter(|step| step.name.eq_ignore_ascii_case(&name)) {
                table = table
                    .child(change_row().child(div().flex_1().min_w_0().child(step.note.clone())));
                for edit in step.included_edits() {
                    table = table.children(included_rows(edit));
                }
            }
            table = table.child(change_row().child(note(tr!(
                "Use Undo or the History tab to take these steps back."
            ))));
        }
        for (position, edit) in edits.iter().enumerate() {
            let name = edit.source().plugin.name.clone();
            if name != plugin {
                plugin.clone_from(&name);
                table = table.child(if self.unsaved_state(&name).is_some() {
                    change_row().child(tr!("Later edits in {name}", name = name))
                } else {
                    self.change_group(&name, position, cx)
                });
            }
            let name_of = |raw| self.change_target_name(raw);
            for (part, value) in draft_values(edit, &name_of).into_iter().enumerate() {
                let open = edit.clone();
                // A flex cell, so that the button is only as wide as its text.
                let mut action = cell(ACTION_WIDTH).flex().justify_end();
                if part == 0 {
                    let discard = edit.clone();
                    action = action.child(
                        btn(("discard-session-draft", position))
                            .text_size(px(12.))
                            .child(tr!("Discard"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.discard_edit(&discard, cx);
                                cx.notify();
                            })),
                    );
                }
                table = table.child(
                    change_row()
                        .child(
                            named(("open-session-draft", row))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .text_color(rgb(PRIMARY))
                                .child(if part == 0 {
                                    self.change_record_label(edit)
                                } else {
                                    String::new()
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_draft(open.clone(), cx);
                                    cx.notify();
                                })),
                        )
                        .child(cell(FIELD_WIDTH).child(value.field))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(rgb(MUTED))
                                .child(escaped_draft_text(&value.before)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(escaped_draft_text(&value.after)),
                        )
                        .child(action),
                );
                row += 1;
            }
        }
        if edits.is_empty() && self.unsaved_names().is_empty() {
            table = table.child(div().p_4().child(note(tr!("No changes yet."))));
        }
        div()
            .id("changes-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.view.changes_scroll)
            .child(table)
    }

    fn change_group(&self, name: &str, position: usize, cx: &mut Context<Self>) -> gpui::Div {
        let export = name.to_owned();
        // Laid out like the heading of the Referenced by tab.
        let head = bar()
            .px_4()
            .py_2()
            .child(
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(name.to_owned()),
            )
            .child(div().flex_1())
            .children(self.unsaved_state(name).is_none().then(|| {
                let copied = name.to_owned();
                btn(("prepare-plugin-copy", position))
                    .text_size(px(12.))
                    .child(tr!("Save a copy elsewhere"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.prepare_draft_export(copied.clone(), cx);
                        cx.notify();
                    }))
            }))
            .child(
                primary(("save-plugin", position))
                    .text_size(px(12.))
                    .child(tr!("Save"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_save(Some(&export), false, window, cx);
                        cx.notify();
                    })),
            );
        let columns = change_row()
            .bg(rgb(HEAD))
            .text_size(px(12.))
            .text_color(rgb(HEAD_INK))
            .child(div().flex_1().child(tr!("Record")))
            .child(cell(FIELD_WIDTH).child(tr!("Field")))
            .child(div().flex_1().child(tr!("Before")))
            .child(div().flex_1().child(tr!("After")))
            .child(cell(ACTION_WIDTH));
        div().flex().flex_col().child(head).child(columns)
    }

    /// Every step this session, newest first. Clicking one returns to it.
    pub(crate) fn history_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let name_of = |raw| self.change_target_name(raw);
        let steps = self.draft_workspace.history();
        let current = steps.iter().filter(|step| step.applied).count();
        let mut list = div().flex().flex_col().w_full();
        for (index, step) in steps.iter().enumerate().rev() {
            let mark = if index + 1 == current {
                tr!("● now").to_owned()
            } else if step.applied {
                String::new()
            } else {
                tr!("undone").to_owned()
            };
            if let Some(plugin) = step.plugin {
                let text = plugin.note.clone();
                list = list.child(history_row(index + 1, mark, text, step.applied, cx));
                continue;
            }
            let Some(edit) = step.after.or(step.before) else {
                continue;
            };
            let values = step_values(step.before, step.after, &name_of)
                .into_iter()
                .map(|value| {
                    format!(
                        "{}: {} → {}",
                        value.field,
                        escaped_draft_text(&value.before),
                        escaped_draft_text(&value.after)
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ");
            let verb = if step.after.is_none() {
                tr!("Discarded · ")
            } else {
                ""
            };
            let text = format!(
                "{verb}{} · {} · {values}",
                self.change_record_label(edit),
                edit.source().plugin.name
            );
            list = list.child(history_row(index + 1, mark, text, step.applied, cx));
        }
        if steps.is_empty() {
            list = list.child(div().p_4().child(note(tr!("No changes this session."))));
        } else {
            let mark = if current == 0 { tr!("● now") } else { "" };
            list = list.child(history_row(
                0,
                mark.to_owned(),
                tr!("Start (before these steps)").to_owned(),
                true,
                cx,
            ));
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(div().flex_none().px_4().py_2().child(note(
                tr!("Click a step to go back to it. Making a new change then removes the undone steps. History is lost when the app closes."),
            )))
            .child(scrolled(
                div()
                    .id("history-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.view.history_scroll)
                    .child(list),
                &self.view.history_scroll,
            ))
    }
}

/// An edit that a later copy took in. It can only be undone together with that step, and
/// its record may have moved, so it is named by what it was.
fn included_rows(edit: &SessionEdit) -> Vec<gpui::Div> {
    let source = edit.source();
    let id = source.location.raw_form_id;
    let label = format!("{} {id:08X}", record_name(source.signature));
    let values = draft_values(edit, &|raw| format!("{raw:08X}")).into_iter();
    let rows = values.enumerate().map(|(part, value)| {
        change_row()
            .text_color(rgb(MUTED))
            .child(div().flex_1().min_w_0().child(if part == 0 {
                label.clone()
            } else {
                String::new()
            }))
            .child(cell(FIELD_WIDTH).child(value.field))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(escaped_draft_text(&value.before)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(escaped_draft_text(&value.after)),
            )
            .child(cell(ACTION_WIDTH).child(tr!("included")))
    });
    rows.collect()
}

fn change_row() -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_1()
        .border_b_1()
        .border_color(rgb(ROW_LINE))
}

fn history_row(
    applied: usize,
    mark: String,
    text: String,
    active: bool,
    cx: &mut Context<ProofOfConcept>,
) -> gpui::Stateful<gpui::Div> {
    change_row()
        .id(("history-step", applied))
        .debug_selector(|| on_screen(format!("history-step-{applied}")))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(HINT)))
        .when(!active, |row| row.text_color(rgb(MUTED)))
        .child(cell(56.).text_size(px(12.)).child(mark))
        .child(div().flex_1().min_w_0().child(text))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.go_to_step(applied, cx);
            cx.notify();
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(field: &str, before: &str, after: &str) -> ValueChange {
        ValueChange {
            field: field.into(),
            before: before.into(),
            after: after.into(),
        }
    }

    #[test]
    fn a_step_shows_only_what_it_changed() {
        let source = draft::DraftSource {
            plugin: sesp_service::Plugin {
                localized: false,
                name: "a.esp".into(),
                masters: vec![],
            },
            signature: *b"ARMO",
            location: sesp_service::RecordLocation {
                raw_form_id: 0x800,
                offset: 0,
                flags: 0,
            },
        };
        let edit = |value: &str| {
            SessionEdit::EditorId(draft::DraftEdit {
                snapshot: draft::EditorIdSnapshot {
                    source: source.clone(),
                    value: "Old".into(),
                },
                value: value.into(),
            })
        };
        let name_of = |raw: u32| raw.to_string();
        let (first, second) = (edit("One"), edit("Two"));
        assert_eq!(
            step_values(None, Some(&first), &name_of),
            [text("Editor ID", "Old", "One")]
        );
        assert_eq!(
            step_values(Some(&first), Some(&second), &name_of),
            [text("Editor ID", "One", "Two")]
        );
        assert_eq!(
            step_values(Some(&second), None, &name_of),
            [text("Editor ID", "Two", "Old")]
        );
        assert!(step_values(Some(&first), Some(&first), &name_of).is_empty());
        assert_eq!(shown(String::new()), "(empty)");
    }
}
