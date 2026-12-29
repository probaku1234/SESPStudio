use super::*;
use crate::draft_export::{prepare_export, write_copy};
use std::{fs, io::Cursor, path::PathBuf};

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
fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}
fn bounds(values: [i16; 6]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    output: PathBuf,
    source: DraftSource,
}

/// A master with three keywords and one plugin armor built from `armor_fields`.
fn fixture(armor_fields: &[Vec<u8>]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Data");
    let output = dir.path().join("Output");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&output).unwrap();
    let keywords: Vec<_> = (0x801..0x804)
        .map(|id| record(b"KYWD", id, &sub(b"EDID", format!("Kw{id:X}\0").as_bytes())))
        .collect();
    let mut master = record(b"TES4", 0, &[]);
    master.extend(group(b"KYWD", &keywords));
    fs::write(root.join("Base.esm"), master).unwrap();
    let mut plugin = record(b"TES4", 0, &sub(b"MAST", b"Base.esm\0"));
    plugin.extend(group(
        b"ARMO",
        &[record(b"ARMO", 0x0100_0800, &armor_fields.concat())],
    ));
    fs::write(root.join("Outfit.esp"), plugin).unwrap();
    let cancel = AtomicBool::new(false);
    let summary = crate::inspect_plugin(&root, "Outfit.esp", &cancel).unwrap();
    let location = summary.types[0].records[0].clone();
    let (_, context) =
        inspect_record_with_context(&root, "Outfit.esp", *b"ARMO", &location).unwrap();
    Fixture {
        _dir: dir,
        root,
        output,
        source: DraftSource {
            plugin: context,
            signature: *b"ARMO",
            location,
        },
    }
}
/// An outfit record in place of the armor, listing three master records.
fn outfit(items: &[u32]) -> Fixture {
    let mut fixture = fixture(&[sub(b"EDID", b"Unused\0")]);
    let pieces: Vec<_> = (0x801..0x804)
        .map(|id| {
            record(
                b"ARMO",
                id,
                &sub(b"EDID", format!("Piece{id:X}\0").as_bytes()),
            )
        })
        .collect();
    let mut master = record(b"TES4", 0, &[]);
    master.extend(group(b"ARMO", &pieces));
    fs::write(fixture.root.join("Base.esm"), master).unwrap();
    let fields = [sub(b"EDID", b"Guard\0"), sub(b"INAM", &words(items))].concat();
    let mut plugin = record(b"TES4", 0, &sub(b"MAST", b"Base.esm\0"));
    plugin.extend(group(b"OTFT", &[record(b"OTFT", 0x0100_0800, &fields)]));
    fs::write(fixture.root.join("Outfit.esp"), plugin).unwrap();
    let cancel = AtomicBool::new(false);
    let summary = crate::inspect_plugin(&fixture.root, "Outfit.esp", &cancel).unwrap();
    let location = summary.types[0].records[0].clone();
    let (_, context) =
        inspect_record_with_context(&fixture.root, "Outfit.esp", *b"OTFT", &location).unwrap();
    fixture.source = DraftSource {
        plugin: context,
        signature: *b"OTFT",
        location,
    };
    fixture
}
fn armor() -> Fixture {
    fixture(&[
        sub(b"EDID", b"Outfit\0"),
        sub(b"OBND", &bounds([-1, -2, -3, 4, 5, 6])),
        sub(b"KSIZ", &words(&[2])),
        sub(b"KWDA", &words(&[0x801, 0x802])),
        sub(b"DESC", b"Old words\0"),
        sub(b"UNKN", b"keep"),
    ])
}
fn details(fixture: &Fixture) -> RecordDetails {
    crate::inspect_record(
        &fixture.root,
        "Outfit.esp",
        *b"ARMO",
        &fixture.source.location,
    )
    .unwrap()
}
fn change(workspace: &mut DraftWorkspace, fixture: &Fixture, change: ListChange) {
    let cancel = AtomicBool::new(false);
    let snapshot = read_list(&fixture.root, &fixture.source, &cancel).unwrap();
    let proposal = workspace.propose_list(snapshot.clone(), change).unwrap();
    workspace.apply_list(&proposal, &snapshot).unwrap();
}
fn export(workspace: &DraftWorkspace, fixture: &Fixture, name: &str) -> RecordDetails {
    let cancel = AtomicBool::new(false);
    let request = workspace.export_request("Outfit.esp").unwrap();
    let plan = prepare_export(&fixture.root, &request, &cancel).unwrap();
    let directory = fixture.output.join(name);
    fs::create_dir(&directory).unwrap();
    let path = directory.join("Outfit.esp");
    write_copy(&fixture.root, &plan, workspace.revision(), &path, &cancel).unwrap();
    let bytes = fs::read(path).unwrap();
    let nodes = sesp_format::index_plugin(Cursor::new(&bytes), 10).unwrap();
    let node = nodes.last().unwrap();
    sesp_format::read_record_details(&bytes[node.offset as usize + 24..], &node.header).unwrap()
}

