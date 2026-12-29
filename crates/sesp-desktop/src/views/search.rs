//! Generated layout for one area of the workbench. Domain rules stay in `sesp-service`.
use super::kit::*;
use crate::language::tr;
use crate::*;

impl ProofOfConcept {
    pub(crate) fn search_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut root = div().flex().flex_col().gap_2().p_4().size_full().min_h_0();
        root = root
            .child(title(tr!("Search this plugin")))
            .child(note(tr!("Pick a record on the left, or search here.")));
        if self.plugin_editor_results.is_some()
            && !matches!(self.browser, BrowserView::SearchResults)
        {
            root = root.child(
                btn("back-plugin-search")
                    .child(tr!("Back to search results"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.loading {
                            this.browser = BrowserView::SearchResults;
                        }
                        cx.notify();
                    })),
            );
        }
        if self.plugin_form_results.is_some() && !matches!(self.browser, BrowserView::FormResults) {
            root = root.child(
                btn("back-form-search")
                    .child(tr!("Back to FormID results"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.loading {
                            this.browser = BrowserView::FormResults;
                        }
                        cx.notify();
                    })),
            );
        }
        if self.browser == BrowserView::Types {
            if let Some(input) = &self.record_search {
                root = root.child(field("find-form-id", input));
            }
            root = root.child(
                btn("search-all-form-ids")
                    .child(tr!("Find raw FormID in this plugin"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_all_form_ids();
                        cx.notify();
                    })),
            );
            if let Some(input) = &self.editor_input {
                root = root.child(field("find-text", input));
            }
            root = root.child(
                btn("search-all-editor-ids")
                    .child(tr!("Search EditorIDs in this plugin"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_all_editor_ids(cx);
                        cx.notify();
                    })),
            );
        }
        let count = self
            .inspected
            .as_ref()
            .map_or(0, |index| match self.browser {
                BrowserView::Types => index.types.len(),
                BrowserView::FormResults => self
                    .plugin_form_results
                    .as_ref()
                    .map_or(0, |result| result.matches.len()),
                BrowserView::SearchResults => self
                    .plugin_editor_results
                    .as_ref()
                    .map_or(0, |result| result.matches.len()),
                BrowserView::Records(type_index) => index.types.get(type_index).map_or(0, |kind| {
                    if let Some((_, result)) = self
                        .editor_results
                        .as_ref()
                        .filter(|(kind, _)| *kind == type_index)
                    {
                        return result.matches.len();
                    }
                    match sesp_service::parse_raw_form_id(&self.record_query) {
                        Ok(None) => kind.records.len(),
                        Ok(Some(id)) => kind.matching_raw_id(id).len(),
                        Err(_) => 0,
                    }
                }),
                BrowserView::Plugins
                | BrowserView::SelectionResults
                | BrowserView::Overrides
                | BrowserView::Comparison
                | BrowserView::Drafts
                | BrowserView::History
                | BrowserView::Referrers
                | BrowserView::Subrecords(_) => 0,
            });
        if matches!(self.browser, BrowserView::Records(_)) {
            root = root.child(tr!("Click a record to read its EditorID · raw file-relative FormID · file offset · flags"));
            if let Some(search) = &self.record_search {
                root = root.child(field("find-form-id", search));
            }
            if let Err(error) = sesp_service::parse_raw_form_id(&self.record_query) {
                root = root.child(error);
            }
            if let BrowserView::Records(type_index) = self.browser {
                if let Some(input) = &self.editor_input {
                    root = root.child(field("find-text", input));
                }
                root = root.child(
                    div()
                        .flex()
                        .gap_3()
                        .child(
                            btn("search-editor-id")
                                .child(tr!("Search EditorIDs"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.search_editor_ids(type_index, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            btn("clear-editor-results")
                                .child(tr!("Clear EditorID results"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if !this.loading {
                                        this.editor_results = None;
                                        this.inspection = None;
                                    }
                                    cx.notify();
                                })),
                        ),
                );
            }
            root = root.child(tr!("{count} matching records", count = count));
        }
        root.child(scrolled(
            uniform_list(
                "record-browser",
                count,
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    let mut rows = Vec::new();
                    if let Some(index) = &this.inspected {
                        for row in range {
                            match this.browser {
                                BrowserView::Types => {
                                    let kind = &index.types[row];
                                    let label = tr!(
                                        "{a} — {records} records",
                                        a = signature_label(kind.signature),
                                        records = kind.records.len()
                                    );
                                    rows.push(
                                        div()
                                            .id(row)
                                            .debug_selector(|| on_screen(format!("result {}", row)))
                                            .py_1()
                                            .cursor_pointer()
                                            .child(label)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !this.loading {
                                                    this.browser = BrowserView::Records(row);
                                                }
                                                cx.notify();
                                            })),
                                    );
                                }
                                BrowserView::FormResults => {
                                    if let Some(result) = &this.plugin_form_results {
                                        let found = &result.matches[row];
                                        let type_index = found.type_index;
                                        let record_index = found.record_index;
                                        let kind = &index.types[type_index];
                                        let location = &kind.records[record_index];
                                        let label = format!(
                                            "{} · {:08X} · offset 0x{:X}",
                                            signature_label(kind.signature),
                                            location.raw_form_id,
                                            location.offset
                                        );
                                        rows.push(
                                            div()
                                                .id(row)
                                                .debug_selector(|| {
                                                    on_screen(format!("result {}", row))
                                                })
                                                .py_1()
                                                .cursor_pointer()
                                                .child(label)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.inspect_record(
                                                        type_index,
                                                        record_index,
                                                        cx,
                                                    );
                                                    cx.notify();
                                                })),
                                        );
                                    }
                                }
                                BrowserView::SearchResults => {
                                    if let Some(result) = &this.plugin_editor_results {
                                        let found = &result.matches[row];
                                        let type_index = found.type_index;
                                        let record_index = found.record_index;
                                        let kind = &index.types[type_index];
                                        let location = &kind.records[record_index];
                                        let label = tr!(
                                            "{a} · {raw_form_id} · EditorID: {preview}{b}",
                                            a = signature_label(kind.signature),
                                            raw_form_id = format!("{:08X}", location.raw_form_id),
                                            preview = found.preview,
                                            b = if found.drafted {
                                                tr!(" · session draft")
                                            } else {
                                                ""
                                            }
                                        );
                                        rows.push(
                                            div()
                                                .id(row)
                                                .debug_selector(|| {
                                                    on_screen(format!("result {}", row))
                                                })
                                                .py_1()
                                                .cursor_pointer()
                                                .child(label)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.inspect_record(
                                                        type_index,
                                                        record_index,
                                                        cx,
                                                    );
                                                    cx.notify();
                                                })),
                                        );
                                    }
                                }
                                BrowserView::Records(type_index) => {
                                    let kind = &index.types[type_index];
                                    let actual_row = if let Some((_, result)) = this
                                        .editor_results
                                        .as_ref()
                                        .filter(|(kind, _)| *kind == type_index)
                                    {
                                        result.matches[row].index
                                    } else {
                                        match sesp_service::parse_raw_form_id(&this.record_query) {
                                            Ok(None) => row,
                                            Ok(Some(id)) => kind.matching_raw_id(id)[row].1,
                                            Err(_) => continue,
                                        }
                                    };
                                    let item = &kind.records[actual_row];
                                    let editor = this
                                        .editor_results
                                        .as_ref()
                                        .filter(|(kind, _)| *kind == type_index)
                                        .map(|(_, result)| {
                                            tr!(
                                                " · EditorID: {preview}{a}",
                                                preview = result.matches[row].preview,
                                                a = if result.matches[row].drafted {
                                                    tr!(" (session draft)")
                                                } else {
                                                    ""
                                                }
                                            )
                                        })
                                        .unwrap_or_default();
                                    rows.push(
                                        div()
                                            .id(row)
                                            .debug_selector(|| on_screen(format!("result {}", row)))
                                            .py_1()
                                            .cursor_pointer()
                                            .child(format!(
                                                "{:08X} · 0x{:X} · 0x{:08X}{editor}",
                                                item.raw_form_id, item.offset, item.flags
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.inspect_record(type_index, actual_row, cx);
                                                cx.notify();
                                            })),
                                    );
                                }
                                BrowserView::Plugins
                                | BrowserView::SelectionResults
                                | BrowserView::Overrides
                                | BrowserView::Comparison
                                | BrowserView::Drafts
                                | BrowserView::History
                                | BrowserView::Referrers
                                | BrowserView::Subrecords(_) => {}
                            }
                        }
                    }
                    rows
                }),
            )
            .track_scroll(self.view.lists.search.clone())
            .size_full(),
            &self.view.lists.search,
        ))
    }
}
