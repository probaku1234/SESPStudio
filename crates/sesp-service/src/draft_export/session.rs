//! Put prepared plugins into the session, and write them to disk when the user asks.
use super::{
    ExportPlan, SessionEdits, bad, check, check_unchanged, prepare_export,
    save::{replace_file, save_over_original, write_verified},
    source_is_unchanged,
};
use crate::{
    Plugin,
    draft::{DraftWorkspace, OwnEdits},
    logs, open_plugin_file, read_plugin,
    session::{self, Content, SessionPlugin, check_masters_are_saved, mark},
};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

/// Everything about a plan that has to be read from disk again before
/// `DraftWorkspace::apply_plan`. Can take long, so it does not need the workspace.
pub fn check_for_session(root: &Path, plan: &ExportPlan, cancel: &AtomicBool) -> io::Result<()> {
    crate::game_files::check_can_change(&plan.name)?;
    source_is_unchanged(root, plan, cancel)?;
    for (source, subrecord, raw) in &plan.reference_checks {
        crate::draft::validate_reference_target(root, source, *subrecord, *raw, cancel)?;
    }
    if plan.new_plugin {
        refuse_existing_file(root, &plan.name)?;
    }
    check(cancel)
}

impl DraftWorkspace {
    /// Make a prepared plugin the current one, as a single undoable step. Nothing is
    /// written to disk. Call `check_for_session` right before this.
    pub fn apply_plan(
        &mut self,
        root: &Path,
        plan: &ExportPlan,
        note: String,
    ) -> io::Result<SessionPlugin> {
        if self.revision() != plan.revision {
            return Err(bad("drafts changed after preview; prepare again"));
        }
        let before = session::content(root, &plan.name);
        let base = match &before {
            Some(_) if plan.new_plugin => {
                return Err(bad("a plugin with that name is already in the list"));
            }
            None if plan.new_plugin => None,
            Some(content) => {
                if content.bytes[..] != plan.source[..] {
                    return Err(bad("the plugin changed after preview; prepare again"));
                }
                content.base.clone()
            }
            None => Some(Arc::from(plan.source.as_slice())),
        };
        let (_, plugin) = read_plugin(plan.name.clone(), plan.output.as_slice())?;
        let mut marks: BTreeSet<_> = before
            .as_ref()
            .map(|content| content.marks().clone())
            .unwrap_or_default();
        let edits = self.all_edits().into_iter();
        marks.extend(
            edits
                .map(|edit| edit.source())
                .filter(|source| source.plugin.name.eq_ignore_ascii_case(&plan.name))
                .filter_map(|source| mark(&source.plugin, source.location.raw_form_id)),
        );
        marks.extend(
            plan.new_records
                .iter()
                .filter_map(|raw| mark(&plugin, *raw)),
        );
        let mut included = plan.included_edits.iter();
        let includes_edits = included.any(|name| name.eq_ignore_ascii_case(&plan.name));
        let after = Content::new(&plan.name, &plan.output, base, marks);
        let described = session::describe(&after)?;
        let edits = if includes_edits {
            OwnEdits::Included
        } else {
            OwnEdits::None
        };
        self.change_plugin(root, before, after, edits, note)?;
        Ok(described)
    }
}