#[test]
fn adds_and_removes_keywords_with_a_matching_count_and_exports_a_copy() {
    let fixture = armor();
    let mut workspace = DraftWorkspace::default();
    change(&mut workspace, &fixture, ListChange::Add(0x803));
    let record = details(&fixture);
    let view = workspace
        .view_subrecord(&fixture.source, 2, &record)
        .unwrap();
    assert!(view.drafted);
    assert_eq!(&*view.bytes, words(&[3]));
    let view = workspace
        .view_subrecord(&fixture.source, 3, &record)
        .unwrap();
    assert_eq!(&*view.bytes, words(&[0x801, 0x802, 0x803]));
    let overlays = overlays_for_record(&workspace.snapshot(), &fixture.source, &record).unwrap();
    assert_eq!(overlays.len(), 2);

    let output = export(&workspace, &fixture, "added");
    assert_eq!(output.subrecord_bytes(2), Some(&words(&[3])[..]));
    assert_eq!(
        output.subrecord_bytes(3),
        Some(&words(&[0x801, 0x802, 0x803])[..])
    );
    assert_eq!(output.subrecord_bytes(5), Some(&b"keep"[..]));

    // Swapping one entry keeps the count, so only the list is rewritten.
    change(&mut workspace, &fixture, ListChange::Remove(0x801));
    assert_eq!(workspace.len(), 1);
    let output = export(&workspace, &fixture, "swapped");
    assert_eq!(output.subrecord_bytes(2), Some(&words(&[2])[..]));
    assert_eq!(output.subrecord_bytes(3), Some(&words(&[0x802, 0x803])[..]));

    assert!(workspace.undo().unwrap());
    assert!(workspace.undo().unwrap());
    assert!(workspace.is_empty());
    assert!(workspace.redo().unwrap());
    let cancel = AtomicBool::new(false);
    let snapshot = read_list(&fixture.root, &fixture.source, &cancel).unwrap();
    let edit = workspace.get_list(&snapshot).unwrap().clone();
    assert_eq!(edit.added(), [0x803]);
    assert_eq!(
        open_list_draft(&fixture.root, &edit, &cancel).unwrap().name,
        "Outfit.esp"
    );
    assert!(workspace.discard_list(&snapshot).unwrap());
    assert!(!workspace.discard_list(&snapshot).unwrap());
}

#[test]
fn returning_to_the_original_list_drops_the_draft() {
    let fixture = armor();
    let mut workspace = DraftWorkspace::default();
    change(&mut workspace, &fixture, ListChange::Add(0x803));
    change(&mut workspace, &fixture, ListChange::Remove(0x803));
    assert!(workspace.is_empty());
}

#[test]
fn rejects_invalid_keyword_changes_and_stale_proposals() {
    let fixture = armor();
    let cancel = AtomicBool::new(false);
    let mut workspace = DraftWorkspace::default();
    let snapshot = read_list(&fixture.root, &fixture.source, &cancel).unwrap();
    for invalid_change in [
        ListChange::Add(0x801),
        ListChange::Add(0),
        ListChange::Add(0x0200_0801),
        ListChange::Remove(0x803),
    ] {
        assert!(
            workspace
                .propose_list(snapshot.clone(), invalid_change)
                .is_err(),
            "{invalid_change:?}"
        );
    }
    let proposal = workspace
        .propose_list(snapshot.clone(), ListChange::Remove(0x801))
        .unwrap();
    change(&mut workspace, &fixture, ListChange::Remove(0x802));
    assert!(workspace.apply_list(&proposal, &snapshot).is_err());
    // Only one keyword is left.
    assert!(
        workspace
            .propose_list(snapshot.clone(), ListChange::Remove(0x801))
            .is_err()
    );
    let mut changed = snapshot.clone();
    changed.bytes = words(&[0x803]);
    assert!(
        workspace
            .propose_list(changed.clone(), ListChange::Add(0x802))
            .is_err()
    );
    let proposal = workspace
        .propose_list(snapshot.clone(), ListChange::Add(0x803))
        .unwrap();
    assert!(workspace.apply_list(&proposal, &changed).is_err());
    cancel.store(true, Ordering::Relaxed);
    assert!(read_list(&fixture.root, &fixture.source, &cancel).is_err());
}

