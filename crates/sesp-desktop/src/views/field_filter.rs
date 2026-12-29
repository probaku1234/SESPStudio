//! The filter above a record's fields, by field name and by value, like SSEEdit's.
use super::field_tree::FieldNode;
use super::kit::{HINT, bar, btn, named, note};
use crate::language::tr;
use crate::*;
use gpui_component::Sizable;

/// What the boxes and choices above the fields hold. It stays while moving between
/// records.
#[derive(Clone, Debug, Default)]
pub(crate) struct FieldFilter {
    pub(crate) name: String,
    pub(crate) value: String,
    /// A row needs only one of the two instead of both.
    pub(crate) either: bool,
    /// Also show the rows below a match.
    pub(crate) children: bool,
    /// Also show the rows beside a match.
    pub(crate) siblings: bool,
    /// Also show the rows beside the group that holds a match.
    pub(crate) parents_siblings: bool,
}

impl FieldFilter {
    pub(crate) fn is_active(&self) -> bool {
        !self.name.trim().is_empty() || !self.value.trim().is_empty()
    }

    /// Whether the row itself is one that was asked for.
    fn matches(&self, node: &FieldNode) -> bool {
        let holds = |text: &str, part: &str| text.to_lowercase().contains(part);
        let name = self.name.trim().to_lowercase();
        let value = self.value.trim().to_lowercase();
        // The name shown, the English one and the code all count.
        let by_name = (!name.is_empty()).then(|| {
            holds(&node.label, &name)
                || holds(&crate::language::english(&node.label), &name)
                || node
                    .signature
                    .is_some_and(|code| holds(&signature_label(code), &name))
        });
        let by_value = (!value.is_empty()).then(|| holds(&node.value, &value));
        match (by_name, by_value) {
            (Some(name), Some(value)) if self.either => name || value,
            (Some(name), Some(value)) => name && value,
            (one, other) => one.or(other).unwrap_or(true),
        }
    }
}

/// What the two boxes ask for.
pub(crate) fn field_filter_hints() -> [&'static str; 2] {
    [tr!("Filter by name"), tr!("Filter by value")]
}

/// The rows that match, with the groups that hold them and whatever else is kept.
/// `edited` stays in sight, so that a new value does not take its own row away.
pub(crate) fn filtered(
    nodes: Vec<FieldNode>,
    filter: &FieldFilter,
    edited: Option<&str>,
) -> Vec<FieldNode> {
    // The group each row is in.
    let mut above: Vec<usize> = Vec::new();
    let parents: Vec<Option<usize>> = nodes
        .iter()
        .enumerate()
        .map(|(at, node)| {
            above.truncate(node.depth);
            let parent = above.last().copied();
            above.push(at);
            parent
        })
        .collect();
    let matched: Vec<bool> = nodes
        .iter()
        .map(|node| filter.matches(node) || (node.changed && edited == Some(node.key.as_str())))
        .collect();
    let mut keep = matched.clone();
    // Groups that have a match directly in them, and those one level further out.
    let mut near = std::collections::HashSet::new();
    let mut far = std::collections::HashSet::new();
    for (at, _) in matched.iter().enumerate().filter(|(_, matched)| **matched) {
        near.insert(parents[at]);
        if let Some(parent) = parents[at] {
            far.insert(parents[parent]);
        }
        let mut group = parents[at];
        while let Some(found) = group {
            keep[found] = true;
            group = parents[found];
        }
    }
    for at in 0..nodes.len() {
        let below_match = || {
            std::iter::successors(parents[at], |&group| parents[group]).any(|group| matched[group])
        };
        keep[at] |= (filter.siblings && near.contains(&parents[at]))
            || (filter.parents_siblings && far.contains(&parents[at]))
            || (filter.children && below_match());
    }
    nodes
        .into_iter()
        .zip(keep)
        .filter_map(|(node, keep)| keep.then_some(node))
        .collect()
}

impl ProofOfConcept {
    /// The rows of the open record as the list shows them.
    pub(crate) fn shown_nodes(&self, nodes: Vec<FieldNode>) -> Vec<FieldNode> {
        let filter = &self.view.field_filter;
        if !filter.is_active() {
            return super::field_tree::visible(nodes, &self.view.folded_fields);
        }
        // A match in a folded group is shown all the same.
        filtered(nodes, filter, self.view.selected_node.as_deref())
    }

