//! The file through which the helper finds the running app.
use crate::SessionSecret;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
};
use zeroize::Zeroize;

const MAX_BYTES: u64 = 4096;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Contents {
    version: u32,
    port: u16,
    key: String,
}

impl Drop for Contents {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn directory(base: &Path) -> io::Result<PathBuf> {
    if !base.is_absolute() {
        return Err(invalid("local app data must be an absolute path"));
    }
    Ok(base.join("SESPstudio"))
}

fn path(base: &Path) -> io::Result<PathBuf> {
    Ok(directory(base)?.join("ai-access.json"))
}

fn to_hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_hex(text: &str) -> Option<[u8; 32]> {
    let mut bytes = [0; 32];
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).ok()?;
    }
    Some(bytes)
}

/// Tells the helper that the app is running, also when AI access is off. The system ends
/// it with the app, even after a crash.
pub struct Running(#[expect(dead_code, reason = "holds the lock")] fs::File);

fn running_file(base: &Path, options: &fs::OpenOptions) -> io::Result<fs::File> {
    let path = directory(base)?.join("running.lock");
    if fs::symlink_metadata(&path).is_ok_and(|found| !found.file_type().is_file()) {
        return Err(invalid("running.lock is not a regular file"));
    }
    options.open(path)
}

/// Call once when the app starts and keep the result. Several windows can do this.
pub fn announce(base: &Path) -> io::Result<Running> {
    fs::create_dir_all(directory(base)?)?;
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    let file = running_file(base, &options)?;
    file.lock_shared()?;
    Ok(Running(file))
}

/// Whether any SESPstudio is running, if that can be told.
pub(crate) fn is_running(base: &Path) -> Option<bool> {
    // Only for reading: Windows gives packaged apps, such as Claude Desktop, a copy of
    // their own of a file in local app data that they or their helpers open for writing.
    let file = match running_file(base, fs::OpenOptions::new().read(true)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Some(false),
        Err(_) => return None,
    };
    match file.try_lock() {
        Ok(()) => Some(false),
        Err(fs::TryLockError::WouldBlock) => Some(true),
        Err(fs::TryLockError::Error(_)) => None,
    }
}

/// Leave the port and key for the helper, replacing those of an earlier session.
pub(crate) fn publish(base: &Path, port: u16, secret: &SessionSecret) -> io::Result<()> {
    let directory = directory(base)?;
    fs::create_dir_all(&directory)?;
    if !fs::symlink_metadata(&directory)?.file_type().is_dir() {
        return Err(invalid("the SESPstudio folder is not a regular folder"));
    }
    let contents = Contents {
        version: 1,
        port,
        key: to_hex(&secret.0),
    };
    let mut bytes = serde_json::to_vec(&contents).map_err(io::Error::other)?;
    let written = (|| {
        let mut staged = tempfile::Builder::new()
            .prefix(".ai-access-")
            .tempfile_in(&directory)?;
        staged.write_all(&bytes)?;
        staged
            .persist(path(base)?)
            .map_err(|error| error.error)
            .map(drop)
    })();
    bytes.zeroize();
    written
}

/// Where the app listens, and its key. `NotFound` when AI access is off.
pub(crate) fn find(base: &Path) -> io::Result<(SocketAddr, SessionSecret)> {
    let path = path(base)?;
    if !fs::symlink_metadata(&path)?.file_type().is_file() {
        return Err(invalid("the AI access file is not a regular file"));
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(path)?;
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid("the AI access file is too large"));
    }
    // Errors from here on must not repeat what the file says.
    let contents = serde_json::from_slice::<Contents>(&bytes);
    bytes.zeroize();
    let contents = contents.map_err(|_| invalid("the AI access file cannot be read"))?;
    if contents.version != 1 {
        return Err(invalid("the AI access file is from another version"));
    }
    let key = from_hex(&contents.key).ok_or_else(|| invalid("the AI access file has no key"))?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, contents.port));
    Ok((address, SessionSecret(key)))
}

/// Remove the file, unless another running app has replaced it.
pub(crate) fn withdraw(base: &Path, secret: &SessionSecret) {
    if let (Ok((_, current)), Ok(path)) = (find(base), path(base))
        && current.0 == secret.0
    {
        let _ = fs::remove_file(path);
    }
}

