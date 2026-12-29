//! Window frame: title bar, work area and status bar.
use super::{developer::PanelDrag, kit::*};
use crate::language::tr;
use crate::*;

pub(crate) const HEADER_HEIGHT: f32 = 40.;

/// Dragging the divider beside the record explorer. Nothing is drawn at the pointer.
struct ExplorerDrag;
impl Render for ExplorerDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

impl ProofOfConcept {
    pub(crate) fn clear_proposals(&mut self) {
        self.draft_proposal = None;
        self.numeric_proposal = None;
        self.text_proposal = None;
        self.list_proposal = None;
    }

    /// The session is about to move to another point, so nothing prepared still applies.
    pub(crate) fn leave_prepared_work(&mut self) {
        self.clear_proposals();
        self.export_plan = None;
        self.export_destination = None;
        self.invalidate_draft_searches();
    }

    pub(crate) fn go_to_step(&mut self, applied: usize, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.leave_prepared_work();
        self.inspection = Some(match self.draft_workspace.step_to(applied) {
            Ok(()) => tr!("Moved in history (session only).").into(),
            Err(error) => tr!(
                "Cannot move in history: {error}",
                error = crate::language::reason(&error)
            ),
        });
        self.sync_unsaved(None, cx);
    }

    pub(crate) fn history_step(&mut self, redo: bool, cx: &mut Context<Self>) {
        self.leave_prepared_work();
        let (result, done, nothing) = if redo {
            (
                self.draft_workspace.redo(),
                tr!("Draft redone (session only)."),
                tr!("Nothing to redo."),
            )
        } else {
            (
                self.draft_workspace.undo(),
                tr!("Draft undone (session only)."),
                tr!("Nothing to undo."),
            )
        };
        self.inspection = Some(match result {
            Ok(true) => done.into(),
            Ok(false) => nothing.into(),
            Err(error) if redo => tr!(
                "Cannot redo: {error}",
                error = crate::language::reason(error)
            ),
            Err(error) => tr!(
                "Cannot undo: {error}",
                error = crate::language::reason(error)
            ),
        });
        self.sync_unsaved(None, cx);
    }