fn refuse_existing_file(root: &Path, name: &str) -> io::Result<()> {
    match fs::symlink_metadata(root.join(name)) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("a file named {name} is already in the Data folder"),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[derive(Debug)]
pub struct SavedPlugin {
    pub path: PathBuf,
    /// The previous file, when there was one.
    pub backup: Option<PathBuf>,
    pub plugin: Plugin,
}

/// Save several plugins, a new plugin before the ones that need it as a master. One that
/// fails does not stop the others; its session content and edits stay.
pub fn save_plugins(
    root: &Path,
    names: &[String],
    edits: &SessionEdits,
    backup_base: Option<&Path>,
    cancel: &AtomicBool,
) -> Vec<(String, io::Result<SavedPlugin>)> {
    let mut waiting: Vec<_> = names
        .iter()
        .map(|name| {
            let content = session::content(root, name);
            let plugin = content.and_then(|content| session::describe(&content).ok());
            let masters = plugin.map_or_else(Vec::new, |it| it.plugin.masters);
            (name, masters)
        })
        .collect();
    let mut results = Vec::new();
    while !waiting.is_empty() {
        let ready = waiting.iter().position(|(_, masters)| {
            !masters
                .iter()
                .any(|master| waiting.iter().any(|it| it.0.eq_ignore_ascii_case(master)))
        });
        // Plugins that need each other are tried anyway, and say so.
        let (name, _) = waiting.remove(ready.unwrap_or(0));
        let result = {
            let _timer = logs::timer("save plugin", name);
            save_session_plugin(root, name, edits, backup_base, cancel)
        };
        match &result {
            Ok(saved) => {
                let backup = saved.backup.as_ref();
                let backup = backup.map_or("no earlier file".into(), |path| {
                    format!("backup {}", path.display())
                });
                logs::info(&format!("Saved {}, {backup}", saved.path.display()));
            }
            Err(error) => logs::warning(&format!("Not saved: {name}: {error}")),
        }
        results.push((name.clone(), result));
    }
    results
}

/// After explicit user approval, write a plugin of the session with its edits into the
/// Data directory. A new plugin never replaces a file; any other file is backed up
/// first. The session keeps everything when this fails.
pub fn save_session_plugin(
    root: &Path,
    name: &str,
    edits: &SessionEdits,
    backup_base: Option<&Path>,
    cancel: &AtomicBool,
) -> io::Result<SavedPlugin> {
    crate::game_files::check_can_change(name)?;
    let no_backup = || bad("LOCALAPPDATA is unavailable, so no backup can be kept");
    let Some(content) = session::content(root, name) else {
        // Only edited: its content is still the file.
        let request = edits.of(name);
        let request = request.ok_or_else(|| bad("this plugin has nothing to save"))?;
        let plan = prepare_export(root, request, cancel)?;
        let backup_base = backup_base.ok_or_else(no_backup)?;
        let saved = save_over_original(root, &plan, plan.revision, backup_base, cancel)?;
        return Ok(SavedPlugin {
            path: root.join(&plan.name),
            backup: Some(saved.backup),
            plugin: saved.plugin,
        });
    };
    let name = &content.name;
    let merged = match edits.of(name) {
        Some(request) => Some(prepare_export(root, request, cancel)?),
        None => None,
    };
    let bytes = match &merged {
        Some(plan) if plan.source[..] != content.bytes[..] => {
            return Err(bad("the plugin changed while saving; try again"));
        }
        Some(plan) => &plan.output[..],
        None => &content.bytes[..],
    };
    check_masters_are_saved(root, name, bytes)?;
    let forget = || session::swap(root, name, Some(content.version), None);
    let path = root.join(name);
    if let Some(base) = &content.base {
        let backup_base = backup_base.ok_or_else(no_backup)?;
        let recheck = || {
            check_unchanged(open_plugin_file(root, name)?, base, cancel).map_err(|error| {
                if error.kind() == io::ErrorKind::Interrupted {
                    return error;
                }
                bad("another program changed the file since it was read")
            })
        };
        let saved = replace_file(root, name, (base, bytes), backup_base, &recheck, cancel)?;
        forget()?;
        return Ok(SavedPlugin {
            path,
            backup: Some(saved.backup),
            plugin: saved.plugin,
        });
    }
    refuse_existing_file(root, name)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".sesp-save-")
        .suffix(".tmp")
        .tempfile_in(root)?;
    write_verified(staged.as_file_mut(), bytes, cancel)?;
    check(cancel)?;
    staged
        .persist_noclobber(&path)
        .map_err(|error| error.error)?;
    let mut written = Vec::with_capacity(bytes.len());
    open_plugin_file(root, name)?.read_to_end(&mut written)?;
    if written != bytes {
        return Err(bad("the saved file differs from the prepared plugin"));
    }
    let (_, plugin) = read_plugin(name.clone(), written.as_slice())?;
    forget()?;
    Ok(SavedPlugin {
        path,
        backup: None,
        plugin,
    })
}
