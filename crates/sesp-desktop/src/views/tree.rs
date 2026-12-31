//! The left record explorer: selected plugins, record groups and records.
use super::{
    kit::*,
    labels::record_name,
    record_menu::{RecordAt, record_clicks},
    trees::{OtherTree, Places, Stamp, Tree},
    widths::*,
};
use crate::language::tr;
use crate::*;
use std::collections::HashMap;

/// Explorer width before the divider is dragged.
const EXPLORER_WIDTH: f32 = 480.;
/// Indent and FormID column widths, shared by the column heads and record rows.
const RECORD_INDENT: f32 = 36.;
const ID_WIDTH: f32 = 68.;
/// How much further in each level inside a cell or world stands.
const STEP: f32 = 16.;
/// Where the arrows of the first level inside a group start, and the width of one.
const TREE_LEFT: f32 = 40.;
const ARROW: f32 = 14.;

/// Where the arrow of a row inside a cell or world starts.
fn arrow_left(depth: usize) -> f32 {
    TREE_LEFT + depth as f32 * STEP
}

/// How much further in than in a plain list the FormID of such a row starts.
fn tree_indent(depth: usize) -> f32 {
    arrow_left(depth) + ARROW - RECORD_INDENT
}

/// Space between the columns of a record row (`gap_2`).
const GAP: f32 = 8.;

/// One of the two text columns of a record row.
fn text_column(width: f32, text: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .flex_none()
        .w(px(width))
        .overflow_hidden()
        .child(text.into())
}

/// Widths of the longest texts in the shown rows, and what they were measured for.
#[derive(Default)]
pub(crate) struct TreeWidths {
    key: Option<TreeKey>,
    editor_id: f32,
    name: f32,
    /// Plugin rows, which use the whole line.
    line: f32,
    /// How far in the deepest shown record stands.
    indent: f32,
}

struct TreeKey {
    index: Option<Arc<sesp_service::InspectionSummary>>,
    labels: Vec<(usize, Arc<Vec<sesp_service::RecordLabel>>)>,
    expanded: Vec<usize>,
    filter: String,
    targets: Vec<String>,
    revision: u64,
    folded: bool,
    others: u64,
}

fn place_text(label: &sesp_service::RecordLabel) -> String {
    let Some(place) = &label.place else {
        return String::new();
    };
    if let Some((x, y)) = place.grid {
        return format!("<{x}, {y}>");
    }
    match (&place.base, &place.cell) {
        (Some(base), Some(cell)) => tr!("{base} in {cell}", base = base, cell = cell),
        (Some(base), None) => base.clone(),
        (None, _) => String::new(),
    }
}

impl PartialEq for TreeKey {
    fn eq(&self, other: &Self) -> bool {
        let same_index = match (&self.index, &other.index) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same_index
            && self.labels.len() == other.labels.len()
            && self
                .labels
                .iter()
                .zip(&other.labels)
                .all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1, &b.1))
            && self.expanded == other.expanded
            && self.filter == other.filter
            && self.targets == other.targets
            && self.revision == other.revision
            && self.folded == other.folded
            && self.others == other.others
    }
}

pub(crate) const OUTFIT_TYPES: [[u8; 4]; 3] = [*b"ARMO", *b"ARMA", *b"TXST"];

/// Scroll positions of the lists that fill the right pane.
#[derive(Default)]
pub(crate) struct ListScrolls {
    pub(crate) fields: gpui::UniformListScrollHandle,
    pub(crate) search: gpui::UniformListScrollHandle,
    pub(crate) overrides: gpui::UniformListScrollHandle,
    pub(crate) comparison: gpui::UniformListScrollHandle,
    pub(crate) selection: gpui::UniformListScrollHandle,
}

/// The record whose header is shown: Data directory, plugin and location.
pub(crate) type HeaderKey = (std::path::PathBuf, String, sesp_service::RecordLocation);

/// An open record and the state of its plugin's unsaved content.
pub(crate) type UnsavedKey = (HeaderKey, u64);

/// The path being checked: its kind, the Data directory and the typed text.
pub(crate) type AssetKey = (sesp_service::assets::AssetKind, std::path::PathBuf, String);
/// `None` while the check runs.
pub(crate) type AssetCheck = Option<Result<sesp_service::assets::AssetStatus, String>>;

