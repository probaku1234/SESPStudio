//! Plugins that stay open in the explorer beside the one being worked on.
use super::{
    record_menu::RecordAt,
    tree::{OUTFIT_TYPES, TreeRow},
};
use crate::language::tr;
use crate::*;
use sesp_service::{InspectionSummary, RecordLabel};
use std::{collections::HashMap, time::SystemTime};

pub(crate) type Labels = HashMap<usize, Arc<Vec<RecordLabel>>>;
/// Size and time of a file, to notice that it was replaced.
pub(crate) type Stamp = Option<(u64, Option<SystemTime>)>;

/// What is open inside the cells and worlds of one plugin.
#[derive(Default)]
pub(crate) struct Places {
    /// The keys of the open folders, cells and worlds.
    pub(crate) open: HashSet<u64>,
    /// Names read one record at a time, by type and row.
    pub(crate) found: HashMap<(usize, usize), RecordLabel>,
    asked: HashSet<(usize, usize)>,
}

impl Places {
    /// Keep what is open, and read the names again.
    fn forget_names(&mut self) {
        self.found.clear();
        self.asked.clear();
    }
}

/// A plugin that is open in the explorer while another one is worked on.
pub(crate) struct OtherTree {
    pub(crate) name: String,
    pub(crate) index: Arc<InspectionSummary>,
    pub(crate) stamp: Stamp,
    pub(crate) folded: bool,
    pub(crate) expanded: HashSet<usize>,
    pub(crate) loading: HashSet<usize>,
    pub(crate) labels: Labels,
    pub(crate) places: Places,
    /// Counts the times it was read again; `stale` until the last one is done.
    reads: u64,
    stale: bool,
}

/// What the explorer shows of one open plugin.
pub(crate) struct Tree<'a> {
    pub(crate) name: &'a str,
    pub(crate) index: &'a InspectionSummary,
    pub(crate) labels: &'a Labels,
    pub(crate) expanded: &'a HashSet<usize>,
    pub(crate) places: &'a Places,
    pub(crate) folded: bool,
    /// The plugin being worked on.
    pub(crate) own: bool,
}

impl<'a> Tree<'a> {
    /// What has been read about one record.
    pub(crate) fn label(&self, kind: usize, row: usize) -> Option<&'a RecordLabel> {
        let whole = self.labels.get(&kind).and_then(|rows| rows.get(row));
        whole.or_else(|| self.places.found.get(&(kind, row)))
    }
}

/// The groups that are unfolded when a plugin is first opened.
fn outfit_groups(index: &InspectionSummary) -> HashSet<usize> {
    (0..index.types.len())
        .filter(|kind| OUTFIT_TYPES.contains(&index.types[*kind].signature))
        .collect()
}

/// The same groups after the plugin was read again. Groups that are new start as usual.
fn same_groups(
    old: &InspectionSummary,
    expanded: &HashSet<usize>,
    new: &InspectionSummary,
) -> HashSet<usize> {
    let first = outfit_groups(new);
    (0..new.types.len())
        .filter(|kind| {
            let signature = new.types[*kind].signature;
            match old.types.iter().position(|it| it.signature == signature) {
                Some(before) => expanded.contains(&before),
                None => first.contains(kind),
            }
        })
        .collect()
}

impl ProofOfConcept {
    fn stamp(&self, name: &str) -> Stamp {
        let file = std::fs::metadata(self.data_root.as_ref()?.join(name)).ok()?;
        Some((file.len(), file.modified().ok()))
    }

    fn other_tree(&self, name: &str) -> Option<usize> {
        let mut others = self.view.others.iter();
        others.position(|tree| tree.name.eq_ignore_ascii_case(name))
    }

