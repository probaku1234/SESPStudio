use super::*;
use crate::draft_export::backups::{RestoredAs, differences};

pub(crate) type Record<'a> = (&'a [u8; 4], u32, u32, Vec<Vec<u8>>);

pub(crate) fn sub(signature: &[u8; 4], value: &[u8]) -> Vec<u8> {
    let mut out = signature.to_vec();
    out.extend((value.len() as u16).to_le_bytes());
    out.extend(value);
    out
}

pub(crate) fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|it| it.to_le_bytes()).collect()
}

pub(crate) fn string(signature: &[u8; 4], value: &str) -> Vec<u8> {
    sub(signature, format!("{value}\0").as_bytes())
}

pub(crate) fn plugin(flags: u32, masters: &[&str], records: &[Record]) -> Vec<u8> {
    let raw = |signature: &[u8; 4], id: u32, flags: u32, fields: &[Vec<u8>]| {
        let data = fields.concat();
        let mut out = signature.to_vec();
        out.extend(words(&[data.len() as u32, flags, id, 0, 44]));
        out.extend(data);
        out
    };
    let mut header = vec![sub(b"HEDR", &[0; 12])];
    for master in masters {
        header.push(string(b"MAST", master));
        header.push(sub(b"DATA", &[0; 8]));
    }
    let mut out = raw(b"TES4", 0, flags, &header);
    for (signature, id, flags, fields) in records {
        out.extend(raw(signature, *id, *flags, fields));
    }
    out
}

/// Every changed value as `field: now → then`, one list for each changed record.
fn compared(now: &[u8], then: &[u8]) -> Vec<(Vec<String>, usize)> {
    let root = tempfile::tempdir().unwrap();
    let keywords = [
        (b"KYWD", 0x900, 0, vec![string(b"EDID", "ArmorLight")]),
        (b"KYWD", 0x901, 0, vec![string(b"EDID", "ArmorHeavy")]),
    ];
    std::fs::write(root.path().join("a.esm"), plugin(1, &[], &keywords)).unwrap();
    let go = AtomicBool::new(false);
    let now = Version::read("my.esp", now, &go).unwrap();
    let then = Version::read("my.esp", then, &go).unwrap();
    let mut differ = Differ {
        root: root.path(),
        now: Side::new(&now, &go).unwrap(),
        then: Side::new(&then, &go).unwrap(),
    };
    let found = differences(&now, &then, &go).unwrap().into_iter();
    let found = found.filter(|it| it.0 == RestoredAs::Changed);
    let found = found.map(|(_, key, _)| differ.values(&key, &go).unwrap());
    let found = found.collect();
    let records = differ.in_words(found, &go).unwrap().into_iter();
    records
        .map(|(values, more)| {
            let values = values.iter();
            let values = values.map(|it| format!("{}: {} → {}", it.field, it.now, it.then));
            (values.collect(), more)
        })
        .collect()
}

/// The changed values of a single record.
fn between(signature: &[u8; 4], now: &[Vec<u8>], then: &[Vec<u8>]) -> Vec<String> {
    let of = |fields: &[Vec<u8>]| {
        let addon = |id, name: &str| (b"ARMA", id, 0, vec![string(b"EDID", name)]);
        let records = [
            (signature, 0x0100_0800, 0, fields.to_vec()),
            addon(0x0100_0801, "AddonA"),
            addon(0x0100_0802, "AddonB"),
        ];
        plugin(0, &["a.esm"], &records)
    };
    let mut found = compared(&of(now), &of(then));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1, 0);
    found.remove(0).0
}

pub(crate) fn data(value: u32, weight: f32) -> Vec<u8> {
    sub(b"DATA", &words(&[value, weight.to_bits()]))
}

#[test]
fn only_the_values_that_differ_are_listed() {
    let now = [
        string(b"EDID", "Body"),
        string(b"FULL", "Body test"),
        string(b"MOD2", "a\\b.nif"),
        data(50, 2.5),
    ];
    let then = [
        string(b"EDID", "Body"),
        string(b"FULL", ""),
        data(50, 4.),
        sub(b"ETYP", &words(&[0])),
    ];
    let expected = [
        "Name: Body test → (empty)",
        "Male world model: a\\b.nif → (none)",
        "Value and weight · Weight: 2.5 → 4",
    ];
    let found = between(b"ARMO", &now, &then);
    assert_eq!(found[..3], expected);
    // A field that is only described well enough to be shown is read too.
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(found[3].contains("(none) → "), "{found:?}");
    // A field without a readable form is not left out.
    let now = [string(b"EDID", "Body"), sub(b"XXXA", &[1, 2])];
    let then = [string(b"EDID", "Body"), sub(b"XXXA", &[1, 3])];
    let found = between(b"ARMO", &now, &then);
    assert!(
        found.len() == 1 && found[0].starts_with("XXXA"),
        "{found:?}"
    );
}

