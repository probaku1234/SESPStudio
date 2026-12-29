//! Replace a plugin in Data with a prepared copy, keeping a verified backup.
use super::{ExportPlan, bad, check, source_is_unchanged};
use crate::{Plugin, open_plugin_file, read_plugin};
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_SAME_MOMENT: u32 = 100;

#[derive(Debug)]
pub struct Saved {
    /// The untouched bytes the plugin had before this save.
    pub backup: PathBuf,
    /// The header now on disk, since masters may have changed.
    pub plugin: Plugin,
}

fn backup_directory(root: &Path, base: &Path) -> io::Result<PathBuf> {
    if !base.is_absolute() {
        return Err(bad("backup location must be an absolute path"));
    }
    let directory = base.join("SESPstudio").join("backups");
    fs::create_dir_all(&directory)?;
    if !fs::symlink_metadata(&directory)?.file_type().is_dir() {
        return Err(bad("backup location is not a regular directory"));
    }
    let directory = fs::canonicalize(directory)?;
    if super::path_is_inside(&directory, &fs::canonicalize(root)?) {
        return Err(bad("backups must be kept outside the game Data directory"));
    }
    Ok(directory)
}

/// Write, flush and reread, so later steps can rely on what is on disk.
pub(super) fn write_verified(
    file: &mut fs::File,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> io::Result<()> {
    for chunk in bytes.chunks(64 * 1024) {
        check(cancel)?;
        file.write_all(chunk)?;
    }
    file.sync_all()?;
    file.seek(SeekFrom::Start(0))?;
    let mut reread = Vec::with_capacity(bytes.len());
    file.take(bytes.len() as u64 + 1).read_to_end(&mut reread)?;
    if reread != bytes {
        return Err(bad("written file failed verification"));
    }
    Ok(())
}

/// Never replaces an earlier backup.
fn write_backup(
    directory: &Path,
    name: &str,
    bytes: &[u8],
    millis: u128,
    cancel: &AtomicBool,
) -> io::Result<PathBuf> {
    for attempt in 0..MAX_SAME_MOMENT {
        let path = directory.join(format!("{name}.{millis}-{attempt}.bak"));
        let mut file = match fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        if let Err(error) = write_verified(&mut file, bytes, cancel) {
            drop(file);
            // A partial backup must not look like a usable one.
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
    Err(bad("too many backups with the same time"))
}

fn check_references(root: &Path, plan: &ExportPlan, cancel: &AtomicBool) -> io::Result<()> {
    for (source, subrecord, raw) in &plan.reference_checks {
        crate::draft::validate_reference_target(root, source, *subrecord, *raw, cancel)?;
    }
    Ok(())
}

/// After explicit user approval, back up the plugin and replace it in one step.
/// Nothing in Data changes unless the backup and the staged file both verify.
pub fn save_over_original(
    root: &Path,
    plan: &ExportPlan,
    current_revision: u64,
    backup_base: &Path,
    cancel: &AtomicBool,
) -> io::Result<Saved> {
    if current_revision != plan.revision {
        return Err(bad("drafts changed after preview; prepare again"));
    }
    if plan.new_plugin {
        return Err(bad("a new plugin has no original to replace"));
    }
    if crate::session_state(root, &plan.name).is_some() {
        return Err(bad("save this plugin from the session instead"));
    }
    crate::session::check_masters_are_saved(root, &plan.name, &plan.output)?;
    let recheck = || {
        source_is_unchanged(root, plan, cancel)?;
        check_references(root, plan, cancel)
    };
    // For every plan with an original, `source` holds the bytes of the replaced file.
    replace_file(
        root,
        &plan.name,
        (&plan.source, &plan.output),
        backup_base,
        &recheck,
        cancel,
    )
}

/// Back up a plugin file and replace it. `recheck` runs before the backup and again
/// right before the replacement.
pub(super) fn replace_file(
    root: &Path,
    name: &str,
    (old, new): (&[u8], &[u8]),
    backup_base: &Path,
    recheck: &dyn Fn() -> io::Result<()>,
    cancel: &AtomicBool,
) -> io::Result<Saved> {
    crate::game_files::check_can_change(name)?;
    // Rejects separators, links and anything that is not a regular file.
    open_plugin_file(root, name)?;
    let permissions = fs::symlink_metadata(root.join(name))?.permissions();
    if permissions.readonly() {
        return Err(bad("plugin is read-only"));
    }
    recheck()?;
    let directory = backup_directory(root, backup_base)?;
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| bad("system clock is before 1970"))?
        .as_millis();
    let backup = write_backup(&directory, name, old, millis, cancel)?;

    let mut staged = tempfile::Builder::new()
        .prefix(".sesp-save-")
        .suffix(".tmp")
        .tempfile_in(root)?;
    write_verified(staged.as_file_mut(), new, cancel)?;
    staged.as_file().set_permissions(permissions)?;
    recheck()?;
    check(cancel)?;
    staged
        .persist(root.join(name))
        .map_err(|error| error.error)?;

    // The replacement happened: from here, errors must point at the backup.
    let verify = || -> io::Result<Plugin> {
        let mut written = Vec::with_capacity(new.len());
        open_plugin_file(root, name)?.read_to_end(&mut written)?;
        if written != new {
            return Err(bad("saved file differs from the prepared copy"));
        }
        Ok(read_plugin(name.to_owned(), written.as_slice())?.1)
    };
    let plugin = verify().map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("{error}; the previous file is at {}", backup.display()),
        )
    })?;
    Ok(Saved { backup, plugin })
}

#[cfg(test)]
mod tests;
