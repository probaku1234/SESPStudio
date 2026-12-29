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
const FACTION: u32 = 0x801;
const OTHER_FACTION: u32 = 0x802;
const SPELL: u32 = 0x803;
const ITEM: u32 = 0x804;
const OTHER_ITEM: u32 = 0x805;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    output: PathBuf,
    source: DraftSource,
}

/// A master with factions, a spell and items, and one NPC in a plugin built from `fields`.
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
        b"FACT",
        &[named(b"FACT", FACTION), named(b"FACT", OTHER_FACTION)],
    ));
    master.extend(group(b"SPEL", &[named(b"SPEL", SPELL)]));
    master.extend(group(
        b"MISC",
        &[named(b"MISC", ITEM), named(b"MISC", OTHER_ITEM)],
    ));
    fs::write(root.join("Base.esm"), master).unwrap();
    let mut plugin = record(b"TES4", 0, &sub(b"MAST", b"Base.esm\0"));
    plugin.extend(group(
        b"NPC_",
        &[record(b"NPC_", 0x0100_0900, &fields.concat())],
    ));
    fs::write(root.join("Forge.esp"), plugin).unwrap();
    let cancel = AtomicBool::new(false);
    let summary = crate::inspect_plugin(&root, "Forge.esp", &cancel).unwrap();
    let location = summary.types[0].records[0].clone();
    let (_, context) =
        inspect_record_with_context(&root, "Forge.esp", *b"NPC_", &location).unwrap();
    Fixture {
        _dir: dir,
        root,
        output,
        source: DraftSource {
            plugin: context,
            signature: *b"NPC_",
            location,
        },
    }
}

fn read(f: &Fixture, kind: ListKind) -> io::Result<RunSnapshot> {
    let record = open_record(&f.root, &f.source, &AtomicBool::new(false))?;
    run_snapshot(f.source.clone(), kind, &record.details)
}

fn change(
    f: &Fixture,
    workspace: &mut DraftWorkspace,
    kind: ListKind,
    change: RunChange,
) -> io::Result<()> {
    let snapshot = read(f, kind)?;
    let drafted = workspace
        .get_run(&snapshot)
        .map(|edit| edit.entries.clone());
    let proposal = preview_run(
        &f.root,
        workspace.revision(),
        &snapshot,
        drafted,
        change,
        &AtomicBool::new(false),
    )?;
    workspace.set_run(proposal)
}

fn entry(signature: &[u8; 4], form: u32, rest: &[u8]) -> Vec<u8> {
    sub(signature, &[&form.to_le_bytes()[..], rest].concat())
}

fn usual() -> Vec<Vec<u8>> {
    vec![
        sub(b"EDID", b"Guard\0"),
        sub(b"ACBS", &[0; 24]),
        entry(b"SNAM", FACTION, &[0xFF, 0, 0, 0]),
        sub(b"RNAM", &[0; 4]),
        sub(b"COCT", &1u32.to_le_bytes()),
        entry(b"CNTO", ITEM, &3i32.to_le_bytes()),
        sub(b"COED", &[7; 12]),
        sub(b"AIDT", &[0; 20]),
    ]
}

/// What the saved copy has of each subrecord of the NPC.
fn saved(f: &Fixture, workspace: &DraftWorkspace) -> Vec<(String, Vec<u8>)> {
    let cancel = AtomicBool::new(false);
    let request = workspace.export_request("Forge.esp").unwrap();
    let plan = prepare_export(&f.root, &request, &cancel).unwrap();
    let path = f.output.join("Forge.esp");
    write_copy(&f.root, &plan, workspace.revision(), &path, &cancel).unwrap();
    let bytes = fs::read(path).unwrap();
    // The one record: its header starts at the only "NPC_" followed by a size and no label.
    let at = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, four)| four == b"NPC_")
        .map(|(at, _)| at)
        .next_back()
        .unwrap();
    let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
    let mut payload = &bytes[at + 24..at + 24 + size];
    let mut result = Vec::new();
    while !payload.is_empty() {
        let size = usize::from(u16::from_le_bytes(payload[4..6].try_into().unwrap()));
        let name = String::from_utf8_lossy(&payload[..4]).into_owned();
        result.push((name, payload[6..6 + size].to_vec()));
        payload = &payload[6 + size..];
    }
    result
}