/// Screen-only state. Nothing here changes plugin data.
#[derive(Default)]
pub(crate) struct ViewState {
    /// Where settings, backups and the AI access key are kept.
    pub(crate) local_app_data: Option<std::ffi::OsString>,
    /// A one-step Apply is waiting for its preparation to finish.
    pub(crate) apply_now: bool,
    pub(crate) edit_error: Option<String>,
    /// Draft revision the edit boxes were filled from.
    pub(crate) input_revision: u64,
    pub(crate) value_inputs: Vec<Entity<InputState>>,
    pub(crate) value_subscriptions: Vec<Subscription>,
    pub(crate) long_text_input: Option<Entity<InputState>>,
    pub(crate) long_text_subscription: Option<Subscription>,
    pub(crate) alternate_edit_entry: Option<usize>,
    /// The typed asset path and whether it was found, `None` while checking.
    pub(crate) asset_status: Option<(AssetKey, AssetCheck)>,
    /// The row whose value is being typed, and the last row clicked.
    pub(crate) row_edit: Option<super::row_edit::RowEdit>,
    pub(crate) selected_node: Option<String>,
    /// The last click was on a field row, so a double click still edits it.
    pub(crate) row_clicked: bool,
    pub(crate) path_checks: super::row_edit::PathChecks,
    pub(crate) fields_focus: Option<gpui::FocusHandle>,
    pub(crate) activation_subscription: Option<Subscription>,
    /// The shown plugin's index, and the name and file it was read from.
    pub(crate) index: Option<Arc<sesp_service::InspectionSummary>>,
    pub(crate) tree_name: Option<String>,
    pub(crate) tree_stamp: Stamp,
    /// It stays open when another plugin is opened.
    pub(crate) tree_kept: bool,
    /// The plugin that the user asked to open.
    pub(crate) opened: Option<String>,
    /// Plugins that are open beside it, and a count of changes to them.
    pub(crate) others: Vec<OtherTree>,
    pub(crate) others_version: u64,
    pub(crate) expanded: HashSet<usize>,
    pub(crate) loading: HashSet<usize>,
    pub(crate) labels: HashMap<usize, Arc<Vec<sesp_service::RecordLabel>>>,
    pub(crate) places: Places,
    pub(crate) filter: String,
    pub(crate) filter_input: Option<Entity<InputState>>,
    pub(crate) filter_subscription: Option<Subscription>,
    pub(crate) raw_open: bool,
    /// Data directory and plugin that the keyword names below belong to.
    pub(crate) keyword_owner: Option<(std::path::PathBuf, sesp_service::Plugin)>,
    /// What the links of the open record lead to; `None` while it is not known.
    pub(crate) link_names: HashMap<u32, Option<sesp_service::query::LinkLabel>>,
    /// Keeps the indexes of the plugins that links were followed into.
    pub(crate) link_reader: std::sync::Arc<sesp_service::query::Reader>,
    /// Where the record is whose links were asked for.
    pub(crate) linked_record: Option<u64>,
    pub(crate) lists: ListScrolls,
    pub(crate) editor_scroll: gpui::ScrollHandle,
    pub(crate) changes_scroll: gpui::ScrollHandle,
    pub(crate) history_scroll: gpui::ScrollHandle,
    pub(crate) referrers_scroll: gpui::ScrollHandle,
    pub(crate) picker: Option<super::picker::RecordPicker>,
    pub(crate) picker_input: Option<gpui::Entity<gpui_component::input::InputState>>,
    pub(crate) picker_query: String,
    pub(crate) picker_subscriptions: Vec<Subscription>,
    pub(crate) referrer_search: Option<super::referrers::ReferrerSearch>,
    pub(crate) referrer_watch: Option<Subscription>,
    /// The last search, with the record it was run for.
    pub(crate) referrers: Option<(
        sesp_service::Plugin,
        sesp_service::RecordLocation,
        sesp_service::referrers::Referrers,
    )>,
    /// What the Fields tab goes back to after Changes or History.
    pub(crate) record_browser: Option<BrowserView>,
    pub(crate) tree_scroll: gpui::UniformListScrollHandle,
    pub(crate) picks: super::record_menu::RecordPicks,
    pub(crate) copy: Option<super::copy::CopyDialog>,
    /// The plugin being opened to show its header.
    pub(crate) header_wanted: Option<String>,
    /// The record to show instead when that plugin was only read again.
    pub(crate) record_wanted: Option<([u8; 4], u32)>,
    /// The tab to return to when the plugin was only read again.
    pub(crate) tab_wanted: Option<BrowserView>,
    /// The last single click on a plugin row found the plugin open already.
    pub(crate) plugin_was_open: bool,
    pub(crate) file_info: Option<super::plugin_header::FileInfo>,
    tree_widths: TreeWidths,
    /// The open plugin's row is folded.
    pub(crate) folded_plugin: bool,
    /// Folded rows of the field tree, kept while moving between records.
    pub(crate) folded_fields: HashSet<String>,
    /// Where the title bar's menu is open.
    pub(crate) app_menu: Option<super::menu_bar::OpenMenu>,
    pub(crate) about: Option<gpui::FocusHandle>,
    /// The group heading that the last click folded or opened.
    pub(crate) group_clicked: Option<String>,
    /// What the fields are filtered by.
    pub(crate) field_filter: super::field_filter::FieldFilter,
    pub(crate) field_filter_inputs: Option<[Entity<InputState>; 2]>,
    pub(crate) field_filter_subscriptions: Vec<gpui::Subscription>,
    /// Pane sizes after dragging: explorer width in pixels, editor share of the height.
    pub(crate) explorer_width: Option<f32>,
    pub(crate) editor_share: Option<f32>,
    /// The same for the short strip, which fits its text until it is dragged.
    pub(crate) strip_share: Option<f32>,
    /// The open record's header, `None` until it has been read.
    pub(crate) header: Option<(HeaderKey, Option<sesp_service::RecordHeaderInfo>)>,
    /// What the open record has that its file does not, `None` until it is compared.
    pub(crate) unsaved_fields: Option<(
        UnsavedKey,
        Option<sesp_service::draft_export::UnsavedFields>,
    )>,
    pub(crate) plugin_scroll: gpui::UniformListScrollHandle,
    /// The row of the last single click, which a double click opens.
    pub(crate) last_clicked: Option<String>,
    /// The open menu of a plugin row.
    pub(crate) plugin_menu: Option<(gpui::Point<gpui::Pixels>, String)>,
    pub(crate) masters: Option<super::masters::MastersDialog>,
    pub(crate) unsaved: Option<super::unsaved::UnsavedDialog>,
    pub(crate) save: Option<super::save::SaveDialog>,
    pub(crate) restore: Option<super::restore::RestoreDialog>,
    /// Set while AI access is on.
    pub(crate) ai: Option<super::ai_access::AiAccess>,
    pub(crate) ai_dialog: Option<super::ai_access::AiDialog>,
    /// Changes that an AI app suggests, and the window to decide on them.
    pub(crate) suggestions: super::suggestions::Suggestions,
    pub(crate) review: Option<super::suggestions::ReviewDialog>,
    pub(crate) settings: Option<super::developer::SettingsDialog>,
    /// The language chosen in Settings, if any, and the one Windows is set to.
    pub(crate) chosen_language: Option<String>,
    pub(crate) windows_language: Option<String>,
    pub(crate) developer: super::developer::Developer,
    pub(crate) quit_subscription: Option<Subscription>,
    pub(crate) keys_subscription: Option<Subscription>,
    pub(crate) shortcuts: super::shortcuts::Shortcuts,
    /// Versions of the unsaved plugins that the list was last brought in step with.
    pub(crate) session_seen: std::collections::BTreeMap<String, u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TreeRow {
    Plugin(usize),
    Group(usize, usize),
    Record(usize, usize),
    /// The same in a plugin that is open beside the current one, by its place in the list.
    OtherGroup(usize, usize, usize),
    OtherRecord(usize, usize, usize),
    /// A block or a part of a cell, by its place in the plugin's tree.
    Folder(usize),
    OtherFolder(usize, usize),
}

/// A row and where it stands inside cells and worlds.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    pub(crate) row: TreeRow,
    pub(crate) depth: usize,
    /// The place of the row in the plugin's tree, for rows that are in it.
    pub(crate) node: Option<usize>,
}

