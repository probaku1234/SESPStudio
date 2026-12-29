//! The Referenced by tab: records in the selected plugins that use the open one.
use super::{
    kit::*,
    labels::{field_name, record_name},
};
use crate::language::{mark, text, tr};
use crate::*;
use sesp_service::referrers::{ReferrerRequest, Referrers};

const TYPE_WIDTH: f32 = 130.;
const PLUGIN_WIDTH: f32 = 220.;
const FIELDS_WIDTH: f32 = 170.;

const COVERAGE: &str = mark!(
    "Reads the saved files of the selected plugins and their masters: armor, armor addon, outfit, leveled list, recipe, form list, container, NPC, race and weapon records. Unsaved changes, scripts, quests and config files are not read, so an empty list does not mean the record is unused."
);

/// The last search, running or done, and the record it was for.
pub(crate) struct ReferrerSearch {
    target: sesp_service::Plugin,
    location: sesp_service::RecordLocation,
    cancel: Arc<AtomicBool>,
    running: bool,
    error: Option<String>,
}

impl ProofOfConcept {
    /// The search for the open record, or why it cannot run.
    fn referrer_request(&self) -> Result<ReferrerRequest, String> {
        let (Some(target), Some(location)) =
            (self.record_context.clone(), self.current_location.clone())
        else {
            return Err(tr!("Open a record to see what uses it.").into());
        };
        if self.details.is_none() {
            return Err(tr!("Open a record to see what uses it.").into());
        }
        if self.header_is_open() {
            return Err(tr!(
                "Records do not link to a file header. Open a record to see what uses it."
            )
            .into());
        }
        let plugins = sesp_service::selection_closure(&self.plugins, &self.targets)
            .map_err(|error| tr!("Cannot search: {error}", error = format!("{:?}", error)))?
            .into_iter()
            .map(|index| self.plugins[index].name.clone())
            .collect();
        Ok(ReferrerRequest {
            target,
            location,
            plugins,
        })
    }

    /// Search for a newly opened record, so its tab can show how many records use it.
    /// It runs beside everything else: the screen is never locked for it.
    pub(crate) fn watch_referrers(&mut self, cx: &mut Context<Self>) {
        if !self.loading && !self.referrers_looked_for() {
            self.start_referrer_search(cx);
        }
    }

    /// Search again for the open record. The files may have changed since last time.
    pub(crate) fn find_referrers(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let running = self.referrers_looked_for()
            && self
                .view
                .referrer_search
                .as_ref()
                .is_some_and(|it| it.running);
        if !running {
            self.start_referrer_search(cx);
        }
        if self
            .view
            .referrer_search
            .as_ref()
            .is_some_and(|it| it.running)
        {
            self.inspection = Some(tr!("Finding records that use this one…").into());
        }
    }

    /// Whether the last search was for the record that is open now.
    fn referrers_looked_for(&self) -> bool {
        let open = self
            .record_context
            .as_ref()
            .zip(self.current_location.as_ref());
        let open = open.filter(|_| self.details.is_some() && !self.header_is_open());
        let searched = self.view.referrer_search.as_ref();
        open == searched.map(|it| (&it.target, &it.location))
    }

    pub(crate) fn forget_referrers(&mut self) {
        if let Some(search) = self.view.referrer_search.take() {
            search.cancel.store(true, Ordering::Relaxed);
        }
        self.view.referrers = None;
    }