#[test]
fn reads_each_list_with_its_numbers_and_owner_data() {
    let f = fixture(&usual());
    let factions = read(&f, ListKind::Factions).unwrap().entries.0;
    assert_eq!(factions.len(), 1);
    assert_eq!(factions[0].form(), FACTION);
    assert_eq!(factions[0].number(ListKind::Factions), Some(-1));
    assert!(read(&f, ListKind::Spells).unwrap().entries.0.is_empty());
    let items = read(&f, ListKind::Items).unwrap().entries.0;
    assert_eq!(items[0].number(ListKind::Items), Some(3));
    assert_eq!(items[0].number(ListKind::Spells), None);
    assert_eq!(items[0].extra, Some(vec![7; 12]));
    assert!(lists_of(*b"WEAP").is_empty());
}

#[test]
fn changes_every_list_and_saves_it_where_it_belongs() {
    let f = fixture(&usual());
    let mut workspace = DraftWorkspace::default();
    let list = ListKind::Factions;
    change(&f, &mut workspace, list, RunChange::Add(OTHER_FACTION)).unwrap();
    change(&f, &mut workspace, list, RunChange::Number(1, 127)).unwrap();
    change(&f, &mut workspace, ListKind::Spells, RunChange::Add(SPELL)).unwrap();
    let list = ListKind::Items;
    change(&f, &mut workspace, list, RunChange::Replace(0, OTHER_ITEM)).unwrap();
    change(&f, &mut workspace, list, RunChange::Add(ITEM)).unwrap();
    change(&f, &mut workspace, list, RunChange::Number(1, 9)).unwrap();
    let fields = saved(&f, &workspace);
    let names: Vec<_> = fields.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "EDID", "ACBS", "SNAM", "SNAM", "RNAM", "SPCT", "SPLO", "COCT", "CNTO", "COED", "CNTO",
            "AIDT"
        ]
    );
    let value = |at: usize| fields[at].1.clone();
    assert_eq!(
        value(3),
        [&OTHER_FACTION.to_le_bytes()[..], &[127, 0, 0, 0]].concat()
    );
    assert_eq!(value(6), SPELL.to_le_bytes());
    assert_eq!(value(7), 2u32.to_le_bytes());
    assert_eq!(
        value(8),
        [OTHER_ITEM.to_le_bytes(), 3u32.to_le_bytes()].concat()
    );
    assert_eq!(value(9), [7; 12]);
    assert_eq!(value(10), [ITEM.to_le_bytes(), 9u32.to_le_bytes()].concat());
}

#[test]
fn a_list_back_to_the_files_has_no_draft_and_can_be_undone() {
    let f = fixture(&usual());
    let mut workspace = DraftWorkspace::default();
    let list = ListKind::Items;
    let snapshot = read(&f, list).unwrap();
    assert!(!workspace.discard_run(&snapshot).unwrap());
    change(&f, &mut workspace, list, RunChange::Number(0, 5)).unwrap();
    assert!(workspace.get_run(&snapshot).is_some());
    change(&f, &mut workspace, list, RunChange::Number(0, 3)).unwrap();
    assert!(workspace.get_run(&snapshot).is_none());
    // Setting what is already there is no step.
    let revision = workspace.revision();
    change(&f, &mut workspace, list, RunChange::Number(0, 3)).unwrap();
    assert_eq!(workspace.revision(), revision);
    change(&f, &mut workspace, list, RunChange::Remove(0)).unwrap();
    let edit = workspace.get_run(&snapshot).unwrap().clone();
    assert!(open_run_draft(&f.root, &edit, &AtomicBool::new(false)).is_ok());
    assert!(workspace.discard_run(&snapshot).unwrap());
    assert!(workspace.get_run(&snapshot).is_none());
}

