//! The app's own settings: the Data directory, the language, developer mode and shortcuts.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const MAX_SETTINGS_BYTES: u64 = 32 * 1024;
const DIRECTORY: &str = "SESPstudio";
const FILENAME: &str = "settings.json";

/// Settings that were never chosen are left out of the file.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    data_directory: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    developer_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    /// Only the shortcuts that differ from the app's own; an empty one is turned off.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    shortcuts: BTreeMap<String, String>,
}

fn directory(base: &Path) -> io::Result<PathBuf> {
    if !base.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "settings base must be an absolute path",
        ));
    }
    Ok(base.join(DIRECTORY))
}

fn check_directory(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "settings directory is not a regular directory",
        ));
    }
    Ok(())
}

/// Reads only this application's bounded settings file. Missing settings are normal.
fn load(base: &Path) -> io::Result<Option<Settings>> {
    let directory = directory(base)?;
    match check_directory(&directory) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let path = directory.join(FILENAME);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if !metadata.file_type().is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "settings file is not a regular file",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "settings file is not a regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_SETTINGS_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SETTINGS_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "settings file is too large",
        ));
    }
    let settings: Settings = serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if settings.version != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported settings version",
        ));
    }
    let data = settings.data_directory.as_deref().map(Path::new);
    if data.is_some_and(|data| !data.is_absolute()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "saved Data directory must be absolute",
        ));
    }
    Ok(Some(settings))
}

pub fn load_data_directory(base: &Path) -> io::Result<Option<PathBuf>> {
    let data = load(base)?.and_then(|settings| settings.data_directory);
    Ok(data.map(PathBuf::from))
}

pub fn load_developer_mode(base: &Path) -> io::Result<bool> {
    Ok(load(base)?.is_some_and(|settings| settings.developer_mode))
}

pub fn save_developer_mode(base: &Path, on: bool) -> io::Result<()> {
    change(base, |settings| settings.developer_mode = on)
}

/// The chosen language, or `None` to follow Windows.
pub fn load_language(base: &Path) -> io::Result<Option<String>> {
    Ok(load(base)?.and_then(|settings| settings.language))
}

pub fn save_language(base: &Path, language: Option<&str>) -> io::Result<()> {
    change(base, |settings| {
        settings.language = language.map(str::to_owned);
    })
}

/// Shortcuts that were changed, by command.
pub fn load_shortcuts(base: &Path) -> io::Result<BTreeMap<String, String>> {
    Ok(load(base)?.map_or_else(BTreeMap::new, |settings| settings.shortcuts))
}

pub fn save_shortcuts(base: &Path, shortcuts: &BTreeMap<String, String>) -> io::Result<()> {
    change(base, |settings| settings.shortcuts.clone_from(shortcuts))
}

pub fn save_data_directory(base: &Path, data: &Path) -> io::Result<()> {
    if !data.is_absolute() || !data.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Data directory must be an existing absolute directory",
        ));
    }
    let data = data.to_str().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Data directory is not valid Unicode",
        )
    })?;
    change(base, |settings| {
        settings.data_directory = Some(data.to_owned());
    })
}

