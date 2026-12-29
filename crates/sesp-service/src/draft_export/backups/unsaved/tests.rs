use super::*;
use crate::draft_export::backups::values::tests::{Record, data, plugin, string, sub, words};
use crate::session::{Content, discard_session, swap};

const ARMOR: u32 = 0x0100_0800;

fn armor(name: &str, weight: f32, addons: &[u32]) -> Vec<Vec<u8>> {
    let mut fields = vec![string(b"EDID", "Body"), string(b"FULL", name)];
    fields.extend(addons.iter().map(|raw| sub(b"MODL", &words(&[*raw]))));
    fields.push(data(1, weight));
    fields
}

/// Compare a record of the session's version with the file's version.
fn compare(
    file: Option<&[u8]>,
    session: &[u8],
    signature: &[u8; 4],
    id: u32,
) -> Option<UnsavedFields> {
    let root = tempfile::tempdir().unwrap();
    let go = AtomicBool::new(false);
    let base = file.map(|file| file.into());
    let content = Content::new("my.esp", session, base, Default::default());
    swap(root.path(), "my.esp", None, Some(content)).unwrap();
    let version = Version::read("my.esp", session, &go).unwrap();
    let node = version.nodes.iter().find(|node| {
        matches!(node.header, NodeHeader::Record { signature: found, form_id, .. }
            if found == *signature && form_id == id)
    });
    let location = RecordLocation {
        raw_form_id: id,
        offset: node.unwrap().offset,
        flags: 0,
    };
    let read = |location: &RecordLocation| {
        unsaved_fields(root.path(), "my.esp", *signature, location, &go).unwrap()
    };
    let moved = RecordLocation {
        offset: 1,
        ..location.clone()
    };
    assert_eq!(read(&moved), None);
    let found = read(&location);
    discard_session(root.path());
    assert_eq!(read(&location), None);
    found
}

#[test]
fn fields_that_the_file_does_not_have_are_found() {
    let of = |masters: &[&str], id, fields| {
        let records: [Record; 1] = [(b"ARMO", id, 0, fields)];
        plugin(0, masters, &records)
    };
    let file = of(&["a.esm"], ARMOR, armor("Old", 4., &[0x801, 0x802]));
    let now = of(&["a.esm"], ARMOR, armor("New", 4., &[0x802]));
    let found = compare(Some(&file), &now, b"ARMO", ARMOR).unwrap();
    // The addon that stays is not marked, although it moved up.
    assert_eq!(found.rows, [(1, Some(b"Old\0".to_vec()))].into());
    assert_eq!(found.removed, [*b"MODL"]);
    // The other way around, the addon is new.
    let found = compare(Some(&now), &file, b"ARMO", ARMOR).unwrap();
    let expected = [(1, Some(b"New\0".to_vec())), (2, None)];
    assert_eq!(found.rows, expected.into());

    let mut short = armor("Old", 4., &[0x801, 0x802]);
    short.remove(1);
    let found = compare(Some(&file), &of(&["a.esm"], ARMOR, short), b"ARMO", ARMOR);
    assert_eq!(found.unwrap().removed, [*b"FULL"]);

    // Another master list writes the same links in another way.
    let addons = [0x0100_0801, 0x0100_0802];
    let moved = of(&["b.esm", "a.esm"], 0x0200_0800, armor("Old", 4., &addons));
    let found = compare(Some(&file), &moved, b"ARMO", 0x0200_0800);
    assert_eq!(found, Some(UnsavedFields::default()));
    // That is a change of the header.
    let found = compare(Some(&file), &moved, b"TES4", 0).unwrap();
    assert!(found.rows.len() == 2 && found.rows.values().all(Option::is_none));

    // Nothing to compare with: another ID, another type, and a plugin without a file.
    let other = of(&["a.esm"], 0x0100_0900, armor("Old", 4., &[]));
    assert_eq!(compare(Some(&other), &now, b"ARMO", ARMOR), None);
    let records: [Record; 1] = [(b"ARMA", ARMOR, 0, armor("Old", 4., &[]))];
    let other = plugin(0, &["a.esm"], &records);
    assert_eq!(compare(Some(&other), &now, b"ARMO", ARMOR), None);
    assert_eq!(compare(None, &now, b"ARMO", ARMOR), None);
}