    fn header(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_4()
            .h(px(HEADER_HEIGHT))
            .bg(rgb(HEADER))
            .text_color(rgb(0xffffff))
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("SESPstudio"),
            )
            .child(
                div()
                    .text_color(rgb(HEADER_MUTED))
                    .child(tr!("Plugin editor")),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(HEADER_MUTED))
                    .child("Skyrim Special Edition"),
            )
            .children(self.review_badge(cx))
            .child(self.ai_badge(cx))
            .child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(HEADER_BADGE))
                    .text_size(px(12.))
                    .child(match self.unsaved_names().len() {
                        0 => tr!("Unsaved changes: {a}", a = self.change_count()),
                        plugins => tr!(
                            "Unsaved changes: {a} · Plugins to save: {plugins}",
                            a = self.change_count(),
                            plugins = plugins
                        ),
                    }),
            )
    }

    /// Asks first when a plugin file is waiting to be saved.
    pub(crate) fn discard_everything(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.unsaved_names().is_empty() {
            let action = super::unsaved::UnsavedAction::DropAll;
            self.open_unsaved(String::new(), action, window, cx);
            cx.notify();
            return;
        }
        self.clear_proposals();
        self.export_plan = None;
        self.export_destination = None;
        self.invalidate_draft_searches();
        self.inspection = Some(match self.draft_workspace.discard_all() {
            Ok(()) => tr!("All session drafts and history discarded.").into(),
            Err(error) => tr!(
                "Cannot discard drafts: {error}",
                error = crate::language::reason(&error)
            ),
        });
        if self.browser == BrowserView::Drafts {
            self.browser = BrowserView::Plugins;
        }
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut status = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_4()
            .py_1()
            .border_t_1()
            .border_color(rgb(0xcad5e1))
            .bg(rgb(STATUS))
            .text_size(px(12.))
            .text_color(rgb(0x586e84));
        if let Some(error) = &self.error {
            status = status.child(div().text_color(rgb(WARN)).child(error.clone()));
        }
        status = status.child(div().flex_1().min_w_0().child(if self.saving {
            tr!("Saving Data directory preference…").to_owned()
        } else {
            self.inspection
                .clone()
                .unwrap_or_else(|| tr!("Ready").to_owned())
        }));
        if self.loading && !self.saving {
            status = status.child(btn("cancel-scan").child(tr!("Cancel operation")).on_click(
                cx.listener(|this, _, _, cx| {
                    this.cancelled.store(true, Ordering::Relaxed);
                    cx.notify();
                }),
            ));
        }
        status.children(self.developer_badge(cx))
    }

    /// The record, who uses it, what will be saved, and the steps taken.
    fn tab_bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let open = match self.browser {
            BrowserView::Referrers | BrowserView::Drafts | BrowserView::History => self.browser,
            _ => BrowserView::Types,
        };
        let changes = tr!("Changes ({a})", a = self.change_count());
        let mut tabs = div()
            .flex()
            .flex_none()
            .gap_1()
            .px_4()
            .pt_1()
            .bg(rgb(TOOLBAR))
            .border_b_1()
            .border_color(rgb(LINE));
        for (view, id, label) in [
            (BrowserView::Types, "tab-fields", tr!("Fields").to_owned()),
            (
                BrowserView::Referrers,
                "tab-referrers",
                self.referrers_label(),
            ),
            (BrowserView::Drafts, "tab-changes", changes),
            (
                BrowserView::History,
                "tab-history",
                tr!("History ({a})", a = self.draft_workspace.history().len()),
            ),
        ] {
            tabs = tabs.child(
                named(id)
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(rgb(if view == open { PRIMARY } else { TOOLBAR }))
                    .when(view != open, |tab| tab.text_color(rgb(MUTED)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_tab(view, cx);
                        cx.notify();
                    })),
            );
        }
        tabs
    }

    /// `Types` stands for the Fields tab, which returns to where the record view was.
    pub(crate) fn open_tab(&mut self, tab: BrowserView, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let wanted = match tab {
            BrowserView::Referrers | BrowserView::Drafts | BrowserView::History => tab,
            _ if matches!(
                self.browser,
                BrowserView::Referrers | BrowserView::Drafts | BrowserView::History
            ) =>
            {
                self.view.record_browser.unwrap_or(BrowserView::Types)
            }
            _ => return,
        };
        self.clear_proposals();
        self.browser = wanted;
        if wanted == BrowserView::Referrers {
            self.find_referrers(cx);
        }
    }

    /// Links between result lists, shown above the right pane.
    fn result_links(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let mut links = bar().flex_none().px_4().pt_2();
        let mut any = false;
        if self.override_results.is_some() && self.browser != BrowserView::Overrides {
            any = true;
            links = links.child(
                btn("back-override-results")
                    .child(tr!("Back to matching records"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.loading {
                            this.browser = BrowserView::Overrides;
                            this.inspection = this.override_status.clone();
                        }
                        cx.notify();
                    })),
            );
        }
        if self.selection_editor_results.is_some() && self.browser != BrowserView::SelectionResults
        {
            any = true;
            links = links.child(
                btn("back-selection-results")
                    .child(tr!("Back to selection search results"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.loading {
                            this.browser = BrowserView::SelectionResults;
                            this.inspection = this.selection_status.clone();
                        }
                        cx.notify();
                    })),
            );
        }
        any.then_some(links)
    }

    fn work_area(&mut self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        if self.browser == BrowserView::Plugins {
            return self.plugins_pane(cx);
        }
        let content = match self.browser {
            BrowserView::Subrecords(type_index) if self.details.is_some() => {
                self.inspector_pane(type_index, window, cx)
            }
            BrowserView::Drafts => self.review_pane(cx),
            BrowserView::History => self.history_pane(cx),
            BrowserView::Referrers => self.referrers_pane(cx),
            BrowserView::Overrides => self.overrides_pane(cx),
            BrowserView::SelectionResults => self.selection_results_pane(cx),
            BrowserView::Comparison => {
                let comparison = self.comparison_pane(cx);
                div().size_full().min_h_0().child(
                    div()
                        .id("comparison-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .child(comparison),
                )
            }
            // Nothing to search while the plugin is being read, or when it could not be.
            _ if self.inspected.is_none() => {
                let state = self.inspection.clone().unwrap_or_default();
                div()
                    .p_4()
                    .child(named("reading-plugin").child(note(state)))
            }
            _ => self.search_pane(cx),
        };
        div()
            .size_full()
            .min_h_0()
            .flex()
            .on_drag_move(
                cx.listener(|this, drag: &gpui::DragMoveEvent<ExplorerDrag>, _, cx| {
                    let width = f32::from(drag.bounds.size.width);
                    let wanted = f32::from(drag.event.position.x - drag.bounds.left());
                    this.view.explorer_width = Some(wanted.clamp(180., (width * 0.75).max(180.)));
                    cx.notify();
                }),
            )
            .child(self.explorer_pane(cx))
            .child(
                divider("explorer-divider")
                    .w(px(5.))
                    .h_full()
                    .cursor_col_resize()
                    .on_drag(ExplorerDrag, |_, _, _, cx| cx.new(|_| ExplorerDrag)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .bg(rgb(PANEL))
                    .child(self.tab_bar(cx))
                    .children(self.result_links(cx))
                    .child(div().flex_1().min_h_0().child(content)),
            )
    }
}

impl Render for ProofOfConcept {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = std::time::Instant::now();
        #[cfg(test)]
        ON_SCREEN.with_borrow_mut(|names| names.clear());
        self.sync_wanted_header(cx);
        self.sync_tree(cx);
        self.sync_picks();
        self.sync_record_action(cx);
        self.sync_tree_widths(window);
        self.sync_inputs(window, cx);
        self.sync_row_edit(cx);
        self.sync_path_checks(cx);
        self.sync_asset_status(cx);
        self.sync_reference_names(cx);
        self.sync_record_header(cx);
        self.sync_unsaved_fields(cx);
        self.sync_file_info(cx);
        self.sync_suggestions();
        self.sync_ai_access();
        self.sync_log();
        if !matches!(
            self.browser,
            BrowserView::Plugins
                | BrowserView::Referrers
                | BrowserView::Drafts
                | BrowserView::History
        ) {
            self.view.record_browser = Some(self.browser);
        }
        let work = self.work_area(window, cx);
        let shown = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(PAGE))
            .text_color(rgb(INK))
            .text_size(px(14.))
            .child(self.header(cx))
            .child(self.menu_bar(cx))
            .child(self.toolbar(cx))
            .on_drag_move(
                cx.listener(|this, drag: &gpui::DragMoveEvent<PanelDrag>, _, cx| {
                    let height = drag.bounds.bottom() - drag.event.position.y;
                    // The status bar is below the panel.
                    let height = f32::from(height) - 24.;
                    this.resize_panel(height, f32::from(drag.bounds.size.height));
                    cx.notify();
                }),
            )
            .child(div().flex_1().min_h_0().child(work))
            .children(self.developer_panel(cx))
            .child(self.status_bar(cx))
            .children(self.picks_menu(cx))
            .children(self.plugin_menu(cx))
            .children(self.copy_dialog(cx))
            .children(self.masters_dialog(cx))
            .children(self.restore_dialog(cx))
            .children(self.ai_dialog(cx))
            .children(self.review_dialog(cx))
            .children(self.unsaved_dialog(cx))
            .children(self.settings_dialog(cx))
            .children(self.about_dialog(cx))
            .children(self.save_dialog(cx));
        self.drew(start);
        shown
    }
}