/// Atomically replaces this application's supported settings after user choice.
/// Unsupported or malformed existing settings are never overwritten.
fn change(base: &Path, change: impl FnOnce(&mut Settings)) -> io::Result<()> {
    let dir = directory(base)?;
    match fs::create_dir(&dir) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    check_directory(&dir)?;
    let mut settings = load(base)?.unwrap_or(Settings {
        version: 1,
        data_directory: None,
        developer_mode: false,
        language: None,
        shortcuts: BTreeMap::new(),
    });
    change(&mut settings);
    let bytes = serde_json::to_vec(&settings).map_err(io::Error::other)?;
    if bytes.len() as u64 > MAX_SETTINGS_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Data directory setting is too large",
        ));
    }
    let mut staged = tempfile::Builder::new()
        .prefix(".settings-")
        .tempfile_in(&dir)?;
    staged.write_all(&bytes)?;
    staged.as_file().sync_all()?;
    staged
        .persist(dir.join(FILENAME))
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_shortcuts_are_kept_beside_other_settings() {
        let base = tempfile::tempdir().unwrap();
        assert!(load_shortcuts(base.path()).unwrap().is_empty());
        save_developer_mode(base.path(), true).unwrap();
        let changed = BTreeMap::from([("undo".to_owned(), "ctrl-u".to_owned())]);
        save_shortcuts(base.path(), &changed).unwrap();
        assert_eq!(load_shortcuts(base.path()).unwrap(), changed);
        assert!(load_developer_mode(base.path()).unwrap());
        save_shortcuts(base.path(), &BTreeMap::new()).unwrap();
        assert!(load_shortcuts(base.path()).unwrap().is_empty());
    }

    #[test]
    fn saves_reloads_and_replaces_only_app_owned_preference() {
        let base = tempfile::tempdir().unwrap();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        assert_eq!(load_data_directory(base.path()).unwrap(), None);
        save_data_directory(base.path(), first.path()).unwrap();
        assert_eq!(
            load_data_directory(base.path()).unwrap(),
            Some(first.path().into())
        );
        save_data_directory(base.path(), second.path()).unwrap();
        assert_eq!(
            load_data_directory(base.path()).unwrap(),
            Some(second.path().into())
        );
        assert!(save_data_directory(base.path(), &base.path().join("missing")).is_err());
        assert_eq!(
            load_data_directory(base.path()).unwrap(),
            Some(second.path().into())
        );
    }

    #[test]
    fn a_language_is_kept_until_following_windows_is_chosen_again() {
        let base = tempfile::tempdir().unwrap();
        assert_eq!(load_language(base.path()).unwrap(), None);
        save_developer_mode(base.path(), true).unwrap();
        save_language(base.path(), Some("ko")).unwrap();
        assert_eq!(load_language(base.path()).unwrap().as_deref(), Some("ko"));
        assert!(load_developer_mode(base.path()).unwrap());
        save_language(base.path(), None).unwrap();
        assert_eq!(load_language(base.path()).unwrap(), None);
        assert!(load_developer_mode(base.path()).unwrap());
    }

    #[test]
    fn one_setting_does_not_change_the_others() {
        let base = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        assert!(!load_developer_mode(base.path()).unwrap());
        save_developer_mode(base.path(), true).unwrap();
        assert!(load_developer_mode(base.path()).unwrap());
        assert_eq!(load_data_directory(base.path()).unwrap(), None);
        save_data_directory(base.path(), data.path()).unwrap();
        assert!(load_developer_mode(base.path()).unwrap());
        save_developer_mode(base.path(), false).unwrap();
        let found = load_data_directory(base.path()).unwrap();
        assert_eq!(found, Some(data.path().into()));
        // As before developer mode existed.
        let file = base.path().join(DIRECTORY).join(FILENAME);
        let text = fs::read_to_string(file).unwrap();
        assert!(!text.contains("developer"), "{text}");
    }

    #[test]
    fn malformed_unknown_and_oversized_settings_are_never_overwritten() {
        let base = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        fs::create_dir(base.path().join(DIRECTORY)).unwrap();
        let file = base.path().join(DIRECTORY).join(FILENAME);
        for contents in [
            b"not json".to_vec(),
            b"[]".to_vec(),
            br#"{"data_directory":"/no/version"}"#.to_vec(),
            br#"{"version":1,"developer_mode":"yes"}"#.to_vec(),
            br#"{"version":1,"data_directory":"relative"}"#.to_vec(),
            br#"{"version":2,"data_directory":"ignored"}"#.to_vec(),
            br#"{"version":1,"data_directory":"ignored","extra":1}"#.to_vec(),
            br#"{"version":1,"version":1,"data_directory":"ignored"}"#.to_vec(),
            vec![b'x'; MAX_SETTINGS_BYTES as usize + 1],
        ] {
            fs::write(&file, &contents).unwrap();
            assert_eq!(
                load_data_directory(base.path()).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
            assert!(save_data_directory(base.path(), data.path()).is_err());
            assert!(load_developer_mode(base.path()).is_err());
            assert!(save_developer_mode(base.path(), true).is_err());
            assert_eq!(fs::read(&file).unwrap(), contents);
        }
    }

    #[test]
    fn rejects_relative_paths_and_non_directory_settings_location() {
        let base = tempfile::tempdir().unwrap();
        assert_eq!(
            load_data_directory(Path::new("relative"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            save_data_directory(base.path(), Path::new("relative"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            save_data_directory(Path::new("relative"), base.path())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        fs::write(base.path().join(DIRECTORY), b"not a folder").unwrap();
        assert!(load_data_directory(base.path()).is_err());
        assert!(save_data_directory(base.path(), base.path()).is_err());
    }

    #[test]
    fn refuses_directory_in_place_of_settings_file() {
        let base = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let directory = base.path().join(DIRECTORY);
        fs::create_dir(&directory).unwrap();
        fs::create_dir(directory.join(FILENAME)).unwrap();
        assert_eq!(
            load_data_directory(base.path()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(save_data_directory(base.path(), data.path()).is_err());
        assert!(directory.join(FILENAME).is_dir());
    }

    #[test]
    fn missing_settings_file_in_existing_app_directory_is_not_an_error() {
        let base = tempfile::tempdir().unwrap();
        fs::create_dir(base.path().join(DIRECTORY)).unwrap();
        assert_eq!(load_data_directory(base.path()).unwrap(), None);
    }
}
