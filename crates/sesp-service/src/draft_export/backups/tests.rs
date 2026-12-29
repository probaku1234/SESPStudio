use super::*;

#[test]
fn backups_are_found_by_name_newest_first() {
    let base = tempfile::tempdir().unwrap();
    assert!(list_backups(base.path(), "My.v2.esp").unwrap().is_empty());
    let directory = base.path().join("SESPstudio").join("backups");
    fs::create_dir_all(&directory).unwrap();
    let names = [
        "My.v2.esp.1000-0.bak",
        "my.V2.esp.2000-0.bak",
        "My.v2.esp.2000-1.bak",
        // Other plugins, and files that saving did not make.
        "My.esp.3000-0.bak",
        "Other.My.v2.esp.3000-0.bak",
        "My.v2.esp.3000.bak",
        "My.v2.esp.new-0.bak",
        "My.v2.esp.3000-0.tmp",
        "My.v2.esp.99999999999999999999-0.bak",
    ];
    for name in names {
        fs::write(directory.join(name), name).unwrap();
    }
    fs::create_dir(directory.join("My.v2.esp.4000-0.bak")).unwrap();
    let found = list_backups(base.path(), "My.v2.esp").unwrap();
    let orders: Vec<_> = found.iter().map(|backup| backup.order).collect();
    assert_eq!(orders, [(2000, 1), (2000, 0), (1000, 0)]);
    assert_eq!(found[2].made, UNIX_EPOCH + Duration::from_secs(1));
    assert_eq!(found[2].size, names[0].len() as u64);
    // The folder's place is taken by something else.
    let file = tempfile::tempdir().unwrap();
    fs::write(file.path().join("SESPstudio"), b"").unwrap();
    let wrong = list_backups(file.path(), "My.v2.esp");
    assert!(wrong.is_err() || wrong.unwrap().is_empty());
}
