// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use super::*;
use std::collections::HashSet;

fn all() -> impl Iterator<Item = (&'static Record, &'static Subrecord)> {
    RECORDS.iter().flat_map(|record| {
        subrecords(record.members)
            .into_iter()
            .map(move |one| (record, one))
    })
}

#[test]
fn every_record_and_subrecord_is_described_once() {
    let mut records = HashSet::new();
    for record in RECORDS {
        assert!(records.insert(record.signature), "{record:?}");
        let mut seen = HashSet::new();
        for one in subrecords(record.members) {
            assert!(seen.insert(one.signature), "{:?}", one.signature);
        }
    }
}

#[test]
fn fields_fit_their_subrecord_and_flags_fit_their_field() {
    for (_, one) in all() {
        let Data::Struct { size, fields } = one.data else {
            continue;
        };
        let (Size::Exact(length) | Size::Prefix(length)) = size;
        for field in fields {
            let (width, names) = match field.kind {
                Kind::Unsigned8 => (1, None),
                Kind::Flags8(names) => (1, Some(names)),
                Kind::Signed16 | Kind::Unsigned16 => (2, None),
                Kind::Flags16(names) => (2, Some(names)),
                Kind::Flags32(names) => (4, Some(names)),
                _ => (4, None),
            };
            // A field may also begin where the shortest form of a record ends.
            let later = matches!(size, Size::Prefix(_)) && field.offset >= length;
            assert!(later || field.offset + width <= length, "{}", field.name);
            let mut used = 0;
            for (bit, _) in names.into_iter().flatten() {
                assert!(bit.is_power_of_two() && used & bit == 0);
                assert!(u64::from(*bit) < 1 << (width * 8));
                used |= bit;
            }
        }
    }
}

#[test]
fn targets_are_given_only_where_there_are_links_to_known_types() {
    for (_, one) in all() {
        let Some(target) = one.target else { continue };
        assert!(name(target).is_some());
        let linked = match one.data {
            Data::Links | Data::Link(_) | Data::AlternateTextures => true,
            Data::Struct { fields, .. } => fields
                .iter()
                .any(|field| matches!(field.kind, Kind::FormId)),
            _ => false,
        };
        assert!(linked, "{:?}", one.signature);
    }
}

#[test]
fn names_come_from_the_record_and_then_from_the_common_list() {
    assert_eq!(title(*b"ARMO", *b"MODL"), Some("Armature"));
    assert_eq!(title(*b"ARMO", *b"FULL"), Some("Name"));
    assert_eq!(title(*b"ZZZZ", *b"EDID"), Some("Editor ID"));
    assert_eq!(title(*b"ARMO", *b"ZZZZ"), None);
    assert!(subrecord(*b"ZZZZ", *b"EDID").is_none());
}

#[test]
fn a_model_path_knows_its_hashes_and_alternate_textures() {
    assert_eq!(
        model_companions(*b"ARMA", *b"MOD3"),
        Some((*b"MO3T", *b"MO3S"))
    );
    assert_eq!(
        model_companions(*b"ARMO", *b"MOD4"),
        Some((*b"MO4T", *b"MO4S"))
    );
    assert_eq!(model_companions(*b"ARMO", *b"MOD3"), None);
    assert_eq!(model_companions(*b"COBJ", *b"CNTO"), None);
    assert_eq!(model_companions(*b"ZZZZ", *b"MOD2"), None);
}

fn signatures(names: &[&str]) -> Vec<Signature> {
    names
        .iter()
        .map(|name| name.as_bytes().try_into().unwrap())
        .collect()
}

fn group(name: &'static str, children: Vec<Node>) -> Node {
    let repeats = !matches!(name, "once" | "Male world model" | "Female world model");
    Node::Group {
        name,
        repeats,
        children,
    }
}

#[test]
fn repeated_groups_start_again_at_their_first_subrecord() {
    let members = record(*b"CONT").unwrap().members;
    let got = arrange(
        members,
        &signatures(&["EDID", "CNTO", "COED", "CNTO", "CNTO", "COED", "FULL"]),
    );
    assert_eq!(
        got,
        vec![
            Node::One(0),
            group("Inventory", vec![Node::One(1), Node::One(2)]),
            group("Inventory", vec![Node::One(3)]),
            group("Inventory", vec![Node::One(4), Node::One(5)]),
            Node::One(6),
        ]
    );
}