/// SSEEdit's stand-in for the EditorID of a placed record that has none.
fn unnamed_placed(tree: &Tree, kind: usize, row: usize) -> Option<String> {
    let signature = tree.index.types.get(kind)?.signature;
    let label = tree.label(kind, row)?;
    let placed = signature != *b"CELL" && label.place.is_some();
    (placed && label.editor_id.is_none()).then(|| record_name(signature))
}

fn folder_text(folder: sesp_service::Folder) -> String {
    use sesp_service::Folder;
    match folder {
        Folder::Block(n) => tr!("Block {n}", n = n),
        Folder::SubBlock(n) => tr!("Sub-Block {n}", n = n),
        Folder::ExteriorBlock(x, y) => tr!("Block {x}, {y}", x = x, y = y),
        Folder::ExteriorSubBlock(x, y) => tr!("Sub-Block {x}, {y}", x = x, y = y),
        Folder::Persistent => tr!("Persistent").into(),
        Folder::Temporary => tr!("Temporary").into(),
        Folder::VisibleDistant => tr!("Visible when distant").into(),
    }
}

impl ProofOfConcept {
    /// EditorID of a record in the loaded plugin, if its group has been read.
    pub(crate) fn record_editor_id(
        &self,
        source: &sesp_service::draft::DraftSource,
    ) -> Option<String> {
        if self.inspected_name.as_deref() != Some(source.plugin.name.as_str()) {
            return None;
        }
        let index = self.inspected.as_ref()?;
        let (type_index, kind) = index
            .types
            .iter()
            .enumerate()
            .find(|(_, kind)| kind.signature == source.signature)?;
        let position = kind
            .records
            .iter()
            .position(|record| record.offset == source.location.offset)?;
        self.own_tree()?
            .label(type_index, position)?
            .editor_id
            .clone()
    }

    /// The in-game name shown for a record, preferring a session draft. The flag
    /// marks a string ID that stands in for text held in a string file.
    #[cfg(test)]
    pub(crate) fn record_full_name(&self, type_index: usize, row: usize) -> Option<(String, bool)> {
        self.full_name_in(&self.own_tree()?, (type_index, row))
    }

