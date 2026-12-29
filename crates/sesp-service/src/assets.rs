//! Bounded, read-only checks for loose outfit assets under a selected Data directory.
use sesp_schema::definitions::{Data, File};
use std::{fs, io, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssetKind {
    Model,
    Texture,
    Morph,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetStatus {
    FoundLoose,
    NotFoundLoose,
    NotChecked,
}

impl AssetKind {
    /// The Data folder and file extension of this kind.
    fn layout(self) -> (&'static str, &'static str) {
        match self {
            Self::Model => ("meshes", ".nif"),
            Self::Texture => ("textures", ".dds"),
            Self::Morph => ("meshes", ".tri"),
        }
    }

    pub fn extension(self) -> &'static str {
        self.layout().1
    }

    pub fn has_extension(self, value: &str) -> bool {
        value.to_ascii_lowercase().ends_with(self.extension())
    }
}

fn file_kind(record: [u8; 4], subrecord: [u8; 4]) -> Option<File> {
    match sesp_schema::definitions::subrecord(record, subrecord)?.data {
        Data::Text(text) => text.file,
        _ => None,
    }
}

/// The kind of file whose path this field holds, if it holds one.
pub fn asset_kind(record: [u8; 4], subrecord: [u8; 4]) -> Option<AssetKind> {
    file_kind(record, subrecord).map(|file| match file {
        File::Texture => AssetKind::Texture,
        File::Model => AssetKind::Model,
        File::Morph => AssetKind::Morph,
    })
}

/// Why a new value for this field is not a usable asset path. Clearing a path is
/// allowed, and fields that are not asset paths are never refused.
pub fn path_extension_error(
    record: [u8; 4],
    subrecord: [u8; 4],
    value: &str,
) -> Option<&'static str> {
    let (extension, message) = match file_kind(record, subrecord)? {
        File::Texture => (".dds", "not applied: a texture path must end in .dds"),
        File::Model => (".nif", "not applied: a model path must end in .nif"),
        File::Morph => (".tri", "not applied: a morph file path must end in .tri"),
    };
    (!value.is_empty() && !value.to_ascii_lowercase().ends_with(extension)).then_some(message)
}

/// Checks one relative game asset path. Archives and redirected paths are not inspected.
pub fn check_loose_asset(root: &Path, kind: AssetKind, value: &str) -> io::Result<AssetStatus> {
    let fail = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a relative asset path without parent components",
        )
    };
    if value.is_empty()
        || value.len() > 1024
        || !value.is_ascii()
        || value.starts_with(['/', '\\'])
        || value
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err(fail());
    }
    let segments: Vec<_> = value.split(['/', '\\']).collect();
    if segments.len() > 64
        || segments.iter().any(|part| {
            part.is_empty() || *part == "." || *part == ".." || part.ends_with(['.', ' '])
        })
    {
        return Err(fail());
    }
    let (base, extension) = kind.layout();
    if !segments
        .last()
        .is_some_and(|part| part.to_ascii_lowercase().ends_with(extension))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path has an unexpected file extension",
        ));
    }
    let mut candidate = root.to_path_buf();
    for (i, segment) in std::iter::once(base)
        .chain(segments.iter().copied())
        .enumerate()
    {
        candidate.push(segment);
        let metadata = match fs::symlink_metadata(&candidate) {
            Ok(metadata) => metadata,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(AssetStatus::NotFoundLoose),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                return Ok(AssetStatus::NotChecked);
            }
            Err(e) => return Err(e),
        };
        #[cfg(windows)]
        let redirected = {
            use std::os::windows::fs::MetadataExt;
            metadata.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let redirected = metadata.file_type().is_symlink();
        if redirected {
            return Ok(AssetStatus::NotChecked);
        }
        if i < segments.len() && !metadata.is_dir() {
            return Ok(AssetStatus::NotFoundLoose);
        }
        if i == segments.len() && !metadata.is_file() {
            return Ok(AssetStatus::NotFoundLoose);
        }
    }
    Ok(AssetStatus::FoundLoose)
}