    fn start_referrer_search(&mut self, cx: &mut Context<Self>) {
        // What was found for this record stays on screen until the new result is in.
        let kept = self
            .referrers_looked_for()
            .then(|| self.view.referrers.take())
            .flatten();
        self.forget_referrers();
        self.view.referrers = kept;
        let (Some(root), Ok(request)) = (self.data_root.clone(), self.referrer_request()) else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.view.referrer_search = Some(ReferrerSearch {
            target: request.target.clone(),
            location: request.location.clone(),
            cancel: Arc::clone(&cancel),
            running: true,
            error: None,
        });
        let work = request.clone();
        let cancelled = Arc::clone(&cancel);
        let task = cx.background_executor().spawn(async move {
            sesp_service::referrers::find_referrers(&root, &work, &cancelled)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                // Another record was opened meanwhile.
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let open = this.browser == BrowserView::Referrers;
                let Some(search) = &mut this.view.referrer_search else {
                    return;
                };
                search.running = false;
                match result {
                    Ok(found) => {
                        if open {
                            this.inspection =
                                Some(tr!("{a} this one.", a = used_by(found.matches.len())));
                        }
                        this.view.referrers = Some((request.target, request.location, found));
                    }
                    Err(error) => {
                        let message = tr!(
                            "Cannot search: {error}",
                            error = crate::language::reason(&error)
                        );
                        search.error = Some(message.clone());
                        this.view.referrers = None;
                        if open {
                            this.inspection = Some(message);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The tab's name, with the number of records that use the open one.
    pub(crate) fn referrers_label(&self) -> String {
        let search = self.view.referrer_search.as_ref();
        let Some(search) = search.filter(|_| self.referrers_looked_for()) else {
            return tr!("Referenced by").to_owned();
        };
        let found = self.view.referrers.as_ref();
        let count = match found {
            Some((_, _, found)) if found.incomplete => format!("{}+", found.matches.len()),
            Some((_, _, found)) => found.matches.len().to_string(),
            None if search.running => "…".to_owned(),
            None => "?".to_owned(),
        };
        tr!("Referenced by ({a})", a = count)
    }

    fn open_referrer(&mut self, record: sesp_service::OverrideMatch, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some(root) = self.data_root.clone() else {
            return;
        };
        let source_type = self.inspected.as_ref().and_then(|index| {
            let signature = self
                .view
                .referrers
                .as_ref()
                .and_then(|(target, location, _)| {
                    (self.record_context.as_ref() == Some(target)
                        && self.current_location.as_ref() == Some(location))
                    .then_some(location)
                })?;
            index
                .types
                .iter()
                .position(|kind| kind.records.contains(signature))
        });
        self.cancelled = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&self.cancelled);
        self.loading = true;
        self.inspection = Some(tr!("Opening record…").into());
        let task = cx.background_executor().spawn(async move {
            sesp_service::referrers::open_listed_record(&root, &record, &cancelled)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                if this.cancelled.load(Ordering::Relaxed) {
                    this.inspection = Some(tr!("Opening cancelled.").into());
                } else {
                    match result {
                        Ok(target) => {
                            this.inspection = Some(this.enter_record(target, source_type));
                        }
                        Err(error) => {
                            this.inspection = Some(tr!(
                                "Cannot open: {error}",
                                error = crate::language::reason(&error)
                            ))
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn referrers_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let pane = div().flex().flex_col().size_full().min_h_0();
        let head = div().flex_none().px_4().py_2();
        let request = match self.referrer_request() {
            Ok(request) => request,
            Err(message) => return pane.child(head.child(note(message))),
        };
        let found = self
            .view
            .referrers
            .as_ref()
            .filter(|(target, location, _)| {
                *target == request.target && *location == request.location
            })
            .map(|(_, _, found)| found);
        let Some(found) = found else {
            let search = self.view.referrer_search.as_ref();
            let message = match search.and_then(|it| it.error.clone()) {
                Some(error) => error,
                None if search.is_some_and(|it| it.running) => tr!("Searching…").to_owned(),
                None => tr!("No result yet. Click the tab again to search.").to_owned(),
            };
            return pane.child(head.child(note(message)));
        };
        let open_name = self
            .details
            .as_ref()
            .and_then(|details| details.editor_id.as_deref())
            .map_or_else(
                || format!("{:08X}", request.location.raw_form_id),
                |id| String::from_utf8_lossy(&id[..id.len().min(128)]).into_owned(),
            );
        let summary = head
            .flex()
            .flex_col()
            .gap_1()
            .child(div().font_weight(gpui::FontWeight::BOLD).child(format!(
                "{} {open_name}{}",
                used_by(found.matches.len()),
                if found.incomplete {
                    tr!(" (incomplete)")
                } else {
                    ""
                }
            )))
            .child(note(text(COVERAGE)))
            .children(problems(found));
        pane.child(summary).child(scrolled(
            div()
                .id("referrers-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.view.referrers_scroll)
                .child(self.referrer_table(found, cx)),
            &self.view.referrers_scroll,
        ))
    }

    fn referrer_table(&self, found: &Referrers, cx: &mut Context<Self>) -> gpui::Div {
        let row = || {
            div()
                .flex()
                .items_start()
                .gap_3()
                .px_4()
                .py_1()
                .border_b_1()
                .border_color(rgb(ROW_LINE))
        };
        let mut table = div().flex().flex_col().w_full().child(
            row()
                .bg(rgb(HEAD))
                .text_size(px(12.))
                .text_color(rgb(HEAD_INK))
                .child(div().flex_1().child(tr!("Record")))
                .child(cell(TYPE_WIDTH).child(tr!("Type")))
                .child(cell(FIELDS_WIDTH).child(tr!("Used in")))
                .child(cell(PLUGIN_WIDTH).child(tr!("Plugin"))),
        );
        for (position, referrer) in found.matches.iter().enumerate() {
            let record = referrer.record.clone();
            let editor_id = if referrer.editor_id.is_empty() {
                tr!("(no EditorID)")
            } else {
                &referrer.editor_id
            };
            let fields = referrer
                .fields
                .iter()
                .map(|field| field_name(record.signature, *field))
                .collect::<Vec<_>>()
                .join(", ");
            table = table.child(
                row()
                    .id(("open-referrer", position))
                    .debug_selector(|| on_screen(format!("open-referrer-{position}")))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(HINT)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(PRIMARY))
                            .child(format!("{editor_id} [{:08X}]", record.location.raw_form_id)),
                    )
                    .child(cell(TYPE_WIDTH).child(record_name(record.signature)))
                    .child(cell(FIELDS_WIDTH).child(fields))
                    .child(cell(PLUGIN_WIDTH).child(record.plugin.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_referrer(record.clone(), cx);
                        cx.notify();
                    })),
            );
        }
        table
    }
}

fn used_by(count: usize) -> String {
    if count == 1 {
        tr!("1 record uses").into()
    } else {
        tr!("{count} records use", count = count)
    }
}

fn problems(found: &Referrers) -> Vec<gpui::Div> {
    let mut lines: Vec<gpui::Div> = found
        .failed_plugins
        .iter()
        .map(|(name, error)| {
            note(tr!(
                "Could not read {name}: {error}",
                name = name,
                error = crate::language::reason(error)
            ))
        })
        .collect();
    if found.skipped_records > 0 {
        lines.push(note(tr!(
            "Unreadable records skipped: {skipped_records}",
            skipped_records = found.skipped_records
        )));
    }
    lines
}
