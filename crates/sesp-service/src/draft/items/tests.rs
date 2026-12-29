use super::*;
use crate::draft_export::{prepare_export, write_copy};
use std::{fs, path::PathBuf};

fn sub(signature: &[u8; 4], value: &[u8]) -> Vec<u8> {
    let mut bytes = signature.to_vec();
    bytes.extend_from_slice(&(value.len() as u16).to_le_bytes());
    bytes.extend_from_slice(value);
    bytes
}
fn record(signature: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; 24];
    bytes[..4].copy_from_slice(signature);
    bytes[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes[12..16].copy_from_slice(&id.to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}
fn group(signature: &[u8; 4], records: &[Vec<u8>]) -> Vec<u8> {
    let records = records.concat();
    let mut bytes = vec![0; 24];
    bytes[..4].copy_from_slice(b"GRUP");
    bytes[4..8].copy_from_slice(&((24 + records.len()) as u32).to_le_bytes());
    bytes[8..12].copy_from_slice(signature);
    bytes.extend(records);
    bytes
}
fn count(value: u32) -> Vec<u8> {
    sub(b"COCT", &value.to_le_bytes())
}
fn cnto(item: u32, amount: i32) -> Vec<u8> {
    sub(
        b"CNTO",
        &[item.to_le_bytes(), amount.to_le_bytes()].concat(),
    )
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    output: PathBuf,
    source: DraftSource,
}

const ITEM: u32 = 0x801;
const OTHER: u32 = 0x802;
const ARROW: u32 = 0x803;
const KEYWORD: u32 = 0x804;

/// A master with items of two types and one plugin recipe built from `fields`.
fn fixture(fields: &[Vec<u8>]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Data");
    let output = dir.path().join("Output");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&output).unwrap();
    let named =
        |kind: &[u8; 4], id: u32| record(kind, id, &sub(b"EDID", format!("It{id:X}\0").as_bytes()));
    let mut master = record(b"TES4", 0, &[]);
    master.extend(group(
        b"MISC",
        &[named(b"MISC", ITEM), named(b"MISC", OTHER)],
    ));
    master.extend(group(b"AMMO", &[named(b"AMMO", ARROW)]));
    master.extend(group(b"KYWD", &[named(b"KYWD", KEYWORD)]));
    fs::write(root.join("Base.esm"), master).unwrap();
    let mut plugin = record(b"TES4", 0, &sub(b"MAST", b"Base.esm\0"));
    plugin.extend(group(
        b"COBJ",
        &[record(b"COBJ", 0x0100_0900, &fields.concat())],
    ));
    fs::write(root.join("Forge.esp"), plugin).unwrap();
    let cancel = AtomicBool::new(false);
    let summary = crate::inspect_plugin(&root, "Forge.esp", &cancel).unwrap();
    let location = summary.types[0].records[0].clone();
    let (_, context) =
        inspect_record_with_context(&root, "Forge.esp", *b"COBJ", &location).unwrap();
    Fixture {
        _dir: dir,
        root,
        output,
        source: DraftSource {
            plugin: context,
            signature: *b"COBJ",
            location,
        },
    }
}

fn read(f: &Fixture) -> io::Result<ItemsSnapshot> {
    read_items(&f.root, &f.source, &AtomicBool::new(false))
}

fn owner() -> Vec<u8> {
    sub(b"COED", &[7; 12])
}

fn usual() -> Vec<Vec<u8>> {
    vec![
        sub(b"EDID", b"Recipe\0"),
        count(2),
        cnto(ITEM, 2),
        owner(),
        cnto(OTHER, 1),
        sub(b"CNAM", &ARROW.to_le_bytes()),
    ]
}

#[test]
fn reads_the_list_with_the_owner_data_of_each_entry() {
    let f = fixture(&usual());
    let found = read(&f).unwrap();
    assert_eq!((found.count_index, found.first), (1, 2));
    assert_eq!(
        found.entries,
        [
            Ingredient {
                item: ITEM,
                count: 2,
                extra: Some(vec![7; 12])
            },
            Ingredient {
                item: OTHER,
                count: 1,
                extra: None
            },
        ]
    );
}

#[test]
fn lists_it_cannot_keep_whole_are_refused() {
    let many: Vec<_> = (0..129).map(|_| cnto(ITEM, 1)).collect();
    for (fields, reason) in [
        (vec![cnto(ITEM, 1)], "no single ingredient count"),
        (vec![count(1), count(1), cnto(ITEM, 1)], "no single"),
        (vec![count(0)], "no ingredients to edit"),
        (vec![count(1), sub(b"CNTO", &[1; 7])], "unexpected size"),
        (
            vec![count(1), cnto(ITEM, 1), owner(), owner()],
            "owner data without an ingredient",
        ),
        (
            vec![count(2), cnto(ITEM, 1), sub(b"DESC", b"\0"), cnto(OTHER, 1)],
            "not listed together",
        ),
        (vec![count(3), cnto(ITEM, 1)], "does not match"),
        ([vec![count(129)], many].concat(), "more than 128"),
    ] {
        let error = read(&fixture(&fields)).unwrap_err().to_string();
        assert!(error.contains(reason), "{error} / {reason}");
    }
    let f = fixture(&usual());
    let mut other = f.source.clone();
    other.signature = *b"CONT";
    let (details, _) =
        inspect_record_with_context(&f.root, "Forge.esp", *b"COBJ", &f.source.location).unwrap();
    assert!(items_snapshot(other, &details).is_err());
    let stopped = AtomicBool::new(true);
    assert!(read_items(&f.root, &f.source, &stopped).is_err());
    let mut moved = f.source.clone();
    moved.plugin.masters.clear();
    assert!(read_items(&f.root, &moved, &AtomicBool::new(false)).is_err());
}