    /// The two boxes above the fields, with a warning and `buttons` on the same line.
    pub(crate) fn field_filter_bar(
        &self,
        warning: Option<gpui::Div>,
        buttons: Vec<gpui::Stateful<gpui::Div>>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut row = bar().flex_none().px_4().py_1().bg(rgb(HINT));
        if let Some([name, value]) = self.view.field_filter_inputs.as_ref() {
            let boxed = |id: &'static str, input: &Entity<InputState>| {
                // A column stretches the box over the whole share of the line.
                named(id)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(80.))
                    .child(Input::new(input).small())
            };
            row = row
                .child(boxed("field-filter-name", name))
                .child(
                    btn("field-filter-join")
                        .text_size(px(12.))
                        .child(if self.view.field_filter.either {
                            tr!("or")
                        } else {
                            tr!("and")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.view.field_filter.either ^= true;
                            cx.notify();
                        })),
                )
                .child(boxed("field-filter-value", value));
        }
        row.children(warning.map(|warning| warning.flex_1().min_w_0()))
            .children(buttons)
    }

    /// What else a filtered list keeps. Shown while something is filtered.
    pub(crate) fn field_filter_options(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let filter = &self.view.field_filter;
        if !filter.is_active() {
            return None;
        }
        let keep = |id: &'static str, on: bool, label: &str| {
            btn(id)
                .text_size(px(12.))
                .child(format!("{} {label}", if on { "☑" } else { "☐" }))
        };
        Some(
            bar()
                .flex_none()
                .px_4()
                .py_1()
                .bg(rgb(HINT))
                .child(note(tr!("Keep:")))
                .child(
                    keep("keep-children", filter.children, tr!("children")).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.view.field_filter.children ^= true;
                            cx.notify();
                        },
                    )),
                )
                .child(
                    keep("keep-siblings", filter.siblings, tr!("siblings")).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.view.field_filter.siblings ^= true;
                            cx.notify();
                        },
                    )),
                )
                .child(
                    keep(
                        "keep-parents-siblings",
                        filter.parents_siblings,
                        tr!("parent's siblings"),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.view.field_filter.parents_siblings ^= true;
                        cx.notify();
                    })),
                )
                .child(div().flex_1())
                .child(
                    btn("field-filter-clear")
                        .text_size(px(12.))
                        .child(tr!("Clear filter"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_field_filter(window, cx);
                            cx.notify();
                        })),
                ),
        )
    }

    fn clear_field_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view.field_filter.name.clear();
        self.view.field_filter.value.clear();
        for input in self.view.field_filter_inputs.iter().flatten() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    /// The two boxes of the filter, made with the window.
    pub(crate) fn build_field_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inputs = field_filter_hints()
            .map(|hint| cx.new(|cx| InputState::new(window, cx).placeholder(hint)));
        for (at, input) in inputs.iter().enumerate() {
            self.view.field_filter_subscriptions.push(cx.subscribe_in(
                input,
                window,
                move |this, state, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let typed = state.read(cx).value().to_string();
                        let filter = &mut this.view.field_filter;
                        *(if at == 0 {
                            &mut filter.name
                        } else {
                            &mut filter.value
                        }) = typed;
                        cx.notify();
                    }
                },
            ));
        }
        self.view.field_filter_inputs = Some(inputs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(depth: usize, label: &str, value: &str) -> FieldNode {
        FieldNode {
            key: label.into(),
            depth,
            label: label.into(),
            value: value.into(),
            ..FieldNode::default()
        }
    }

    /// Data: Priority 10, Sliders: (Heavy 1). Model: Path a.nif. Other: Note.
    fn rows() -> Vec<FieldNode> {
        vec![
            row(0, "Data", ""),
            row(1, "Priority", "10"),
            row(1, "Sliders", ""),
            row(2, "Heavy", "1"),
            row(0, "Model", ""),
            row(1, "Path", "a.nif"),
            row(0, "Other", "Note"),
        ]
    }

    fn shown(filter: FieldFilter) -> Vec<String> {
        let rows = filtered(rows(), &filter, None);
        rows.into_iter().map(|row| row.label).collect()
    }

    fn by(name: &str, value: &str) -> FieldFilter {
        FieldFilter {
            name: name.into(),
            value: value.into(),
            ..FieldFilter::default()
        }
    }

    #[test]
    fn a_match_is_shown_with_the_groups_that_hold_it() {
        assert_eq!(shown(by("heavy", "")), ["Data", "Sliders", "Heavy"]);
        assert_eq!(shown(by("", "A.NIF")), ["Model", "Path"]);
        assert_eq!(shown(by("priority", "10")), ["Data", "Priority"]);
        assert!(shown(by("priority", "a.nif")).is_empty());
        let either = FieldFilter {
            either: true,
            ..by("priority", "a.nif")
        };
        assert_eq!(shown(either), ["Data", "Priority", "Model", "Path"]);
    }

    #[test]
    fn more_rows_are_kept_on_request() {
        let children = FieldFilter {
            children: true,
            ..by("data", "")
        };
        assert_eq!(shown(children), ["Data", "Priority", "Sliders", "Heavy"]);
        let siblings = FieldFilter {
            siblings: true,
            ..by("priority", "")
        };
        assert_eq!(shown(siblings), ["Data", "Priority", "Sliders"]);
        let beside_group = FieldFilter {
            parents_siblings: true,
            ..by("heavy", "")
        };
        assert_eq!(
            shown(beside_group),
            ["Data", "Priority", "Sliders", "Heavy"]
        );
    }

    #[test]
    fn a_row_that_was_just_changed_stays() {
        let mut edited = rows();
        edited[1].changed = true;
        let kept = filtered(edited, &by("", "a.nif"), Some("Priority"));
        let labels: Vec<_> = kept.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, ["Data", "Priority", "Model", "Path"]);
    }
}