#[test]
fn a_group_ends_at_what_it_already_holds_and_strays_stay_alone() {
    let members = record(*b"ARMA").unwrap().members;
    let got = arrange(
        members,
        &signatures(&["MOD2", "MO2T", "MO2T", "MOD3", "MO3S", "MO2S"]),
    );
    assert_eq!(
        got,
        vec![
            group("Male world model", vec![Node::One(0), Node::One(1)]),
            Node::One(2),
            group("Female world model", vec![Node::One(3), Node::One(4)]),
            Node::One(5),
        ]
    );
    assert!(arrange(members, &[]).is_empty());
}

const fn plain(signature: &[u8; 4]) -> Member {
    Member::One(Subrecord {
        signature: *signature,
        title: None,
        data: Data::Unknown,
        target: None,
        any_of: &[],
    })
}

const NESTED: &[Member] = &[Member::Group(Group {
    name: "stage",
    repeats: true,
    members: &[
        plain(b"STGE"),
        Member::Group(Group {
            name: "entry",
            repeats: true,
            members: &[plain(b"QSDT"), plain(b"CNAM")],
        }),
        Member::Group(Group {
            name: "once",
            repeats: false,
            members: &[plain(b"ONCE")],
        }),
    ],
})];

#[test]
fn groups_can_be_nested() {
    let got = arrange(
        NESTED,
        &signatures(&["STGE", "QSDT", "CNAM", "QSDT", "ONCE", "ONCE", "STGE"]),
    );
    assert_eq!(
        got,
        vec![
            group(
                "stage",
                vec![
                    Node::One(0),
                    group("entry", vec![Node::One(1), Node::One(2)]),
                    group("entry", vec![Node::One(3)]),
                    group("once", vec![Node::One(4)]),
                ]
            ),
            Node::One(5),
            group("stage", vec![Node::One(6)]),
        ]
    );
}

#[test]
fn a_group_that_begins_with_a_group_is_arranged() {
    const OUTER: &[Member] = &[Member::Group(Group {
        name: "outer",
        repeats: true,
        members: NESTED,
    })];
    let got = arrange(OUTER, &signatures(&["STGE", "QSDT"]));
    assert_eq!(
        got,
        vec![group(
            "outer",
            vec![group(
                "stage",
                vec![Node::One(0), group("entry", vec![Node::One(1)])]
            )]
        )]
    );
}

/// A group that stands only once, as it comes out of arranging.
fn once(name: &'static str, children: Vec<Node>) -> Node {
    Node::Group {
        name,
        repeats: false,
        children,
    }
}

/// MPAI and MPAV appear several times in one race group, each with its own meaning.
#[test]
fn a_member_listed_twice_stays_in_its_group() {
    const TWICE: &[Member] = &[Member::Group(Group {
        name: "morphs",
        repeats: false,
        members: &[
            plain(b"MPAI"),
            plain(b"NEXT"),
            plain(b"MPAI"),
            plain(b"NEXT"),
        ],
    })];
    let got = arrange(TWICE, &signatures(&["MPAI", "NEXT", "MPAI", "NEXT"]));
    assert_eq!(got, vec![once("morphs", (0..4).map(Node::One).collect())]);
}

/// Quest aliases and scene actions are one of several kinds, each with its own parts.
#[test]
fn a_choice_takes_whichever_alternative_starts() {
    const KINDS: &[Member] = &[Member::Group(Group {
        name: "alias",
        repeats: true,
        members: &[Member::Choice(&[
            Member::Group(Group {
                name: "reference",
                repeats: false,
                members: &[plain(b"ALST"), plain(b"ALED")],
            }),
            plain(b"ALLS"),
        ])],
    })];
    let got = arrange(KINDS, &signatures(&["ALST", "ALED", "ALLS", "ALST"]));
    let reference = |from| once("reference", vec![Node::One(from)]);
    assert_eq!(
        got,
        vec![
            group(
                "alias",
                vec![once("reference", vec![Node::One(0), Node::One(1)])]
            ),
            group("alias", vec![Node::One(2)]),
            group("alias", vec![reference(3)]),
        ]
    );
}