    fn full_name_in(&self, tree: &Tree, (type_index, row): RecordAt) -> Option<(String, bool)> {
        let location = tree.index.types.get(type_index)?.records.get(row)?;
        let plugin = tree.name;
        let drafted = self
            .draft_workspace
            .all_edits()
            .into_iter()
            .find_map(|edit| match edit {
                sesp_service::draft::SessionEdit::Text(edit)
                    if edit.snapshot.subrecord == *b"FULL"
                        && edit.snapshot.source.location == *location
                        && edit
                            .snapshot
                            .source
                            .plugin
                            .name
                            .eq_ignore_ascii_case(plugin) =>
                {
                    let (_, after) = sesp_service::draft::text_change_values(edit).ok()?;
                    Some((after, false))
                }
                _ => None,
            });
        drafted.or_else(|| match &tree.label(type_index, row)?.name {
            sesp_service::RecordName::None => None,
            sesp_service::RecordName::Text(text) => Some((text.clone(), false)),
            sesp_service::RecordName::Localized(id) => Some((format!("string {id:08X}"), true)),
        })
    }

    /// The EditorID shown for a record, preferring a session draft.
    pub(crate) fn record_label(&self, type_index: usize, row: usize) -> Option<String> {
        self.label_in(&self.own_tree()?, (type_index, row))
    }

    fn label_in(&self, tree: &Tree, (type_index, row): RecordAt) -> Option<String> {
        let location = tree.index.types.get(type_index)?.records.get(row)?;
        let name = tree.name;
        let drafted = self
            .draft_workspace
            .all_edits()
            .into_iter()
            .find_map(|edit| match edit {
                sesp_service::draft::SessionEdit::EditorId(edit)
                    if edit.snapshot.source.location == *location
                        && edit.snapshot.source.plugin.name.eq_ignore_ascii_case(name) =>
                {
                    Some(edit.value.clone())
                }
                _ => None,
            });
        drafted.or_else(|| tree.label(type_index, row)?.editor_id.clone())
    }

    /// Where a cell or placed record is, shown when it has no name.
    fn place_in(&self, tree: &Tree, (type_index, row): RecordAt) -> String {
        tree.label(type_index, row)
            .map(place_text)
            .unwrap_or_default()
    }

    /// The same for a row inside its cell, which need not name the cell again.
    fn placed_text(&self, tree: &Tree, (type_index, row): RecordAt, inside: bool) -> String {
        let place = tree
            .label(type_index, row)
            .and_then(|label| label.place.as_ref());
        match place.and_then(|place| place.base.as_ref()) {
            Some(base) if inside => base.clone(),
            _ => self.place_in(tree, (type_index, row)),
        }
    }

    /// What the open groups say about where their records are, in list order.
    #[cfg(test)]
    pub(crate) fn shown_places(&self) -> Vec<String> {
        let tree = self.own_tree().unwrap();
        let lines = self.tree_lines().into_iter();
        lines
            .filter_map(|line| match line.row {
                TreeRow::Record(kind, row) => {
                    Some(self.placed_text(&tree, (kind, row), line.depth > 0))
                }
                _ => None,
            })
            .filter(|told| !told.is_empty())
            .collect()
    }

    /// The in-game names of the open groups, in list order.
    #[cfg(test)]
    pub(crate) fn shown_names(&self) -> Vec<String> {
        let tree = self.own_tree().unwrap();
        let rows = self.tree_rows().into_iter();
        rows.filter_map(|row| match row {
            TreeRow::Record(kind, row) => self.full_name_in(&tree, (kind, row)),
            _ => None,
        })
        .map(|name| name.0)
        .collect()
    }

    /// The EditorID in the file, whatever this session changed.
    pub(crate) fn stored_editor_id(&self, type_index: usize, row: usize) -> Option<String> {
        self.own_tree()?.label(type_index, row)?.editor_id.clone()
    }

    /// Records with unsaved changes, as lowercase plugin name, type and file offset.
    pub(crate) fn changed_records(&self) -> HashSet<(String, [u8; 4], u64)> {
        let edits = self.draft_workspace.all_edits().into_iter();
        let mut changed: HashSet<_> = edits
            .map(|edit| {
                let source = edit.source();
                (
                    source.plugin.name.to_lowercase(),
                    source.signature,
                    source.location.offset,
                )
            })
            .collect();
        // Records that a copy added or that were edited before one.
        for plugin in &self.plugins {
            let name = &plugin.name;
            let (Some(root), Some(tree)) = (&self.data_root, self.tree_of(name)) else {
                continue;
            };
            if self.unsaved_state(name) != Some(sesp_service::SessionState::Changed) {
                continue;
            }
            let marks = sesp_service::session_marks(root, plugin);
            for kind in &tree.index.types {
                let records = kind.records.iter();
                changed.extend(
                    records
                        .filter(|record| marks.contains(&record.raw_form_id))
                        .map(|record| (name.to_lowercase(), kind.signature, record.offset)),
                );
            }
        }
        changed
    }

    /// Rows of the explorer for the current selection, expansion and filter.
    pub(crate) fn tree_rows(&self) -> Vec<TreeRow> {
        self.tree_lines().into_iter().map(|line| line.row).collect()
    }