#[test]
fn export_refuses_a_keyword_that_does_not_resolve() {
    let fixture = armor();
    let mut workspace = DraftWorkspace::default();
    change(&mut workspace, &fixture, ListChange::Add(0x8FF));
    let cancel = AtomicBool::new(false);
    let request = workspace.export_request("Outfit.esp").unwrap();
    assert!(prepare_export(&fixture.root, &request, &cancel).is_err());
}

#[test]
fn requires_one_consistent_keyword_pair() {
    let cancel = AtomicBool::new(false);
    let edid = sub(b"EDID", b"Outfit\0");
    let one = sub(b"KSIZ", &words(&[1]));
    let list = sub(b"KWDA", &words(&[0x801]));
    for fields in [
        vec![edid.clone()],
        vec![edid.clone(), one.clone()],
        vec![edid.clone(), list.clone()],
        vec![edid.clone(), one.clone(), list.clone(), list.clone()],
        vec![edid.clone(), sub(b"KSIZ", &words(&[2])), list.clone()],
        vec![edid.clone(), one.clone(), sub(b"KWDA", &[1, 2, 3])],
        vec![edid.clone(), one.clone(), sub(b"KWDA", &[])],
    ] {
        let fixture = fixture(&fields);
        assert!(read_list(&fixture.root, &fixture.source, &cancel).is_err());
    }
    let mut other = fixture(&[edid, one, list]);
    let armor_details = details(&other);
    other.source.signature = *b"ARMA";
    assert!(list_snapshot(other.source.clone(), &armor_details).is_err());
}

#[test]
fn drafts_signed_bounds_and_the_description_into_one_copy() {
    let fixture = armor();
    let record = details(&fixture);
    let mut workspace = DraftWorkspace::default();
    let numeric = numeric_snapshot(fixture.source.clone(), 1, &record).unwrap();
    for rejected in ["32768", "-32769", "1.5", ""] {
        assert!(
            workspace
                .propose_numeric(numeric.clone(), "X1", rejected)
                .is_err()
        );
    }
    let proposal = workspace
        .propose_numeric(numeric.clone(), "X1", "-32768")
        .unwrap();
    assert_eq!(proposal.before_display, "-1");
    workspace.apply_numeric(&proposal, &numeric).unwrap();

    let text = text_snapshot(fixture.source.clone(), 4, &record).unwrap();
    assert_eq!(text.field, "Description");
    assert_eq!(text_snapshot_value(&text).unwrap(), "Old words");
    let proposal = workspace
        .propose_text(text.clone(), "New words\nsecond line")
        .unwrap();
    workspace.apply_text(&proposal, &text).unwrap();

    let output = export(&workspace, &fixture, "fields");
    assert_eq!(
        output.subrecord_bytes(1),
        Some(&bounds([-32768, -2, -3, 4, 5, 6])[..])
    );
    assert_eq!(
        output.subrecord_bytes(4),
        Some(&b"New words\nsecond line\0"[..])
    );

    let mut localized = fixture.source.clone();
    localized.plugin.localized = true;
    assert!(text_snapshot(localized, 4, &record).is_err());
}

