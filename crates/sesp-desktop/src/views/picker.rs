//! The record list of the panels that add an entry: every record that may be added,
//! narrowed by typing, taken by a click or with the arrows and Enter.
use super::{kit::*, row_edit::record_columns};
use crate::language::{text, tr};
use crate::*;
use gpui::UniformListScrollHandle;
use gpui_component::input::{Enter, MoveDown, MoveUp};
use sesp_service::draft::DraftSource;
use sesp_service::reference_search::{
    ReferenceSuggestions, ReferenceTargets, load_reference_targets,
};
use std::rc::Rc;

const LINE_HEIGHT: f32 = 22.;
const LINES: usize = 8;

/// The records of one field, read once while its panel is open.
pub(crate) struct RecordPicker {
    source: DraftSource,
    index: usize,
    subrecord: [u8; 4],
    targets: Option<Result<ReferenceTargets, String>>,
    found: Option<ReferenceSuggestions>,
    /// The typed text that `found` answers.
    asked: String,
    highlighted: Option<usize>,
    list: UniformListScrollHandle,
    cancel: Arc<AtomicBool>,
}

impl RecordPicker {
    fn find(&mut self, typed: &str) {
        let Some(Ok(targets)) = &self.targets else {
            return;
        };
        let typed_nothing = typed.trim().is_empty();
        let found = if typed_nothing {
            targets.all()
        } else {
            targets.find(typed)
        };
        self.highlighted = (!typed_nothing && !found.matches.is_empty()).then_some(0);
        self.list.scroll_to_item(0, gpui::ScrollStrategy::Top);
        self.found = Some(found);
        typed.clone_into(&mut self.asked);
    }

    fn step(&mut self, down: bool) {
        let count = self.found.as_ref().map_or(0, |found| found.matches.len());
        if count == 0 {
            return;
        }
        let next = match (self.highlighted, down) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
        };
        self.highlighted = Some(next);
        self.list.scroll_to_item(next, gpui::ScrollStrategy::Center);
    }
}

/// What a panel does with a picked record.
pub(crate) type Pick = Rc<dyn Fn(&mut ProofOfConcept, u32, &mut Context<ProofOfConcept>)>;

impl ProofOfConcept {
    /// The field whose panel is showing a record list.
    fn picker_field(&self) -> Option<(DraftSource, usize, [u8; 4])> {
        use sesp_service::draft;
        let (source, details) = (self.active_draft_source()?, self.details.as_ref()?);
        let index = self.selected_subrecord?;
        let item = self.selected_signature()?;
        let record = source.signature;
        let listed = self.selected_run().is_some()
            || draft::list_field(record) == Some(item)
            || (draft::has_ingredients(record) && item == *b"CNTO")
            || self.alternate_picker_entry.is_some();
        if !listed || self.game_file_is_open() || index >= details.subrecords.len() {
            return None;
        }
        let subrecord = if draft::reference_targets(record, item).is_empty() {
            draft::alternate_insertion_snapshot(source.clone(), index, details)
                .ok()?
                .signature
        } else {
            item
        };
        Some((source, index, subrecord))
    }