    /// The same with where each row stands. A filter lists its matches by type.
    pub(crate) fn tree_lines(&self) -> Vec<Line> {
        let states =
            sesp_service::selection_states(&self.plugins, &self.targets).unwrap_or_default();
        let filter = self.view.filter.trim().to_lowercase();
        let flat = |row| Line {
            row,
            depth: 0,
            node: None,
        };
        let mut lines = Vec::new();
        for (plugin, state) in states.iter().enumerate() {
            if !matches!(
                state,
                sesp_service::Inclusion::Explicit | sesp_service::Inclusion::Required
            ) {
                continue;
            }
            lines.push(flat(TreeRow::Plugin(plugin)));
            // A filter shows its matches even in a folded plugin.
            let tree = self.tree_of(&self.plugins[plugin].name);
            let Some(tree) = tree.filter(|tree| !tree.folded || !filter.is_empty()) else {
                continue;
            };
            let index = tree.index;
            let group = |kind, total| match tree.own {
                true => TreeRow::Group(kind, total),
                false => TreeRow::OtherGroup(plugin, kind, total),
            };
            let record = |kind, row| match tree.own {
                true => TreeRow::Record(kind, row),
                false => TreeRow::OtherRecord(plugin, kind, row),
            };
            let mut order: Vec<usize> = (0..index.types.len())
                .filter(|kind| index.types[*kind].signature != *b"TES4")
                .collect();
            order.sort_by_key(|kind| {
                let signature = index.types[*kind].signature;
                OUTFIT_TYPES
                    .iter()
                    .position(|item| *item == signature)
                    .unwrap_or(OUTFIT_TYPES.len())
            });
            for kind in order {
                let signature = index.types[kind].signature;
                let records = &index.types[kind].records;
                if filter.is_empty() {
                    // Types whose records all stand in cells have no list of their own.
                    let listed = index.tree.listed(kind, signature, records.len());
                    if listed == 0 {
                        continue;
                    }
                    lines.push(flat(group(kind, listed)));
                    if !tree.expanded.contains(&kind) {
                        continue;
                    }
                    for root in index.tree.roots(signature) {
                        self.place_lines(&tree, plugin, *root, 0, &mut lines);
                    }
                    match index.tree.loose(kind) {
                        Some(loose) => {
                            lines.extend(loose.iter().map(|row| flat(record(kind, *row))))
                        }
                        None => lines.extend((0..records.len()).map(|row| flat(record(kind, row)))),
                    }
                    continue;
                }
                let found: Vec<_> =
                    (0..records.len())
                        .filter(|row| {
                            format!("{:08x}", records[*row].raw_form_id).contains(&filter)
                                || self
                                    .label_in(&tree, (kind, *row))
                                    .is_some_and(|label| label.to_lowercase().contains(&filter))
                                || self.full_name_in(&tree, (kind, *row)).is_some_and(
                                    |(name, id)| !id && name.to_lowercase().contains(&filter),
                                )
                        })
                        .map(|row| flat(record(kind, row)))
                        .collect();
                if !found.is_empty() {
                    lines.push(flat(group(kind, found.len())));
                    lines.extend(found);
                }
            }
        }
        lines
    }

    /// A folder, cell or world and, when it is open, what stands in it.
    fn place_lines(
        &self,
        tree: &Tree,
        plugin: usize,
        at: usize,
        depth: usize,
        lines: &mut Vec<Line>,
    ) {
        let Some(node) = tree.index.tree.node(at) else {
            return;
        };
        let row = match (node.item, tree.own) {
            (sesp_service::TreeItem::Folder(_), true) => TreeRow::Folder(at),
            (sesp_service::TreeItem::Folder(_), false) => TreeRow::OtherFolder(plugin, at),
            (sesp_service::TreeItem::Record { kind, row }, true) => TreeRow::Record(kind, row),
            (sesp_service::TreeItem::Record { kind, row }, false) => {
                TreeRow::OtherRecord(plugin, kind, row)
            }
        };
        lines.push(Line {
            row,
            depth,
            node: Some(at),
        });
        if tree.places.open.contains(&node.key) {
            for child in &node.children {
                self.place_lines(tree, plugin, *child, depth + 1, lines);
            }
        }
    }