    /// The plugin being worked on.
    pub(crate) fn own_tree(&self) -> Option<Tree<'_>> {
        Some(Tree {
            name: self.inspected_name.as_deref()?,
            index: self.inspected.as_deref()?,
            labels: &self.view.labels,
            expanded: &self.view.expanded,
            places: &self.view.places,
            folded: self.view.folded_plugin,
            own: true,
        })
    }

    /// An open plugin by name.
    pub(crate) fn tree_of(&self, name: &str) -> Option<Tree<'_>> {
        let own = self.own_tree();
        if own
            .as_ref()
            .is_some_and(|tree| tree.name.eq_ignore_ascii_case(name))
        {
            return own;
        }
        let tree = &self.view.others[self.other_tree(name)?];
        Some(Tree {
            name: &tree.name,
            index: &tree.index,
            labels: &tree.labels,
            expanded: &tree.expanded,
            places: &tree.places,
            folded: tree.folded,
            own: false,
        })
    }

    /// Keep the shown plugin open in the explorer while another one takes its place.
    /// One that was only passed through by following a link is not kept.
    pub(crate) fn shelve_tree(&mut self) {
        let view = &mut self.view;
        let (index, name) = (view.index.take(), view.tree_name.take());
        let folded = std::mem::take(&mut view.folded_plugin);
        let expanded = std::mem::take(&mut view.expanded);
        let loading = std::mem::take(&mut view.loading);
        let labels = std::mem::take(&mut view.labels);
        let places = std::mem::take(&mut view.places);
        let stamp = view.tree_stamp.take();
        view.others_version += 1;
        let (Some(index), Some(name), true) = (index, name, std::mem::take(&mut view.tree_kept))
        else {
            return;
        };
        self.drop_tree(&name);
        self.view.others.push(OtherTree {
            name,
            index,
            stamp,
            folded,
            expanded,
            loading,
            labels,
            places,
            reads: 0,
            stale: false,
        });
    }

    pub(crate) fn drop_tree(&mut self, name: &str) {
        self.view
            .others
            .retain(|tree| !tree.name.eq_ignore_ascii_case(name));
        self.view.others_version += 1;
    }

    /// Bring the explorer in step with the plugin that is now being worked on.
    pub(crate) fn sync_tree(&mut self, cx: &mut Context<Self>) {
        let same = match (&self.view.index, &self.inspected) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.shelve_tree();
            // Positions belong to the plugin that was shown.
            self.view.picks = super::record_menu::RecordPicks {
                focus: self.view.picks.focus.take(),
                ..Default::default()
            };
            if let (Some(index), Some(name)) = (self.inspected.clone(), self.inspected_name.clone())
            {
                self.show_tree(index, name, cx);
            }
        }
        if !self.view.others.is_empty() {
            let shown: HashSet<String> = self
                .view
                .others
                .iter()
                .filter(|tree| self.draft_source_is_selected(&tree.name))
                .map(|tree| tree.name.clone())
                .collect();
            if shown.len() < self.view.others.len() {
                self.view.others.retain(|tree| shown.contains(&tree.name));
                self.view.others_version += 1;
            }
        }
    }

    fn show_tree(&mut self, index: Arc<InspectionSummary>, name: String, cx: &mut Context<Self>) {
        let before = self.other_tree(&name).map(|at| self.view.others.remove(at));
        let opened = self.view.opened.take();
        self.view.tree_kept = before.is_some() || opened.as_ref() == Some(&name);
        self.view.expanded = match before {
            Some(before) if Arc::ptr_eq(&before.index, &index) => {
                self.view.folded_plugin = before.folded;
                self.view.loading = before.loading;
                self.view.labels = before.labels;
                self.view.tree_stamp = before.stamp;
                self.view.places = before.places;
                before.expanded
            }
            before => {
                self.view.tree_stamp = self.stamp(&name);
                match before {
                    Some(before) => {
                        self.view.places.open = before.places.open;
                        same_groups(&before.index, &before.expanded, &index)
                    }
                    None => outfit_groups(&index),
                }
            }
        };
        self.view.tree_name = Some(name);
        self.view.index = Some(index);
        self.load_shown_labels(cx);
    }

    /// Read the names of every group that can be seen. A filter looks at all groups.
    pub(crate) fn load_shown_labels(&mut self, cx: &mut Context<Self>) {
        let all = !self.view.filter.trim().is_empty();
        let others = self.view.others.iter();
        let mut wanted: Vec<_> = others
            .map(|tree| (tree.name.clone(), tree.index.clone(), tree.expanded.clone()))
            .collect();
        if let (Some(name), Some(index)) = (&self.view.tree_name, &self.view.index) {
            wanted.push((name.clone(), index.clone(), self.view.expanded.clone()));
        }
        for (name, index, expanded) in wanted {
            for kind in (0..index.types.len()).filter(|kind| all || expanded.contains(kind)) {
                self.load_labels_of(&name, &index, kind, cx);
            }
        }
        self.load_place_labels(cx);
    }

    /// Read the names of the records that stand in open cells and worlds and have
    /// none yet. Their whole types can be too large to read.
    fn load_place_labels(&mut self, cx: &mut Context<Self>) {
        let mut wanted: HashMap<(String, usize), Vec<usize>> = HashMap::new();
        let mut plugin = 0;
        for line in self.tree_lines() {
            let (name, kind, row) = match line.row {
                TreeRow::Plugin(at) => {
                    plugin = at;
                    continue;
                }
                TreeRow::Record(kind, row) | TreeRow::OtherRecord(_, kind, row)
                    if line.node.is_some() =>
                {
                    (&self.plugins[plugin].name, kind, row)
                }
                _ => continue,
            };
            let Some(tree) = self.tree_of(name) else {
                continue;
            };
            if tree.label(kind, row).is_none() && !tree.places.asked.contains(&(kind, row)) {
                wanted.entry((name.clone(), kind)).or_default().push(row);
            }
        }
        for ((name, kind), rows) in wanted {
            self.load_rows(name, kind, rows, cx);
        }
    }

    fn places_mut(&mut self, index: &Arc<InspectionSummary>) -> Option<&mut Places> {
        let view = &mut self.view;
        if view
            .index
            .as_ref()
            .is_some_and(|own| Arc::ptr_eq(own, index))
        {
            return Some(&mut view.places);
        }
        let mut others = view.others.iter_mut();
        others
            .find(|tree| Arc::ptr_eq(&tree.index, index))
            .map(|tree| &mut tree.places)
    }

    fn load_rows(&mut self, name: String, kind: usize, rows: Vec<usize>, cx: &mut Context<Self>) {
        let Some(root) = self.data_root.clone() else {
            return;
        };
        let index = match self.other_tree(&name) {
            Some(at) => self.view.others[at].index.clone(),
            None => match &self.view.index {
                Some(index) => index.clone(),
                None => return,
            },
        };
        // A type that is being read as a whole will bring these too.
        let Some((_, loading)) = self.labels_mut(&index) else {
            return;
        };
        if loading.contains(&kind) {
            return;
        }
        let Some(places) = self.places_mut(&index) else {
            return;
        };
        places.asked.extend(rows.iter().map(|row| (kind, *row)));
        let requested = Arc::clone(&index);
        let language = crate::language::current();
        let reader = Arc::clone(&self.view.link_reader);
        let task = cx.background_executor().spawn(async move {
            let go = AtomicBool::new(false);
            let read = sesp_service::row_labels(&root, &name, &index, kind, &rows, &reader, &go);
            (rows, read)
        });
        cx.spawn(async move |view, cx| {
            let (rows, result) = task.await;
            let _ = view.update(cx, |this, cx| {
                if language != crate::language::current() {
                    return;
                }
                let Some(places) = this.places_mut(&requested) else {
                    return;
                };
                match result {
                    Ok(read) => {
                        let rows = rows.into_iter().map(|row| (kind, row));
                        places.found.extend(rows.zip(read));
                        this.view.others_version += 1;
                    }
                    Err(error) => {
                        this.inspection = Some(tr!(
                            "Could not read record names: {error}",
                            error = crate::language::reason(&error)
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Fold or unfold a folder, cell or world of any open plugin.
    pub(crate) fn toggle_place(&mut self, name: &str, key: u64, cx: &mut Context<Self>) {
        let places = match self.other_tree(name) {
            Some(at) => &mut self.view.others[at].places,
            None => {
                self.view.tree_kept = true;
                &mut self.view.places
            }
        };
        if !places.open.remove(&key) {
            places.open.insert(key);
        }
        self.view.others_version += 1;
        self.load_shown_labels(cx);
    }

    /// Read the names again, such as after the language was changed.
    pub(crate) fn reload_labels(&mut self, cx: &mut Context<Self>) {
        let view = &mut self.view;
        view.labels.clear();
        view.loading.clear();
        view.places.forget_names();
        view.link_names.clear();
        view.linked_record = None;
        for tree in &mut view.others {
            tree.labels.clear();
            tree.loading.clear();
            tree.places.forget_names();
        }
        view.others_version += 1;
        self.load_shown_labels(cx);
    }

    /// Names already read and being read for this index, while it is still open.
    fn labels_mut(
        &mut self,
        index: &Arc<InspectionSummary>,
    ) -> Option<(&mut Labels, &mut HashSet<usize>)> {
        let view = &mut self.view;
        if let Some(own) = &view.index
            && Arc::ptr_eq(own, index)
        {
            return Some((&mut view.labels, &mut view.loading));
        }
        let mut others = view.others.iter_mut();
        others
            .find(|tree| Arc::ptr_eq(&tree.index, index))
            .map(|tree| (&mut tree.labels, &mut tree.loading))
    }

    /// Read the EditorIDs of one record group in the background, once.
    fn load_labels_of(
        &mut self,
        name: &str,
        index: &Arc<InspectionSummary>,
        type_index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.data_root.clone() else {
            return;
        };
        let Some((labels, loading)) = self.labels_mut(index) else {
            return;
        };
        if type_index >= index.types.len()
            || labels.contains_key(&type_index)
            || !loading.insert(type_index)
        {
            return;
        }
        let (index, name) = (Arc::clone(index), name.to_owned());
        let requested = Arc::clone(&index);
        let language = crate::language::current();
        let reader = Arc::clone(&self.view.link_reader);
        let task = cx.background_executor().spawn(async move {
            let go = AtomicBool::new(false);
            sesp_service::group_labels(&root, &name, &index, type_index, &reader, &go)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                // Names in an earlier language are being read again.
                if language != crate::language::current() {
                    return;
                }
                let Some((labels, loading)) = this.labels_mut(&requested) else {
                    return;
                };
                loading.remove(&type_index);
                let (read, error) = match result {
                    Ok(read) => (Arc::new(read), None),
                    Err(error) => (Arc::default(), Some(error)),
                };
                labels.insert(type_index, read);
                this.view.others_version += 1;
                if let Some(error) = error {
                    this.inspection = Some(tr!(
                        "Could not read record names: {error}",
                        error = crate::language::reason(&error)
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Fold or unfold a record group of any open plugin.
    pub(crate) fn toggle_group(&mut self, name: &str, kind: usize, cx: &mut Context<Self>) {
        let expanded = match self.other_tree(name) {
            Some(at) => &mut self.view.others[at].expanded,
            None => {
                self.view.tree_kept = true;
                &mut self.view.expanded
            }
        };
        if !expanded.remove(&kind) {
            expanded.insert(kind);
        }
        self.view.others_version += 1;
        self.load_shown_labels(cx);
    }

    /// Fold or unfold an open plugin that is not being worked on.
    pub(crate) fn toggle_other(&mut self, name: &str) -> bool {
        let Some(at) = self.other_tree(name) else {
            return false;
        };
        let tree = &mut self.view.others[at];
        tree.folded = !tree.folded;
        self.view.others_version += 1;
        true
    }

    /// Work on another plugin that is open already. A file that was replaced since
    /// is read again instead, and `false` returned.
    pub(crate) fn switch_tree(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        if self.loading {
            return false;
        }
        let Some(at) = self.other_tree(name) else {
            return false;
        };
        let tree = &self.view.others[at];
        let (name, index) = (tree.name.clone(), tree.index.clone());
        if tree.stale || tree.stamp != self.stamp(&name) {
            self.open_plugin(name, cx);
            return false;
        }
        self.close_record();
        self.inspected = Some(index);
        self.inspected_name = Some(name);
        self.browser = BrowserView::Types;
        self.sync_tree(cx);
        true
    }

    /// A click on a record of another open plugin opens it there.
    pub(crate) fn click_other_record(
        &mut self,
        name: &str,
        at: RecordAt,
        plain: bool,
        cx: &mut Context<Self>,
    ) {
        if !plain {
            self.inspection =
                Some(tr!("Several records can only be selected inside one plugin.").into());
        } else if self.switch_tree(name, cx) {
            self.click_record(at, false, false, cx);
        }
    }

    /// The menu of a record of another open plugin, which is opened with it.
    pub(crate) fn open_other_record_menu(
        &mut self,
        name: &str,
        at: RecordAt,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.switch_tree(name, cx) {
            self.open_record_menu(at, position, window);
            self.inspect_record(at.0, at.1, cx);
        }
    }

    /// Read plugins that are open beside the current one again after they changed.
    pub(crate) fn refresh_trees(&mut self, names: &[String], cx: &mut Context<Self>) {
        let Some(root) = self.data_root.clone() else {
            return;
        };
        for name in names {
            let Some(at) = self.other_tree(name) else {
                continue;
            };
            let tree = &mut self.view.others[at];
            tree.reads += 1;
            tree.stale = true;
            let (name, reads, old) = (tree.name.clone(), tree.reads, tree.index.clone());
            let stamp = self.stamp(&name);
            let (root, read) = (root.clone(), name.clone());
            let task = cx.background_executor().spawn(async move {
                sesp_service::inspect_plugin(&root, &read, &AtomicBool::new(false))
            });
            cx.spawn(async move |view, cx| {
                let result = task.await;
                let _ = view.update(cx, |this, cx| {
                    let current = this.other_tree(&name).filter(|at| {
                        let tree = &this.view.others[*at];
                        tree.reads == reads && Arc::ptr_eq(&tree.index, &old)
                    });
                    let Some(at) = current else {
                        return;
                    };
                    match result {
                        Ok(new) => {
                            let tree = &mut this.view.others[at];
                            tree.expanded = same_groups(&old, &tree.expanded, &new);
                            tree.index = Arc::new(new);
                            tree.stamp = stamp;
                            tree.stale = false;
                            tree.labels.clear();
                            tree.loading.clear();
                            tree.places.forget_names();
                            this.view.others_version += 1;
                            this.load_shown_labels(cx);
                        }
                        Err(_) => this.drop_tree(&name),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
}
