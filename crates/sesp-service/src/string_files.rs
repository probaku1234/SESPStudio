//! Where the texts of a localized plugin are: loose files, its archive, or for the
//! plugins of the game the game's archives.
use std::{
    collections::HashMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

/// String files and archive entries larger than this are not read.
const MAX_BYTES: usize = 64 * 1024 * 1024;

/// The plugins whose texts the game's own archives have.
const GAME: [&str; 5] = ["skyrim", "update", "dawnguard", "hearthfires", "dragonborn"];

/// In the order the game prefers them: the later loaded archive wins.
const GAME_ARCHIVES: [&str; 2] = ["Skyrim - Patch.bsa", "Skyrim - Interface.bsa"];

/// Which of the three kinds of string file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum StringKind {
    /// Names and other short texts.
    Strings,
    /// Descriptions and book texts.
    Descriptions,
}

pub(crate) type Texts = Arc<HashMap<u32, String>>;

/// The texts found for a plugin. A file with too much text is not used: `texts` is empty,
/// and `refused` names the file. No other file takes its place.
#[derive(Clone)]
struct Loaded {
    texts: Texts,
    refused: Option<String>,
}

type Stamp = (PathBuf, u64, Option<SystemTime>);
type Key = (PathBuf, String, String, StringKind);
type Cache = HashMap<Key, Option<(Stamp, Loaded)>>;

/// Tables that were read. A table that was not found is not looked for again until
/// the program is restarted.
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn stamp(path: &Path) -> Option<Stamp> {
    let info = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
    Some((path.to_owned(), info.len(), info.modified().ok()))
}

/// The language of the texts, as the game writes it in file names.
static LANGUAGE: Mutex<String> = Mutex::new(String::new());

/// Read the texts of localized plugins in `language`, such as `korean`, where there
/// are files for it, and in English elsewhere. Other than letters are refused.
pub fn set_string_language(language: &str) {
    if language.chars().all(|c| c.is_ascii_alphabetic()) {
        *LANGUAGE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = language.to_lowercase();
    }
}

pub(crate) fn string_language() -> String {
    let chosen = LANGUAGE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match chosen.is_empty() {
        true => "english".into(),
        false => chosen.clone(),
    }
}

/// The texts of `plugin` in the chosen language, or else in English.
pub(crate) fn texts(root: &Path, plugin: &str, kind: StringKind) -> Option<Texts> {
    load(root, plugin, kind).map(|loaded| loaded.texts)
}

/// The file that has too much text to be used, when that is why `plugin` has no names.
pub(crate) fn refused_file(root: &Path, plugin: &str, kind: StringKind) -> Option<String> {
    load(root, plugin, kind)?.refused
}

fn load(root: &Path, plugin: &str, kind: StringKind) -> Option<Loaded> {
    let language = string_language();
    // Only a plain file name may choose which files are opened.
    if plugin.contains(['/', '\\', ':']) || language.is_empty() {
        return None;
    }
    let stem = plugin.rsplit_once('.')?.0;
    let key = (root.to_owned(), stem.to_lowercase(), language.clone(), kind);
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let cache = cache.get_or_insert_default();
    match cache.get(&key) {
        Some(None) => return None,
        Some(Some((read, loaded))) if stamp(&read.0).as_ref() == Some(read) => {
            return Some(loaded.clone());
        }
        _ => {}
    }
    let mut languages = vec![language.as_str()];
    if language != "english" {
        languages.push("english");
    }
    let found = languages
        .into_iter()
        .find_map(|language| find(root, stem, language, kind));
    cache.insert(key, found.clone());
    found.map(|(_, loaded)| loaded)
}

fn find(root: &Path, stem: &str, language: &str, kind: StringKind) -> Option<(Stamp, Loaded)> {
    let (extension, prefixed) = match kind {
        StringKind::Strings => ("strings", false),
        StringKind::Descriptions => ("dlstrings", true),
    };
    let file = format!("{stem}_{language}.{extension}");
    // A damaged file counts as missing; one with too much text ends the search.
    let table = |bytes: Vec<u8>| match sesp_format::parse_string_table(&bytes, prefixed) {
        Ok(texts) => Some(Loaded {
            texts: Arc::new(texts),
            refused: None,
        }),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Some(Loaded {
            texts: Arc::default(),
            refused: Some(file.clone()),
        }),
        Err(_) => None,
    };
    // Windows does not mind the case of names; other systems get the usual two.
    for folder in ["Strings", "strings"] {
        let path = root.join(folder).join(&file);
        if let Some(stamp) = stamp(&path)
            && let Ok(bytes) = read_limited(&path)
            && let Some(texts) = table(bytes)
        {
            return Some((stamp, texts));
        }
    }
    let mut archives = vec![format!("{stem}.bsa")];
    if GAME.iter().any(|game| game.eq_ignore_ascii_case(stem)) {
        archives.extend(GAME_ARCHIVES.map(String::from));
    }
    archives.into_iter().find_map(|archive| {
        let path = root.join(archive);
        let stamp = stamp(&path)?;
        let input = io::BufReader::new(fs::File::open(&path).ok()?);
        let bytes = sesp_format::read_bsa_file(input, "strings", &file, MAX_BYTES).ok()??;
        Some((stamp, table(bytes)?))
    })
}