    /// Measure the explorer's columns again when its rows change.
    pub(crate) fn sync_tree_widths(&mut self, window: &Window) {
        let mut labels: Vec<_> = self
            .view
            .labels
            .iter()
            .map(|(kind, labels)| (*kind, labels.clone()))
            .collect();
        labels.sort_by_key(|(kind, _)| *kind);
        let mut expanded: Vec<_> = self.view.expanded.iter().copied().collect();
        expanded.sort_unstable();
        let key = TreeKey {
            index: self.inspected.clone(),
            labels,
            expanded,
            filter: self.view.filter.clone(),
            targets: self.targets.clone(),
            revision: self.draft_workspace.revision(),
            folded: self.view.folded_plugin,
            others: self.view.others_version,
        };
        if self.view.tree_widths.key.as_ref() == Some(&key) {
            return;
        }
        let (mut ids, mut names, mut lines) =
            (Longest::default(), Longest::default(), Longest::default());
        let mut indent = 0f32;
        for line in self.tree_lines() {
            let shown = line.row;
            match shown {
                TreeRow::Plugin(plugin) => {
                    lines.add(&tr!("{name}  not saved", name = self.plugins[plugin].name))
                }
                TreeRow::Group(..) | TreeRow::OtherGroup(..) => {}
                TreeRow::Folder(..) | TreeRow::OtherFolder(..) => {}
                TreeRow::Record(kind, row) | TreeRow::OtherRecord(_, kind, row) => {
                    if line.node.is_some() {
                        indent = indent.max(tree_indent(line.depth));
                    }
                    let tree = match shown {
                        TreeRow::OtherRecord(plugin, ..) => {
                            self.tree_of(&self.plugins[plugin].name)
                        }
                        _ => self.own_tree(),
                    };
                    let Some(tree) = tree else { continue };
                    let Some(label) = tree.label(kind, row) else {
                        continue;
                    };
                    if let Some(kind_name) = unnamed_placed(&tree, kind, row) {
                        ids.add(&kind_name);
                    }
                    if let Some(id) = &label.editor_id {
                        ids.add(id);
                    }
                    match &label.name {
                        sesp_service::RecordName::Text(name) => names.add(name),
                        sesp_service::RecordName::None => {
                            names.add(&self.placed_text(&tree, (kind, row), line.depth > 0))
                        }
                        sesp_service::RecordName::Localized(_) => {}
                    }
                }
            }
        }
        // Unsaved names can be longer than the ones in the file.
        for edit in self.draft_workspace.all_edits() {
            match edit {
                sesp_service::draft::SessionEdit::EditorId(edit) => ids.add(&edit.value),
                sesp_service::draft::SessionEdit::Text(edit)
                    if edit.snapshot.subrecord == *b"FULL" =>
                {
                    if let Ok((_, after)) = sesp_service::draft::text_change_values(edit) {
                        names.add(&after);
                    }
                }
                _ => {}
            }
        }
        self.view.tree_widths = TreeWidths {
            key: Some(key),
            editor_id: ids.width(window).max(60.),
            name: names.width(window).max(60.),
            // Padding, the arrow, the mark for changes and the gaps between them.
            line: lines.width(window) + 60.,
            indent,
        };
    }

    /// Widths of the EditorID column, the Name column and the whole row.
    pub(crate) fn tree_columns(&self) -> (f32, f32, f32) {
        let widths = &self.view.tree_widths;
        let shown = match list_width(&self.view.tree_scroll) {
            shown if shown > 0. => shown,
            _ => self.view.explorer_width.unwrap_or(EXPLORER_WIDTH),
        };
        let fixed = RECORD_INDENT + ID_WIDTH + widths.indent + 2. * GAP + BAR;
        let room = (shown - fixed).max(widths.line - fixed).max(0.);
        let (id, name) = split_columns(room, widths.editor_id, widths.name);
        (id, name, fixed + id + name)
    }

    /// What tests call a row.
    fn row_name(&self, row: &TreeRow) -> String {
        let (name, tree) = match row {
            TreeRow::Plugin(plugin) => return format!("plugin {}", self.plugins[*plugin].name),
            TreeRow::OtherGroup(plugin, ..)
            | TreeRow::OtherRecord(plugin, ..)
            | TreeRow::OtherFolder(plugin, _) => {
                let name = &self.plugins[*plugin].name;
                (Some(name.as_str()), self.tree_of(name))
            }
            _ => (self.inspected_name.as_deref(), self.own_tree()),
        };
        let (Some(name), Some(tree)) = (name, tree) else {
            return String::new();
        };
        match row {
            TreeRow::Group(kind, _) | TreeRow::OtherGroup(_, kind, _) => {
                let group = tree.index.types.get(*kind).map(|it| it.signature);
                format!(
                    "group {name} {}",
                    signature_label(group.unwrap_or(*b"????"))
                )
            }
            TreeRow::Record(kind, row) | TreeRow::OtherRecord(_, kind, row) => {
                let label = self.label_in(&tree, (*kind, *row));
                format!("record {name} {}", label.unwrap_or_default())
            }
            TreeRow::Folder(at) | TreeRow::OtherFolder(_, at) => {
                match tree.index.tree.node(*at).map(|node| node.item) {
                    Some(sesp_service::TreeItem::Folder(folder)) => {
                        format!("folder {name} {}", folder_text(folder))
                    }
                    _ => String::new(),
                }
            }
            TreeRow::Plugin(_) => String::new(),
        }
    }