#[test]
fn changes_that_make_no_sense_are_refused() {
    let f = fixture(&usual());
    let snapshot = read(&f).unwrap();
    let mut workspace = DraftWorkspace::default();
    for (change, reason) in [
        (ItemChange::Add(ITEM), "already uses"),
        (ItemChange::Add(0), "master slot"),
        (ItemChange::Item(0, 0), "master slot"),
        (ItemChange::Item(9, ARROW), "does not have"),
        (ItemChange::Count(9, 1), "does not have"),
        (ItemChange::Count(0, 0), "1 or more"),
        (ItemChange::Remove(2), "does not have"),
    ] {
        let error = workspace
            .change_items(&snapshot, change, workspace.revision())
            .unwrap_err()
            .to_string();
        assert!(error.contains(reason), "{error} / {reason}");
    }
    assert!(
        workspace
            .change_items(&snapshot, ItemChange::Add(ARROW), 9)
            .is_err()
    );
    let change = |workspace: &mut DraftWorkspace, snapshot: &ItemsSnapshot, change| {
        workspace.change_items(snapshot, change, workspace.revision())
    };
    // Putting a value back leaves no draft.
    change(&mut workspace, &snapshot, ItemChange::Count(1, 4)).unwrap();
    let revision = workspace.revision();
    change(&mut workspace, &snapshot, ItemChange::Count(1, 4)).unwrap();
    assert_eq!(workspace.revision(), revision);
    change(&mut workspace, &snapshot, ItemChange::Count(1, 1)).unwrap();
    assert!(workspace.get_items(&snapshot).is_none());
    assert!(!workspace.discard_items(&snapshot).unwrap());
    change(&mut workspace, &snapshot, ItemChange::Remove(1)).unwrap();
    let error = change(&mut workspace, &snapshot, ItemChange::Remove(0)).unwrap_err();
    assert!(error.to_string().contains("last ingredient"));
    let mut stale = snapshot.clone();
    stale.entries[0].count = 9;
    assert!(change(&mut workspace, &stale, ItemChange::Add(ARROW)).is_err());
    assert!(workspace.discard_items(&snapshot).unwrap());
    assert!(workspace.undo().unwrap());
    assert_eq!(workspace.get_items(&snapshot).unwrap().entries.len(), 1);
}

#[test]
fn a_saved_copy_has_the_new_list_and_keeps_the_rest() {
    let f = fixture(&usual());
    let snapshot = read(&f).unwrap();
    let cancel = AtomicBool::new(false);
    let mut workspace = DraftWorkspace::default();
    for change in [ItemChange::Add(ARROW), ItemChange::Count(0, 5)] {
        workspace
            .change_items(&snapshot, change, workspace.revision())
            .unwrap();
    }
    assert_eq!(workspace.get_items(&snapshot).unwrap().added(), [ARROW]);
    // The count row follows the draft.
    let (details, _) =
        inspect_record_with_context(&f.root, "Forge.esp", *b"COBJ", &f.source.location).unwrap();
    let view = workspace.view_subrecord(&f.source, 1, &details).unwrap();
    assert!(view.drafted);
    assert_eq!(view.bytes.as_ref(), 3u32.to_le_bytes());
    assert!(
        !workspace
            .view_subrecord(&f.source, 2, &details)
            .unwrap()
            .drafted
    );
    assert!(overlays_for_record(&workspace.snapshot(), &f.source, &details).is_err());

    let request = workspace.export_request("Forge.esp").unwrap();
    let plan = prepare_export(&f.root, &request, &cancel).unwrap();
    let path = f.output.join("Forge.esp");
    write_copy(&f.root, &plan, workspace.revision(), &path, &cancel).unwrap();
    let written = fs::read(path).unwrap();
    let expected = [
        count(3),
        cnto(ITEM, 5),
        owner(),
        cnto(OTHER, 1),
        cnto(ARROW, 1),
        sub(b"CNAM", &ARROW.to_le_bytes()),
    ]
    .concat();
    assert!(written.windows(expected.len()).any(|at| at == expected));
}

#[test]
fn an_added_item_has_to_be_of_a_type_a_recipe_takes() {
    let f = fixture(&usual());
    let snapshot = read(&f).unwrap();
    let cancel = AtomicBool::new(false);
    let mut workspace = DraftWorkspace::default();
    workspace
        .change_items(&snapshot, ItemChange::Item(0, KEYWORD), 0)
        .unwrap();
    let request = workspace.export_request("Forge.esp").unwrap();
    let error = prepare_export(&f.root, &request, &cancel).unwrap_err();
    assert!(error.to_string().contains("wrong record type"), "{error}");
}

#[test]
fn a_record_field_takes_any_of_its_types() {
    let f = fixture(&usual());
    let cancel = AtomicBool::new(false);
    let found =
        crate::reference_search::load_reference_targets(&f.root, &f.source, *b"CNTO", &cancel)
            .unwrap()
            .find("It80");
    let names: Vec<_> = found
        .matches
        .iter()
        .map(|it| it.editor_id.as_str())
        .collect();
    assert_eq!(names, ["It801", "It802", "It803"]);
    for (field, raw, taken) in [
        (b"CNTO", ARROW, true),
        (b"CNAM", ITEM, true),
        (b"CNAM", KEYWORD, false),
        (b"BNAM", KEYWORD, true),
        (b"BNAM", ITEM, false),
    ] {
        let checked = validate_reference_target(&f.root, &f.source, *field, raw, &cancel);
        assert_eq!(checked.is_ok(), taken, "{field:?} {raw:X}");
    }
}
