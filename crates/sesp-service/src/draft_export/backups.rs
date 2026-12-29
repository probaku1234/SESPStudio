//! Bring back an earlier version of a plugin from the backups that saving made. The
//! result is session content like any other change: undoable, and written only by saving.
use super::{
    Current, MAX_SOURCE, SessionEdits, bad, check,
    copy_records::{index, record_bytes, record_details},
};
use crate::{
    Plugin,
    draft::{DraftWorkspace, OwnEdits},
    open_plugin, read_plugin,
    session::{self, Content, SessionPlugin, mark},
};
use sesp_format::{IndexedNode, NodeHeader};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

mod unsaved;
mod values;
pub use unsaved::{UnsavedFields, unsaved_fields};
pub use values::RestoredValue;
use values::{Differ, Side};

/// Differences that are listed by name; all of them are counted.
const MAX_LISTED: usize = 500;

/// A file that saving kept from before it replaced a plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    path: PathBuf,
    pub size: u64,
    /// When the plugin was replaced.
    pub made: SystemTime,
    order: (u64, u32),
}

/// `<plugin>.<milliseconds>-<n>.bak`, as saving names them.
fn parse(file: &str, name: &str) -> Option<(u64, u32)> {
    let (plugin, stamp) = file.strip_suffix(".bak")?.rsplit_once('.')?;
    let (millis, count) = stamp.split_once('-')?;
    plugin
        .eq_ignore_ascii_case(name)
        .then_some((millis.parse().ok()?, count.parse().ok()?))
}

/// The backups of a plugin, newest first. They are found by filename only, whatever
/// Data directory they came from.
pub fn list_backups(base: &Path, name: &str) -> io::Result<Vec<Backup>> {
    let directory = base.join("SESPstudio").join("backups");
    let files = match fs::read_dir(&directory) {
        Ok(files) => files,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut found = Vec::new();
    for file in files {
        let file = file?;
        let order = file.file_name().to_str().and_then(|it| parse(it, name));
        // Does not follow links.
        let about = file.metadata()?;
        if let Some(order) = order
            && about.is_file()
            && let Some(made) = UNIX_EPOCH.checked_add(Duration::from_millis(order.0))
        {
            found.push(Backup {
                path: file.path(),
                size: about.len(),
                made,
                order,
            });
        }
    }
    found.sort_by_key(|backup| std::cmp::Reverse(backup.order));
    Ok(found)
}

/// What restoring does to a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RestoredAs {
    Removed,
    Changed,
    Added,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoredRecord {
    pub what: RestoredAs,
    pub signature: [u8; 4],
    /// As written in the version that has the record.
    pub form_id: u32,
    pub editor_id: Option<String>,
    /// What changes inside a changed record; empty when the same values are only stored
    /// in another way.
    pub values: Vec<RestoredValue>,
    /// Values that are not listed.
    pub more_values: usize,
}

/// How a backup differs from the plugin as it is now, seen as what restoring it does.
#[derive(Debug)]
pub struct RestoreChanges {
    /// Nothing would change.
    pub identical: bool,
    pub header_differs: bool,
    pub masters_now: Vec<String>,
    pub masters_then: Vec<String>,
    pub removed: usize,
    pub changed: usize,
    pub added: usize,
    /// Removed records first; at most 500 in all.
    pub records: Vec<RestoredRecord>,
    /// Unsaved edits that the backup takes the place of.
    pub replaced_edits: usize,
}

/// A checked backup, ready to become the plugin's content in this session.
#[derive(Debug)]
pub struct RestorePlan {
    name: String,
    bytes: Vec<u8>,
    base: Option<Arc<[u8]>>,
    seen: Option<u64>,
    revision: u64,
    marks: BTreeSet<(String, u32)>,
    pub changes: RestoreChanges,
}

/// A record by its owner, object ID and, for doubled FormIDs, its turn.
type RecordKey = (String, u32, usize);

struct Version<'a> {
    bytes: &'a [u8],
    plugin: Plugin,
    nodes: Vec<IndexedNode>,
}

impl<'a> Version<'a> {
    fn read(name: &str, bytes: &'a [u8], cancel: &AtomicBool) -> io::Result<Self> {
        let nodes = index(bytes, cancel)?;
        let plugin = read_plugin(name.to_owned(), bytes)?.1;
        Ok(Self {
            bytes,
            plugin,
            nodes,
        })
    }

    fn records(&self, cancel: &AtomicBool) -> io::Result<BTreeMap<RecordKey, &IndexedNode>> {
        let mut records = BTreeMap::new();
        for node in self.nodes.iter().skip(1) {
            check(cancel)?;
            if let NodeHeader::Record { form_id, .. } = node.header {
                let (owner, id) = mark(&self.plugin, form_id).unwrap_or((String::new(), form_id));
                let mut turn = 0;
                while records.contains_key(&(owner.clone(), id, turn)) {
                    turn += 1;
                }
                records.insert((owner, id, turn), node);
            }
        }
        Ok(records)
    }

    fn describe(&self, node: &IndexedNode, what: RestoredAs) -> Option<RestoredRecord> {
        let NodeHeader::Record {
            signature, form_id, ..
        } = node.header
        else {
            return None;
        };
        let details = record_details(self.bytes, node).ok();
        let editor_id = details.and_then(|details| details.editor_id);
        Some(RestoredRecord {
            what,
            signature,
            form_id,
            editor_id: editor_id.map(|id| String::from_utf8_lossy(&id).into_owned()),
            values: Vec::new(),
            more_values: 0,
        })
    }
}