#[test]
fn refuses_what_the_game_could_not_use() {
    let f = fixture(&usual());
    let mut workspace = DraftWorkspace::default();
    let mut refused = |list, what| {
        change(&f, &mut workspace, list, what)
            .unwrap_err()
            .to_string()
    };
    let (factions, items) = (ListKind::Factions, ListKind::Items);
    let already = "the record is already in the list";
    assert_eq!(refused(factions, RunChange::Add(FACTION)), already);
    let gone = "the entry is no longer in the list";
    assert_eq!(refused(factions, RunChange::Remove(1)), gone);
    assert_eq!(refused(factions, RunChange::Replace(1, FACTION)), gone);
    assert_eq!(refused(factions, RunChange::Number(1, 0)), gone);
    let rank = "a rank is from -128 to 127";
    assert_eq!(refused(factions, RunChange::Number(0, 128)), rank);
    let few = "a count is at least 1";
    assert_eq!(refused(items, RunChange::Number(0, 0)), few);
    // A record of the wrong kind, and one that no file has.
    assert!(!refused(factions, RunChange::Add(ITEM)).is_empty());
    assert!(!refused(items, RunChange::Add(SPELL)).is_empty());
    assert!(!refused(items, RunChange::Add(0x999)).is_empty());
    assert_eq!(workspace.revision(), 0);

    change(&f, &mut workspace, ListKind::Spells, RunChange::Add(SPELL)).unwrap();
    let spells = read(&f, ListKind::Spells).unwrap();
    let drafted = workspace.get_run(&spells).unwrap().entries.clone();
    let cancel = AtomicBool::new(false);
    let number = RunChange::Number(0, 1);
    let error = preview_run(&f.root, 0, &spells, Some(drafted), number, &cancel).unwrap_err();
    assert_eq!(error.to_string(), "this list has no numbers");

    let full = Run((0..128)
        .map(|form| RunEntry {
            bytes: u32::to_le_bytes(form).to_vec(),
            extra: None,
        })
        .collect());
    let add = RunChange::Add(SPELL);
    let error = preview_run(&f.root, 0, &spells, Some(full), add, &cancel).unwrap_err();
    assert_eq!(error.to_string(), "a list can have at most 128 entries");
}

#[test]
fn refuses_stale_work() {
    let f = fixture(&usual());
    let cancel = AtomicBool::new(false);
    let mut workspace = DraftWorkspace::default();
    let snapshot = read(&f, ListKind::Items).unwrap();
    let remove = RunChange::Remove(0);
    let late = preview_run(&f.root, 7, &snapshot, None, remove, &cancel).unwrap();
    assert!(workspace.set_run(late).is_err());
    let mut other = snapshot.clone();
    other.entries.0.clear();
    assert!(preview_run(&f.root, 0, &other, None, remove, &cancel).is_err());
    let edit = RunEdit {
        snapshot: other,
        entries: Run(Vec::new()),
    };
    assert!(open_run_draft(&f.root, &edit, &cancel).is_err());
}

#[test]
fn leaves_alone_a_list_stored_in_an_unexpected_way() {
    let item = entry(b"CNTO", ITEM, &3i32.to_le_bytes());
    let count = |value: u32| sub(b"COCT", &value.to_le_bytes());
    let cases = [
        // No count, a wrong count, a short entry, owner data with no item, a list in pieces.
        vec![item.clone()],
        vec![count(2), item.clone()],
        vec![count(1), sub(b"CNTO", &[0; 4])],
        vec![sub(b"COED", &[7; 12]), count(1), item.clone()],
        vec![count(2), item.clone(), sub(b"AIDT", &[0; 20]), item.clone()],
    ];
    for fields in cases {
        let f = fixture(&fields);
        let error = read(&f, ListKind::Items).unwrap_err();
        assert_eq!(
            error.to_string(),
            "this list is stored in a way that cannot be changed"
        );
    }
    let f = fixture(&usual());
    let record = open_record(&f.root, &f.source, &AtomicBool::new(false)).unwrap();
    let mut source = f.source.clone();
    source.signature = *b"WEAP";
    assert!(run_snapshot(source, ListKind::Items, &record.details).is_err());
}

#[test]
fn addon_and_race_lists_hold_one_link_each() {
    assert_eq!(lists_of(*b"ARMO"), [ListKind::Armature]);
    assert_eq!(lists_of(*b"ARMA"), [ListKind::Races]);
    assert_eq!(link_run(*b"ARMO", *b"MODL"), Some(ListKind::Armature));
    assert_eq!(link_run(*b"ARMA", *b"MODL"), Some(ListKind::Races));
    assert_eq!(link_run(*b"ARMA", *b"RNAM"), None);
    assert_eq!(link_run(*b"NPC_", *b"SNAM"), None);
    for kind in [ListKind::Armature, ListKind::Races] {
        let empty = Run(Vec::new());
        assert_eq!(empty.encode(kind), []);
        let one = empty.changed(kind, RunChange::Add(0x801)).unwrap();
        assert_eq!(
            one.encode(kind),
            [(*b"MODL", 0x801u32.to_le_bytes().to_vec())]
        );
        assert_eq!(one.0[0].number(kind), None);
        assert!(one.changed(kind, RunChange::Number(0, 1)).is_err());
        assert!(one.changed(kind, RunChange::Add(0x801)).is_err());
        assert_eq!(one.changed(kind, RunChange::Remove(0)).unwrap(), empty);
    }
    assert_eq!(ListKind::Armature.before(), [*b"DATA", *b"DNAM", *b"TNAM"]);
    assert_eq!(ListKind::Races.before(), [*b"SNDD", *b"ONAM"]);
}