fn read_limited(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let limit = MAX_BYTES as u64;
    fs::File::open(path)?.take(limit).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The kind of string file, and the ID, that a `FULL` or `DESC` stands for.
fn locate(record: [u8; 4], subrecord: [u8; 4], bytes: &[u8]) -> Option<(StringKind, u32)> {
    let id = u32::from_le_bytes(bytes.try_into().ok()?);
    let kind = match &subrecord {
        b"FULL" => StringKind::Strings,
        // Loading screens keep their description with the short texts.
        b"DESC" if record == *b"LSCR" => StringKind::Strings,
        b"DESC" => StringKind::Descriptions,
        _ => return None,
    };
    (id != 0).then_some((kind, id))
}

/// The text that the `FULL` or `DESC` of a localized plugin stands for.
pub fn localized_text(
    root: &Path,
    plugin: &str,
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
) -> Option<String> {
    let (kind, id) = locate(record, subrecord, bytes)?;
    texts(root, plugin, kind)?.get(&id).cloned()
}

/// The string file that was not used because it has too much text, when it is the one
/// the `FULL` or `DESC` would have been read from.
pub fn refused_string_file(
    root: &Path,
    plugin: &str,
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
) -> Option<String> {
    refused_file(root, plugin, locate(record, subrecord, bytes)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An archive with these files, each as (folder, name, content).
    fn archive(flags: u32, files: &[(&str, &str, &[u8])]) -> Vec<u8> {
        let mut folders: Vec<&str> = files.iter().map(|file| file.0).collect();
        folders.dedup();
        let names: usize = files.iter().map(|file| file.1.len() + 1).sum();
        let folder_names: usize = folders.iter().map(|folder| folder.len() + 1).sum();
        let records = 36 + folders.len() * 24;
        let mut at = records + folder_names + folders.len() + files.len() * 16 + names;
        let mut out = b"BSA\0".to_vec();
        for value in [105, 36, flags, folders.len() as u32, files.len() as u32] {
            out.extend(value.to_le_bytes());
        }
        for value in [folder_names as u32, names as u32, 0] {
            out.extend(value.to_le_bytes());
        }
        for folder in &folders {
            let count = files.iter().filter(|file| file.0 == *folder).count() as u32;
            out.extend([0; 8]);
            out.extend(count.to_le_bytes());
            out.extend([0; 12]);
        }
        for folder in &folders {
            out.push(folder.len() as u8 + 1);
            out.extend(folder.as_bytes());
            out.push(0);
            for file in files.iter().filter(|file| file.0 == *folder) {
                let path = if flags & 0x100 != 0 {
                    file.1.len() + 1
                } else {
                    0
                };
                out.extend([0; 8]);
                out.extend(((file.2.len() + path) as u32).to_le_bytes());
                out.extend((at as u32).to_le_bytes());
                at += file.2.len() + path;
            }
        }
        for file in files {
            out.extend(file.1.as_bytes());
            out.push(0);
        }
        for file in files {
            if flags & 0x100 != 0 {
                out.push(file.1.len() as u8);
                out.extend(file.1.as_bytes());
            }
            out.extend(file.2);
        }
        out
    }

    fn table(prefixed: bool, texts: &[(u32, &str)]) -> Vec<u8> {
        let (mut entries, mut data) = (Vec::new(), Vec::new());
        for (id, text) in texts {
            entries.extend(id.to_le_bytes());
            entries.extend((data.len() as u32).to_le_bytes());
            if prefixed {
                data.extend((text.len() as u32 + 1).to_le_bytes());
            }
            data.extend(text.as_bytes());
            data.push(0);
        }
        let count = (texts.len() as u32).to_le_bytes();
        let size = (data.len() as u32).to_le_bytes();
        [&count[..], &size, &entries, &data].concat()
    }

    fn name(root: &Path, plugin: &str) -> Option<String> {
        let id = 1u32.to_le_bytes();
        localized_text(root, plugin, *b"ARMO", *b"FULL", &id)
    }

    fn loose(root: &Path, file: &str, text: &str) {
        fs::create_dir_all(root.join("Strings")).unwrap();
        fs::write(root.join("Strings").join(file), table(false, &[(1, text)])).unwrap();
    }

    /// A table whose 1,025 IDs all point to one text of 32 KiB: too much text in total.
    fn too_much() -> Vec<u8> {
        let mut out = 1025u32.to_le_bytes().to_vec();
        out.extend(32_769u32.to_le_bytes());
        for id in 1..=1025u32 {
            out.extend(id.to_le_bytes());
            out.extend(0u32.to_le_bytes());
        }
        out.extend(vec![b'a'; 32 * 1024]);
        out.push(0);
        out
    }

    #[test]
    fn a_file_with_too_much_text_is_not_replaced_by_another_and_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        set_string_language("korean");
        let english = table(false, &[(1, "From English")]);
        fs::create_dir_all(root.join("Strings")).unwrap();
        fs::write(root.join("Strings/Big_korean.strings"), too_much()).unwrap();
        loose(root, "Big_english.strings", "From English");
        // The same in an archive, for a file that is not loose.
        let files = [
            ("strings", "arc_korean.strings", too_much()),
            ("strings", "arc_english.strings", english),
        ];
        let files = files.each_ref().map(|f| (f.0, f.1, f.2.as_slice()));
        fs::write(root.join("Arc.bsa"), archive(3, &files)).unwrap();
        for plugin in ["Big", "Arc"] {
            assert_eq!(name(root, &format!("{plugin}.esp")), None, "{plugin}");
            let refused = refused_file(root, &format!("{plugin}.esp"), StringKind::Strings);
            assert_eq!(refused, Some(format!("{plugin}_korean.strings")));
        }
        let id = 1u32.to_le_bytes();
        let refused = refused_string_file(root, "Big.esp", *b"ARMO", *b"FULL", &id);
        assert_eq!(refused.as_deref(), Some("Big_korean.strings"));
        assert_eq!(
            refused_string_file(root, "Big.esp", *b"ARMO", *b"EDID", &id),
            None
        );
        // A file that is fine, or missing, is not named.
        loose(root, "Fine_korean.strings", "Fine");
        assert_eq!(refused_file(root, "Fine.esp", StringKind::Strings), None);
        assert_eq!(refused_file(root, "None.esp", StringKind::Strings), None);
        set_string_language("english");
    }

    #[test]
    fn loose_files_come_before_archives_and_the_chosen_language_before_english() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let english = table(false, &[(1, "From its archive")]);
        let files = [("strings", "mod_english.strings", english.as_slice())];
        fs::write(root.join("Mod.bsa"), archive(3, &files)).unwrap();
        set_string_language("korean");
        assert_eq!(name(root, "Mod.esp").as_deref(), Some("From its archive"));
        loose(root, "Other_korean.strings", "다른 것");
        assert_eq!(name(root, "Other.esp").as_deref(), Some("다른 것"));
        set_string_language("not a language");
        assert_eq!(string_language(), "korean");
        set_string_language("english");
        // A file that changed is read again.
        loose(root, "New_english.strings", "First");
        assert_eq!(name(root, "New.esp").as_deref(), Some("First"));
        loose(root, "New_english.strings", "Second, longer");
        assert_eq!(name(root, "New.esp").as_deref(), Some("Second, longer"));
    }

    #[test]
    fn plugins_of_the_game_use_the_archives_of_the_game_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let old = table(false, &[(1, "Old")]);
        let new = table(false, &[(1, "Patched")]);
        let description = table(true, &[(2, "About it")]);
        let old = [("strings", "update_english.strings", old.as_slice())];
        let new = [
            ("strings", "update_english.strings", new.as_slice()),
            (
                "strings",
                "update_english.dlstrings",
                description.as_slice(),
            ),
        ];
        fs::write(root.join("Skyrim - Interface.bsa"), archive(3, &old)).unwrap();
        fs::write(root.join("Skyrim - Patch.bsa"), archive(3, &new)).unwrap();
        assert_eq!(name(root, "Update.esm").as_deref(), Some("Patched"));
        let two = 2u32.to_le_bytes();
        let text = |record, subrecord, bytes: &[u8]| {
            localized_text(root, "Update.esm", record, subrecord, bytes)
        };
        let found = text(*b"ARMO", *b"DESC", &two);
        assert_eq!(found.as_deref(), Some("About it"));
        // Loading screens keep descriptions with the names.
        assert_eq!(text(*b"LSCR", *b"DESC", &two), None);
        assert_eq!(text(*b"ARMO", *b"EDID", &two), None);
        assert_eq!(text(*b"ARMO", *b"FULL", &[0; 4]), None);
        assert_eq!(text(*b"ARMO", *b"FULL", b"x"), None);
        // A mod does not get the texts of the game.
        assert_eq!(name(root, "Mod.esp"), None);
    }

    #[test]
    fn only_plain_plugin_names_and_readable_files_are_used() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        loose(root, "Bad_english.strings", "Fine");
        fs::write(root.join("Strings").join("Cut_english.strings"), [1]).unwrap();
        for plugin in ["../Bad.esp", "a\\Bad.esp", "C:Bad.esp", "Bad", "Cut.esp"] {
            assert_eq!(name(root, plugin), None, "{plugin}");
        }
        // Not looked for again, also when the file appears later.
        assert_eq!(name(root, "Late.esp"), None);
        loose(root, "Late_english.strings", "Late");
        assert_eq!(name(root, "Late.esp"), None);
    }
}
