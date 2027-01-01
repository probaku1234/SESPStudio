//! Plugins whose content in this session differs from their file, or that have no file
//! yet. Every reader of a plugin goes through `open_plugin`, which returns the session's
//! content when there is one. Nothing here writes to disk; see
//! `draft_export::save_session_plugin`.
use crate::{Plugin, RelativeReference, read_plugin, resolve_relative_reference};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    io::{self, Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

type Store = BTreeMap<(PathBuf, String), Content>;
static STORE: Mutex<Store> = Mutex::new(BTreeMap::new());
static CHANGES: AtomicU64 = AtomicU64::new(1);

/// One state of a plugin in this session.
#[derive(Clone, Debug)]
pub(crate) struct Content {
    pub(crate) name: String,
    pub(crate) bytes: Arc<[u8]>,
    /// The file this started from; `None` for a new plugin.
    pub(crate) base: Option<Arc<[u8]>>,
    /// Records that differ from the file, as owning plugin and object ID.
    marks: BTreeSet<(String, u32)>,
    /// Different for every state, so that readers notice a change like on disk.
    pub(crate) version: u64,
}

impl Content {
    pub(crate) fn new(
        name: &str,
        bytes: &[u8],
        base: Option<Arc<[u8]>>,
        marks: BTreeSet<(String, u32)>,
    ) -> Self {
        Self {
            name: name.to_owned(),
            bytes: bytes.into(),
            base,
            marks,
            version: CHANGES.fetch_add(1, Ordering::Relaxed),
        }
    }

    pub(crate) fn marks(&self) -> &BTreeSet<(String, u32)> {
        &self.marks
    }

    /// What this state keeps in memory, for limiting the history.
    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    /// Only in this session; no file exists.
    New,
    /// The session holds changes that its file does not have.
    Changed,
}

/// A plugin of this session as the plugin list needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionPlugin {
    pub plugin: Plugin,
    pub state: SessionState,
    pub flags: u32,
    pub size: usize,
}

fn store() -> MutexGuard<'static, Store> {
    // Every change is a single insert or remove, so a panic elsewhere leaves it whole.
    STORE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn key(root: &Path, name: &str) -> (PathBuf, String) {
    (root.to_owned(), name.to_lowercase())
}