    /// Read the records when a panel opens, and narrow them as the text changes.
    pub(crate) fn watch_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let wanted = self.picker_field();
        let current = self.view.picker.as_ref();
        let same = current.map(|it| (&it.source, it.index, it.subrecord))
            == wanted.as_ref().map(|it| (&it.0, it.1, it.2));
        if same {
            let typed = &self.view.picker_query;
            if let Some(picker) = &mut self.view.picker
                && picker.asked != *typed
                && picker.found.is_some()
            {
                picker.find(typed);
                cx.notify();
            }
            return;
        }
        self.forget_picker();
        let (Some((source, index, subrecord)), Some(root)) = (wanted, self.data_root.clone())
        else {
            return;
        };
        // Text typed for another list does not narrow this one.
        self.view.picker_query.clear();
        if let Some(input) = &self.view.picker_input {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.view.picker = Some(RecordPicker {
            source: source.clone(),
            index,
            subrecord,
            targets: None,
            found: None,
            asked: String::new(),
            highlighted: None,
            list: UniformListScrollHandle::new(),
            cancel: Arc::clone(&cancel),
        });
        let cancelled = Arc::clone(&cancel);
        let task = cx
            .background_executor()
            .spawn(async move { load_reference_targets(&root, &source, subrecord, &cancelled) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(picker) = &mut this.view.picker {
                    picker.targets =
                        Some(result.map_err(|error| crate::language::reason(&error).to_string()));
                    picker.find(&this.view.picker_query);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn forget_picker(&mut self) {
        if let Some(picker) = self.view.picker.take() {
            picker.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// The listed records, for tests.
    #[cfg(test)]
    pub(crate) fn picker_matches(
        &self,
    ) -> Vec<sesp_service::reference_search::ReferenceSuggestion> {
        let found = self.view.picker.as_ref().and_then(|it| it.found.as_ref());
        found.map_or_else(Vec::new, |found| found.matches.clone())
    }

    fn pick_line(
        &self,
        id: &'static str,
        index: usize,
        taken: &[u32],
        pick: &Pick,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let picker = self.view.picker.as_ref()?;
        let hit = picker.found.as_ref()?.matches.get(index)?;
        let (raw, pick) = (hit.raw, Rc::clone(pick));
        let has = taken.contains(&raw);
        let (name, place) = record_columns(hit);
        let line = named((id, index))
            .h(px(LINE_HEIGHT))
            .w_full()
            .flex()
            .gap_2()
            .px_2()
            .whitespace_nowrap()
            .overflow_hidden()
            .when(picker.highlighted == Some(index), |line| {
                line.bg(rgb(SELECTED))
            })
            .child(name)
            .children(has.then(|| div().flex_none().child(tr!("already added"))))
            .child(place);
        Some(if has {
            line.text_color(rgb(MUTED))
        } else {
            line.cursor_pointer()
                .hover(|style| style.bg(rgb(HINT)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    pick(this, raw, cx);
                    cx.notify();
                }))
        })
    }

    /// Enter takes the highlighted record, unless the list has it already.
    fn pick_highlighted(&mut self, taken: &[u32], pick: &Pick, cx: &mut Context<Self>) {
        let raw = self.view.picker.as_ref().and_then(|picker| {
            let at = picker.highlighted?;
            Some(picker.found.as_ref()?.matches.get(at)?.raw)
        });
        if let Some(raw) = raw.filter(|raw| !taken.contains(raw)) {
            pick(self, raw, cx);
        }
    }

    /// A box to narrow the records, and the list under it. `id` names its lines.
    pub(crate) fn record_picker(
        &self,
        id: &'static str,
        taken: Vec<u32>,
        pick: Pick,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let taken: Rc<[u32]> = taken.into();
        let (enter_taken, enter_pick) = (Rc::clone(&taken), Rc::clone(&pick));
        let mut root = div().flex().flex_col().gap_1();
        if let Some(input) = &self.view.picker_input {
            root = root.child(
                div()
                    .capture_action(cx.listener(move |this, _: &Enter, _, cx| {
                        cx.stop_propagation();
                        this.pick_highlighted(&enter_taken, &enter_pick, cx);
                        cx.notify();
                    }))
                    .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                        cx.stop_propagation();
                        if let Some(picker) = &mut this.view.picker {
                            picker.step(true);
                        }
                        cx.notify();
                    }))
                    .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                        cx.stop_propagation();
                        if let Some(picker) = &mut this.view.picker {
                            picker.step(false);
                        }
                        cx.notify();
                    }))
                    .child(field("pick-text", input)),
            );
        }
        let Some(picker) = &self.view.picker else {
            return root;
        };
        let found = match (&picker.targets, &picker.found) {
            (Some(Err(error)), _) => {
                return root.child(note(tr!("Could not list records: {error}", error = error)));
            }
            (_, Some(found)) => found,
            _ => return root.child(note(tr!("Reading records…"))),
        };
        let count = found.matches.len();
        if count == 0 {
            root = root.child(note(tr!(
                "No matching records in this plugin or its masters"
            )));
        } else {
            let lines = uniform_list(
                "picker-records",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|index| this.pick_line(id, index, &taken, &pick, cx))
                        .collect()
                }),
            )
            .track_scroll(picker.list.clone())
            .size_full();
            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    // The border takes a point above and below.
                    .h(px(LINE_HEIGHT * count.min(LINES) as f32 + 2.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .text_size(px(13.))
                    .child(scrolled(lines, &picker.list)),
            );
        }
        if !found.failed_plugins.is_empty() {
            let names = found.failed_plugins.iter().map(|(name, _)| name.as_str());
            let names = names.collect::<Vec<_>>().join(", ");
            root = root.child(note(tr!("Could not read {a}", a = names)));
        } else if found.skipped_records > 0 {
            root = root.child(note(tr!(
                "{skipped_records} unreadable records are not listed.",
                skipped_records = found.skipped_records
            )));
        } else if found.incomplete {
            root = root.child(note(tr!(
                "Some records are not listed; type more to narrow."
            )));
        }
        if found.localized_names_skipped {
            root = root.child(note(text(super::LOCALIZED_NAMES_NOTE)));
        }
        root
    }
}
