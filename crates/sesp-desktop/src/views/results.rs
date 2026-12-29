//! Generated layout for one area of the workbench. Domain rules stay in `sesp-service`.
use super::kit::*;
use crate::language::tr;
use crate::*;

impl ProofOfConcept {
    pub(crate) fn overrides_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut root = div().flex().flex_col().gap_2().p_4().size_full().min_h_0();
        root = root.child(tr!("Records with the same origin and object ID; listed in approximate plugin order. No winning override is calculated."));
        let can_return_to_source = self.override_request.as_ref().is_some_and(|request| {
            (self.record_context.as_ref() == Some(&request.source)
                && self.current_location.as_ref() == Some(&request.location))
                || self.reference_history.as_ref().is_some_and(|previous| {
                    previous.context == request.source && previous.location == request.location
                })
        });
        if can_return_to_source {
            root = root.child(
                btn("overrides-back-record")
                    .child(tr!("Back to source record"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.back_to_override_source();
                        cx.notify();
                    })),
            );
        }
        let count = self
            .override_results
            .as_ref()
            .map_or(0, |results| results.matches.len());
        root.child(scrolled(
            uniform_list(
                "override-results",
                count,
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    let mut rows = Vec::new();
                    if let (Some(results), Some(request)) =
                        (&this.override_results, &this.override_request)
                    {
                        for row in range {
                            let hit = results.matches[row].clone();
                            let warning = if hit.signature != request.signature {
                                tr!(" — different signature: possible collision")
                            } else {
                                ""
                            };
                            let text = tr!(
                                "{plugin} · {a} · {raw_form_id} · flags {flags}{warning}",
                                plugin = hit.plugin,
                                a = signature_label(hit.signature),
                                raw_form_id = format!("{:08X}", hit.location.raw_form_id),
                                flags = format!("{:08X}", hit.location.flags),
                                warning = warning
                            );
                            rows.push(
                                div()
                                    .id(row)
                                    .debug_selector(|| on_screen(format!("result {}", row)))
                                    .py_1()
                                    .cursor_pointer()
                                    .child(text)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.compare_override(hit.clone(), cx);
                                        cx.notify();
                                    })),
                            );
                        }
                    }
                    rows
                }),
            )
            .track_scroll(self.view.lists.overrides.clone())
            .size_full(),
            &self.view.lists.overrides,
        ))
    }
}

