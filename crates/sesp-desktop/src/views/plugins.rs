//! The plugin selection screen.
use super::kit::*;
use crate::language::tr;
use crate::*;

const WIDTHS: [f32; 4] = [44., 90., 90., 110.];

fn table_row() -> gpui::Div {
    div()
        .flex()
        .w_full()
        .items_center()
        .gap_2()
        .px_4()
        .border_b_1()
        .border_color(rgb(ROW_LINE))
}

impl ProofOfConcept {
    fn selection_bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut controls = div().flex().flex_col().flex_none().gap_2().px_4().pb_2();
        if let Some(search) = &self.search {
            controls = controls.child(div().w_full().child(Input::new(search)));
        }
        let mut row = bar();
        let chosen = sesp_service::selection_closure(&self.plugins, &self.targets)
            .map_or(self.targets.len(), |closure| closure.len());
        for (element, label, filter) in [
            ("filter-all", tr!("All").to_owned(), ListFilter::All),
            (
                "filter-selected",
                tr!("Selected ({chosen})", chosen = chosen),
                ListFilter::Selected,
            ),
            (
                "filter-active",
                tr!("Marked active").to_owned(),
                ListFilter::MarkedActive,
            ),
            (
                "filter-errors",
                tr!("Unreadable").to_owned(),
                ListFilter::Unreadable,
            ),
        ] {
            let current = std::mem::discriminant(&self.filter) == std::mem::discriminant(&filter);
            row = row.child(
                btn(element)
                    .when(current, |style| style.bg(rgb(SELECTED)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filter = match element {
                            "filter-selected" => ListFilter::Selected,
                            "filter-active" => ListFilter::MarkedActive,
                            "filter-errors" => ListFilter::Unreadable,
                            _ => ListFilter::All,
                        };
                        cx.notify();
                    })),
            );
        }
        controls.child(
            row.child(div().flex_1())
                .child(
                    btn("select-all")
                        .child(tr!("Select all"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.select_all();
                            cx.notify();
                        })),
                )
                .child(
                    btn("select-none")
                        .child(tr!("Select none"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.select_none();
                            cx.notify();
                        })),
                ),
        )
    }

    /// Searching inside records only makes sense once something is ticked.
    fn record_search_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let input = self
            .editor_input
            .as_ref()
            .filter(|_| !self.targets.is_empty())?;
        Some(
            bar()
                .flex_none()
                .px_4()
                .py_2()
                .border_t_1()
                .border_color(rgb(ROW_LINE))
                .bg(rgb(HINT))
                .child(tr!("Find a record by EditorID"))
                .child(
                    div()
                        .debug_selector(|| on_screen("find-text".into()))
                        .flex_1()
                        .min_w(px(200.))
                        .child(Input::new(input)),
                )
                .child(
                    btn("search-selection-editor-ids")
                        .child(tr!("Search selected plugins"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.search_selected_editor_ids(cx);
                            cx.notify();
                        })),
                ),
        )
    }

    /// Title, plugin count and folder on one line; other messages below it.
    fn selection_header(&self) -> gpui::Div {
        let heading = bar().child(title(tr!("Select plugins")));
        let header = div().flex().flex_col().flex_none().px_4().py_3().gap_1();
        let lines: Vec<&String> = self.lines.iter().take(3).collect();
        let summary = match lines.as_slice() {
            [directory, count, order] => directory
                .strip_prefix("Directory: ")
                .zip(count.strip_prefix("Visible plugin files: "))
                .map(|(directory, _)| {
                    // One line per listed plugin, also for new ones.
                    let count = self.lines.len() - 3;
                    (
                        tr!(
                            "{count} plugins · {directory}",
                            count = count,
                            directory = directory
                        ),
                        *order,
                    )
                }),
            _ => None,
        };
        let Some((summary, order)) = summary else {
            return lines
                .into_iter()
                .fold(header.child(heading), |header, line| {
                    header.child(note(line.clone()))
                });
        };
        let header = header.child(heading.child(note(summary)));
        if order.starts_with("Approximate order") {
            header
        } else {
            header.child(note(order.clone()).text_color(rgb(WARN)))
        }
    }

    pub(crate) fn plugins_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let states =
            sesp_service::selection_states(&self.plugins, &self.targets).unwrap_or_default();
        let required = states
            .iter()
            .filter(|state| **state == sesp_service::Inclusion::Required)
            .count();
        let mut intro = self.selection_header();
        if let Some(path) = self.candidate.clone() {
            intro = intro.child(
                bar()
                    .child(tr!("Detected game Data directory: {a}", a = path.display()))
                    .child(
                        primary("scan-detected")
                            .child(tr!("Scan detected directory"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.scan_chosen_directory(
                                    path.clone(),
                                    this.view.local_app_data.clone(),
                                    cx,
                                );
                            })),
                    ),
            );
        }
        let head = table_row()
            .flex_none()
            .py_1()
            .bg(rgb(HEAD))
            .text_size(px(12.))
            .text_color(rgb(HEAD_INK))
            .child(cell(WIDTHS[0]))
            .child(div().flex_1().child(tr!("Plugin")))
            .child(cell(WIDTHS[1]).child(tr!("Type")))
            .child(cell(WIDTHS[2]).child(tr!("Profile")))
            .child(cell(WIDTHS[3]).child(tr!("Selection")))
            .child(cell(70.));
        let visible: Vec<usize> = self
            .visible_rows()
            .into_iter()
            .filter(|index| *index >= 3)
            .collect();
        let table = uniform_list(
            "plugins",
            visible.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let states = sesp_service::selection_states(&this.plugins, &this.targets)
                    .unwrap_or_default();
                let reasons =
                    sesp_service::required_by(&this.plugins, &this.targets).unwrap_or_default();
                range
                    .map(|visible_index| {
                        let index = visible[visible_index];
                        let line = this.lines[index].clone();
                        let found = line.split_once(": ").and_then(|(name, rest)| {
                            this.plugins
                                .iter()
                                .position(|plugin| plugin.name == name)
                                .map(|position| (name.to_owned(), rest.to_owned(), position))
                        });
                        let row = table_row().h(px(40.)).whitespace_nowrap().overflow_hidden();
                        let Some((name, rest, position)) = found else {
                            return row
                                .id(index)
                                .text_color(rgb(WARN))
                                .child(cell(WIDTHS[0]))
                                .child(line);
                        };
                        let (mark, selection) = match states.get(position) {
                            Some(sesp_service::Inclusion::Explicit) => ("☑", tr!("Selected")),
                            Some(sesp_service::Inclusion::Required) => ("▣", tr!("Required")),
                            _ => ("☐", tr!("Available")),
                        };
                        let flags = rest
                            .split_once("flags 0x")
                            .and_then(|(_, tail)| tail.split(',').next())
                            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                            .unwrap_or(0);
                        let kind = match sesp_service::plugin_kind(&name, flags) {
                            sesp_service::PluginKind::Master => tr!("Master"),
                            sesp_service::PluginKind::Light => tr!("Light"),
                            sesp_service::PluginKind::Regular => tr!("Plugin"),
                        };
                        let unsaved = rest.ends_with(super::unsaved::NOT_SAVED);
                        let profile = if unsaved {
                            tr!("Not saved")
                        } else if rest.ends_with("[marked active in plugins.txt]") {
                            tr!("Active")
                        } else if rest.ends_with("in plugins.txt]") {
                            tr!("Inactive")
                        } else {
                            "—"
                        };
                        let needed =
                            reasons
                                .get(position)
                                .filter(|names| !names.is_empty())
                                .map(|names| {
                                    let shown = names
                                        .iter()
                                        .take(3)
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    if names.len() > 3 {
                                        tr!(
                                            "required by {shown} and {a} more",
                                            shown = shown,
                                            a = names.len() - 3
                                        )
                                    } else {
                                        tr!("required by {shown}", shown = shown)
                                    }
                                });
                        let chosen = matches!(
                            states.get(position),
                            Some(
                                sesp_service::Inclusion::Explicit
                                    | sesp_service::Inclusion::Required
                            )
                        );
                        let click_name = name.clone();
                        let open_name = name.clone();
                        let mut entry = row
                            .id(("select-plugin", index))
                            .debug_selector(|| on_screen(format!("select {name}")))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(HINT)))
                            .when(chosen, |style| style.bg(rgb(0xe9f2fb)))
                            .child(cell(WIDTHS[0]).text_size(px(18.)).child(mark))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .gap_2()
                                    .overflow_hidden()
                                    .child(name)
                                    .children(needed.map(note)),
                            )
                            .child(cell(WIDTHS[1]).child(kind))
                            .child(cell(WIDTHS[2]).child(profile))
                            .child(cell(WIDTHS[3]).child(selection))
                            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                                this.click_plugin(&click_name, event.click_count(), cx);
                                cx.notify();
                            }));
                        let mut action = cell(70.).flex().justify_end();
                        if chosen {
                            action = action.child(
                                btn(("inspect-plugin", index)).child(tr!("Open")).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_plugin(open_name.clone(), cx);
                                        cx.notify();
                                    }),
                                ),
                            );
                        }
                        entry = entry.child(action);
                        entry
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.view.plugin_scroll.clone())
        .size_full();
        let table = scrolled(table, &self.view.plugin_scroll);
        let load = if self.targets.is_empty() {
            div().child(note(tr!("Tick a plugin to continue")))
        } else {
            div().child(
                primary("load-selected")
                    .child(tr!("Load selected"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(name) = this.targets.first().cloned() {
                            this.open_plugin(name, cx);
                        }
                        cx.notify();
                    })),
            )
        };
        div()
            .size_full()
            .min_h_0()
            .flex()
            .justify_center()
            .p_4()
            .child(
                div()
                    .w_full()
                    .max_w(px(1100.))
                    .h_full()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(0xcbd6e2))
                    .rounded_md()
                    .child(intro)
                    .child(self.selection_bar(cx))
                    .child(head)
                    .child(table)
                    .children(self.record_search_bar(cx))
                    .child(
                        bar()
                            .flex_none()
                            .justify_between()
                            .px_4()
                            .py_2()
                            .child(tr!(
                                "{targets} selected · {required} required",
                                targets = self.targets.len(),
                                required = required
                            ))
                            .child(load),
                    ),
            )
    }
}