#[test]
fn bytes_that_a_shown_layout_does_not_name_are_still_reported() {
    // Object bounds of a type that is only shown: the same names, other bytes.
    let now = [string(b"EDID", "Arrow"), sub(b"YNAM", &words(&[0x900]))];
    let then = [string(b"EDID", "Arrow"), sub(b"YNAM", &words(&[0x901]))];
    assert_eq!(between(b"AMMO", &now, &then).len(), 1);
}

#[test]
fn lists_show_what_is_taken_out_and_put_in() {
    let link = |signature, raw| sub(signature, &words(&[raw]));
    let keywords = |raw: &[u32]| {
        let count = sub(b"KSIZ", &words(&[raw.len() as u32]));
        [count, sub(b"KWDA", &words(raw))].concat()
    };
    let armor = |list: &[u32], addons: &[u32]| {
        let addons = addons.iter().map(|raw| link(b"MODL", *raw));
        std::iter::once(keywords(list))
            .chain(addons)
            .collect::<Vec<_>>()
    };
    let now = armor(&[0x900, 0x777], &[0x0100_0801, 0x0100_0802]);
    let then = armor(&[0x901, 0x777], &[0x0100_0802]);
    let expected = [
        "Keywords: ArmorLight [000900] → (none)",
        "Keywords: (none) → ArmorHeavy [000901]",
        "Armature: AddonA [000801] → (none)",
    ];
    assert_eq!(between(b"ARMO", &now, &then), expected);

    let order = "Keywords: (same entries) → (in another order)";
    let turned = armor(&[0x777, 0x900], &[]);
    assert_eq!(
        between(b"ARMO", &armor(&[0x900, 0x777], &[]), &turned),
        [order]
    );
    let turned = armor(&[], &[0x0100_0802, 0x0100_0801]);
    let found = between(b"ARMO", &armor(&[], &[0x0100_0801, 0x0100_0802]), &turned);
    assert_eq!(found, ["Armature: (same entries) → (in another order)"]);
    // Without a name, the plugin says where a record is.
    let found = between(b"ARMO", &armor(&[0x777], &[]), &armor(&[0x0900_0777], &[]));
    assert_eq!(found[0], "Keywords: a.esm 000777 → (none)");
    assert!(found[1].contains("09000777 (names a master"), "{found:?}");
    assert_eq!(
        between(b"ARMO", &[link(b"RNAM", 0)], &[link(b"RNAM", 0x19)]),
        ["Race: None → a.esm 000019"]
    );
}

#[test]
fn texture_entries_are_matched_by_shape() {
    let textures = |entries: &[(&str, u32, u32)]| {
        let mut out = words(&[entries.len() as u32]);
        for (name, texture, index) in entries {
            out.extend(words(&[name.len() as u32]));
            out.extend(name.as_bytes());
            out.extend(words(&[*texture, *index]));
        }
        [sub(b"MO3S", &out)]
    };
    let now = textures(&[("Top", 0x0100_0801, 0), ("Belt", 0x0100_0801, 1)]);
    let then = textures(&[("Belt", 0x0100_0802, 1)]);
    assert_eq!(
        between(b"ARMA", &now, &then),
        [
            "Female alternate texture · Top, 3D index 0: AddonA [000801] → (none)",
            "Female alternate texture · Belt, 3D index 1: AddonA [000801] → AddonB [000802]",
        ]
    );
}