    pub(crate) fn explorer_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let lines = self.tree_lines();
        let rows: Arc<Vec<TreeRow>> = Arc::new(lines.iter().map(|line| line.row).collect());
        let current = self
            .current_location
            .clone()
            .filter(|_| self.details.is_some());
        // Counting needs every row, so skip it for the usual single record.
        let selected = (self.view.picks.picked.len() > 1)
            .then(|| note(tr!("{a} selected", a = self.picked_records().len())));
        let mut pane = div()
            .w(px(self.view.explorer_width.unwrap_or(EXPLORER_WIDTH)))
            .max_w(gpui::relative(0.75))
            .flex_none()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(PANEL))
            .child(
                pane_head().child(
                    bar()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::BOLD)
                                .child(tr!("Records")),
                        )
                        .children(selected),
                ),
            );
        if let Some(input) = &self.view.filter_input {
            let filter = named("tree-filter").child(Input::new(input));
            pane = pane.child(div().flex_none().p_2().child(filter));
        }
        let (id_column, name_column, content) = self.tree_columns();
        let form_column = ID_WIDTH + self.view.tree_widths.indent;
        pane = pane.child(headings(
            &self.view.tree_scroll,
            content,
            div()
                .flex()
                .gap_2()
                .pl(px(RECORD_INDENT))
                .pb_1()
                .text_size(px(11.))
                .text_color(rgb(MUTED))
                .child(div().flex_none().w(px(form_column)).child(tr!("FormID")))
                .child(text_column(id_column, tr!("Editor ID")))
                .child(text_column(name_column, tr!("Name"))),
        ));
        let count = rows.len();
        let changed = self.changed_records();
        let list = uniform_list(
            "record-tree",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|position| {
                        let entry = div()
                            .id(position)
                            .debug_selector(|| on_screen(this.row_name(&rows[position])))
                            .relative()
                            .h(px(28.))
                            .w(px(content))
                            .min_w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(HINT)));
                        let Line { depth, node, .. } = lines[position];
                        let tree = match rows[position] {
                            TreeRow::OtherGroup(plugin, ..)
                            | TreeRow::OtherRecord(plugin, ..)
                            | TreeRow::OtherFolder(plugin, _) => {
                                this.tree_of(&this.plugins[plugin].name)
                            }
                            _ => this.own_tree(),
                        };
                        match rows[position] {
                            TreeRow::Plugin(plugin) => {
                                let name = this.plugins[plugin].name.clone();
                                let loaded = this.inspected_name.as_deref() == Some(name.as_str())
                                    && this.inspected.is_some();
                                let open = this.tree_of(&name).is_some_and(|tree| {
                                    !tree.folded || !this.view.filter.trim().is_empty()
                                });
                                let lower = name.to_lowercase();
                                let arrow = name.clone();
                                let menu = name.clone();
                                let dirty = changed.iter().any(|(plugin, ..)| *plugin == lower);
                                entry
                                    .px_3()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .when(loaded && this.header_is_open(), |style| {
                                        style.bg(rgb(SELECTED))
                                    })
                                    .child(
                                        div()
                                            .id(("plugin-arrow", plugin))
                                            .debug_selector(|| on_screen(format!("arrow {name}")))
                                            .child(if open { "▾" } else { "▸" })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.click_plugin_arrow(arrow.clone(), cx);
                                                cx.notify();
                                            })),
                                    )
                                    .child(name.clone())
                                    .children(
                                        sesp_service::is_game_file(&name)
                                            .then(|| note(tr!("read-only"))),
                                    )
                                    .children(
                                        this.unsaved_state(&name)
                                            .is_some()
                                            .then(|| note(tr!("not saved")).text_color(rgb(WARN))),
                                    )
                                    .children(dirty.then(change_dot))
                                    .on_mouse_down(
                                        gpui::MouseButton::Right,
                                        cx.listener(
                                            move |this,
                                                  event: &gpui::MouseDownEvent,
                                                  window,
                                                  cx| {
                                                this.open_plugin_menu(
                                                    menu.clone(),
                                                    event.position,
                                                    window,
                                                );
                                                cx.stop_propagation();
                                                cx.notify();
                                            },
                                        ),
                                    )
                                    .on_click(cx.listener(
                                        move |this, event: &gpui::ClickEvent, _, cx| {
                                            this.click_plugin_row(
                                                name.clone(),
                                                event.click_count(),
                                                cx,
                                            );
                                            cx.notify();
                                        },
                                    ))
                            }
                            TreeRow::Group(kind, total) | TreeRow::OtherGroup(_, kind, total) => {
                                let Some(tree) = tree else {
                                    return entry;
                                };
                                let signature = tree
                                    .index
                                    .types
                                    .get(kind)
                                    .map_or(*b"????", |item| item.signature);
                                let open = tree.expanded.contains(&kind)
                                    || !this.view.filter.trim().is_empty();
                                let loaded = tree.name.to_lowercase();
                                let name = tree.name.to_owned();
                                let dirty = changed.iter().any(|(plugin, kind, _)| {
                                    *plugin == loaded && *kind == signature
                                });
                                entry
                                    .pl_6()
                                    .when(dirty, |style| style.font_weight(gpui::FontWeight::BOLD))
                                    .child(if open { "▾" } else { "▸" })
                                    .child(record_name(signature))
                                    .child(
                                        div().text_size(px(11.)).text_color(rgb(MUTED)).child(
                                            format!("{} · {total}", signature_label(signature)),
                                        ),
                                    )
                                    .children(dirty.then(change_dot))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_group(&name, kind, cx);
                                        cx.notify();
                                    }))
                            }
                            TreeRow::Record(kind, row) | TreeRow::OtherRecord(_, kind, row) => {
                                let Some(tree) = tree else {
                                    return entry;
                                };
                                let records = tree.index.types.get(kind);
                                let Some(location) = records.and_then(|it| it.records.get(row))
                                else {
                                    return entry;
                                };
                                let id = location.raw_form_id;
                                let active = tree.own && current.as_ref() == Some(location);
                                let label = this.label_in(&tree, (kind, row)).unwrap_or_default();
                                let name = this.full_name_in(&tree, (kind, row));
                                let plugin = tree.name.to_lowercase();
                                let dirty = changed.iter().any(|(name, _, offset)| {
                                    *name == plugin && *offset == location.offset
                                });
                                let inside = depth > 0;
                                // A cell or world unfolds by its arrow or a double click.
                                let holds = node
                                    .and_then(|at| tree.index.tree.node(at))
                                    .filter(|node| !node.children.is_empty())
                                    .map(|node| (node.key, tree.places.open.contains(&node.key)));
                                let start = arrow_left(depth);
                                let further = node.map_or(0., |_| tree_indent(depth));
                                let stand_in = unnamed_placed(&tree, kind, row);
                                let arrow = holds.map(|(key, open)| {
                                    let plugin = tree.name.to_owned();
                                    let test = format!("open {plugin} {id:08X}");
                                    div()
                                        .id(("place-arrow", position))
                                        .debug_selector(|| on_screen(test))
                                        .absolute()
                                        .left(px(start))
                                        .w(px(ARROW))
                                        .child(if open { "▾" } else { "▸" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_place(&plugin, key, cx);
                                            cx.notify();
                                        }))
                                });
                                let twice = holds.map(|(key, _)| (tree.name.to_owned(), key));
                                let picked =
                                    tree.own && this.view.picks.picked.contains(&(kind, row));
                                let other = (!tree.own).then(|| tree.name.to_owned());
                                let entry = record_clicks(entry, other, (kind, row), cx);
                                let entry = match twice {
                                    Some((plugin, key)) => entry.on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(
                                            move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                if event.click_count == 2 {
                                                    this.toggle_place(&plugin, key, cx);
                                                    cx.notify();
                                                }
                                            },
                                        ),
                                    ),
                                    None => entry,
                                };
                                entry
                                    .pl(px(RECORD_INDENT))
                                    .when(dirty, |style| style.font_weight(gpui::FontWeight::BOLD))
                                    .children(dirty.then(|| {
                                        change_dot().absolute().left(px(match node {
                                            Some(_) => start - 8.,
                                            None => RECORD_INDENT - 12.,
                                        }))
                                    }))
                                    .when(picked, |style| style.bg(rgb(SELECTED)))
                                    .when(active, |style| style.text_color(rgb(PRIMARY_DARK)))
                                    .child(
                                        div()
                                            .flex_none()
                                            .w(px(form_column))
                                            .pl(px(further))
                                            .text_size(px(11.))
                                            .text_color(rgb(MUTED))
                                            .child(format!("{id:08X}")),
                                    )
                                    .children(arrow)
                                    .child(match stand_in {
                                        Some(kind) => {
                                            text_column(id_column, kind).text_color(rgb(MUTED))
                                        }
                                        None => text_column(id_column, label),
                                    })
                                    .child(match name {
                                        None => text_column(
                                            name_column,
                                            this.placed_text(&tree, (kind, row), inside),
                                        )
                                        .text_color(rgb(MUTED)),
                                        Some((name, true)) => {
                                            text_column(name_column, name).text_color(rgb(MUTED))
                                        }
                                        Some((name, false)) => text_column(name_column, name),
                                    })
                            }
                            TreeRow::Folder(at) | TreeRow::OtherFolder(_, at) => {
                                let Some(tree) = tree else {
                                    return entry;
                                };
                                let Some(node) = tree.index.tree.node(at) else {
                                    return entry;
                                };
                                let sesp_service::TreeItem::Folder(folder) = node.item else {
                                    return entry;
                                };
                                let (key, name) = (node.key, tree.name.to_owned());
                                let open = tree.places.open.contains(&key);
                                entry
                                    .pl(px(arrow_left(depth)))
                                    .child({
                                        let test =
                                            format!("toggle {} {}", tree.name, folder_text(folder));
                                        div()
                                            .debug_selector(|| on_screen(test))
                                            .w(px(ARROW - GAP))
                                            .child(if open { "▾" } else { "▸" })
                                    })
                                    .child(folder_text(folder))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(MUTED))
                                            .child(node.children.len().to_string()),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_place(&name, key, cx);
                                        cx.notify();
                                    }))
                            }
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.view.tree_scroll.clone())
        .with_horizontal_sizing_behavior(gpui::ListHorizontalSizingBehavior::Unconstrained)
        .size_full();
        pane.child(scrolled_both(
            "record-tree-bars",
            list,
            &self.view.tree_scroll,
            content,
        ))
    }
}

/// The orange mark beside something with unsaved changes.
fn change_dot() -> gpui::Div {
    div().flex_none().size(px(7.)).rounded_full().bg(rgb(WARN))
}

#[cfg(test)]
impl ViewState {
    pub(crate) fn expand(&mut self, kind: usize) {
        self.expanded.insert(kind);
    }
}