/// The game has a few packages with one part written twice. What follows must not be
/// taken for another part that begins with the same subrecord.
#[test]
fn a_stray_subrecord_does_not_move_what_follows_to_an_earlier_group() {
    const PARTS: &[Member] = &[
        Member::Group(Group {
            name: "data",
            repeats: false,
            members: &[plain(b"ANAM"), plain(b"CNAM")],
        }),
        Member::Group(Group {
            name: "tree",
            repeats: false,
            members: &[plain(b"ANAM"), plain(b"PFOR")],
        }),
    ];
    let got = arrange(
        PARTS,
        &signatures(&["ANAM", "CNAM", "ANAM", "PFOR", "PFOR", "ANAM"]),
    );
    assert_eq!(
        got,
        vec![
            once("data", vec![Node::One(0), Node::One(1)]),
            once("tree", vec![Node::One(2), Node::One(3)]),
            Node::One(4),
            once("tree", vec![Node::One(5)]),
        ]
    );
}

#[test]
fn converted_parts_of_quests_scenes_and_races_are_grouped() {
    let grouped = |record: &[u8; 4], list: &[&str]| {
        let found = PORTED_RECORDS.iter().find(|r| r.signature == *record);
        let nodes = arrange(found.expect("record").members, &signatures(list));
        nodes.iter().all(|node| matches!(node, Node::Group { .. }))
    };
    assert!(grouped(
        b"RACE",
        &[
            "NAM0", "MNAM", "INDX", "HEAD", "INDX", "HEAD", "MPAI", "MPAV"
        ]
    ));
    assert!(grouped(
        b"QUST",
        &["ALST", "ALID", "FNAM", "ALED", "ALLS", "ALID", "ALED"]
    ));
    assert!(grouped(
        b"SCEN",
        &["ANAM", "NAM0", "ALID", "INAM", "DATA", "HTID", "ANAM"]
    ));
}

/// Cells and placed objects are written in ways of their own in SSEEdit.
#[test]
fn every_part_of_cells_and_placed_objects_has_a_name() {
    for record in [b"CELL", b"REFR", b"ACHR", b"PARW", b"PGRE"] {
        for signature in [b"EDID", b"DATA"] {
            let named = title(*record, *signature);
            assert!(named.is_some(), "{record:?} {signature:?}");
        }
    }
    assert_eq!(title(*b"CELL", *b"XCLC"), Some("Grid"));
    assert_eq!(title(*b"CELL", *b"MHDT"), Some("Max Height Data"));
    assert_eq!(title(*b"REFR", *b"NAME"), Some("Base"));
    assert!(title(*b"ACHR", *b"XRGD").is_some() && title(*b"REFR", *b"XOWN").is_some());
}

#[test]
fn converted_records_only_show_and_fit_their_fields() {
    let mut records = HashSet::new();
    for record in PORTED_RECORDS {
        assert!(
            records.insert(record.signature) && !record.complete,
            "{record:?}"
        );
        for one in subrecords(record.members) {
            let Data::Struct { size, fields } = one.data else {
                continue;
            };
            let mut names = HashSet::new();
            for field in fields {
                assert_eq!(field.edit, Edit::Locked);
                // A prefix may name values that shorter, older records leave out.
                if let Size::Exact(length) = size {
                    assert!(field.offset < length, "{}", field.name);
                }
                assert!(names.insert(field.name), "{}", field.name);
            }
        }
    }
    assert!(records.len() > 100);
}

#[test]
fn converted_names_fill_the_gaps_and_described_ones_win() {
    assert_eq!(name(*b"WEAP"), Some("Weapon"));
    assert_eq!(name(*b"ARMA"), Some("Armor addon"));
    assert_eq!(name(*b"AMMO"), Some("Ammunition"));
    assert_eq!(name(*b"ZZZZ"), None);
    assert_eq!(title(*b"ARMO", *b"MODL"), Some("Armature"));
    assert_eq!(title(*b"ARMO", *b"YNAM"), Some("Sound - Pick Up"));
    assert!(shown(*b"AMMO", *b"OBND").is_some() && subrecord(*b"AMMO", *b"OBND").is_none());
    assert!(shown(*b"ZZZZ", *b"OBND").is_none());
}

/// The builders of the converted entries normally run while compiling.
#[test]
fn converted_builders_record_what_they_are_given() {
    use crate::ported::{f, g, r, s, text};
    assert_eq!(f("A", 2, Kind::Signed16).edit, Edit::Locked);
    assert!(matches!(s(b"DATA", None, Data::Links), Member::One(one) if one.title.is_none()));
    assert!(matches!(g("G", true, &[]), Member::Group(group) if group.repeats));
    assert!(!r(b"TEST", "Test", &[]).complete);
    assert!(matches!(text("T"), Data::Text(made) if !made.editable));
}