#[test]
fn suggests_and_names_keywords_from_the_master() {
    use crate::reference_search::{reference_labels, search_reference_suggestions};
    let fixture = armor();
    let cancel = AtomicBool::new(false);
    let found =
        search_reference_suggestions(&fixture.root, &fixture.source, *b"KWDA", "kw80", &cancel)
            .unwrap();
    assert!(!found.incomplete, "{:?}", found.failed_plugins);
    let raws: Vec<_> = found.matches.iter().map(|hit| hit.raw).collect();
    assert_eq!(raws, [0x801, 0x802, 0x803]);
    let labels = reference_labels(
        &fixture.root,
        &fixture.source,
        *b"KYWD",
        &[0x803, 0x8FF, 0x0900_0001, 0x801],
        &cancel,
    )
    .unwrap();
    assert_eq!(
        labels,
        [
            (0x803, Some("Kw803".into())),
            (0x8FF, None),
            (0x0900_0001, None),
            (0x801, Some("Kw801".into())),
        ]
    );
    cancel.store(true, Ordering::Relaxed);
    assert!(reference_labels(&fixture.root, &fixture.source, *b"KYWD", &[0x801], &cancel).is_err());
}

#[test]
fn outfit_items_are_added_swapped_and_removed_without_a_count() {
    let outfit = outfit(&[0x801, 0x802]);
    let snapshot = read_list(&outfit.root, &outfit.source, &AtomicBool::new(false)).unwrap();
    assert_eq!(snapshot.count_index, None);
    let mut workspace = DraftWorkspace::default();
    for change in [
        ListChange::Replace(0x801, 0x803),
        ListChange::Add(0x801),
        ListChange::Remove(0x802),
    ] {
        let proposal = workspace.propose_list(snapshot.clone(), change).unwrap();
        workspace.apply_list(&proposal, &snapshot).unwrap();
    }
    let drafted = &workspace.get_list(&snapshot).unwrap().bytes;
    assert_eq!(list_entries(drafted).unwrap(), [0x803, 0x801]);
    for change in [
        ListChange::Add(0x803),
        ListChange::Replace(0x803, 0x801),
        ListChange::Replace(0x802, 0x0100_0900),
        ListChange::Remove(0x802),
        ListChange::Add(0),
    ] {
        assert!(
            workspace.propose_list(snapshot.clone(), change).is_err(),
            "{change:?}"
        );
    }
    let saved = export(&workspace, &outfit, "swapped");
    assert_eq!(saved.subrecords.len(), 2);
    assert_eq!(saved.subrecord_bytes(1).unwrap(), words(&[0x803, 0x801]));
}

/// A plugin with one head part that has a type and the given extra parts, among three parts.
fn head_part(fields: &[Vec<u8>]) -> Fixture {
    let mut fixture = fixture(&[sub(b"EDID", b"Unused\0")]);
    let parts: Vec<_> = (0x801..0x804)
        .map(|id| {
            record(
                b"HDPT",
                id,
                &sub(b"EDID", format!("Part{id:X}\0").as_bytes()),
            )
        })
        .collect();
    let mut master = record(b"TES4", 0, &[]);
    master.extend(group(b"HDPT", &parts));
    fs::write(fixture.root.join("Base.esm"), master).unwrap();
    let mut plugin = record(b"TES4", 0, &sub(b"MAST", b"Base.esm\0"));
    plugin.extend(group(
        b"HDPT",
        &[record(b"HDPT", 0x0100_0800, &fields.concat())],
    ));
    fs::write(fixture.root.join("Outfit.esp"), plugin).unwrap();
    let cancel = AtomicBool::new(false);
    let summary = crate::inspect_plugin(&fixture.root, "Outfit.esp", &cancel).unwrap();
    let location = summary.types[0].records[0].clone();
    let (_, context) =
        inspect_record_with_context(&fixture.root, "Outfit.esp", *b"HDPT", &location).unwrap();
    fixture.source = DraftSource {
        plugin: context,
        signature: *b"HDPT",
        location,
    };
    fixture
}

fn signatures(record: &RecordDetails) -> Vec<String> {
    record
        .subrecords
        .iter()
        .map(|item| String::from_utf8_lossy(&item.signature).into_owned())
        .collect()
}