impl ProofOfConcept {
    pub(crate) fn comparison_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut root = div().flex().flex_col().gap_2().p_4();
        root = root.child(if self.comparison_uses_drafts {
            tr!("Comparing session values where drafts exist.")
        } else {
            tr!("Comparing original file values.")
        });
        root = root.child(tr!("Raw decoded subrecord bytes are aligned by signature and occurrence; subrecord order is not compared. Field comparisons cover supported schemas only. FormID differences can reflect different master slots."));
        if let Some(hit) = self.override_compare_hit.clone()
            && !self.loading
        {
            let next_mode = !self.comparison_uses_drafts;
            root = root.child(
                btn("toggle-comparison-drafts")
                    .child(if next_mode {
                        tr!("Compare with session drafts")
                    } else {
                        tr!("Compare original files")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.compare_override_mode(hit.clone(), next_mode, cx);
                        cx.notify();
                    })),
            );
        }
        if let (Some(target), Some(request)) = (&self.override_target, &self.override_request)
            && target.summary.types[target.type_index].signature != request.signature
        {
            root = root.child(tr!(
                "Different record signatures: this may be a FormID collision, not an override."
            ));
        }
        if let Some(comparison) = &self.override_comparison {
            root = root.child(tr!("Record flags: source {source_flags} · target {target_flags} · drafted subrecords: source {source_drafts}, target {target_drafts}", source_flags = format!("{:08X}", comparison.source_flags), target_flags = format!("{:08X}", comparison.target_flags), source_drafts = comparison.source_drafts, target_drafts = comparison.target_drafts));
        }
        if self.override_target.is_some() {
            root = root.child(
                btn("inspect-compared-record")
                    .child(tr!("Inspect compared record"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.inspect_compared_override();
                        cx.notify();
                    })),
            );
        }
        root = root.child(tr!(
            "Select a subrecord below to compare its supported decoded fields."
        ));
        if let (Some(comparison), Some(target), Some(row)) = (
            &self.override_comparison,
            &self.override_target,
            self.selected_comparison_field,
        ) {
            match comparison.field_comparison(&target.details, row) {
                Ok(fields) => {
                    for line in field_comparison_lines(&fields) {
                        root = root.child(line);
                    }
                }
                Err(error) => {
                    root = root.child(tr!(
                        "Cannot compare fields: {error}",
                        error = crate::language::reason(&error)
                    ));
                }
            }
        }
        let count = self
            .override_comparison
            .as_ref()
            .map_or(0, |comparison| comparison.differences.len());
        root = root.child(
            scrolled(
                uniform_list(
                    "override-comparison",
                    count,
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        let mut rows = Vec::new();
                        if let Some(comparison) = &this.override_comparison {
                            for row in range {
                                let diff = &comparison.differences[row];
                                let label = match diff.kind {
                                    sesp_service::DifferenceKind::Same => tr!("Same bytes"),
                                    sesp_service::DifferenceKind::Changed => tr!("Different bytes"),
                                    sesp_service::DifferenceKind::SourceOnly => tr!("Source only"),
                                    sesp_service::DifferenceKind::TargetOnly => tr!("Target only"),
                                };
                                rows.push(
                                    div()
                                        .id(row)
                                        .debug_selector(|| on_screen(format!("result {}", row)))
                                        .py_1()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.selected_comparison_field = Some(row);
                                            cx.notify();
                                        }))
                                        .child(tr!("{a} #{occurrence} · {label} · source {b}{c} · target {d}{e}", a = signature_label(diff.signature), occurrence = diff.occurrence, label = label, b = byte_summary_label(diff.source.as_ref()), c = if diff.source_drafted {
                                                tr!(" (session draft)")
                                            } else {
                                                ""
                                            }, d = byte_summary_label(diff.target.as_ref()), e = if diff.target_drafted {
                                                tr!(" (session draft)")
                                            } else {
                                                ""
                                            })),
                                );
                            }
                        }
                        rows
                    }),
                )
                .track_scroll(self.view.lists.comparison.clone())
                .size_full(),
                &self.view.lists.comparison,
            )
            .flex_none()
            .h(px(360.)),
        );
        root
    }
}

impl ProofOfConcept {
    pub(crate) fn selection_results_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut root = div().flex().flex_col().gap_2().p_4().size_full().min_h_0();
        root = root.child(
            btn("selection-back-plugins")
                .child(tr!("Back to plugins"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.loading {
                        this.browser = BrowserView::Plugins;
                    }
                    cx.notify();
                })),
        );
        if let Some(cursor) = self.selection_next_cursor.clone() {
            root = root.child(
                btn("search-next-selection-batch")
                    .child(tr!("Search next batch of selected plugins"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.search_selected_editor_batch(Some(cursor.clone()), cx);
                        cx.notify();
                    })),
            );
        }
        if self.selection_editor_results.is_some() {
            root = root.child(
                btn("search-first-selection-batch")
                    .child(tr!("Restart search from first batch"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_selected_editor_batch(None, cx);
                        cx.notify();
                    })),
            );
        }
        let count = self
            .selection_editor_results
            .as_ref()
            .map_or(0, |result| result.matches.len());
        root.child(scrolled(
            uniform_list(
                "selection-results",
                count,
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    let mut rows = Vec::new();
                    if let Some(results) = &this.selection_editor_results {
                        for row in range {
                            let hit = results.matches[row].clone();
                            let text = format!(
                                "{} · {} · {:08X} · {}{}",
                                hit.plugin,
                                signature_label(hit.signature),
                                hit.location.raw_form_id,
                                hit.preview,
                                if hit.drafted {
                                    tr!(" · session draft")
                                } else {
                                    ""
                                }
                            );
                            rows.push(
                                div()
                                    .id(row)
                                    .debug_selector(|| on_screen(format!("result {}", row)))
                                    .py_1()
                                    .cursor_pointer()
                                    .child(text)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_selection_editor_match(hit.clone(), cx);
                                        cx.notify();
                                    })),
                            );
                        }
                    }
                    rows
                }),
            )
            .track_scroll(self.view.lists.selection.clone())
            .size_full(),
            &self.view.lists.selection,
        ))
    }
}