#[test]
fn long_texts_begin_near_the_difference_and_bytes_at_it() {
    let long = |end: &str| [string(b"DESC", &format!("{}{end}", "same ".repeat(60)))];
    let found = between(b"ARMO", &long("old"), &long(&"new ".repeat(60)));
    assert!(found[0].contains("same old → …"), "{found:?}");
    assert!(found[0].ends_with("new…") || found[0].ends_with('…'));
    assert!(found[0].chars().count() < 2 * LONG_TEXT + 60);

    let bytes = |last: &[u8]| [sub(b"XXYY", &[&[1, 2, 3][..], last].concat())];
    assert_eq!(
        between(b"ARMO", &bytes(&[4]), &bytes(&[])),
        ["XXYY: 4 bytes, from byte 4: 04 → 3 bytes"]
    );
    let found = between(b"ARMO", &bytes(&[4]), &bytes(&[9; 17]));
    assert!(found[0].ends_with("09 …"), "{found:?}");
    // Text that differs only in what cannot be shown.
    let name = |tail: &[u8]| [sub(b"FULL", &[b"A\0", tail].concat())];
    let found = between(b"ARMO", &name(&[1]), &name(&[2]));
    assert_eq!(
        found,
        ["Name: 3 bytes, from byte 3: 01 → 3 bytes, from byte 3: 02"]
    );
}

#[test]
fn other_masters_and_flags_are_told_apart_from_values() {
    let armor = |flags, slot: u32, keyword: u32, name: Vec<u8>| {
        let fields = vec![name, sub(b"KWDA", &words(&[slot << 24 | keyword]))];
        vec![(b"ARMO", 0x0200_0800u32, flags, fields)]
    };
    let name = || string(b"FULL", "A");
    let now = plugin(0, &["a.esm", "b.esm"], &armor(0, 0, 0x900, name()));
    let then = plugin(0, &["b.esm", "a.esm"], &armor(0, 1, 0x900, name()));
    // The keyword is the same one, written in another way.
    assert_eq!(compared(&now, &then), [(vec![], 0)]);
    let then = plugin(0, &["b.esm", "a.esm"], &armor(4, 0, 0x900, name()));
    let expected = [
        "Record flags: 0x0 → 0x4",
        "Keywords: ArmorLight [000900] → (none)",
        "Keywords: (none) → b.esm 000900",
    ];
    assert_eq!(compared(&now, &then)[0].0, expected);

    // Names in a localized plugin are numbers, and a broken record says so.
    let id = |id| sub(b"FULL", &words(&[id]));
    let now = plugin(0x80, &["a.esm", "b.esm"], &armor(0, 0, 0x900, id(1)));
    let then = plugin(0x80, &["a.esm", "b.esm"], &armor(0, 0, 0x900, id(2)));
    let expected = ["Name: text number 00000001 → text number 00000002"];
    assert_eq!(compared(&now, &then)[0].0, expected);
    let broken = plugin(0x80, &["a.esm", "b.esm"], &armor(0x4_0000, 0, 0x900, id(2)));
    let found = compared(&now, &broken);
    assert_eq!(found[0].0[1], "Contents: cannot be read → cannot be read");
}

#[test]
fn flags_and_choices_are_shown_by_name() {
    let body = |slots, kind| [sub(b"BOD2", &words(&[slots, kind]))];
    let found = between(b"ARMO", &body(0, 2), &body(1 << 2 | 1 << 3, 77));
    assert!(
        found[0].ends_with(": None → 32 - Body, 33 - Hands"),
        "{found:?}"
    );
    assert!(
        found[1].contains("Clothing → unknown value 77"),
        "{found:?}"
    );
    let count = |count| [sub(b"KSIZ", &words(&[count]))];
    let found = between(b"ARMO", &count(1), &count(2));
    assert_eq!(found, ["Keyword count: 1 → 2"]);
}

#[test]
fn long_lists_are_cut_and_counted() {
    let armors = |value: u32| {
        let keywords: Vec<_> = (1..=60).map(|it| value + it).collect();
        let fields = vec![sub(b"KWDA", &words(&keywords))];
        let armors = (0..6).map(|at| (b"ARMO", 0x0100_0800 + at, 0, fields.clone()));
        plugin(0, &["a.esm"], &armors.collect::<Vec<_>>())
    };
    let found = compared(&armors(0x1000), &armors(0x2000));
    assert!(found.iter().all(|it| (it.0.len(), it.1) == (50, 70)));
    let fields = |value| vec![data(value, 1.)];
    let many = |value| {
        let armors = (0..502).map(|at| (b"ARMO", 0x0100_0800 + at, 0, fields(value)));
        plugin(0, &["a.esm"], &armors.collect::<Vec<_>>())
    };
    let found = compared(&many(1), &many(2));
    assert_eq!((found[499].0.len(), found[499].1), (1, 0));
    assert_eq!((found[500].0.len(), found[500].1), (0, 1));
}