/// Most folders and files listed for one directory, together.
const SUGGESTION_LIMIT: usize = 200;
const DIRECTORY_LIMIT: usize = 20_000;

/// Bounded suggestions from one loose asset directory. Archive entries are not searched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetSuggestions {
    /// Folders to look in next, each ending in a backslash.
    pub folders: Vec<String>,
    pub paths: Vec<String>,
    pub incomplete: bool,
}

pub fn suggest_loose_assets(
    root: &Path,
    kind: AssetKind,
    query: &str,
) -> io::Result<AssetSuggestions> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a relative asset path without parent components",
        )
    };
    if query.len() > 1024
        || !query.is_ascii()
        || query.starts_with(['/', '\\'])
        || query
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err(invalid());
    }
    let parts: Vec<_> = query.split(['/', '\\']).collect();
    if parts.len() > 64
        || parts.iter().enumerate().any(|(index, part)| {
            *part == "."
                || *part == ".."
                || (index + 1 != parts.len() && part.is_empty())
                || (index + 1 != parts.len() && part.ends_with(['.', ' ']))
        })
    {
        return Err(invalid());
    }
    let base = kind.layout().0;
    let mut directory = root.to_path_buf();
    for component in std::iter::once(base).chain(parts[..parts.len() - 1].iter().copied()) {
        directory.push(component);
        let metadata = match fs::symlink_metadata(&directory) {
            Ok(m) => m,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) =>
            {
                return Ok(AssetSuggestions {
                    folders: Vec::new(),
                    paths: Vec::new(),
                    incomplete: true,
                });
            }
            Err(e) => return Err(e),
        };
        #[cfg(windows)]
        let redirected = {
            use std::os::windows::fs::MetadataExt;
            metadata.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let redirected = metadata.file_type().is_symlink();
        if redirected || !metadata.is_dir() {
            return Ok(AssetSuggestions {
                folders: Vec::new(),
                paths: Vec::new(),
                incomplete: true,
            });
        }
    }
    let prefix = parts
        .last()
        .expect("split always yields a component")
        .to_ascii_lowercase();
    let leading = parts[..parts.len() - 1].join("\\");
    let mut result = AssetSuggestions {
        folders: Vec::new(),
        paths: Vec::new(),
        incomplete: false,
    };
    for (index, entry) in fs::read_dir(directory)?.enumerate() {
        if index == DIRECTORY_LIMIT {
            result.incomplete = true;
            break;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                result.incomplete = true;
                continue;
            }
        };
        let name = match entry.file_name().into_string() {
            Ok(name) if name.is_ascii() => name,
            _ => {
                result.incomplete = true;
                continue;
            }
        };
        if !name.to_ascii_lowercase().starts_with(&prefix) {
            continue;
        }
        // Does not follow links, and needs no extra file access on Windows.
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(_) => {
                result.incomplete = true;
                continue;
            }
        };
        #[cfg(windows)]
        let redirected = {
            use std::os::windows::fs::MetadataExt;
            metadata.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let redirected = metadata.file_type().is_symlink();
        if redirected {
            result.incomplete = true;
            continue;
        }
        let folder = metadata.is_dir();
        if !folder && !(metadata.is_file() && kind.has_extension(&name)) {
            continue;
        }
        let mut path = if leading.is_empty() {
            name
        } else {
            format!("{leading}\\{name}")
        };
        if folder {
            path.push('\\');
        }
        if path.len() > 255 {
            result.incomplete = true;
            continue;
        }
        if folder {
            result.folders.push(path);
        } else {
            result.paths.push(path);
        }
    }
    result
        .folders
        .sort_by_key(|value| value.to_ascii_lowercase());
    result.paths.sort_by_key(|value| value.to_ascii_lowercase());
    if result.folders.len() + result.paths.len() > SUGGESTION_LIMIT {
        result.folders.truncate(SUGGESTION_LIMIT);
        result
            .paths
            .truncate(SUGGESTION_LIMIT - result.folders.len());
        result.incomplete = true;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_only_wrong_extensions_on_asset_fields() {
        assert!(path_extension_error(*b"TXST", *b"TX00", "a\\b.ddsx").is_some());
        assert!(path_extension_error(*b"TXST", *b"TX07", "a\\b.DDS").is_none());
        assert!(path_extension_error(*b"ARMA", *b"MOD5", "a.dds").is_some());
        assert!(path_extension_error(*b"ARMO", *b"MOD2", "a.nif").is_none());
        assert!(path_extension_error(*b"ARMO", *b"MOD2", "").is_none());
        assert!(path_extension_error(*b"ARMO", *b"FULL", "a.ddsx").is_none());
    }

    #[test]
    fn suggests_bounded_files_without_following_unsafe_paths() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("meshes").join("outfit");
        fs::create_dir_all(&folder).unwrap();
        for name in ["Body.nif", "body2.NIF", "body.dds", "head.nif"] {
            fs::write(folder.join(name), b"x").unwrap();
        }
        let result = suggest_loose_assets(dir.path(), AssetKind::Model, "outfit\\bo").unwrap();
        assert_eq!(result.paths, ["outfit\\Body.nif", "outfit\\body2.NIF"]);
        assert!(!result.incomplete);
        // Folders are listed for both kinds, and a file never counts as one.
        fs::create_dir_all(folder.join("Boots")).unwrap();
        let result = suggest_loose_assets(dir.path(), AssetKind::Model, "outfit\\bo").unwrap();
        assert_eq!(result.folders, ["outfit\\Boots\\"]);
        assert_eq!(result.paths.len(), 2);
        let result = suggest_loose_assets(dir.path(), AssetKind::Model, "").unwrap();
        assert_eq!(result.folders, ["outfit\\"]);
        assert!(
            suggest_loose_assets(dir.path(), AssetKind::Texture, "outfit/")
                .unwrap()
                .incomplete
        );
        for bad in [
            "../a",
            "C:\\x",
            "/absolute",
            "foo//bar",
            "foo/../bar",
            "x?.nif",
        ] {
            assert!(suggest_loose_assets(dir.path(), AssetKind::Model, bad).is_err());
        }
        for i in 0..205 {
            fs::write(folder.join(format!("part{i:03}.nif")), b"x").unwrap();
        }
        let result = suggest_loose_assets(dir.path(), AssetKind::Model, "outfit/part").unwrap();
        assert_eq!(result.paths.len(), 200);
        assert!(result.incomplete);
    }

    #[test]
    fn checks_only_relative_loose_assets_and_reports_unknown() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("meshes").join("armor")).unwrap();
        fs::write(
            dir.path().join("meshes").join("armor").join("body.nif"),
            b"fixture",
        )
        .unwrap();
        assert_eq!(
            check_loose_asset(dir.path(), AssetKind::Model, "armor\\body.nif").unwrap(),
            AssetStatus::FoundLoose
        );
        assert_eq!(
            check_loose_asset(dir.path(), AssetKind::Model, "armor/missing.nif").unwrap(),
            AssetStatus::NotFoundLoose
        );
        assert_eq!(
            check_loose_asset(dir.path(), AssetKind::Texture, "armor/body.dds").unwrap(),
            AssetStatus::NotFoundLoose
        );
        for bad in [
            "",
            "../secret.nif",
            "armor/../secret.nif",
            "C:\\secret.nif",
            "\\\\server\\a.nif",
            "armor//a.nif",
            "armor/a.txt",
            "armor/a?.nif",
            "armor/a.nif ",
        ] {
            assert!(
                check_loose_asset(dir.path(), AssetKind::Model, bad).is_err(),
                "{bad}"
            );
        }
        assert!(check_loose_asset(dir.path(), AssetKind::Texture, "armor/body.nif").is_err());
        assert!(check_loose_asset(dir.path(), AssetKind::Model, &"a".repeat(1025)).is_err());
        let too_deep = format!("{}file.nif", "a/".repeat(64));
        assert!(check_loose_asset(dir.path(), AssetKind::Model, &too_deep).is_err());
        assert_eq!(
            check_loose_asset(dir.path(), AssetKind::Model, "armor/body.nif/other.nif").unwrap(),
            AssetStatus::NotFoundLoose
        );
    }
}