fn problem(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(crate) fn content(root: &Path, name: &str) -> Option<Content> {
    store().get(&key(root, name)).cloned()
}

/// Whether the session holds its own content for this plugin, and which kind.
pub fn session_state(root: &Path, name: &str) -> Option<SessionState> {
    store().get(&key(root, name)).map(state)
}

fn state(content: &Content) -> SessionState {
    if content.base.is_none() {
        SessionState::New
    } else {
        SessionState::Changed
    }
}

fn contents(root: &Path) -> Vec<Content> {
    let store = store();
    let found = store.iter().filter(|((directory, _), _)| directory == root);
    found.map(|(_, content)| content.clone()).collect()
}

/// The plugins of one Data directory that are not saved.
pub fn session_plugins(root: &Path) -> io::Result<Vec<SessionPlugin>> {
    contents(root).iter().map(describe).collect()
}

/// Lowercase names and versions of the plugins that are not saved. Any change shows here.
pub fn session_versions(root: &Path) -> BTreeMap<String, u64> {
    let contents = contents(root).into_iter();
    contents
        .map(|content| (content.name.to_lowercase(), content.version))
        .collect()
}

pub(crate) fn describe(content: &Content) -> io::Result<SessionPlugin> {
    let (header, plugin) = read_plugin(content.name.clone(), Cursor::new(&content.bytes))?;
    Ok(SessionPlugin {
        plugin,
        state: state(content),
        flags: header.flags,
        size: content.bytes.len(),
    })
}

/// Raw FormIDs, as this plugin writes them now, of the records that differ from its file.
pub fn session_marks(root: &Path, plugin: &Plugin) -> HashSet<u32> {
    let Some(content) = content(root, &plugin.name) else {
        return HashSet::new();
    };
    let own = [&plugin.name];
    let slots = plugin.masters.iter().chain(own).enumerate();
    let slots: BTreeMap<_, _> = slots
        .map(|(slot, name)| (name.to_lowercase(), slot as u32))
        .collect();
    let marks = content.marks.iter();
    marks
        .filter_map(|(owner, object_id)| Some((slots.get(owner)? << 24) | object_id))
        .collect()
}

/// The record a raw FormID names, in a form that survives a new master list.
pub(crate) fn mark(plugin: &Plugin, raw: u32) -> Option<(String, u32)> {
    match resolve_relative_reference(plugin, raw) {
        RelativeReference::Slot { plugin, object_id } => Some((plugin.to_lowercase(), object_id)),
        _ => None,
    }
}

/// Replace the state that the caller has seen; `None` is the file, or no plugin at all.
pub(crate) fn swap(
    root: &Path,
    name: &str,
    seen: Option<u64>,
    new: Option<Content>,
) -> io::Result<()> {
    let mut store = store();
    let current = store.get(&key(root, name)).map(|content| content.version);
    if current != seen {
        return Err(problem(format!(
            "{name} changed in the meantime; prepare again"
        )));
    }
    match new {
        Some(content) => store.insert(key(root, name), content),
        None => store.remove(&key(root, name)),
    };
    Ok(())
}

/// Drop a plugin's session content for good: a new plugin disappears, any other one is
/// its file again. Refused while another unsaved plugin uses it.
pub fn discard_session_plugin(root: &Path, name: &str) -> io::Result<()> {
    for other in session_plugins(root)? {
        let mut masters = other.plugin.masters.iter();
        if masters.any(|master| master.eq_ignore_ascii_case(name)) {
            return Err(problem(format!(
                "{} is not saved and uses {name}. Save {name}, or drop {} first.",
                other.plugin.name, other.plugin.name
            )));
        }
    }
    store()
        .remove(&key(root, name))
        .map(|_| ())
        .ok_or_else(|| problem(format!("{name} has no unsaved content")))
}

/// Drop everything unsaved of one Data directory.
pub fn discard_session(root: &Path) {
    store().retain(|(directory, _), _| directory != root);
}

/// A written plugin must not depend on content that exists only in memory.
pub(crate) fn check_masters_are_saved(root: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let (_, plugin) = read_plugin(name.to_owned(), Cursor::new(bytes))?;
    let mut masters = plugin.masters.iter();
    match masters.find(|master| session_state(root, master).is_some()) {
        Some(master) => Err(problem(format!(
            "{name} needs {master}, which is not saved yet. Save {master} first."
        ))),
        None => Ok(()),
    }
}

/// Masters of a plugin in the list that are neither in Data nor in the session. Neither
/// the game nor SSEEdit can load the plugin without them.
pub fn missing_masters(root: &Path, name: &str) -> io::Result<Vec<String>> {
    let (_, plugin) = read_plugin(name.to_owned(), crate::open_plugin(root, name)?)?;
    Ok(missing_among(root, plugin.masters))
}

pub(crate) fn missing_among(root: &Path, mut masters: Vec<String>) -> Vec<String> {
    masters.retain(|master| {
        // The names come from the file, so one that is no filename is not looked up.
        let is_path = master.contains(['/', '\\', ':']);
        session_state(root, master).is_none() && (is_path || !root.join(master).is_file())
    });
    masters
}

/// An opened plugin, on disk or in memory.
#[derive(Debug)]
pub(crate) enum PluginFile {
    Disk(fs::File),
    Memory(Cursor<Arc<[u8]>>, u64),
}

/// What tells whether a plugin changed while it was read.
pub(crate) struct PluginState {
    len: u64,
    modified: io::Result<SystemTime>,
}

impl PluginState {
    pub(crate) fn len(&self) -> u64 {
        self.len
    }
    pub(crate) fn modified(&self) -> io::Result<SystemTime> {
        match &self.modified {
            Ok(time) => Ok(*time),
            Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
        }
    }
}

impl From<Content> for PluginFile {
    fn from(content: Content) -> Self {
        Self::Memory(Cursor::new(content.bytes), content.version)
    }
}

impl PluginFile {
    pub(crate) fn metadata(&self) -> io::Result<PluginState> {
        Ok(match self {
            Self::Disk(file) => {
                let metadata = file.metadata()?;
                PluginState {
                    len: metadata.len(),
                    modified: metadata.modified(),
                }
            }
            Self::Memory(cursor, change) => PluginState {
                len: cursor.get_ref().len() as u64,
                modified: Ok(UNIX_EPOCH + Duration::from_millis(*change)),
            },
        })
    }
}

impl Read for PluginFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Disk(file) => file.read(buffer),
            Self::Memory(cursor, _) => cursor.read(buffer),
        }
    }
}

impl Seek for PluginFile {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        match self {
            Self::Disk(file) => file.seek(position),
            Self::Memory(cursor, _) => cursor.seek(position),
        }
    }
}