#[test]
fn extra_parts_are_added_from_none_swapped_and_removed() {
    let part = head_part(&[
        sub(b"EDID", b"Hair\0"),
        sub(b"PNAM", &words(&[3])),
        sub(b"RNAM", &words(&[0])),
    ]);
    let cancel = AtomicBool::new(false);
    let snapshot = read_list(&part.root, &part.source, &cancel).unwrap();
    assert_eq!(snapshot.list_index, 1);
    assert!(snapshot.bytes.is_empty());
    let mut workspace = DraftWorkspace::default();
    let step = |workspace: &mut DraftWorkspace, change| {
        let proposal = workspace.propose_list(snapshot.clone(), change).unwrap();
        workspace.apply_list(&proposal, &snapshot).unwrap();
    };
    step(&mut workspace, ListChange::Add(0x801));
    step(&mut workspace, ListChange::Add(0x802));
    let saved = export(&workspace, &part, "two");
    assert_eq!(signatures(&saved), ["EDID", "PNAM", "HNAM", "HNAM", "RNAM"]);
    assert_eq!(saved.subrecord_bytes(2), Some(&words(&[0x801])[..]));
    assert_eq!(saved.subrecord_bytes(3), Some(&words(&[0x802])[..]));

    // The type is changed too: it leads the parts, and both changes are written.
    let read =
        crate::inspect_record(&part.root, "Outfit.esp", *b"HDPT", &part.source.location).unwrap();
    let numbers = crate::draft::numeric_snapshot(part.source.clone(), 1, &read).unwrap();
    let proposal = workspace
        .propose_numeric(numbers.clone(), "Head part type", "4")
        .unwrap();
    workspace.apply_numeric(&proposal, &numbers).unwrap();
    let saved = export(&workspace, &part, "typed");
    assert_eq!(saved.subrecord_bytes(1), Some(&words(&[4])[..]));
    assert_eq!(saved.subrecords.len(), 5);
    // Comparing a record needs every subrecord in its place.
    let error = overlays_for_record(&workspace.snapshot(), &part.source, &read).unwrap_err();
    assert!(
        error.to_string().contains("save before comparing"),
        "{error}"
    );

    step(&mut workspace, ListChange::Remove(0x801));
    step(&mut workspace, ListChange::Remove(0x802));
    let saved = export(&workspace, &part, "none");
    assert_eq!(signatures(&saved), ["EDID", "PNAM", "RNAM"]);
    assert_eq!(saved.subrecord_bytes(1), Some(&words(&[4])[..]));
}

#[test]
fn an_extra_part_is_changed_only_through_a_sound_list() {
    let part = head_part(&[
        sub(b"EDID", b"Hair\0"),
        sub(b"PNAM", &words(&[3])),
        sub(b"HNAM", &words(&[0x801])),
    ]);
    let cancel = AtomicBool::new(false);
    let snapshot = read_list(&part.root, &part.source, &cancel).unwrap();
    let mut workspace = DraftWorkspace::default();
    // Itself, a part already listed, and nothing are refused.
    for change in [
        ListChange::Add(0x0100_0800),
        ListChange::Add(0x801),
        ListChange::Add(0),
    ] {
        assert!(
            workspace.propose_list(snapshot.clone(), change).is_err(),
            "{change:?}"
        );
    }
    let proposal = workspace
        .propose_list(snapshot.clone(), ListChange::Replace(0x801, 0x803))
        .unwrap();
    workspace.apply_list(&proposal, &snapshot).unwrap();
    let read =
        crate::inspect_record(&part.root, "Outfit.esp", *b"HDPT", &part.source.location).unwrap();
    let overlays = overlays_for_record(&workspace.snapshot(), &part.source, &read).unwrap();
    assert_eq!(overlays.len(), 1);
    let saved = export(&workspace, &part, "swapped");
    assert_eq!(saved.subrecord_bytes(2), Some(&words(&[0x803])[..]));
    assert!(crate::draft::numeric_snapshot(part.source.clone(), 2, &read).is_err());

    // Parts that are apart, or a record without a type, are left alone.
    for fields in [
        vec![
            sub(b"PNAM", &words(&[3])),
            sub(b"RNAM", &words(&[0])),
            sub(b"HNAM", &words(&[0x801])),
        ],
        vec![sub(b"PNAM", &words(&[3])), sub(b"HNAM", b"ab")],
        vec![sub(b"HNAM", &words(&[0x801]))],
    ] {
        let part = head_part(&fields);
        assert!(read_list(&part.root, &part.source, &cancel).is_err());
    }
}