/// Every record that is not the same in both versions, and which version to show it from.
fn differences<'a>(
    now: &'a Version,
    then: &'a Version,
    cancel: &AtomicBool,
) -> io::Result<Vec<(RestoredAs, RecordKey, &'a IndexedNode)>> {
    let (old, new) = (now.records(cancel)?, then.records(cancel)?);
    let mut found = Vec::new();
    for (key, node) in &old {
        check(cancel)?;
        match new.get(key) {
            None => found.push((RestoredAs::Removed, key.clone(), *node)),
            Some(other) => {
                if record_bytes(now.bytes, node)? != record_bytes(then.bytes, other)? {
                    found.push((RestoredAs::Changed, key.clone(), *other));
                }
            }
        }
    }
    let added = new.iter().filter(|(key, _)| !old.contains_key(*key));
    found.extend(added.map(|(key, node)| (RestoredAs::Added, key.clone(), *node)));
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(found)
}

/// Read and check a backup, and compare it with the plugin and its edits.
pub fn prepare_restore(
    root: &Path,
    name: &str,
    backup: &Backup,
    edits: &SessionEdits,
    cancel: &AtomicBool,
) -> io::Result<RestorePlan> {
    let _timer = crate::logs::timer("compare backup", name);
    crate::game_files::check_can_change(name)?;
    let content = session::content(root, name);
    let current = Current::read(root, name, edits, cancel)?;
    let mut bytes = Vec::new();
    let file = fs::File::open(&backup.path)?;
    file.take(MAX_SOURCE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SOURCE {
        return Err(bad("the backup exceeds the 64 MiB limit"));
    }
    let then = Version::read(name, &bytes, cancel)?;
    for master in &then.plugin.masters {
        if let Err(error) = open_plugin(root, master) {
            return Err(io::Error::new(
                error.kind(),
                format!("the backup needs {master}, which cannot be opened: {error}"),
            ));
        }
    }
    let now = Version::read(name, current.bytes(), cancel)?;
    let found = differences(&now, &then, cancel)?;
    let count = |what| found.iter().filter(|it| it.0 == what).count();
    let header = |version: &Version| -> io::Result<Vec<u8>> {
        Ok(record_bytes(version.bytes, &version.nodes[0])?.to_vec())
    };
    let (mut records, mut values) = (Vec::new(), Vec::new());
    let mut differ = Differ {
        root,
        now: Side::new(&now, cancel)?,
        then: Side::new(&then, cancel)?,
    };
    for (what, key, node) in found.iter().take(MAX_LISTED) {
        let version = match what {
            RestoredAs::Removed => &now,
            _ => &then,
        };
        if let Some(record) = version.describe(node, *what) {
            records.push(record);
            values.push(match what {
                RestoredAs::Changed => differ.values(key, cancel)?,
                _ => Vec::new(),
            });
        }
    }
    let values = differ.in_words(values, cancel)?;
    for (record, (values, more)) in records.iter_mut().zip(values) {
        (record.values, record.more_values) = (values, more);
    }
    let changes = RestoreChanges {
        identical: now.bytes == then.bytes,
        header_differs: header(&now)? != header(&then)?,
        masters_now: now.plugin.masters.clone(),
        masters_then: then.plugin.masters.clone(),
        removed: count(RestoredAs::Removed),
        changed: count(RestoredAs::Changed),
        added: count(RestoredAs::Added),
        records,
        replaced_edits: edits.of(name).map_or(0, |request| request.edits.len()),
    };
    // The list marks what differs from the file, not from the session.
    let base = match &content {
        Some(content) => content.base.clone(),
        None => Some(Arc::from(current.stored.as_slice())),
    };
    let marks = match &base {
        Some(base) => {
            let file = Version::read(name, base, cancel)?;
            let found = differences(&file, &then, cancel)?.into_iter();
            found
                .filter(|(what, ..)| *what != RestoredAs::Removed)
                .map(|(_, (owner, id, _), _)| (owner, id))
                .collect()
        }
        None => BTreeSet::new(),
    };
    Ok(RestorePlan {
        name: name.to_owned(),
        base,
        seen: content.map(|content| content.version),
        revision: edits.revision,
        marks,
        changes,
        bytes,
    })
}

impl DraftWorkspace {
    /// Make a backup the plugin's current content, as a single undoable step. Its edits
    /// are replaced, and come back with undo. Nothing is written to disk.
    pub fn apply_restore(
        &mut self,
        root: &Path,
        plan: &RestorePlan,
        note: String,
    ) -> io::Result<SessionPlugin> {
        let before = session::content(root, &plan.name);
        let seen = before.as_ref().map(|content| content.version);
        if self.revision() != plan.revision || seen != plan.seen {
            return Err(bad(
                "the plugin changed in the meantime; pick the backup again",
            ));
        }
        if plan.changes.identical {
            return Err(bad("the backup is the same as the plugin"));
        }
        let (base, marks) = (plan.base.clone(), plan.marks.clone());
        let after = Content::new(&plan.name, &plan.bytes, base, marks);
        let described = session::describe(&after)?;
        self.change_plugin(root, before, after, OwnEdits::Replaced, note)?;
        Ok(described)
    }
}

#[cfg(test)]
mod tests;