/// The settings text that makes Claude Desktop start the helper.
pub fn claude_desktop_settings(helper: &Path) -> String {
    let settings = serde_json::json!({
        "mcpServers": { "sespstudio": { "command": helper.to_string_lossy() } }
    });
    format!("{settings:#}")
}

/// Only the entry, for settings that list other servers already.
pub fn claude_desktop_entry(helper: &Path) -> String {
    let entry = serde_json::json!({ "command": helper.to_string_lossy() });
    format!("\"sespstudio\": {entry:#}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_found_replaced_and_withdrawn_by_its_owner() {
        let base = tempfile::tempdir().unwrap();
        let missing = find(base.path()).err().unwrap();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        let (first, second) = (SessionSecret([1; 32]), SessionSecret([0xab; 32]));
        publish(base.path(), 1000, &first).unwrap();
        publish(base.path(), 2000, &second).unwrap();
        let (address, secret) = find(base.path()).unwrap();
        assert_eq!(address, "127.0.0.1:2000".parse().unwrap());
        assert_eq!(secret.0, second.0);
        // The first app closes later and leaves the second one's file alone.
        withdraw(base.path(), &first);
        assert!(find(base.path()).is_ok());
        withdraw(base.path(), &second);
        assert!(find(base.path()).is_err());
        withdraw(base.path(), &second);
        let folder = fs::read_dir(base.path().join("SESPstudio")).unwrap();
        assert_eq!(folder.count(), 0);
        assert!(publish(Path::new("relative"), 1, &first).is_err());
    }

    #[test]
    fn a_running_app_is_noticed_until_its_last_window_closes() {
        let base = tempfile::tempdir().unwrap();
        assert_eq!(is_running(base.path()), Some(false));
        let first = announce(base.path()).unwrap();
        let second = announce(base.path()).unwrap();
        assert_eq!(is_running(base.path()), Some(true));
        drop(first);
        assert_eq!(is_running(base.path()), Some(true));
        drop(second);
        assert_eq!(is_running(base.path()), Some(false));
        // Looking does not keep a new one from starting.
        assert!(announce(base.path()).is_ok());

        let path = base.path().join("SESPstudio").join("running.lock");
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(announce(base.path()).is_err());
        assert_eq!(is_running(base.path()), None);
        assert_eq!(is_running(Path::new("relative")), None);
    }

    #[test]
    fn damaged_files_are_refused_without_repeating_them() {
        let base = tempfile::tempdir().unwrap();
        publish(base.path(), 1000, &SessionSecret([1; 32])).unwrap();
        let path = path(base.path()).unwrap();
        let key = "0".repeat(64);
        for text in [
            "secret".to_owned(),
            format!(r#"{{"version":2,"port":1,"key":"{key}"}}"#),
            r#"{"version":1,"port":1,"key":"secret"}"#.to_owned(),
            format!(r#"{{"version":1,"port":1,"key":"{}"}}"#, "zz".repeat(32)),
            format!(r#"{{"version":1,"port":1,"key":"{}"}}"#, "é".repeat(32)),
            "secret".repeat(1000),
        ] {
            fs::write(&path, text).unwrap();
            let error = find(base.path()).err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert!(!error.to_string().contains("secret"), "{error}");
        }
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(find(base.path()).is_err());
        let blocked = tempfile::tempdir().unwrap();
        fs::write(blocked.path().join("SESPstudio"), b"").unwrap();
        assert!(publish(blocked.path(), 1, &SessionSecret([1; 32])).is_err());
    }

    #[test]
    fn settings_for_claude_desktop_escape_windows_paths() {
        let text = claude_desktop_settings(Path::new(r"C:\My Mods\sespstudio-mcp.exe"));
        assert!(text.contains(r#""command": "C:\\My Mods\\sespstudio-mcp.exe""#));
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(value["mcpServers"]["sespstudio"].is_object());
        // The entry alone fits into a list that has others.
        let entry = claude_desktop_entry(Path::new(r"C:\a\sespstudio-mcp.exe"));
        let merged = format!(r#"{{"mcpServers": {{"blender": {{}}, {entry}}}}}"#);
        let value: serde_json::Value = serde_json::from_str(&merged).unwrap();
        let command = &value["mcpServers"]["sespstudio"]["command"];
        assert_eq!(command, r"C:\a\sespstudio-mcp.exe");
    }
}
