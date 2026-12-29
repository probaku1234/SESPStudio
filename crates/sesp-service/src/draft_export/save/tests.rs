use super::*;
use crate::draft_export::prepare_master_cleanup;

fn field(signature: &[u8; 4], value: &[u8]) -> Vec<u8> {
    let mut bytes = signature.to_vec();
    bytes.extend((value.len() as u16).to_le_bytes());
    bytes.extend(value);
    bytes
}

fn original() -> Vec<u8> {
    let mut header = field(b"HEDR", &[0; 12]);
    header.extend(field(b"MAST", b"Unused.esm\0"));
    header.extend(field(b"DATA", &[0; 8]));
    let mut bytes = b"TES4".to_vec();
    bytes.extend((header.len() as u32).to_le_bytes());
    bytes.extend([0; 16]);
    bytes.extend(header);
    bytes
}

fn prepared() -> (tempfile::TempDir, ExportPlan) {
    let data = tempfile::tempdir().unwrap();
    fs::write(data.path().join("Out.esp"), original()).unwrap();
    let plan = prepare_master_cleanup(data.path(), "Out.esp", 3, &never()).unwrap();
    (data, plan)
}

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

fn files(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn replaces_the_plugin_and_keeps_the_previous_bytes() {
    let (data, plan) = prepared();
    let base = tempfile::tempdir().unwrap();
    let saved = save_over_original(data.path(), &plan, 3, base.path(), &never()).unwrap();
    assert_eq!(fs::read(&saved.backup).unwrap(), original());
    assert!(saved.plugin.masters.is_empty());
    assert_eq!(fs::read(data.path().join("Out.esp")).unwrap(), plan.output);
    // No staging file is left beside the plugin.
    assert_eq!(files(data.path()), ["Out.esp"]);
    // The same plan cannot be applied twice.
    assert!(save_over_original(data.path(), &plan, 3, base.path(), &never()).is_err());
}

#[test]
fn refuses_without_touching_the_plugin() {
    let (data, plan) = prepared();
    let base = tempfile::tempdir().unwrap();
    let path = data.path().join("Out.esp");
    let save = |revision, base: &Path, cancel: &AtomicBool| {
        save_over_original(data.path(), &plan, revision, base, cancel)
    };
    assert!(save(4, base.path(), &never()).is_err());
    assert!(save(3, Path::new("relative"), &never()).is_err());
    assert!(save(3, data.path(), &never()).is_err());
    assert!(save(3, base.path(), &AtomicBool::new(true)).is_err());
    let file_base = base.path().join("file");
    fs::write(&file_base, b"x").unwrap();
    assert!(save(3, &file_base, &never()).is_err());

    let mut permissions = fs::metadata(&path).unwrap().permissions();
    let writable = permissions.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    assert!(save(3, base.path(), &never()).is_err());
    fs::set_permissions(&path, writable).unwrap();
    assert_eq!(fs::read(&path).unwrap(), original());

    let mut changed = original();
    changed.push(0);
    fs::write(&path, &changed).unwrap();
    assert!(save(3, base.path(), &never()).is_err());
    assert_eq!(fs::read(&path).unwrap(), changed);
}

#[test]
fn a_new_plugin_has_nothing_to_replace() {
    let (data, mut plan) = prepared();
    plan.new_plugin = true;
    let base = tempfile::tempdir().unwrap();
    assert!(save_over_original(data.path(), &plan, 3, base.path(), &never()).is_err());
}

#[test]
fn backups_are_never_overwritten() {
    let directory = tempfile::tempdir().unwrap();
    let first = write_backup(directory.path(), "A.esp", b"one", 7, &never()).unwrap();
    let second = write_backup(directory.path(), "A.esp", b"two", 7, &never()).unwrap();
    assert_ne!(first, second);
    assert_eq!(fs::read(first).unwrap(), b"one");
    assert!(write_backup(directory.path(), "B.esp", b"x", 7, &AtomicBool::new(true)).is_err());
    assert_eq!(files(directory.path()).len(), 2);
}

#[test]
fn a_moment_has_room_for_a_limited_number_of_backups() {
    let directory = tempfile::tempdir().unwrap();
    let write = || write_backup(directory.path(), "A.esp", b"one", 7, &never());
    for _ in 0..MAX_SAME_MOMENT {
        write().unwrap();
    }
    let error = write().unwrap_err();
    assert!(error.to_string().contains("too many"), "{error}");
    let missing = directory.path().join("missing");
    assert!(write_backup(&missing, "A.esp", b"one", 7, &never()).is_err());
}

#[test]
fn a_file_that_cannot_be_written_is_an_error() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("A.esp");
    fs::write(&path, b"old").unwrap();
    let mut only_read = fs::File::open(&path).unwrap();
    assert!(write_verified(&mut only_read, b"new", &never()).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"old");
}

/// `/dev/full` behaves like a disk without space.
#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_is_an_error() {
    let mut options = fs::OpenOptions::new();
    let mut full = options.read(true).write(true).open("/dev/full").unwrap();
    let error = write_verified(&mut full, b"new", &never()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::StorageFull);
}

#[cfg(unix)]
#[test]
fn a_backup_folder_that_leads_elsewhere_is_refused() {
    let (data, plan) = prepared();
    let base = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    fs::create_dir(base.path().join("SESPstudio")).unwrap();
    let link = base.path().join("SESPstudio").join("backups");
    std::os::unix::fs::symlink(elsewhere.path(), link).unwrap();
    assert!(save_over_original(data.path(), &plan, 3, base.path(), &never()).is_err());
    assert_eq!(fs::read(data.path().join("Out.esp")).unwrap(), original());
    assert!(files(elsewhere.path()).is_empty());
}
