//! Questions about the open plugins, answered as the app would save them now: with every
//! unsaved change. For callers outside the window, so nothing here changes anything.
use crate::{
    ConditionValue, InspectionSummary, Plugin, RecordLabel, RecordLocation, RecordName,
    RelativeReference, SchemaValue, SessionState,
    assets::{AssetStatus, asset_kind, check_loose_asset},
    decode_schema_fields,
    draft::list_entries,
    draft_export::{SessionEdits, edited_content},
    inspect_file, is_game_file,
    labels::{field_name, record_name, signature_label},
    open_plugin, open_plugin_file, parse_raw_form_id, read_labels, read_plugin,
    referrers::{ReferrerRequest, find_referrers_in, used_references},
    resolve_relative_reference, search_plugin_form_id,
    session::{PluginFile, session_state},
    string_files::StringKind,
};
pub mod suggest;

use serde::Serialize;
use serde_json::{Value, json};
use sesp_format::RecordDetails;
use std::{
    collections::{BTreeMap, HashMap},
    io::{self, BufReader, Cursor, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

/// Rows returned for one search at most.
pub const MAX_RESULTS: usize = 200;
const MAX_FIELDS: usize = 400;
const MAX_ENTRIES: usize = 200;
const MAX_TEXT: usize = 2_000;
const MAX_QUERY: usize = 128;

/// Placed objects, landscape and dialogue lines. There are hundreds of thousands, hardly
/// any with a name, so a search reads them only when it asks for their type.
const LARGE_TYPES: [[u8; 4]; 15] = [
    *b"REFR", *b"ACHR", *b"NAVM", *b"NAVI", *b"LAND", *b"INFO", *b"PGRE", *b"PMIS", *b"PHZD",
    *b"PARW", *b"PBAR", *b"PBEA", *b"PCON", *b"PFLA", *b"DIAL",
];

/// What is open at one moment.
#[derive(Clone, Default)]
pub struct View {
    pub root: PathBuf,
    /// Loaded plugins, in list order.
    pub plugins: Vec<String>,
    pub edits: SessionEdits,
}

impl View {
    /// The same plugins without their edits, which is what edits are made against.
    fn without_edits(&self) -> Self {
        Self {
            root: self.root.clone(),
            plugins: self.plugins.clone(),
            edits: SessionEdits::default(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RecordQuery {
    /// Part of an EditorID or name, or a FormID. May be empty with a type.
    pub text: String,
    pub plugin: Option<String>,
    pub record_type: Option<String>,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Serialize)]
pub struct FoundRecord {
    pub plugin: String,
    /// As written in that plugin.
    pub form_id: String,
    pub r#type: String,
    pub type_name: String,
    pub editor_id: Option<String>,
    pub name: Option<String>,
    /// The plugin that the record comes from, when this is an override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overrides: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FoundRecords {
    pub total: usize,
    pub offset: usize,
    pub records: Vec<FoundRecord>,
    /// What the search did not cover.
    pub notes: Vec<String>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tells whether a plugin is still what it was when it was indexed.
#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    root: PathBuf,
    /// The names that were read are in this language.
    language: String,
    len: u64,
    modified: Option<SystemTime>,
    in_session: bool,
    /// Set when the plugin has edits.
    revision: Option<u64>,
}

/// One plugin, indexed. Names are read by type when a question needs them.
struct Catalog {
    stamp: Stamp,
    plugin: Plugin,
    index: InspectionSummary,
    /// The content with its edits; the file or session is read without it.
    edited: Option<Arc<[u8]>>,
    labels: Mutex<HashMap<usize, Arc<Vec<RecordLabel>>>>,
}

type At = (usize, usize);

impl Catalog {
    fn open(&self) -> io::Result<PluginFile> {
        match &self.edited {
            Some(bytes) => Ok(PluginFile::Memory(Cursor::new(Arc::clone(bytes)), 0)),
            None => open_plugin(&self.stamp.root, &self.plugin.name),
        }
    }

    fn location(&self, (kind, row): At) -> &RecordLocation {
        &self.index.types[kind].records[row]
    }

    fn labels(&self, kind: usize, cancel: &AtomicBool) -> io::Result<Arc<Vec<RecordLabel>>> {
        let mut labels = lock(&self.labels);
        if let Some(read) = labels.get(&kind) {
            return Ok(Arc::clone(read));
        }
        let item = &self.index.types[kind];
        let mut read = read_labels(
            BufReader::new(self.open()?),
            self.plugin.localized,
            item.signature,
            &item.records,
            cancel,
        )?;
        crate::name_labels(&self.stamp.root, &self.plugin.name, &mut read);
        let read = Arc::new(read);
        labels.insert(kind, Arc::clone(&read));
        Ok(read)
    }

    /// The names of one record, without reading all others of its type.
    fn label(&self, at: At, cancel: &AtomicBool) -> io::Result<RecordLabel> {
        if let Some(read) = lock(&self.labels).get(&at.0) {
            return Ok(read[at.1].clone());
        }
        let item = &self.index.types[at.0];
        let one = &item.records[at.1..=at.1];
        let file = BufReader::new(self.open()?);
        let mut read = read_labels(file, self.plugin.localized, item.signature, one, cancel)?;
        crate::name_labels(&self.stamp.root, &self.plugin.name, &mut read);
        Ok(read.into_iter().next().unwrap_or_default())
    }

    fn details(&self, at: At) -> io::Result<RecordDetails> {
        let mut file = BufReader::new(self.open()?);
        file.seek(SeekFrom::Start(self.location(at).offset))?;
        let header = sesp_format::read_node_header(&mut file)?;
        sesp_format::read_record_details(file, &header)
    }

    fn find(&self, raw: u32) -> Option<At> {
        let found = search_plugin_form_id(&self.index, raw).matches;
        found.first().map(|it| (it.type_index, it.record_index))
    }

    /// How this plugin writes the record that `owner` has as `object_id`.
    fn raw_of(&self, owner: &str, object_id: u32) -> Option<u32> {
        let own = std::iter::once(&self.plugin.name);
        let slot = self
            .plugin
            .masters
            .iter()
            .chain(own)
            .position(|name| name.eq_ignore_ascii_case(owner))?;
        Some(((slot as u32) << 24) | object_id)
    }

    fn found(&self, at: At, label: &RecordLabel) -> FoundRecord {
        let signature = self.index.types[at.0].signature;
        let raw = self.location(at).raw_form_id;
        let owner = match resolve_relative_reference(&self.plugin, raw) {
            RelativeReference::Slot { plugin, .. }
                if !plugin.eq_ignore_ascii_case(&self.plugin.name) =>
            {
                Some(plugin.to_owned())
            }
            _ => None,
        };
        FoundRecord {
            plugin: self.plugin.name.clone(),
            form_id: format!("{raw:08X}"),
            r#type: signature_label(signature),
            type_name: record_name(signature),
            editor_id: label.editor_id.clone(),
            name: shown_name(&label.name),
            overrides: owner,
        }
    }
}

fn shown_name(name: &RecordName) -> Option<String> {
    match name {
        RecordName::None => None,
        RecordName::Text(text) => Some(text.clone()),
        RecordName::Localized(id) => Some(format!("(in the plugin's string files, ID {id:08X})")),
    }
}

/// What a link leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkLabel {
    pub signature: [u8; 4],
    pub editor_id: Option<String>,
    /// The in-game name.
    pub name: Option<String>,
}

/// Longer EditorIDs and names of linked records are cut.
const MAX_LINK_TEXT: usize = 128;

fn cut(text: String) -> String {
    match text.char_indices().nth(MAX_LINK_TEXT) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// Answers questions and keeps the indexes of the plugins it has read.
#[derive(Default)]
pub struct Reader {
    catalogs: Mutex<HashMap<String, Arc<Catalog>>>,
}

impl Reader {
    /// The records that the FormIDs of `plugin` lead to, in it and in its masters, of
    /// any type. Links that lead to no record, or into a plugin that cannot be read,
    /// are left out. Overrides in other plugins are not looked at.
    pub fn link_labels(
        &self,
        root: &Path,
        plugin: &Plugin,
        raws: &[u32],
        cancel: &AtomicBool,
    ) -> io::Result<Vec<(u32, LinkLabel)>> {
        let mut plugins = plugin.masters.clone();
        plugins.push(plugin.name.clone());
        let view = View {
            root: root.to_owned(),
            plugins,
            edits: SessionEdits::default(),
        };
        let mut owners: BTreeMap<&str, Vec<(u32, u32)>> = BTreeMap::new();
        for raw in raws {
            if let RelativeReference::Slot { plugin, object_id } =
                resolve_relative_reference(plugin, *raw)
            {
                owners.entry(plugin).or_default().push((*raw, object_id));
            }
        }
        let mut found = Vec::new();
        for (owner, links) in owners {
            let catalog = match self.catalog(&view, owner, cancel) {
                Ok(catalog) => catalog,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
                Err(_) => continue,
            };
            // How the owner writes each record, and how the linking plugin does.
            let mut wanted: HashMap<u32, u32> = links
                .into_iter()
                .map(|(raw, object)| (catalog.raw_of(owner, object).unwrap_or(object), raw))
                .collect();
            for item in &catalog.index.types {
                if wanted.is_empty() {
                    break;
                }
                if cancel.load(Ordering::Relaxed) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let (locations, raws): (Vec<_>, Vec<_>) = item
                    .records
                    .iter()
                    .filter_map(|record| {
                        let raw = wanted.remove(&record.raw_form_id)?;
                        Some((record.clone(), raw))
                    })
                    .unzip();
                if locations.is_empty() {
                    continue;
                }
                let localized = catalog.plugin.localized;
                let file = BufReader::new(catalog.open()?);
                let mut labels = read_labels(file, localized, item.signature, &locations, cancel)?;
                crate::name_labels(root, &catalog.plugin.name, &mut labels);
                found.extend(raws.into_iter().zip(labels).map(|(raw, label)| {
                    let name = match label.name {
                        RecordName::Text(name) => Some(cut(name)),
                        _ => None,
                    };
                    let link = LinkLabel {
                        signature: item.signature,
                        editor_id: label.editor_id.map(cut),
                        name,
                    };
                    (raw, link)
                }));
            }
        }
        Ok(found)
    }

    /// The loaded plugin with this name, as the list spells it.
    fn loaded<'a>(view: &'a View, name: &str) -> io::Result<&'a str> {
        let mut loaded = view.plugins.iter();
        loaded
            .find(|plugin| plugin.eq_ignore_ascii_case(name.trim()))
            .map(String::as_str)
            .ok_or_else(|| {
                invalid(format!(
                    "{name:?} is not loaded in SESPstudio. Loaded: {}",
                    view.plugins.join(", ")
                ))
            })
    }

    fn catalog(&self, view: &View, name: &str, cancel: &AtomicBool) -> io::Result<Arc<Catalog>> {
        let name = Self::loaded(view, name)?;
        let state = open_plugin(&view.root, name)?.metadata()?;
        let stamp = Stamp {
            root: view.root.clone(),
            language: crate::string_files::string_language(),
            len: state.len(),
            modified: state.modified().ok(),
            in_session: session_state(&view.root, name).is_some(),
            revision: view.edits.of(name).map(|_| view.edits.revision()),
        };
        // Held while indexing, so that questions asked together share the work.
        let mut catalogs = lock(&self.catalogs);
        // Plugins that were unloaded do not have to stay in memory.
        catalogs.retain(|key, _| view.plugins.iter().any(|it| it.to_lowercase() == *key));
        let key = name.to_lowercase();
        if let Some(known) = catalogs.get(&key)
            && known.stamp == stamp
        {
            return Ok(Arc::clone(known));
        }
        let edited = edited_content(&view.root, name, &view.edits, cancel)?.map(Arc::from);
        let file = match &edited {
            Some(bytes) => PluginFile::Memory(Cursor::new(Arc::clone(bytes)), 0),
            None => open_plugin(&view.root, name)?,
        };
        let (index, plugin) = inspect_file(file, name, cancel)?;
        let catalog = Arc::new(Catalog {
            stamp,
            plugin,
            index,
            edited,
            labels: Mutex::default(),
        });
        catalogs.insert(key, Arc::clone(&catalog));
        Ok(catalog)
    }

    /// A plugin's record types with their counts, and its file header.
    pub fn plugin_contents(
        &self,
        view: &View,
        plugin: &str,
        cancel: &AtomicBool,
    ) -> io::Result<Value> {
        let catalog = self.catalog(view, plugin, cancel)?;
        let (header, _) = read_plugin(catalog.plugin.name.clone(), catalog.open()?)?;
        let flag = |bit: u32| header.flags & bit != 0;
        let types = catalog.index.types.iter();
        let types: Vec<_> = types
            .filter(|kind| kind.signature != *b"TES4")
            .map(|kind| {
                json!({
                    "type": signature_label(kind.signature),
                    "type_name": record_name(kind.signature),
                    "records": kind.records.len(),
                })
            })
            .collect();
        Ok(json!({
            "plugin": catalog.plugin.name,
            "masters": catalog.plugin.masters,
            "master_flag": flag(0x1),
            "light_flag": flag(0x200),
            "names_in_string_files": catalog.plugin.localized,
            "own_form_ids_start_with": format!("{:02X}", catalog.plugin.masters.len()),
            "record_types": types,
        }))
    }

    pub fn search(
        &self,
        view: &View,
        query: &RecordQuery,
        cancel: &AtomicBool,
    ) -> io::Result<FoundRecords> {
        let text = query.text.trim().to_lowercase();
        if text.len() > MAX_QUERY {
            return Err(invalid("the search text is too long"));
        }
        let wanted = query.record_type.as_deref().map(parse_type).transpose()?;
        if text.is_empty() && wanted.is_none() {
            return Err(invalid("give a text to search for, a record type, or both"));
        }
        let form_id = parse_raw_form_id(&text).ok().flatten();
        // Up to six digits name an object in any plugin, more include the plugin's slot.
        let digits = text.trim_start_matches("0x").len();
        let by_object = form_id.filter(|_| digits <= 6);
        let names = match &query.plugin {
            Some(plugin) => vec![Self::loaded(view, plugin)?.to_owned()],
            None => view.plugins.clone(),
        };
        let mut notes = Vec::new();
        let (mut skipped, mut localized) = (false, Vec::new());
        let mut found: Vec<(u8, Arc<Catalog>, At)> = Vec::new();
        for name in &names {
            let catalog = match self.catalog(view, name, cancel) {
                Ok(catalog) => catalog,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
                Err(error) => {
                    notes.push(format!("{name} could not be read: {error}"));
                    continue;
                }
            };
            if catalog.plugin.localized {
                match crate::string_files::refused_file(&view.root, name, StringKind::Strings) {
                    Some(file) => notes.push(format!(
                        "{file} has too much text and was not used, so names in {name} were not searched."
                    )),
                    None if crate::string_files::texts(&view.root, name, StringKind::Strings).is_none() => {
                        localized.push(name.clone());
                    }
                    None => {}
                }
            }
            for (kind, item) in catalog.index.types.iter().enumerate() {
                let fits = wanted.map_or(item.signature != *b"TES4", |it| it == item.signature);
                if !fits {
                    continue;
                }
                let read_names = wanted.is_some() || !LARGE_TYPES.contains(&item.signature);
                skipped |= !read_names && !text.is_empty();
                let labels = match read_names && !text.is_empty() {
                    true => Some(catalog.labels(kind, cancel)?),
                    false => None,
                };
                for (row, location) in item.records.iter().enumerate() {
                    let raw = location.raw_form_id;
                    let same_id = match by_object {
                        Some(object) => raw & 0xFF_FFFF == object,
                        None => form_id == Some(raw),
                    };
                    let label = labels.as_ref().map(|labels| &labels[row]);
                    let rank = if text.is_empty() || (same_id && digits > 3) {
                        Some(0)
                    } else {
                        label
                            .and_then(|label| rank(label, &text))
                            .or(same_id.then_some(3))
                    };
                    if let Some(rank) = rank {
                        found.push((rank, Arc::clone(&catalog), (kind, row)));
                    }
                }
            }
        }
        // Keeps the order of plugins and files within a rank.
        found.sort_by_key(|(rank, ..)| *rank);
        if skipped {
            notes.push("Placed objects, landscape, navigation and dialogue were searched by FormID only. Give their record type to search them by EditorID or name.".into());
        }
        if !localized.is_empty() && !text.is_empty() {
            notes.push(format!(
                "In-game names in {} are in string files and were not searched; EditorIDs were.",
                localized.join(", ")
            ));
        }
        let limit = query.limit.clamp(1, MAX_RESULTS);
        let page = found.iter().skip(query.offset).take(limit);
        let records = page
            .map(|(_, catalog, at)| Ok(catalog.found(*at, &catalog.label(*at, cancel)?)))
            .collect::<io::Result<Vec<_>>>()?;
        Ok(FoundRecords {
            total: found.len(),
            offset: query.offset,
            records,
            notes,
        })
    }

    fn record(
        &self,
        view: &View,
        plugin: &str,
        form_id: &str,
        cancel: &AtomicBool,
    ) -> io::Result<(Arc<Catalog>, At)> {
        let catalog = self.catalog(view, plugin, cancel)?;
        let raw = parse_raw_form_id(form_id)
            .map_err(invalid)?
            .ok_or_else(|| invalid("give a FormID"))?;
        // A short ID can leave out the slot of the plugin's own records.
        let own = ((catalog.plugin.masters.len() as u32) << 24) | raw;
        let short = form_id.trim().trim_start_matches("0x").len() <= 6;
        catalog
            .find(raw)
            .or_else(|| short.then(|| catalog.find(own)).flatten())
            .map(|at| (Arc::clone(&catalog), at))
            .ok_or_else(|| {
                invalid(format!(
                    "{} has no record {raw:08X}. FormIDs are given as that plugin writes them; its own start with {:02X}.",
                    catalog.plugin.name,
                    catalog.plugin.masters.len()
                ))
            })
    }

    /// Every field of a record, with unsaved changes, where links lead, and whether
    /// files exist.
    pub fn read_record(
        &self,
        view: &View,
        plugin: &str,
        form_id: &str,
        cancel: &AtomicBool,
    ) -> io::Result<Value> {
        let (catalog, at) = self.record(view, plugin, form_id, cancel)?;
        let signature = catalog.index.types[at.0].signature;
        let details = catalog.details(at)?;
        let label = catalog.label(at, cancel)?;
        let location = catalog.location(at).clone();
        let mut record = serde_json::to_value(catalog.found(at, &label))?;
        let flags = [
            (0x20, "Deleted"),
            (0x1000, "Ignored"),
            (0x4_0000, "Compressed"),
        ];
        let set = flags.iter().filter(|(bit, _)| location.flags & bit != 0);
        record["flags"] = set.map(|(_, name)| *name).collect();
        let saved = self.saved(view, &catalog, location.raw_form_id);
        if is_game_file(&catalog.plugin.name) {
            record["game_file"] = "belongs to the game, so it cannot be changed".into();
        }
        if let Saved::NoFile = saved {
            record["not_in_the_file_yet"] = true.into();
        }
        let context = Context {
            reader: self,
            view,
            catalog: &catalog,
            signature,
            cancel,
        };
        let mut seen: HashMap<[u8; 4], usize> = HashMap::new();
        let mut fields = Vec::new();
        for (row, item) in details.subrecords.iter().enumerate().take(MAX_FIELDS) {
            let turn = seen.entry(item.signature).or_default();
            let bytes = details.subrecord_bytes(row).unwrap_or_default();
            let mut field = context.field(item.signature, bytes)?;
            if let Some(parts) = suggest::parts(&catalog, at, &details, row) {
                field["can_change"] = parts;
            }
            if let Saved::Record(old, plugin) = &saved {
                let old = nth(old, item.signature, *turn);
                // Links are compared by where they lead when the masters changed.
                if old != Some(bytes) {
                    let before = Context {
                        catalog: &Catalog::only_header(&catalog, plugin),
                        ..context
                    };
                    let value = old
                        .map(|old| before.value(item.signature, old))
                        .transpose()?;
                    if value.as_ref() != Some(&field["value"]) {
                        field["changed"] = true.into();
                        field["saved_value"] = value.unwrap_or("(not in the file)".into());
                    }
                }
            }
            *turn += 1;
            fields.push(field);
        }
        record["fields"] = fields.into();
        if details.subrecords.len() > MAX_FIELDS {
            record["fields_left_out"] = (details.subrecords.len() - MAX_FIELDS).into();
        }
        if let Saved::Record(old, _) = &saved {
            let gone = old.subrecords.iter().map(|item| item.signature);
            let mut gone: Vec<_> = gone
                .filter(|signature| !seen.contains_key(signature))
                .map(|it| field_name(signature, it))
                .collect();
            gone.dedup();
            if !gone.is_empty() {
                record["removed_fields"] = gone.into();
            }
        }
        let others = self.same_record(view, &catalog, location.raw_form_id, cancel);
        if !others.is_empty() {
            record["also_in"] = others.into();
        }
        Ok(record)
    }

    /// Other loaded plugins with a version of this record, in list order.
    fn same_record(
        &self,
        view: &View,
        catalog: &Catalog,
        raw: u32,
        cancel: &AtomicBool,
    ) -> Vec<Value> {
        let RelativeReference::Slot {
            plugin: owner,
            object_id,
        } = resolve_relative_reference(&catalog.plugin, raw)
        else {
            return Vec::new();
        };
        let others = view
            .plugins
            .iter()
            .filter(|name| !name.eq_ignore_ascii_case(&catalog.plugin.name));
        others
            .filter_map(|name| {
                let other = self.catalog(view, name, cancel).ok()?;
                let raw = other.raw_of(owner, object_id)?;
                other.find(raw)?;
                Some(json!({ "plugin": name, "form_id": format!("{raw:08X}") }))
            })
            .collect()
    }

    /// The record as it is in the file on disk, to tell what is not saved.
    fn saved(&self, view: &View, catalog: &Catalog, raw: u32) -> Saved {
        let name = &catalog.plugin.name;
        if catalog.edited.is_none() && session_state(&view.root, name).is_none() {
            return Saved::Same;
        }
        if session_state(&view.root, name) == Some(SessionState::New) {
            return Saved::NoFile;
        }
        let read = || -> io::Result<Option<Saved>> {
            let never = AtomicBool::new(false);
            let (index, plugin) = inspect_file(open_plugin_file(&view.root, name)?, name, &never)?;
            let file = Catalog {
                stamp: catalog.stamp.clone(),
                plugin,
                index,
                edited: None,
                labels: Mutex::default(),
            };
            let RelativeReference::Slot { plugin, object_id } =
                resolve_relative_reference(&catalog.plugin, raw)
            else {
                return Ok(None);
            };
            let at = file
                .raw_of(plugin, object_id)
                .and_then(|raw| file.find(raw));
            let Some(at) = at else {
                return Ok(None);
            };
            let mut input = BufReader::new(open_plugin_file(&view.root, name)?);
            input.seek(SeekFrom::Start(file.location(at).offset))?;
            let header = sesp_format::read_node_header(&mut input)?;
            let details = sesp_format::read_record_details(input, &header)?;
            Ok(Some(Saved::Record(Box::new(details), file.plugin)))
        };
        match read() {
            Ok(Some(saved)) => saved,
            Ok(None) => Saved::NoFile,
            Err(_) => Saved::Same,
        }
    }

    /// Records of the loaded plugins that use this one.
    pub fn find_references(
        &self,
        view: &View,
        plugin: &str,
        form_id: &str,
        cancel: &AtomicBool,
    ) -> io::Result<Value> {
        let (catalog, at) = self.record(view, plugin, form_id, cancel)?;
        let request = ReferrerRequest {
            target: catalog.plugin.clone(),
            location: catalog.location(at).clone(),
            plugins: view.plugins.clone(),
        };
        let open = |name: &str| self.catalog(view, name, cancel)?.open();
        let found = find_referrers_in(&open, &request, cancel)?;
        let used_by: Vec<_> = found
            .matches
            .iter()
            .map(|user| {
                let signature = user.record.signature;
                let fields = user.fields.iter();
                json!({
                    "plugin": user.record.plugin,
                    "form_id": format!("{:08X}", user.record.location.raw_form_id),
                    "type": signature_label(signature),
                    "type_name": record_name(signature),
                    "editor_id": user.editor_id,
                    "through": fields.map(|it| field_name(signature, *it)).collect::<Vec<_>>(),
                })
            })
            .collect();
        let mut notes = vec!["Only loaded plugins are searched, and only armor, armor addons, outfits, leveled items, recipes, form lists, containers, NPCs, races and weapons. An empty list does not prove that a record is unused.".to_owned()];
        if found.incomplete {
            notes.push(
                "The search is incomplete: a limit was reached or something could not be read."
                    .into(),
            );
        }
        for (name, error) in &found.failed_plugins {
            notes.push(format!("{name} could not be read: {error}"));
        }
        Ok(json!({
            "record": catalog.found(at, &catalog.label(at, cancel)?),
            "used_by": used_by,
            "notes": notes,
        }))
    }
}

/// A record in the file, when that differs from what is open.
enum Saved {
    Same,
    /// The plugin or the record is not in a file.
    NoFile,
    Record(Box<RecordDetails>, Plugin),
}

impl Catalog {
    /// Enough of a catalog to read links as another master list writes them.
    fn only_header(like: &Catalog, plugin: &Plugin) -> Self {
        Self {
            stamp: like.stamp.clone(),
            plugin: plugin.clone(),
            index: InspectionSummary {
                tree: Default::default(),
                records: 0,
                groups: 0,
                types: Vec::new(),
                cells: Vec::new(),
            },
            edited: None,
            labels: Mutex::default(),
        }
    }
}

fn nth(details: &RecordDetails, signature: [u8; 4], turn: usize) -> Option<&[u8]> {
    let mut same = details.subrecords.iter().enumerate();
    let mut same = same
        .by_ref()
        .filter(|(_, item)| item.signature == signature);
    same.nth(turn)
        .and_then(|(row, _)| details.subrecord_bytes(row))
}

fn parse_type(text: &str) -> io::Result<[u8; 4]> {
    let upper = text.trim().to_ascii_uppercase();
    <[u8; 4]>::try_from(upper.as_bytes())
        .map_err(|_| invalid("a record type has four letters, such as ARMO, ARMA or TXST"))
}

/// Whole texts first, then texts that start with the query, then the rest.
fn rank(label: &RecordLabel, text: &str) -> Option<u8> {
    let one = |value: &str| {
        let value = value.to_lowercase();
        match () {
            () if value == text => Some(0),
            () if value.starts_with(text) => Some(1),
            () if value.contains(text) => Some(2),
            () => None,
        }
    };
    let name = match &label.name {
        RecordName::Text(name) => one(name),
        _ => None,
    };
    let id = label.editor_id.as_deref().and_then(one);
    id.into_iter().chain(name).min()
}

fn text(bytes: &[u8]) -> Value {
    let end = bytes.iter().position(|byte| *byte == 0);
    let text = String::from_utf8_lossy(&bytes[..end.unwrap_or(bytes.len())]);
    match text.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => format!("{}… (cut)", &text[..end]).into(),
        None => text.into(),
    }
}

/// What is needed to say where a field leads.
#[derive(Clone, Copy)]
struct Context<'a> {
    reader: &'a Reader,
    view: &'a View,
    catalog: &'a Catalog,
    signature: [u8; 4],
    cancel: &'a AtomicBool,
}

impl Context<'_> {
    fn field(&self, signature: [u8; 4], bytes: &[u8]) -> io::Result<Value> {
        let mut field = json!({
            "field": signature_label(signature),
            "label": field_name(self.signature, signature),
            "value": self.value(signature, bytes)?,
        });
        if let Some(kind) = asset_kind(self.signature, signature)
            && let Some(path) = field["value"].as_str().filter(|path| !path.is_empty())
        {
            field["file"] = match check_loose_asset(&self.view.root, kind, path) {
                Ok(AssetStatus::FoundLoose) => "found",
                Ok(AssetStatus::NotFoundLoose) => {
                    "not found as a loose file; it can still be in a BSA archive"
                }
                Ok(AssetStatus::NotChecked) | Err(_) => "could not be checked",
            }
            .into();
        }
        Ok(field)
    }

    fn value(&self, signature: [u8; 4], bytes: &[u8]) -> io::Result<Value> {
        let record = self.signature;
        if signature == *b"CTDA"
            && let Some(condition) = crate::condition(bytes)
        {
            return self.condition(&condition);
        }
        match &signature {
            b"EDID" => return Ok(text(bytes)),
            b"FULL" | b"DESC" if self.catalog.plugin.localized => {
                let (root, plugin) = (&self.view.root, &self.catalog.plugin.name);
                if let Some(found) = crate::localized_text(root, plugin, record, signature, bytes) {
                    return Ok(text(found.as_bytes()));
                }
                let id = bytes.try_into().map(u32::from_le_bytes).unwrap_or_default();
                return Ok(json!({ "string_file_id": format!("{id:08X}") }));
            }
            b"FULL" | b"DESC" => return Ok(text(bytes)),
            b"KSIZ" if bytes.len() == 4 => {
                return Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]).into());
            }
            b"KWDA" => {
                if let Ok(keywords) = list_entries(bytes) {
                    return self.links(&keywords);
                }
            }
            _ => {}
        }
        if crate::is_alternate_texture_layout(record, signature)
            && let Ok(entries) = crate::alternate_textures(bytes)
        {
            let entries = entries.iter().take(MAX_ENTRIES).map(|entry| {
                Ok(json!({
                    "3d_name": String::from_utf8_lossy(entry.name),
                    "texture_set": self.link(entry.texture)?,
                    "3d_index": entry.index,
                }))
            });
            return entries.collect::<io::Result<Vec<_>>>().map(Value::from);
        }
        if let Ok(Some(decoded)) = decode_schema_fields(record, signature, bytes) {
            let mut fields = serde_json::Map::new();
            for field in &decoded.fields {
                fields.insert(field.name.to_owned(), self.schema_value(&field.value)?);
            }
            if decoded.partial {
                fields.insert("partly_decoded".into(), true.into());
            } else if fields.len() == 1 {
                return Ok(fields.into_iter().next().map(|it| it.1).unwrap_or_default());
            }
            return Ok(fields.into());
        }
        let links = used_references(record, signature, bytes);
        if !links.is_empty() {
            return Ok(json!({ "links": self.links(&links)?, "partly_decoded": true }));
        }
        let start = bytes.iter().take(32).map(|byte| format!("{byte:02X}"));
        Ok(json!({
            "not_decoded_bytes": bytes.len(),
            "starts_with": start.collect::<Vec<_>>().join(" "),
        }))
    }

    fn schema_value(&self, value: &SchemaValue) -> io::Result<Value> {
        // Through text, so that 0.1 does not become 0.10000000149011612.
        let decimal = |text: String| match text.parse::<f64>() {
            Ok(number) if number.is_finite() => number.into(),
            _ => Value::from(text),
        };
        Ok(match value {
            SchemaValue::Signed(value) => (*value).into(),
            SchemaValue::Unsigned(value) => (*value).into(),
            SchemaValue::Float(value) => decimal(value.to_string()),
            SchemaValue::Scaled(value) => decimal(value.to_string()),
            SchemaValue::Hex(value) => format!("{value:08X}").into(),
            SchemaValue::FormId(raw) => self.link(*raw)?,
            SchemaValue::Text(value) => text(value.as_bytes()),
            SchemaValue::Flags { names, unknown, .. } => {
                let mut names: Vec<_> = names.iter().map(|name| (*name).to_owned()).collect();
                if *unknown != 0 {
                    names.push(format!("unknown bits 0x{unknown:X}"));
                }
                names.into()
            }
            SchemaValue::Enum { raw, name } => match name {
                Some(name) => (*name).into(),
                None => format!("unknown value {raw}").into(),
            },
        })
    }

    fn condition(&self, condition: &crate::Condition) -> io::Result<Value> {
        let value = |value: ConditionValue| {
            Ok::<_, io::Error>(match value {
                ConditionValue::None => Value::Null,
                ConditionValue::Link(raw) => self.link(raw)?,
                ConditionValue::Float(number) => self.schema_value(&SchemaValue::Float(number))?,
                ConditionValue::Number(number) => number.into(),
                ConditionValue::Name(name) => name.into(),
                ConditionValue::Bytes(bytes) => format!("{:08X}", u32::from_le_bytes(bytes)).into(),
            })
        };
        let parameters = condition.parameters.into_iter().map(value);
        let mut out = json!({
            "function": condition.name,
            "function_number": condition.function,
            "operator": condition.operator,
            "comparison": value(condition.comparison)?,
            "parameters": parameters.collect::<io::Result<Vec<_>>>()?,
            "run_on": condition.run_on_name(),
            "joined_to_next_by": if condition.or { "OR" } else { "AND" },
        });
        if let Some(raw) = condition.reference {
            out["reference"] = self.link(raw)?;
        }
        if condition.swap_subject_and_target {
            out["swap_subject_and_target"] = true.into();
        }
        Ok(out)
    }

    fn links(&self, raw: &[u32]) -> io::Result<Value> {
        let shown = raw.iter().take(MAX_ENTRIES).map(|raw| self.link(*raw));
        let mut links = shown.collect::<io::Result<Vec<_>>>()?;
        if raw.len() > MAX_ENTRIES {
            links.push(format!("… and {} more", raw.len() - MAX_ENTRIES).into());
        }
        Ok(links.into())
    }

    /// The record a FormID leads to, so that it can be asked for next.
    fn link(&self, raw: u32) -> io::Result<Value> {
        let (owner, object_id) = match resolve_relative_reference(&self.catalog.plugin, raw) {
            RelativeReference::Null => return Ok(Value::Null),
            RelativeReference::Slot { plugin, object_id } => (plugin, object_id),
            _ => {
                return Ok(json!({
                    "form_id": format!("{raw:08X}"),
                    "problem": "names a master that the plugin does not have",
                }));
            }
        };
        let target = match self.reader.catalog(self.view, owner, self.cancel) {
            Ok(target) => target,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            Err(_) => {
                return Ok(json!({
                    "plugin": owner,
                    "object_id": format!("{object_id:06X}"),
                    "problem": "the plugin cannot be read",
                }));
            }
        };
        let raw = target.raw_of(owner, object_id).unwrap_or(object_id);
        let Some(at) = target.find(raw) else {
            // Skyrim itself creates these, such as the player.
            let built_in = object_id < 0x800 && target.plugin.masters.is_empty();
            let problem = match built_in {
                true => "built into the game, not a record",
                false => "no such record",
            };
            return Ok(json!({
                "plugin": target.plugin.name,
                "form_id": format!("{raw:08X}"),
                "problem": problem,
            }));
        };
        let label = target.label(at, self.cancel)?;
        let mut link = json!({
            "plugin": target.plugin.name,
            "form_id": format!("{raw:08X}"),
            "type": signature_label(target.index.types[at.0].signature),
            "editor_id": label.editor_id,
        });
        if let Some(name) = shown_name(&label.name) {
            link["name"] = name.into();
        }
        Ok(link)
    }
}

#[cfg(test)]
mod tests;
