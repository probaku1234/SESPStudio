//! User stories from start to end, with the mouse and keyboard only. A step finds what
//! it clicks on the screen by its name, so it fails when that is missing, covered or
//! outside the window. Results are checked in the files.
use crate::*;
use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext};
use sesp_ipc::{Action, Reply, Request, SuggestedChange, SuggestedCopy, ask};
use std::fs;

fn sub(signature: &[u8; 4], value: &[u8]) -> Vec<u8> {
    let mut out = signature.to_vec();
    out.extend((value.len() as u16).to_le_bytes());
    out.extend(value);
    out
}

fn text(signature: &[u8; 4], value: &str) -> Vec<u8> {
    sub(signature, format!("{value}\0").as_bytes())
}

fn link(signature: &[u8; 4], raw: u32) -> Vec<u8> {
    sub(signature, &raw.to_le_bytes())
}

fn record(signature: &[u8; 4], id: u32, fields: &[Vec<u8>]) -> Vec<u8> {
    let data = fields.concat();
    let mut out = signature.to_vec();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(id.to_le_bytes());
    out.extend([0, 0, 0, 0, 44, 0, 0, 0]);
    out.extend(data);
    out
}

fn plugin(masters: &[&str], groups: &[(&[u8; 4], Vec<Vec<u8>>)]) -> Vec<u8> {
    let count: usize = groups.iter().map(|group| group.1.len() + 1).sum();
    let mut values = 1.7f32.to_le_bytes().to_vec();
    values.extend((count as u32).to_le_bytes());
    values.extend(0x900u32.to_le_bytes());
    let mut header = vec![sub(b"HEDR", &values)];
    for master in masters {
        header.push(text(b"MAST", master));
        header.push(sub(b"DATA", &[0; 8]));
    }
    let mut out = record(b"TES4", 0, &header);
    for (signature, records) in groups {
        let body = records.concat();
        out.extend(b"GRUP");
        out.extend((body.len() as u32 + 24).to_le_bytes());
        out.extend(*signature);
        out.extend([0; 12]);
        out.extend(body);
    }
    out
}

/// A dress with its addon and texture set, which need the game's race and keywords.
fn outfit() -> Vec<u8> {
    let mut textures = 1u32.to_le_bytes().to_vec();
    textures.extend(4u32.to_le_bytes());
    textures.extend(b"Body");
    textures.extend(0x0100_0802u32.to_le_bytes());
    textures.extend(0i32.to_le_bytes());
    let mut data = 50i32.to_le_bytes().to_vec();
    data.extend(4f32.to_le_bytes());
    let mut body = 4u32.to_le_bytes().to_vec();
    body.extend(0u32.to_le_bytes());
    let mut keywords = 0x900u32.to_le_bytes().to_vec();
    keywords.extend(0x901u32.to_le_bytes());
    let dress = [
        text(b"EDID", "Dress"),
        sub(b"OBND", &[0; 12]),
        text(b"FULL", "Night Dress"),
        text(b"MOD2", "dress\\ground.nif"),
        sub(b"BOD2", &body),
        link(b"RNAM", 0x19),
        link(b"KSIZ", 2),
        sub(b"KWDA", &keywords),
        text(b"DESC", &"A dress. ".repeat(20)),
        link(b"MODL", 0x0100_0801),
        sub(b"DATA", &data),
    ];
    let addon = [
        text(b"EDID", "DressAA"),
        sub(b"BOD2", &body),
        link(b"RNAM", 0x19),
        sub(b"DNAM", &[10, 10, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]),
        text(b"MOD3", "dress\\body_1.nif"),
        sub(b"MO3S", &textures),
    ];
    let texture = [
        text(b"EDID", "DressText"),
        text(b"TX00", "dress\\black.dds"),
    ];
    plugin(
        &["Skyrim.esm"],
        &[
            (b"TXST", vec![record(b"TXST", 0x0100_0802, &texture)]),
            (b"ARMO", vec![record(b"ARMO", 0x0100_0800, &dress)]),
            (b"ARMA", vec![record(b"ARMA", 0x0100_0801, &addon)]),
        ],
    )
}

fn game() -> Vec<u8> {
    let race = record(b"RACE", 0x19, &[text(b"EDID", "DefaultRace")]);
    let keyword = |id: u32, name: &str| record(b"KYWD", id, &[text(b"EDID", name)]);
    let keywords = vec![
        keyword(0x900, "ArmorLight"),
        keyword(0x901, "ArmorClothing"),
        keyword(0x902, "ArmorJewelry"),
    ];
    plugin(&[], &[(b"KYWD", keywords), (b"RACE", vec![race])])
}

/// Another version of the dress, in a plugin with a master that nothing needs.
fn patch() -> Vec<u8> {
    let dress = [text(b"EDID", "Dress"), text(b"FULL", "Patched Dress")];
    plugin(
        &["Skyrim.esm", OUTFIT, "Unused.esm"],
        &[(b"ARMO", vec![record(b"ARMO", 0x0100_0800, &dress)])],
    )
}

/// Ammunition is a type that is shown with names but cannot be edited.
fn arrows() -> Vec<u8> {
    let mut data = vec![0; 8];
    data.extend(8f32.to_le_bytes());
    data.extend(1u32.to_le_bytes());
    data.extend(0f32.to_le_bytes());
    // More than one group of 5,000, where names once stopped being read.
    let arrows = (0..5_002).map(|number| {
        let id = match number {
            0 => "Arrow".to_owned(),
            _ => format!("Arrow{number:04}"),
        };
        let arrow = [
            text(b"EDID", &id),
            link(b"YNAM", 0x901),
            sub(b"DATA", &data),
        ];
        record(b"AMMO", 0x0100_0800 + number, &arrow)
    });
    plugin(&["Skyrim.esm"], &[(b"AMMO", arrows.collect())])
}

/// A wall placed in an outdoor cell that has no EditorID.
fn world() -> Vec<u8> {
    let group = |label: [u8; 4], kind: i32, content: Vec<u8>| {
        let size = (content.len() as u32 + 24).to_le_bytes();
        let kind = kind.to_le_bytes();
        [b"GRUP".as_slice(), &size, &label, &kind, &[0; 8], &content].concat()
    };
    let mut grid = 19i32.to_le_bytes().to_vec();
    grid.extend(28i32.to_le_bytes());
    grid.extend(0u32.to_le_bytes());
    let cell = record(b"CELL", 0x10, &[sub(b"DATA", &[0, 0]), sub(b"XCLC", &grid)]);
    let placed = record(b"REFR", 0x11, &[link(b"NAME", 0x12)]);
    let id = 0x10u32.to_le_bytes();
    let inside = group(id, 6, group(id, 9, placed));
    let wall = record(b"STAT", 0x12, &[text(b"EDID", "Wall")]);
    [
        record(b"TES4", 0, &[sub(b"HEDR", &[0; 12])]),
        group(*b"STAT", 0, wall),
        group(*b"CELL", 0, [cell, inside].concat()),
    ]
    .concat()
}

/// A plugin with a room in a block and a beach in a world.
fn maps() -> Vec<u8> {
    let group = |label: [u8; 4], kind: i32, content: Vec<u8>| {
        let size = (content.len() as u32 + 24).to_le_bytes();
        let kind = kind.to_le_bytes();
        [b"GRUP".as_slice(), &size, &label, &kind, &[0; 8], &content].concat()
    };
    let at = |x: i16, y: i16| {
        let [a, b] = y.to_le_bytes();
        let [c, d] = x.to_le_bytes();
        [a, b, c, d]
    };
    let number = |n: u32| n.to_le_bytes();
    let named = |kind: &[u8; 4], id, name: &str| record(kind, id, &[text(b"EDID", name)]);
    let room = [
        named(b"CELL", 0x20, "Bathroom"),
        group(
            number(0x20),
            6,
            [
                group(number(0x20), 8, named(b"REFR", 0x21, "DoorInBathroom")),
                group(number(0x20), 9, named(b"REFR", 0x22, "TowelOnFloor")),
            ]
            .concat(),
        ),
    ]
    .concat();
    let interiors = group(number(5), 2, group(number(9), 3, room));
    let beach = [
        named(b"CELL", 0x31, "Beach"),
        group(
            number(0x31),
            6,
            group(number(0x31), 10, named(b"REFR", 0x32, "Lighthouse")),
        ),
    ]
    .concat();
    let sea = group(at(-1, 0), 4, group(at(-1, 2), 5, beach));
    let world = [named(b"WRLD", 0x30, "Island"), group(number(0x30), 1, sea)].concat();
    [
        record(b"TES4", 0, &[sub(b"HEDR", &[0; 12])]),
        group(*b"CELL", 0, interiors),
        group(*b"WRLD", 0, world),
    ]
    .concat()
}

/// A plugin whose names are in string files, in two languages.
fn localized(data: &std::path::Path) {
    let weapon = record(b"WEAP", 0x800, &[text(b"EDID", "Blade"), link(b"FULL", 5)]);
    let mut bytes = plugin(&[], &[(b"WEAP", vec![weapon])]);
    bytes[8] = 0x80;
    fs::write(data.join("Words.esp"), bytes).unwrap();
    fs::create_dir(data.join("Strings")).unwrap();
    for (language, name) in [("english", "Sword"), ("korean", "검")] {
        let name = format!("{name}\0");
        let table = [
            &1u32.to_le_bytes()[..],
            &(name.len() as u32).to_le_bytes(),
            &5u32.to_le_bytes(),
            &0u32.to_le_bytes(),
            name.as_bytes(),
        ]
        .concat();
        let file = format!("Strings/Words_{language}.strings");
        fs::write(data.join(file), table).unwrap();
    }
}

fn condition(flags: u8, comparison: u32, function: u16, values: [u32; 4]) -> Vec<u8> {
    let mut bytes = vec![flags, 0, 0, 0];
    bytes.extend(comparison.to_le_bytes());
    bytes.extend(function.to_le_bytes());
    bytes.extend([0, 0]);
    bytes.extend(values.into_iter().flat_map(u32::to_le_bytes));
    bytes.extend((-1i32).to_le_bytes());
    sub(b"CTDA", &bytes)
}

/// A quest with one stage and two aliases of different kinds.
fn quest() -> Vec<u8> {
    let number = |value: u32| value.to_le_bytes();
    record(
        b"QUST",
        0x806,
        &[
            text(b"EDID", "Errand"),
            sub(b"DNAM", &[0; 12]),
            sub(b"NEXT", &[]),
            sub(b"INDX", &number(10)),
            sub(b"QSDT", &[0]),
            sub(b"ANAM", &number(2)),
            sub(b"ALST", &number(0)),
            text(b"ALID", "Courier"),
            sub(b"FNAM", &number(0)),
            sub(b"ALED", &[]),
            sub(b"ALLS", &number(1)),
            text(b"ALID", "Town"),
            sub(b"ALED", &[]),
        ],
    )
}

/// The apple, placed somewhere and turned half round.
fn placed_apple() -> Vec<u8> {
    let place: Vec<u8> = [10.0, 20.0, 30.0, 0.0, 0.0, std::f32::consts::PI]
        .iter()
        .flat_map(|value: &f32| value.to_le_bytes())
        .collect();
    record(
        b"REFR",
        0x807,
        &[
            text(b"EDID", "AppleOnTable"),
            link(b"NAME", 0x801),
            sub(b"DATA", &place),
        ],
    )
}

/// A chest with two items and a potion with two effects, one of them conditional.
fn lists(data: &std::path::Path) {
    let number = |value: u32| value.to_le_bytes();
    let item = |id: u32, count: u32| sub(b"CNTO", &[number(id), number(count)].concat());
    let chest = record(
        b"CONT",
        0x800,
        &[
            text(b"EDID", "Chest"),
            text(b"MODL", "chest.nif"),
            sub(b"COCT", &number(2)),
            item(0x801, 5),
            sub(b"COED", &[0; 12]),
            item(0x802, 1),
        ],
    );
    let effect = [number(2.5f32.to_bits()), number(0), number(30)].concat();
    let potion = record(
        b"ALCH",
        0x803,
        &[
            text(b"EDID", "Potion"),
            link(b"EFID", 0x810),
            sub(b"EFIT", &effect),
            // Is a guard (function 72 on Lists.esp's outfit), or else, on a reference,
            // the variable that the CIS2 text names is at least a global.
            condition(0x01, 1f32.to_bits(), 72, [0x804, 0, 0, 0]),
            condition(0x64, 0x805, 53, [0x14, 0, 2, 0x14]),
            sub(b"CIS2", b"::count_var\0"),
            link(b"EFID", 0x811),
            sub(b"EFIT", &effect),
        ],
    );
    let outfit = record(
        b"OTFT",
        0x804,
        &[
            text(b"EDID", "Guard"),
            sub(b"INAM", &[number(0x805), number(0x802)].concat()),
        ],
    );
    let food = |id: u32, fields: &[Vec<u8>]| record(b"MISC", id, fields);
    let apple = food(0x801, &[text(b"EDID", "Apple"), text(b"FULL", "Red apple")]);
    let bread = food(0x802, &[text(b"EDID", "Bread")]);
    let boots = record(b"ARMO", 0x805, &[text(b"EDID", "Boots")]);
    let groups = [
        (b"ARMO", vec![boots]),
        (b"MISC", vec![apple, bread]),
        (b"CONT", vec![chest]),
        (b"ALCH", vec![potion]),
        (b"OTFT", vec![outfit]),
    ];
    let mut groups = groups.to_vec();
    groups.push((b"QUST", vec![quest()]));
    groups.push((b"REFR", vec![placed_apple()]));
    fs::write(data.join("Lists.esp"), plugin(&[], &groups)).unwrap();
}

/// A sword with the fields weapon mods change, and what its links can point to.
fn armory(data: &std::path::Path) {
    let number = |value: f32| value.to_le_bytes();
    let mut stats = vec![0; 100];
    stats[4..8].copy_from_slice(&number(1.0));
    stats[8..12].copy_from_slice(&number(1.0));
    let mut critical = vec![0; 24];
    critical[..2].copy_from_slice(&3u16.to_le_bytes());
    critical[4..8].copy_from_slice(&number(1.0));
    critical[16..20].copy_from_slice(&0x0000_0805u32.to_le_bytes());
    let mut basics = 25u32.to_le_bytes().to_vec();
    basics.extend(number(9.0));
    basics.extend(7u16.to_le_bytes());
    let sword = record(
        b"WEAP",
        0x800,
        &[
            text(b"EDID", "Sword"),
            text(b"FULL", "Iron sword"),
            text(b"MODL", "old.nif"),
            link(b"SNAM", 0x801),
            sub(b"KSIZ", &1u32.to_le_bytes()),
            link(b"KWDA", 0x803),
            text(b"DESC", ""),
            sub(b"DATA", &basics),
            sub(b"DNAM", &stats),
            sub(b"CRDT", &critical),
        ],
    );
    let named = |kind: &[u8; 4], id, name| record(kind, id, &[text(b"EDID", name)]);
    let groups = [
        (
            b"KYWD",
            vec![
                named(b"KYWD", 0x803, "WeapTypeSword"),
                named(b"KYWD", 0x804, "WeapMaterialIron"),
            ],
        ),
        (
            b"SNDR",
            vec![
                named(b"SNDR", 0x801, "SwingOld"),
                named(b"SNDR", 0x802, "SwingNew"),
            ],
        ),
        (b"WEAP", vec![sword]),
    ];
    fs::write(data.join("Armory.esp"), plugin(&[], &groups)).unwrap();
    fs::create_dir_all(data.join("meshes/blades")).unwrap();
    fs::write(data.join("meshes/blades/long.nif"), b"").unwrap();
}

/// A plugin with one recipe that takes two ingredients.
/// A level 5 female guard who helps nobody yet.
/// The record with its data compressed, as every NPC in the game has it.
fn compressed(plain: &[u8]) -> Vec<u8> {
    let data = &plain[sesp_format::RECORD_HEADER_SIZE..];
    let (mut low, mut high) = (1u32, 0u32);
    for byte in data {
        low = (low + u32::from(*byte)) % 65_521;
        high = (high + low) % 65_521;
    }
    let length = u16::try_from(data.len()).unwrap();
    // The data's length, then a zlib stream with one block that is stored as it is.
    let mut packed = u32::from(length).to_le_bytes().to_vec();
    packed.extend([0x78, 0x01, 0x01]);
    packed.extend(length.to_le_bytes());
    packed.extend((!length).to_le_bytes());
    packed.extend(data);
    packed.extend(((high << 16) | low).to_be_bytes());
    let mut out = plain[..sesp_format::RECORD_HEADER_SIZE].to_vec();
    out[4..8].copy_from_slice(&u32::try_from(packed.len()).unwrap().to_le_bytes());
    out[8..12].copy_from_slice(&0x0004_0000u32.to_le_bytes());
    out.extend(packed);
    out
}

fn guard_npc() -> Vec<u8> {
    let mut configuration = [0u8; 24];
    configuration[0] = 1;
    configuration[8] = 5;
    let mut ai = [0u8; 20];
    ai[2] = 50;
    compressed(&record(
        b"NPC_",
        0x820,
        &[
            text(b"EDID", "GuardNpc"),
            sub(b"ACBS", &configuration),
            link(b"RNAM", 0x823),
            sub(b"AIDT", &ai),
            sub(b"CNAM", &0x821u32.to_le_bytes()),
            text(b"FULL", "Guard woman"),
            text(b"SHRT", "Guard"),
            sub(b"DNAM", &[15; 52]),
            link(b"PNAM", 0x810),
            link(b"HCLF", 0x824),
            sub(b"NAM6", &1.0f32.to_le_bytes()),
            sub(b"NAM7", &50.0f32.to_le_bytes()),
            link(b"DOFT", 0x80C),
            sub(b"QNAM", &[1.0f32.to_le_bytes(); 3].concat()),
        ],
    ))
}

fn forge(data: &std::path::Path) {
    let entry =
        |item: u32, count: i32| sub(b"CNTO", &[item.to_le_bytes(), count.to_le_bytes()].concat());
    let recipe = record(
        b"COBJ",
        0x800,
        &[
            text(b"EDID", "RecipeSword"),
            sub(b"COCT", &2u32.to_le_bytes()),
            entry(0x801, 2),
            entry(0x802, 1),
            link(b"CNAM", 0x805),
            link(b"BNAM", 0x807),
            sub(b"NAM1", &1u16.to_le_bytes()),
        ],
    );
    let named = |kind: &[u8; 4], id, name| record(kind, id, &[text(b"EDID", name)]);
    let outfit = record(
        b"OTFT",
        0x80C,
        &[
            text(b"EDID", "GuardOutfit"),
            sub(
                b"INAM",
                &[0x809u32.to_le_bytes(), 0x80Au32.to_le_bytes()].concat(),
            ),
        ],
    );
    let head = record(
        b"HDPT",
        0x810,
        &[
            text(b"EDID", "GuardHair"),
            text(b"FULL", "Guard hair"),
            text(b"MODL", "guard\\hair.nif"),
            sub(b"DATA", &[5]),
            sub(b"PNAM", &3u32.to_le_bytes()),
            link(b"HNAM", 0x811),
            sub(b"NAM0", &1u32.to_le_bytes()),
            text(b"NAM1", "guard\\hair.tri"),
            link(b"TNAM", 0x813),
            link(b"RNAM", 0x815),
        ],
    );
    let groups = [
        (
            b"HDPT",
            vec![
                head,
                record(
                    b"HDPT",
                    0x811,
                    &[
                        text(b"EDID", "GuardHairline"),
                        text(b"FULL", "경비병 머리선"),
                    ],
                ),
                record(
                    b"HDPT",
                    0x812,
                    &[
                        text(b"EDID", "ScoutHairline"),
                        sub(b"PNAM", &3u32.to_le_bytes()),
                    ],
                ),
            ],
        ),
        (
            b"CLAS",
            vec![
                named(b"CLAS", 0x821, "GuardWarrior"),
                named(b"CLAS", 0x822, "GuardScout"),
            ],
        ),
        (b"NPC_", vec![guard_npc()]),
        (
            b"FACT",
            vec![
                named(b"FACT", 0x830, "GuardFaction"),
                named(b"FACT", 0x831, "TownFaction"),
            ],
        ),
        (b"SPEL", vec![named(b"SPEL", 0x832, "Flames")]),
        (
            b"RACE",
            vec![
                named(b"RACE", 0x823, "NordRace"),
                named(b"RACE", 0x825, "ElfRace"),
            ],
        ),
        (b"CLFM", vec![named(b"CLFM", 0x824, "HairColorBlack")]),
        (
            b"TXST",
            vec![
                named(b"TXST", 0x813, "HairBrown"),
                named(b"TXST", 0x814, "HairBlack"),
            ],
        ),
        (b"FLST", vec![named(b"FLST", 0x815, "HumanRaces")]),
        (
            b"ARMO",
            vec![
                named(b"ARMO", 0x809, "GuardBoots"),
                named(b"ARMO", 0x80A, "GuardHelmet"),
                named(b"ARMO", 0x80D, "GuardHood"),
                record(
                    b"ARMO",
                    0x840,
                    &[
                        text(b"EDID", "PlateCuirass"),
                        text(b"ICON", "plate\\icon.dds"),
                        link(b"RNAM", 0x823),
                        link(b"MODL", 0x841),
                        sub(b"DATA", &[0; 8]),
                        sub(b"DNAM", &[0; 4]),
                    ],
                ),
            ],
        ),
        (
            b"ARMA",
            vec![
                record(
                    b"ARMA",
                    0x841,
                    &[
                        text(b"EDID", "PlateAA"),
                        // The older body template: slots, general flags and armor type.
                        sub(b"BODT", &[4, 0, 0, 0, 16, 0, 0, 0, 2, 0, 0, 0]),
                        link(b"RNAM", 0x823),
                        sub(b"DNAM", &[0; 12]),
                    ],
                ),
                named(b"ARMA", 0x842, "HeroAA"),
            ],
        ),
        (b"ENCH", vec![named(b"ENCH", 0x843, "FireShield")]),
        (b"LVLI", vec![named(b"LVLI", 0x80B, "LootGloves")]),
        (b"OTFT", vec![outfit]),
        (
            b"KYWD",
            vec![
                named(b"KYWD", 0x807, "CraftingForge"),
                named(b"KYWD", 0x808, "CraftingRack"),
            ],
        ),
        (
            b"MISC",
            vec![
                named(b"MISC", 0x801, "IngotIron"),
                named(b"MISC", 0x802, "Leather"),
                named(b"MISC", 0x803, "LeatherStrips"),
                named(b"MISC", 0x804, "IngotGold"),
            ],
        ),
        (
            b"WEAP",
            vec![
                named(b"WEAP", 0x805, "SwordIron"),
                named(b"WEAP", 0x806, "SwordSteel"),
            ],
        ),
        (b"COBJ", vec![recipe]),
    ];
    fs::write(data.join("Forge.esp"), plugin(&[], &groups)).unwrap();
}

const OUTFIT: &str = "Outfit.esp";

#[gpui::test]
fn an_armor_gets_addons_an_enchantment_and_an_icon(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "ARMO", "PlateCuirass");
    assert_eq!(app.values("run:MODL/"), ["PlateAA [ARMA:00000841]"]);
    // The list is shown once, not also as the record's own rows.
    assert_eq!(app.values("MODL#"), [""; 0]);
    assert_eq!(app.values("group:MODL"), [""; 0]);
    // A second addon is added below, then the first is removed.
    app.click("field Armature");
    // The records to add are not cut off under the box.
    assert!(app.sees("add-entry-0") && app.sees("add-entry-1"));
    app.fill("pick-text", "HeroAA");
    app.click("add-entry-0");
    assert_eq!(
        app.values("run:MODL/1"),
        ["HeroAA [ARMA:00000842]"],
        "{}",
        app.status()
    );
    app.click("remove-entry-0");
    assert_eq!(app.values("run:MODL/"), ["HeroAA [ARMA:00000842]"]);
    // The armor has no enchantment; its row is there to give it one.
    app.double_click("field Object Effect");
    app.type_text("FireShield");
    app.click("row-choice-0");
    assert_eq!(
        app.values("add:EITM"),
        ["FireShield [ENCH:00000843]"],
        "{}",
        app.status()
    );
    // The icon is a path, typed in its row.
    app.double_click("field Icon Image");
    app.keys("ctrl-a");
    app.type_text("plate\\new.dds");
    app.keys("enter");
    assert_eq!(app.values("ICON#1"), ["plate\\new.dds"], "{}", app.status());

    app.save_everything();
    let saved = |signature| app.saved("Forge.esp", 0x840, signature);
    assert_eq!(saved(b"MODL"), 0x842u32.to_le_bytes());
    assert_eq!(saved(b"EITM"), 0x843u32.to_le_bytes());
    assert_eq!(saved(b"ICON"), b"plate\\new.dds\0");
    app.open_record("Forge.esp", "ARMO", "PlateCuirass");
    assert_eq!(
        app.signatures(0x840),
        ["EDID", "EITM", "ICON", "RNAM", "MODL", "DATA", "DNAM"]
    );

    // An addon takes extra races, which it starts without.
    app.open_record("Forge.esp", "ARMA", "PlateAA");
    assert_eq!(app.values("run:MODL"), ["None"]);
    assert_eq!(app.values("MODL#"), [""; 0]);
    app.click("field Additional Races");
    app.fill("pick-text", "ElfRace");
    app.click("add-entry-0");
    assert_eq!(
        app.values("run:MODL/"),
        ["ElfRace [RACE:00000825]"],
        "{}",
        app.status()
    );
    app.save_everything();
    assert_eq!(
        app.saved("Forge.esp", 0x841, b"MODL"),
        0x825u32.to_le_bytes()
    );
}

#[gpui::test]
fn buttons_of_an_armor_addon_work_on_the_korean_screen(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.click("open-settings");
    app.click("language-ko");
    app.click("settings-done");
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "ARMA", "PlateAA");
    // The older body template is changed like the newer one.
    app.click("field 신체 슬롯");
    app.click("body-slot-1");
    app.click("armor-type-1");
    app.click("field 남성 우선순위");
    app.click("weight-slider-2");
    assert_eq!(app.changes(), 2, "{}", app.status());
    app.save_everything();
    assert_eq!(
        app.saved("Forge.esp", 0x841, b"BODT"),
        [6, 0, 0, 0, 16, 0, 0, 0, 1, 0, 0, 0]
    );
    assert_eq!(app.saved("Forge.esp", 0x841, b"DNAM")[2], 2);
}

#[gpui::test]
fn a_texture_set_gets_new_slots_and_decal_values(cx: &mut TestAppContext) {
    let mut decal = Vec::new();
    for value in [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0, 0.5] {
        decal.extend_from_slice(&value.to_le_bytes());
    }
    decal.extend_from_slice(&[4, 0x72, 9, 9, 10, 20, 30, 0]);
    let body = vec![
        text(b"EDID", "Skin"),
        text(b"TX00", "skin\\d.dds"),
        sub(b"DODT", &decal),
        sub(b"DNAM", &[0, 0]),
    ];
    let mut app = App::start(cx);
    let plugin = plugin(&[], &[(b"TXST", vec![record(b"TXST", 0x800, &body)])]);
    std::fs::write(app.data.path().join("Unused.esm"), plugin).unwrap();
    app.click("open-settings");
    app.click("language-ko");
    app.click("settings-done");
    app.double_click("select Unused.esm");
    app.open_record("Unused.esm", "TXST", "Skin");

    // A later slot first, then an earlier one: each still lands in its place.
    app.double_click("field 환경");
    app.keys("ctrl-a");
    app.type_text("skin\\e.dds");
    app.keys("enter");
    assert_eq!(app.changes(), 1, "{}", app.status());
    app.double_click("field 노멀/광택");
    app.type_text("skin\\x.png");
    app.keys("enter");
    assert_eq!(app.changes(), 1, "a wrong file type is refused");
    app.keys("ctrl-a");
    app.type_text("skin\\n.dds");
    app.keys("enter");
    assert_eq!(app.changes(), 2, "{}", app.status());

    // Decal data: a number, the passes, which stop at 30, and a flag.
    app.double_click("field 최소 너비");
    app.keys("ctrl-a");
    app.type_text("1.5");
    app.keys("enter");
    app.double_click("field 시차 패스");
    app.keys("ctrl-a");
    app.type_text("31");
    app.keys("enter");
    assert_eq!(app.changes(), 3, "{}", app.status());
    app.keys("escape");
    app.click("field 데칼 플래그");
    app.click("flag-choice-1");
    app.save_everything();
    let saved = app.saved("Unused.esm", 0x800, b"DODT");
    assert_eq!(saved[..4], 1.5f32.to_le_bytes());
    // The bits that have no name stay as they were.
    assert_eq!(saved[28..32], [4, 0x73, 9, 9]);
    assert_eq!(app.saved("Unused.esm", 0x800, b"TX01"), b"skin\\n.dds\0");
    assert_eq!(app.saved("Unused.esm", 0x800, b"TX05"), b"skin\\e.dds\0");
    let file = std::fs::read(app.data.path().join("Unused.esm")).unwrap();
    let place = |name: &[u8]| file.windows(4).position(|found| found == name).unwrap();
    assert!(place(b"TX00") < place(b"TX01") && place(b"TX01") < place(b"TX05"));
    assert!(place(b"TX05") < place(b"DODT"));
}

#[gpui::test]
fn the_fields_are_filtered_by_name_and_value(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.click("open-settings");
    app.click("language-ko");
    app.click("settings-done");
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "ARMA", "PlateAA");
    // A folded group does not hide what the filter finds.
    app.click("collapse-fields");
    // English names are found on the Korean screen too.
    app.fill("field-filter-name", "male");
    assert!(app.sees("field 남성 우선순위"), "{}", app.status());
    assert!(app.sees("field 여성 우선순위"));
    assert!(!app.sees("field Editor ID"));
    app.fill("field-filter-name", "dnam");
    assert!(!app.sees("field 남성 우선순위"));
    app.click("keep-children");
    assert!(app.sees("field 남성 우선순위"));
    app.click("keep-children");

    app.fill("field-filter-name", "nothing here");
    assert!(app.sees("field-filter-empty"));
    app.click("field-filter-join");
    app.fill("field-filter-value", "PlateAA");
    assert!(app.sees("field Editor ID"));

    // A changed value keeps its row, although it no longer matches.
    app.click("field-filter-clear");
    app.fill("field-filter-value", "PlateAA");
    app.double_click("field Editor ID");
    app.keys("ctrl-a");
    app.type_text("LightAA");
    app.keys("enter");
    assert_eq!(app.changes(), 1, "{}", app.status());
    assert!(app.sees("field Editor ID"));
    // The filter stays on the next record, until it is cleared.
    app.open_record("Forge.esp", "ARMO", "PlateCuirass");
    assert!(!app.sees("field Editor ID"));
    assert!(app.sees("keep-children"));
    app.click("field-filter-clear");
    assert!(!app.sees("field-filter-empty"));
    assert!(!app.sees("keep-children"));
    assert!(app.sees("field Editor ID"));
}

#[gpui::test]
fn a_link_is_picked_from_a_dropdown_of_all_records(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "NPC_", "GuardNpc");
    let listed = |app: &mut App| {
        app.view.read_with(app.cx, |view, _| {
            view.listed_records().expect("an open list")
        })
    };
    // The ▾ opens the whole list without typing, with the value it has highlighted.
    app.click("open-list Race");
    let (ids, at) = listed(&mut app);
    assert!(ids.len() > 1, "{ids:?}");
    let mut sorted = ids.clone();
    sorted.sort_by_key(|id| id.to_lowercase());
    assert_eq!(ids, sorted);
    let current = at.expect("the current race is highlighted");
    // Enter on the current value changes nothing, and Escape needs one press.
    app.keys("enter");
    assert_eq!(app.changes(), 0, "{}", app.status());
    app.click("open-list Race");
    app.keys("escape");
    assert!(!app.sees("row-choice-0"));

    // Typing narrows it; emptying the box lists everything again.
    app.click("open-list Race");
    app.keys("ctrl-a");
    app.type_text("Elf");
    assert_eq!(listed(&mut app).0, ["ElfRace"]);
    app.keys("ctrl-a backspace");
    assert_eq!(listed(&mut app).0, ids);
    let other = usize::from(current == 0);
    app.click(&format!("row-choice-{other}"));
    assert_eq!(app.changes(), 1, "{}", app.status());
    assert!(
        app.values("")
            .iter()
            .any(|value| value.contains(&ids[other])),
        "{}",
        app.status()
    );
}

#[gpui::test]
fn the_apps_commands_are_in_the_menu_bar_and_toolbar(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    // The toolbar is always there; what cannot run now is greyed out in its place.
    for tool in [
        "tool-plugins",
        "save-all-off",
        "tool-undo-off",
        "tool-redo-off",
    ] {
        assert!(app.sees(tool), "{tool}");
    }
    app.click("save-all-off");
    assert!(!app.sees("save-done"));
    assert!(!app.sees("open-settings"));
    // A name opens its menu; the name, Escape and a click elsewhere close it.
    app.click("bar-edit");
    assert!(app.sees("undo-draft-off") && app.sees("discard-drafts-off"));
    app.click("bar-edit");
    assert!(!app.sees("undo-draft-off"));
    app.click("bar-tools");
    app.keys("escape");
    assert!(!app.sees("open-settings"));
    app.click("bar-tools");
    app.click("select Forge.esp");
    assert!(!app.sees("open-settings"));
    // Moving onto another name while a menu is open shows that menu, and the click
    // that follows keeps it.
    app.click("bar-file");
    app.click("bar-help");
    assert!(app.sees("open-about") && !app.sees("choose-directory"));
    app.click("open-about");
    assert!(app.sees("about-close") && !app.sees("open-about"));
    app.keys("escape");
    assert!(!app.sees("about-close"));
    app.click("bar-help");
    app.click("open-about");
    app.click("about-close");
    assert!(!app.sees("about-close"));
    app.click("bar-view");
    assert!(app.sees("menu-developer-panel-off"));
    app.click("bar-tools");
    app.click("open-settings");
    assert!(app.sees("settings-done"));
    app.click("settings-done");
    // The toolbar's buttons run their commands.
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "HDPT", "GuardHairline");
    app.double_click("field Name");
    app.keys("ctrl-a");
    app.type_text("Steel");
    app.keys("enter");
    app.click("tool-undo");
    assert_eq!(app.changes(), 0, "{}", app.status());
    app.click("tool-redo");
    assert_eq!(app.changes(), 1, "{}", app.status());
    app.click("save-all");
    assert!(app.sees("save-done") || app.sees("save-cancel"));
}

#[gpui::test]
fn the_menu_bar_and_toolbar_are_shown_in_korean(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.click("bar-tools");
    app.click("open-settings");
    app.click("language-ko");
    app.click("settings-done");
    app.click("tool-plugins");
    app.click("bar-file");
    assert!(app.sees("choose-directory") && app.sees("menu-save-off"));
    app.keys("escape");
    app.click("bar-help");
    app.click("open-about");
    assert!(app.sees("about-close"));
}

#[gpui::test]
fn a_change_is_undone_and_redone_with_the_keyboard(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "HDPT", "GuardHairline");
    app.double_click("field Name");
    app.keys("ctrl-a");
    app.type_text("Steel");
    app.keys("enter");
    assert_eq!(app.values("FULL#1"), ["Steel"], "{}", app.status());
    app.keys("ctrl-z");
    assert_eq!(app.values("FULL#1"), ["경비병 머리선"], "{}", app.status());
    assert_eq!(app.changes(), 0);
    app.keys("ctrl-y");
    assert_eq!(app.values("FULL#1"), ["Steel"], "{}", app.status());
    // While text is typed, Ctrl+Z belongs to the box and leaves the record alone.
    app.double_click("field Name");
    app.type_text("x");
    app.keys("ctrl-z");
    assert_eq!(app.changes(), 1, "{}", app.status());
    app.keys("escape");
    // A window that is asking for something keeps the keys too.
    app.click("bar-tools");
    app.click("open-settings");
    app.keys("ctrl-z");
    assert_eq!(app.changes(), 1, "{}", app.status());
}

#[gpui::test]
fn shortcuts_are_changed_in_settings_and_kept(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    let base = app.local.path().to_owned();
    let saved = || sesp_service::settings::load_shortcuts(&base).unwrap();
    app.click("bar-tools");
    app.click("open-settings");
    app.click("settings-shortcuts");
    app.click("shortcut undo");
    // Escape keeps the old keys and leaves the window open.
    app.keys("escape");
    assert!(app.sees("shortcut undo") && saved().is_empty());
    // Keys of another command are refused, and the button goes on waiting.
    app.click("shortcut undo");
    app.keys("ctrl-s");
    assert!(saved().is_empty());
    app.keys("ctrl-u");
    assert_eq!(saved()["undo"], "ctrl-u");
    app.click("shortcut plugins");
    app.keys("ctrl-p");
    app.click("clear-shortcut redo");
    assert_eq!(saved()["redo"], "");
    app.click("settings-done");
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "HDPT", "GuardHairline");
    app.double_click("field Name");
    app.keys("ctrl-a");
    app.type_text("Steel");
    app.keys("enter");
    app.keys("ctrl-z");
    app.keys("ctrl-y");
    assert_eq!(app.changes(), 1, "{}", app.status());
    app.keys("ctrl-u");
    assert_eq!(app.changes(), 0, "{}", app.status());
    app.keys("ctrl-p");
    assert!(app.sees("select Forge.esp"), "{}", app.status());
    app.click("bar-tools");
    app.click("open-settings");
    app.click("settings-shortcuts");
    app.click("reset-shortcut undo");
    assert!(!saved().contains_key("undo"));
    assert!(!app.sees("reset-shortcut undo"));
    app.click("reset-shortcuts");
    assert!(saved().is_empty());
    app.click("settings-general");
    assert!(app.sees("developer-mode") && !app.sees("reset-shortcuts"));
}

#[gpui::test]
fn buttons_in_table_rows_fit_their_text_and_line_up(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.click("select Forge.esp");
    let width = |app: &mut App, name: &'static str| app.cx.debug_bounds(name).unwrap().size.width;
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "HDPT", "GuardHairline");
    app.double_click("field Name");
    app.keys("ctrl-a");
    app.type_text("Steel");
    app.keys("enter");
    app.click("tab-changes");
    assert!(width(&mut app, "discard-session-draft-0") < px(80.));
    let button = app.place("discard-session-draft-0").unwrap();
    let record = app.place("open-session-draft-0").unwrap();
    assert!(
        (button.y - record.y).abs() < px(1.),
        "{button:?} {record:?}"
    );
}

#[gpui::test]
fn the_tabs_show_how_many_records_use_it_and_how_many_steps(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "HDPT", "GuardHairline");
    // Counted when the record is opened, without going to the tab.
    let label = |app: &mut App| app.view.read_with(app.cx, |view, _| view.referrers_label());
    let first = label(&mut app);
    assert!(first.ends_with(')') && !first.contains('…'), "{first}");
    let steps = |app: &mut App| {
        app.view
            .read_with(app.cx, |view, _| view.draft_workspace.history().len())
    };
    assert_eq!(steps(&mut app), 0);
    app.double_click("field Name");
    app.keys("ctrl-a");
    app.type_text("Steel");
    app.keys("enter");
    assert_eq!(steps(&mut app), 1);
    app.click("tab-referrers");
    assert_eq!(label(&mut app), first);
    let shown = app.view.read_with(app.cx, |view, _| {
        let found = view.view.referrers.as_ref().map(|it| it.2.matches.len());
        found.map(|count| format!("({count})"))
    });
    assert!(first.ends_with(&shown.unwrap()), "{first}");
}

#[gpui::test]
fn an_entry_is_added_from_the_list_with_keys_or_a_click(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    app.open_record("Outfit.esp", "ARMA", "DressAA");
    app.click("field Alternate textures");
    app.click("choose-new-alternate-texture");
    // Every record that may be added is listed before anything is typed.
    let listed = |app: &mut App| {
        app.view
            .read_with(app.cx, |view, _| view.picker_matches().len())
    };
    let all = listed(&mut app);
    assert!(
        all > 0 && app.sees("alternate-texture-suggestion-0"),
        "{all}"
    );
    app.fill("pick-text", "nothing like this");
    assert_eq!(listed(&mut app), 0);
    app.keys("enter");
    assert!(!app.sees("remove-alternate-entry-1"), "{}", app.status());
    app.fill("pick-text", "Text");
    app.keys("down");
    app.keys("up");
    app.keys("enter");
    assert!(app.sees("remove-alternate-entry-1"), "{}", app.status());
    // The next list starts unfiltered.
    app.click("choose-new-alternate-texture");
    assert_eq!(listed(&mut app), all);
}

#[gpui::test]
fn a_korean_name_is_shown_and_changed(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "HDPT", "GuardHairline");
    assert_eq!(app.values("FULL#1"), ["경비병 머리선"]);
    // Another Korean name is typed in its row and saved as UTF-8.
    app.double_click("field Name");
    app.keys("ctrl-a");
    app.type_text("강철 머리선 뷁");
    app.keys("enter");
    assert_eq!(app.values("FULL#1"), ["강철 머리선 뷁"], "{}", app.status());
    assert_eq!(app.changes(), 1);
    app.save_everything();
    let name = app.saved("Forge.esp", 0x811, b"FULL");
    assert_eq!(name, "강철 머리선 뷁\0".as_bytes());
}

#[gpui::test]
fn extra_parts_are_added_to_and_removed_from_a_head_part(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    // This one has none, and the row is there to add the first.
    app.open_record("Forge.esp", "HDPT", "ScoutHairline");
    assert_eq!(app.values("group:Extra Parts"), ["None"]);
    let add = |app: &mut App, id: &str| {
        app.fill("pick-text", id);
        app.click("add-keyword-0");
    };
    app.click("field Extra Parts");
    add(&mut app, "GuardHairline");
    add(&mut app, "GuardHair");
    let shown = app.values("Extra Parts#1/").join("\n");
    assert!(shown.contains("[HDPT:00000811]"), "{shown}");
    assert!(shown.contains("[HDPT:00000810]"), "{shown}");
    assert_eq!(app.changes(), 1, "{}", app.status());
    // A part that is not in the file yet has nothing to follow.
    let open = |app: &mut App| {
        let button = (0..40)
            .map(|at| format!("overview-open-reference-{at}"))
            .find(|button| app.sees(button))
            .expect("no Open button");
        app.click(&button);
    };
    open(&mut app);
    assert_eq!(app.shown(), "Forge.esp ScoutHairline");
    assert!(app.status().contains("original values"), "{}", app.status());
    // The list of changes leads back to the parts.
    app.open_record("Forge.esp", "HDPT", "GuardHair");
    app.click("tab-changes");
    app.click("open-session-draft-0");
    assert_eq!(app.shown(), "Forge.esp ScoutHairline");
    assert!(app.sees("remove-keyword-1"), "{}", app.status());
    // An entry can be swapped in its row and removed in the panel.
    app.click("remove-keyword-1");
    app.double_click("field #1");
    app.keys("ctrl-a");
    app.type_text("GuardHair");
    app.click("row-choice-0");
    let shown = app.values("Extra Parts#1/").join("\n");
    assert!(shown.contains("[HDPT:00000810]"), "{shown}");
    app.save_everything();
    assert_eq!(
        app.saved("Forge.esp", 0x812, b"HNAM"),
        0x810u32.to_le_bytes()
    );

    // A saved part is followed like any other link.
    app.open_record("Forge.esp", "HDPT", "ScoutHairline");
    open(&mut app);
    assert_eq!(app.shown(), "Forge.esp GuardHair", "{}", app.status());
    // Removing the last one leaves the row, saying so.
    app.open_record("Forge.esp", "HDPT", "ScoutHairline");
    app.click("field Extra Parts");
    app.click("remove-keyword-0");
    assert_eq!(app.values("group:Extra Parts"), ["None"]);
    assert_eq!(app.changes(), 1, "{}", app.status());
}

#[gpui::test]
fn an_npc_has_its_appearance_edited(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "NPC_", "GuardNpc");
    let retype = |app: &mut App, field: &str, value: &str| {
        app.double_click(field);
        app.keys("ctrl-a");
        app.type_text(value);
        app.keys("enter");
    };
    let pick = |app: &mut App, field: &str, id: &str| {
        app.double_click(field);
        app.keys("ctrl-a");
        app.type_text(id);
        app.click("row-choice-0");
    };
    // What the face is made from says that it has to be exported again.
    app.click("field Race");
    assert!(app.sees("facegen-note"), "{}", app.status());
    app.click("field Height");
    assert!(!app.sees("facegen-note"), "{}", app.status());
    pick(&mut app, "field Race", "ElfRace");
    retype(&mut app, "field Height", "1.05");
    retype(&mut app, "field Weight", "80");
    retype(&mut app, "field Red", "128");

    // Head parts are a list: add one, then remove the one it had.
    assert!(app.values("Head Parts#1/")[0].contains("[HDPT:00000810]"));
    app.click("field Head Parts");
    app.fill("pick-text", "GuardHairline");
    app.click("add-keyword-0");
    app.click("remove-keyword-0");
    let shown = app.values("").join("\n");
    for value in [
        "ElfRace [RACE:00000825]",
        "1.05",
        "80",
        "128",
        "[HDPT:00000811]",
    ] {
        assert!(shown.contains(value), "{value} is not in {shown}");
    }
    assert!(!shown.contains("[HDPT:00000810]"), "{shown}");
    // The skills stand before the list and are still edited.
    retype(&mut app, "field OneHanded", "70");
    app.save_everything();
    let saved = |signature| app.saved("Forge.esp", 0x820, signature);
    assert_eq!(saved(b"RNAM"), 0x825u32.to_le_bytes());
    assert_eq!(saved(b"NAM6"), 1.05f32.to_le_bytes());
    assert_eq!(saved(b"NAM7"), 80.0f32.to_le_bytes());
    assert_eq!(saved(b"QNAM")[..4], (128.0f32 / 255.0).to_le_bytes());
    assert_eq!(saved(b"PNAM"), 0x811u32.to_le_bytes());
    assert_eq!(saved(b"DNAM")[0], 70);

    // With no head part left, the row is there to add one again.
    app.open_record("Forge.esp", "NPC_", "GuardNpc");
    app.click("field Head Parts");
    app.click("remove-keyword-0");
    assert_eq!(app.values("group:Head Parts"), ["None"]);
}

#[gpui::test]
fn fields_that_an_npc_lacks_are_added(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "NPC_", "GuardNpc");
    let pick = |app: &mut App, field: &str, id: &str| {
        app.double_click(field);
        app.keys("ctrl-a");
        app.type_text(id);
        app.click("row-choice-0");
    };
    for field in ["add:WNAM", "add:SOFT", "add:FTST"] {
        assert_eq!(app.values(field), ["None"], "{field}");
    }
    // A field that the record has is not offered twice.
    assert!(app.values("add:HCLF").is_empty());

    pick(&mut app, "field Skin", "00000809");
    assert_eq!(app.values("add:WNAM"), ["GuardBoots [ARMO:00000809]"]);
    assert_eq!(app.changes(), 1);
    // The panel has no bytes to show: the ones at hand are another field's.
    assert!(!app.sees("toggle-raw-bytes"), "{}", app.status());
    // Choosing again replaces the choice, and Undo goes back one.
    pick(&mut app, "field Skin", "0000080A");
    assert!(
        app.values("add:WNAM")[0].contains("[ARMO:0000080A]"),
        "{}",
        app.status()
    );
    app.click("undo-draft");
    assert!(app.values("add:WNAM")[0].contains("[ARMO:00000809]"));
    pick(&mut app, "field Sleeping outfit", "0000080C");
    pick(&mut app, "field Head texture", "00000813");
    assert_eq!(app.changes(), 3, "{}", app.status());
    // Reset takes one away again.
    app.click("reset-field");
    assert_eq!(app.values("add:FTST"), ["None"], "{}", app.status());
    pick(&mut app, "field Head texture", "00000813");
    // The list of changes leads back to the added field.
    app.open_record("Forge.esp", "HDPT", "GuardHair");
    app.click("tab-changes");
    app.click("open-session-draft-0");
    assert_eq!(app.shown(), "Forge.esp GuardNpc", "{}", app.status());
    assert_eq!(app.values("add:SOFT").len(), 1, "{}", app.status());

    app.save_everything();
    let saved = |signature| app.saved("Forge.esp", 0x820, signature);
    assert_eq!(saved(b"WNAM"), 0x809u32.to_le_bytes());
    assert_eq!(saved(b"SOFT"), 0x80Cu32.to_le_bytes());
    assert_eq!(saved(b"FTST"), 0x813u32.to_le_bytes());

    // They are ordinary fields now, each in its place.
    app.open_record("Forge.esp", "NPC_", "GuardNpc");
    assert!(app.values("add:").is_empty());
    let order = app.signatures(0x820);
    let at = |signature: &str| order.iter().position(|one| one == signature).unwrap();
    assert!(
        at("RNAM") < at("WNAM") && at("WNAM") < at("AIDT"),
        "{order:?}"
    );
    assert!(
        at("DOFT") < at("SOFT") && at("SOFT") < at("FTST"),
        "{order:?}"
    );
    assert!(at("FTST") < at("QNAM"), "{order:?}");
}

#[gpui::test]
fn an_npc_gets_factions_spells_and_items(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "NPC_", "GuardNpc");
    let add = |app: &mut App, list: &str, name: &str| {
        app.click(list);
        app.fill("pick-text", name);
        app.click("add-entry-0");
    };
    let retype = |app: &mut App, field: &str, value: &str| {
        app.double_click(field);
        app.keys("ctrl-a");
        app.type_text(value);
        app.keys("enter");
    };
    // The record has none of the three lists; each has its row all the same.
    for list in ["run:SNAM", "run:SPLO", "run:CNTO"] {
        assert_eq!(app.values(list), ["None"], "{list}");
    }

    add(&mut app, "field Factions", "GuardFaction");
    assert_eq!(
        app.values("run:SNAM/"),
        ["GuardFaction [FACT:00000830]", "0"],
        "{}",
        app.status()
    );
    retype(&mut app, "field Rank", "2");
    assert_eq!(app.values("run:SNAM/")[1], "2", "{}", app.status());

    add(&mut app, "field Actor Effects", "Flames");
    assert_eq!(app.values("run:SPLO/"), ["Flames [SPEL:00000832]"]);

    add(&mut app, "field Inventory", "IngotIron");
    add(&mut app, "field Inventory", "Leather");
    // Room for both entries' rows above the panel.
    app.drag("editor-divider", gpui::point(px(0.), px(300.)));
    retype(&mut app, "field Count", "5");
    // Of rows with one name, the one drawn last is pressed: the second entry's.
    assert_eq!(app.values("run:CNTO/0"), ["IngotIron [MISC:00000801]", "1"]);
    assert_eq!(app.values("run:CNTO/1"), ["Leather [MISC:00000802]", "5"]);
    // A count of nothing is refused.
    retype(&mut app, "field Count", "0");
    assert_eq!(app.values("run:CNTO/1")[1], "5", "{}", app.status());
    app.keys("escape");
    app.drag("editor-divider", gpui::point(px(0.), px(-300.)));
    assert_eq!(app.changes(), 3, "{}", app.status());
    // An entry is swapped in its row and keeps its count.
    app.double_click("field #2");
    app.keys("ctrl-a");
    app.type_text("LeatherStrips");
    app.click("row-choice-0");
    assert_eq!(
        app.values("run:CNTO/1"),
        ["LeatherStrips [MISC:00000803]", "5"],
        "{}",
        app.status()
    );
    app.click("undo-draft");
    assert_eq!(app.values("run:CNTO/1"), ["Leather [MISC:00000802]", "5"]);
    // Reset puts the whole list back.
    app.click("field Actor Effects");
    app.click("reset-field");
    assert_eq!(app.values("run:SPLO"), ["None"], "{}", app.status());
    app.click("undo-draft");
    assert_eq!(app.values("run:SPLO/"), ["Flames [SPEL:00000832]"]);
    // The list of changes leads back to the list.
    app.open_record("Forge.esp", "HDPT", "GuardHair");
    app.click("tab-changes");
    app.click("open-session-draft-0");
    assert_eq!(app.shown(), "Forge.esp GuardNpc", "{}", app.status());

    app.save_everything();
    let saved = |signature| app.saved("Forge.esp", 0x820, signature);
    assert_eq!(saved(b"SNAM"), [0x30, 0x08, 0, 0, 2, 0, 0, 0]);
    assert_eq!(saved(b"SPCT"), 1u32.to_le_bytes());
    assert_eq!(saved(b"SPLO"), 0x832u32.to_le_bytes());
    assert_eq!(saved(b"COCT"), 2u32.to_le_bytes());
    assert_eq!(saved(b"CNTO"), [1, 8, 0, 0, 1, 0, 0, 0]);
    app.open_record("Forge.esp", "NPC_", "GuardNpc");
    let order = app.signatures(0x820);
    let at = |signature: &str| order.iter().position(|one| one == signature).unwrap();
    assert!(
        at("ACBS") < at("SNAM") && at("SNAM") < at("RNAM"),
        "{order:?}"
    );
    assert!(
        at("RNAM") < at("SPCT") && at("SPCT") < at("SPLO"),
        "{order:?}"
    );
    assert!(
        at("SPLO") < at("COCT") && at("COCT") < at("CNTO"),
        "{order:?}"
    );
    assert!(at("CNTO") < at("AIDT"), "{order:?}");

    // Removing every entry takes the count away with them.
    app.click("field Inventory");
    app.click("remove-entry-1");
    app.click("remove-entry-0");
    assert_eq!(app.values("run:CNTO"), ["None"], "{}", app.status());
    app.save_everything();
    app.open_record("Forge.esp", "NPC_", "GuardNpc");
    let order = app.signatures(0x820);
    assert!(
        !order.iter().any(|one| one == "COCT" || one == "CNTO"),
        "{order:?}"
    );
}

#[gpui::test]
fn an_npc_has_its_name_stats_and_flags_edited(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "NPC_", "GuardNpc");
    let retype = |app: &mut App, field: &str, value: &str| {
        app.double_click(field);
        app.keys("ctrl-a");
        app.type_text(value);
        app.keys("enter");
    };
    retype(&mut app, "field Name", "Watch woman");
    retype(&mut app, "field Short Name", "Watch");
    retype(&mut app, "field Level", "12");
    retype(&mut app, "field Health Offset", "-10");
    // Flags are clicked, each list of them on its own row.
    app.click("field Flags");
    // The last of the 32 flags is inside the window too, not off its right edge.
    assert!(app.sees("flag-choice-2147483648"), "{}", app.shown());
    app.click("flag-choice-2");
    app.click("field Template Flags");
    app.click("flag-choice-2");
    app.click("field Aggression");
    app.click("value-choice-1");
    app.click("field Assistance");
    app.click("value-choice-2");
    retype(&mut app, "field OneHanded", "70");
    app.double_click("field Class");
    app.keys("ctrl-a");
    app.type_text("GuardScout");
    app.click("row-choice-0");
    let shown = app.values("").join("\n");
    for value in [
        "Watch woman",
        "Female, Essential",
        "Stats",
        "Aggressive",
        "Helps Friends and Allies",
        "-10",
        "70",
        "GuardScout [CLAS:00000822]",
    ] {
        assert!(shown.contains(value), "{value} is not in {shown}");
    }
    // With the level taken from the player, the number is a multiplier.
    app.click("field Flags");
    app.click("flag-choice-128");
    // As in SSEEdit, 12 is below the smallest multiplier and becomes 0.1.
    assert_eq!(app.values("ACBS#1/Level"), ["0.1"], "{}", app.status());
    retype(&mut app, "field Level Mult", "50");
    assert_eq!(app.values("ACBS#1/Level"), ["10"], "{}", app.status());
    retype(&mut app, "field Level Mult", "1.5");
    assert_eq!(app.values("ACBS#1/Level"), ["1.5"], "{}", app.status());
    app.save_everything();
    let saved = |signature| app.saved("Forge.esp", 0x820, signature);
    assert_eq!(saved(b"FULL"), b"Watch woman\0");
    assert_eq!(saved(b"SHRT"), b"Watch\0");
    assert_eq!(saved(b"CNAM"), 0x822u32.to_le_bytes());
    let configuration = saved(b"ACBS");
    assert_eq!(configuration[..4], 0x83u32.to_le_bytes());
    assert_eq!(configuration[8..10], 1500u16.to_le_bytes());
    assert_eq!(configuration[18..20], 2u16.to_le_bytes());
    assert_eq!(configuration[20..22], (-10i16).to_le_bytes());
    assert_eq!(saved(b"AIDT")[..8], [1, 0, 50, 0, 0, 2, 0, 0]);
    assert_eq!(saved(b"DNAM")[..2], [70, 15]);
}

#[gpui::test]
fn a_head_part_is_edited_row_by_row(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "HDPT", "GuardHair");
    let retype = |app: &mut App, field: &str, value: &str| {
        app.double_click(field);
        app.keys("ctrl-a");
        app.type_text(value);
    };
    retype(&mut app, "field Name", "Watch hair");
    app.keys("enter");
    // Flags are set one by one and the type is one of a list.
    app.click("field Flags");
    app.click("flag-choice-2");
    app.click("flag-choice-4");
    app.click("field Type");
    app.click("value-choice-4");
    assert_eq!(app.changes(), 3, "{}", app.status());
    // A link takes another record from the list.
    retype(&mut app, "field Texture Set", "HairBlack");
    app.click("row-choice-0");
    // The parts are numbered too, so they are folded away to reach the extra part.
    app.double_click("field Parts");
    // Double-clicking a heading opens no box for the field selected before.
    assert!(
        app.view
            .read_with(app.cx, |view, _| view.view.row_edit.is_none())
    );
    retype(&mut app, "field #1", "Scout");
    app.click("row-choice-0");
    app.double_click("field Parts");
    // A morph file has to be one.
    retype(&mut app, "field Filename", "guard\\short.nif");
    app.keys("enter");
    assert!(app.status().contains(".tri"), "{}", app.status());
    app.keys("escape");
    retype(&mut app, "field Filename", "guard\\short.tri");
    app.keys("enter");
    app.click("field Part Type");
    app.click("value-choice-2");
    let shown = app.values("").join("\n");
    for value in [
        "Watch hair",
        "Facial Hair",
        "HairBlack [TXST:00000814]",
        "ScoutHairline [HDPT:00000812]",
        "guard\\short.tri",
        "Chargen Morph",
    ] {
        assert!(shown.contains(value), "{value} is not in {shown}");
    }
    app.save_everything();
    let saved = |signature| app.saved("Forge.esp", 0x810, signature);
    assert_eq!(saved(b"FULL"), b"Watch hair\0");
    assert_eq!(saved(b"DATA"), [3]);
    assert_eq!(saved(b"PNAM"), 4u32.to_le_bytes());
    assert_eq!(saved(b"TNAM"), 0x814u32.to_le_bytes());
    assert_eq!(saved(b"HNAM"), 0x812u32.to_le_bytes());
    assert_eq!(saved(b"NAM1"), b"guard\\short.tri\0");
    assert_eq!(saved(b"NAM0"), 2u32.to_le_bytes());
}

/// The menu bar's commands, with the name each is under.
const MENU_ITEMS: [(&str, &str); 8] = [
    ("toolbar-plugins", "bar-file"),
    ("choose-directory", "bar-file"),
    ("back-to-records", "bar-view"),
    ("review-drafts", "bar-edit"),
    ("undo-draft", "bar-edit"),
    ("redo-draft", "bar-edit"),
    ("discard-drafts", "bar-edit"),
    ("open-settings", "bar-tools"),
];

/// A running app with its own Data folder and settings.
struct App<'a> {
    data: tempfile::TempDir,
    local: tempfile::TempDir,
    view: Entity<ProofOfConcept>,
    cx: &'a mut gpui::VisualTestContext,
}

impl<'a> App<'a> {
    fn start(cx: &'a mut TestAppContext) -> Self {
        cx.update(gpui_component::init);
        let data = tempfile::tempdir().unwrap();
        let local = tempfile::tempdir().unwrap();
        fs::write(data.path().join("Skyrim.esm"), game()).unwrap();
        fs::write(data.path().join(OUTFIT), outfit()).unwrap();
        fs::write(data.path().join("Patch.esp"), patch()).unwrap();
        fs::write(data.path().join("Unused.esm"), plugin(&[], &[])).unwrap();
        fs::write(data.path().join("Arrows.esp"), arrows()).unwrap();
        fs::write(data.path().join("World.esp"), world()).unwrap();
        fs::write(data.path().join("Maps.esp"), maps()).unwrap();
        fs::write(data.path().join("Broken.esp"), b"nothing").unwrap();
        localized(data.path());
        lists(data.path());
        armory(data.path());
        forge(data.path());
        let folder = |dir: &tempfile::TempDir| Some(dir.path().as_os_str().to_owned());
        let (root, cx) = cx.add_window_view(|window, cx| {
            let view = workbench(folder(&data), None, folder(&local), window, cx);
            Root::new(view, window, cx)
        });
        let view = root.read_with(cx, |root, _| {
            root.view().clone().downcast::<ProofOfConcept>().unwrap()
        });
        let mut app = Self {
            data,
            local,
            view,
            cx,
        };
        app.settle();
        app
    }

    /// Start with the outfit loaded and its armor shown.
    fn with_dress(cx: &'a mut TestAppContext) -> Self {
        let mut app = Self::start(cx);
        app.double_click("select Outfit.esp");
        app.open_record("Outfit.esp", "ARMO", "Dress");
        app
    }

    fn settle(&mut self) {
        self.cx.run_until_parked();
        // What the last change led to is on the screen after drawing once more.
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn sees(&mut self, name: &str) -> bool {
        self.place(name).is_some()
    }

    fn place(&mut self, name: &str) -> Option<gpui::Point<gpui::Pixels>> {
        if !crate::views::kit::ON_SCREEN.with_borrow(|names| names.contains(name)) {
            return None;
        }
        // GPUI asks for a name that lives as long as the program.
        let bounds = self.cx.debug_bounds(String::leak(name.to_owned()))?;
        let window = self.cx.update(|window, _| window.viewport_size());
        let center = bounds.center();
        let inside = center.x > px(0.)
            && center.y > px(0.)
            && center.x < window.width
            && center.y < window.height;
        assert!(inside, "{name} is outside the window: {bounds:?}");
        Some(center)
    }

    #[track_caller]
    fn press_button(&mut self, name: &str, button: MouseButton, clicks: usize) {
        if name.starts_with("field ") {
            self.scroll_to(name);
        }
        // The app's commands are in the title bar's menu, which is opened first.
        let menu = MENU_ITEMS.iter().find(|(item, _)| *item == name);
        if let Some((_, menu)) = menu
            && !self.sees(name)
        {
            self.press_button(menu, MouseButton::Left, 1);
        }
        let Some(position) = self.place(name) else {
            panic!("{name} is not on the screen. {}", self.status());
        };
        let modifiers = Modifiers::default();
        self.cx.simulate_mouse_move(position, None, modifiers);
        for click_count in 1..=clicks {
            self.cx.simulate_event(MouseDownEvent {
                position,
                modifiers,
                button,
                click_count,
                first_mouse: false,
            });
            self.cx.simulate_event(MouseUpEvent {
                position,
                modifiers,
                button,
                click_count,
            });
        }
        self.settle();
    }

    /// Turn the wheel over the fields until one is there. Rows outside are not drawn.
    fn scroll_to(&mut self, field: &str) {
        for step in 0..40 {
            let list = self.view.read_with(self.cx, |view, _| {
                view.view.lists.fields.0.borrow().base_handle.bounds()
            });
            // A row at the edge can be half hidden, so its middle has to be inside.
            if self.place(field).is_some_and(|at| list.contains(&at)) {
                return;
            }
            // First to the top, then down.
            let y = if step == 0 { 10_000. } else { -84. };
            self.cx.simulate_event(gpui::ScrollWheelEvent {
                position: list.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(y))),
                ..Default::default()
            });
            self.settle();
        }
    }

    #[track_caller]
    fn click(&mut self, name: &str) {
        self.press_button(name, MouseButton::Left, 1);
    }

    #[track_caller]
    fn double_click(&mut self, name: &str) {
        self.press_button(name, MouseButton::Left, 2);
    }

    #[track_caller]
    fn right_click(&mut self, name: &str) {
        self.press_button(name, MouseButton::Right, 1);
    }

    fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.settle();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.settle();
    }

    #[track_caller]
    fn open_record(&mut self, plugin: &str, kind: &str, id: &str) {
        let row = format!("record {plugin} {id}");
        if !self.sees(&row) {
            self.click(&format!("group {plugin} {kind}"));
        }
        self.click(&row);
    }

    /// Fill a box: click it, replace what it says.
    #[track_caller]
    fn fill(&mut self, name: &str, value: &str) {
        self.click(name);
        self.keys("ctrl-a");
        self.type_text(value);
    }

    /// Press on something and let go `by` further.
    #[track_caller]
    fn drag(&mut self, name: &str, by: gpui::Point<gpui::Pixels>) {
        let from = self.place(name).unwrap();
        let none = Modifiers::default();
        self.cx.simulate_mouse_down(from, MouseButton::Left, none);
        for part in [0.5, 1.] {
            let to = from + gpui::point(by.x * part, by.y * part);
            self.cx.simulate_mouse_move(to, MouseButton::Left, none);
        }
        self.cx
            .simulate_mouse_up(from + by, MouseButton::Left, none);
        self.settle();
    }

    /// The EditorID of the record on the right.
    fn shown(&mut self) -> String {
        self.view.read_with(self.cx, |view, _| {
            let id = view.details.as_ref().and_then(|it| it.editor_id.clone());
            let plugin = view.inspected_name.clone().unwrap_or_default();
            let id = String::from_utf8_lossy(&id.unwrap_or_default()).into_owned();
            format!("{plugin} {id}")
        })
    }

    /// Changes that are not saved, as the Changes tab counts them.
    fn changes(&mut self) -> usize {
        self.view.read_with(self.cx, |view, _| view.change_count())
    }

    /// Fields of the open armor that are bold because they are not saved.
    fn marked(&mut self) -> Vec<String> {
        self.view.read_with(self.cx, |view, _| {
            let nodes = view.field_nodes(*b"ARMO").into_iter();
            nodes.filter(|it| it.changed).map(|it| it.label).collect()
        })
    }

    fn save_everything(&mut self) {
        self.click("save-all");
        self.click("save-ticked");
        self.click("save-done");
    }

    /// Type a value in its row, as a user does.
    #[track_caller]
    fn edit(&mut self, field: &str, value: &str) {
        self.double_click(&format!("field {field}"));
        self.keys("ctrl-a");
        self.type_text(value);
        self.keys("enter");
    }

    /// The values of the rows below a key, as the table shows them.
    fn values(&mut self, below: &str) -> Vec<String> {
        self.view.read_with(self.cx, |view, _| {
            let nodes = view.field_nodes(view.active_draft_source().unwrap().signature);
            let below = nodes.iter().filter(|node| node.key.starts_with(below));
            below.map(|node| node.value.clone()).collect()
        })
    }

    /// The line at the bottom of the window.
    fn status(&mut self) -> String {
        self.view.read_with(self.cx, |view, _| {
            let error = view.error.clone().unwrap_or_default();
            format!("{} {error}", view.inspection.clone().unwrap_or_default())
        })
    }

    fn file(&self, name: &str) -> Vec<u8> {
        fs::read(self.data.path().join(name)).unwrap()
    }

    fn backups(&self) -> Vec<PathBuf> {
        let folder = self.local.path().join("SESPstudio").join("backups");
        let files = fs::read_dir(folder).into_iter().flatten();
        files.map(|file| file.unwrap().path()).collect()
    }

    /// A field of a record in a file on disk, read without the app.
    #[track_caller]
    fn signatures(&mut self, id: u32) -> Vec<String> {
        self.view.read_with(self.cx, |view, _| {
            let details = view.details.as_ref().unwrap();
            assert_eq!(view.current_location.as_ref().unwrap().raw_form_id, id);
            let rows = details.subrecords.iter();
            rows.map(|row| String::from_utf8_lossy(&row.signature).into_owned())
                .collect()
        })
    }

    fn saved(&self, name: &str, id: u32, signature: &[u8; 4]) -> Vec<u8> {
        let bytes = self.file(name);
        let nodes = index(&bytes);
        let (offset, header) = nodes
            .iter()
            .find(|(_, header)| {
                matches!(header, sesp_format::NodeHeader::Record { form_id, .. } if *form_id == id)
            })
            .unwrap_or_else(|| panic!("{id:08X} is not in {name}"));
        let start = *offset as usize + sesp_format::RECORD_HEADER_SIZE;
        let details = sesp_format::read_record_details(&bytes[start..], header).unwrap();
        let mut fields = details.subrecords.iter();
        let row = fields.position(|field| field.signature == *signature);
        details.subrecord_bytes(row.unwrap()).unwrap().to_vec()
    }
}

fn index(bytes: &[u8]) -> Vec<(u64, sesp_format::NodeHeader)> {
    let nodes = sesp_format::index_plugin(std::io::Cursor::new(bytes), 1_000).unwrap();
    nodes
        .into_iter()
        .map(|node| (node.offset, node.header))
        .collect()
}

fn weight(data: &[u8]) -> f32 {
    f32::from_le_bytes(data[4..8].try_into().unwrap())
}

#[gpui::test]
fn change_a_weight_save_it_and_restore_the_backup(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let original = app.file(OUTFIT);
    assert!(!app.sees("save-all"));
    app.edit("Weight", "2.5");
    // Nothing is written before saving.
    assert_eq!(app.file(OUTFIT), original);
    app.click("save-all");
    app.click("save-ticked");
    assert_eq!(weight(&app.saved(OUTFIT, 0x0100_0800, b"DATA")), 2.5);
    let backups = app.backups();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(&backups[0]).unwrap(), original);
    app.click("save-done");
    assert!(!app.sees("save-all") && !app.sees("save-done"));

    // The backup comes back as an unsaved change, and only saving writes it.
    let changed = app.file(OUTFIT);
    app.right_click("plugin Outfit.esp");
    app.click("menu-restore");
    app.click("backup-0");
    // It says which value changes, before anything does.
    assert!(app.sees("restores Value and weight · Weight: 2.5 → 4"));
    app.click("restore-picked");
    assert_eq!(app.file(OUTFIT), changed);
    // The record and the value that came back are marked, and nothing else.
    app.open_record(OUTFIT, "ARMO", "Dress");
    assert!(app.sees("record-not-saved"));
    app.scroll_to("field Weight");
    assert_eq!(app.marked(), ["Value and weight", "Weight"]);
    assert!(app.sees("changed Value and weight"));
    // An edit on top of it is marked as well, and undo takes both away.
    app.edit("Value", "60");
    assert_eq!(app.marked(), ["Value and weight", "Value", "Weight"]);
    app.click("undo-draft");
    assert_eq!(app.marked(), ["Value and weight", "Weight"]);
    app.click("undo-draft");
    app.open_record(OUTFIT, "ARMO", "Dress");
    assert!(!app.sees("record-not-saved") && app.marked().is_empty());
    app.click("redo-draft");
    app.open_record(OUTFIT, "ARMO", "Dress");
    assert!(app.sees("record-not-saved"));
    app.keys("ctrl-s");
    app.click("save-ticked");
    assert_eq!(app.file(OUTFIT), original);
    assert_eq!(app.backups().len(), 2);
    app.click("save-done");
    app.open_record(OUTFIT, "ARMO", "Dress");
    assert!(!app.sees("record-not-saved") && app.marked().is_empty());
}

#[gpui::test]
fn copy_a_dress_with_what_it_uses_into_a_new_plugin(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let original = app.file(OUTFIT);
    app.right_click("record Outfit.esp Dress");
    app.click("menu-copy");
    app.click("copy-to-new");
    app.click("new-file-name");
    app.type_text("Red Dress");
    app.click("copy-linked-records");
    app.click("copy-preview");
    app.click("copy-save");
    // The new plugin is listed, and there is no file yet.
    assert!(app.sees("plugin Red Dress.esp"), "{}", app.status());
    assert!(!app.data.path().join("Red Dress.esp").exists());
    app.open_record("Red Dress.esp", "TXST", "DressText_Copy");
    app.edit("Diffuse", "dress\\red.dds");
    app.click("save-all");
    app.click("save-ticked");
    app.click("save-done");

    let id = |signature| {
        let bytes = app.saved("Red Dress.esp", 0x0100_0800, signature);
        u32::from_le_bytes(bytes.try_into().unwrap())
    };
    // The dress uses the new addon, and that uses the new textures.
    let addon = id(b"MODL");
    let textures = app.saved("Red Dress.esp", addon, b"MO3S");
    let texture = u32::from_le_bytes(textures[12..16].try_into().unwrap());
    assert_eq!(
        app.saved("Red Dress.esp", texture, b"TX00"),
        b"dress\\red.dds\0"
    );
    assert_eq!(app.file(OUTFIT), original);
    assert!(app.backups().is_empty());
}

#[gpui::test]
fn an_ai_app_suggests_and_the_user_decides(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let original = app.file(OUTFIT);
    let base = app.local.path().to_owned();
    let change = |part: &str, value: &str| SuggestedChange {
        plugin: OUTFIT.into(),
        form_id: "01000800".into(),
        field: "DATA".into(),
        number: None,
        entry: None,
        part: Some(part.into()),
        action: Action::Set,
        value: Some(value.into()),
        record: None,
    };
    let lighter = Request::SuggestChanges {
        reason: "A dress is light".into(),
        changes: vec![change("Weight", "1"), change("Value", "99")],
    };
    assert!(ask(&base, lighter.clone()).is_err());
    app.click("ai-access");
    app.click("ai-toggle");
    app.click("ai-done");
    assert!(matches!(ask(&base, lighter), Ok(Reply::Data(_))));
    let copy = SuggestedCopy {
        from: OUTFIT.into(),
        records: vec![("01000802".into(), Some("RedText".into()))],
        into: "Red.esp".into(),
        new_plugin: true,
        light: true,
        overrides: false,
    };
    let reason = "For a red one".into();
    let copied = ask(&base, Request::SuggestCopy { reason, copy });
    assert!(matches!(copied, Ok(Reply::Data(_))), "{copied:?}");
    app.settle();

    app.click("review-suggestions");
    app.click("reject-2");
    app.click("approve-1");
    assert!(app.sees("approve-all") && !app.sees("approve-1"));
    app.click("approve-all");
    app.click("review-done");
    assert!(app.sees("plugin Red.esp") && !app.sees("review-suggestions"));
    // Taking the copy back leaves the approved value.
    app.click("undo-draft");
    assert!(!app.sees("plugin Red.esp"));
    assert_eq!(app.file(OUTFIT), original);
    app.click("save-all");
    app.click("save-ticked");
    let saved = app.saved(OUTFIT, 0x0100_0800, b"DATA");
    assert_eq!((weight(&saved), saved[0]), (1., 50));
}

#[gpui::test]
fn closing_with_unsaved_changes_asks_first(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    app.edit("Name", "Day Dress");
    assert!(!app.cx.simulate_close());
    app.settle();
    app.click("save-cancel");
    assert_eq!(app.saved(OUTFIT, 0x0100_0800, b"FULL"), b"Night Dress\0");
    assert!(app.sees("save-all"));
}

#[gpui::test]
fn saving_while_closing_writes_the_change(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    app.edit("Name", "Day Dress");
    assert!(!app.cx.simulate_close());
    app.settle();
    let position = app.place("save-ticked").unwrap();
    app.cx.simulate_click(position, Default::default());
    app.cx.run_until_parked();
    assert_eq!(app.saved(OUTFIT, 0x0100_0800, b"FULL"), b"Day Dress\0");
    assert!(app.cx.windows().is_empty(), "the window is still open");
}

#[gpui::test]
fn a_plugin_of_the_game_cannot_be_typed_into(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    app.click("arrow Skyrim.esm");
    app.open_record("Skyrim.esm", "RACE", "DefaultRace");
    app.double_click("field Editor ID");
    app.type_text("Mine");
    app.keys("enter");
    assert!(!app.sees("save-all"));
    app.right_click("plugin Skyrim.esm");
    assert!(!app.sees("menu-restore"));
}

#[gpui::test]
fn a_type_that_is_only_shown_has_named_values_that_cannot_be_typed_into(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Arrows.esp");
    app.open_record("Arrows.esp", "AMMO", "Arrow");
    assert_eq!(app.shown(), "Arrows.esp Arrow");
    for field in ["Sound - Pick Up", "Damage", "Value"] {
        assert!(app.sees(&format!("field {field}")), "{field}");
    }
    app.double_click("field Damage");
    app.type_text("99");
    app.keys("enter");
    assert!(!app.sees("save-all"));
    assert_eq!(app.changes(), 0);
}

#[gpui::test]
fn a_record_far_down_a_large_group_is_found_by_its_editor_id(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Arrows.esp");
    app.fill("tree-filter", "Arrow5001");
    app.click("record Arrows.esp Arrow5001");
    assert_eq!(app.shown(), "Arrows.esp Arrow5001");
}

#[gpui::test]
fn cells_and_placed_records_without_names_say_where_they_are(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select World.esp");
    // What stands in cells has no list of its own.
    assert!(!app.sees("group World.esp REFR"));
    app.click("group World.esp CELL");
    app.click("open World.esp 00000010");
    app.click("folder World.esp Temporary");
    app.settle();
    let told = app.view.read_with(app.cx, |view, _| view.shown_places());
    assert_eq!(told, ["<19, 28>", "Wall [STAT:00000012]"]);
    // Opening the record inside works as anywhere else, and folding hides it.
    app.click("record World.esp ");
    app.click("folder World.esp Temporary");
    app.settle();
    let told = app.view.read_with(app.cx, |view, _| view.shown_places());
    assert_eq!(told, ["<19, 28>"]);
}

#[gpui::test]
fn cells_stand_in_blocks_and_worlds_as_they_do_in_the_file(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Maps.esp");
    // Interior cells are listed by block and sub-block.
    app.click("group Maps.esp CELL");
    app.click("folder Maps.esp Block 5");
    app.click("folder Maps.esp Sub-Block 9");
    app.click("open Maps.esp 00000020");
    app.click("folder Maps.esp Persistent");
    // Every level stands one step further in than the one that holds it.
    let left: Vec<f32> = [
        "toggle Maps.esp Block 5",
        "toggle Maps.esp Sub-Block 9",
        "open Maps.esp 00000020",
        "toggle Maps.esp Persistent",
    ]
    .iter()
    .map(|name| f32::from(app.place(name).unwrap().x))
    .collect();
    // Arrows of records are wider than those of folders, so compare left edges.
    let half = [4., 4., 7., 4.];
    for at in 1..left.len() {
        let step = (left[at] - half[at]) - (left[at - 1] - half[at - 1]);
        assert!((step - 16.).abs() < 1.5, "{left:?}");
    }
    app.click("record Maps.esp DoorInBathroom");
    assert_eq!(app.shown(), "Maps.esp DoorInBathroom");
    app.click("folder Maps.esp Temporary");
    assert!(app.sees("record Maps.esp TowelOnFloor"));
    // Outdoor cells are inside their world, not in the list of cells.
    assert!(!app.sees("record Maps.esp Beach"));
    app.click("group Maps.esp WRLD");
    app.double_click("record Maps.esp Island");
    app.click("folder Maps.esp Block -1, 0");
    app.click("folder Maps.esp Sub-Block -1, 2");
    assert!(app.sees("record Maps.esp Beach"));
    app.click("open Maps.esp 00000031");
    app.click("folder Maps.esp Visible when distant");
    assert!(app.sees("record Maps.esp Lighthouse"));
    // A search lists matches by type, wherever they stand.
    app.fill("tree-filter", "lighthouse");
    assert!(app.sees("group Maps.esp REFR"));
    assert!(app.sees("record Maps.esp Lighthouse"));
    // Clearing it leaves what was open as it was.
    app.click("tree-filter");
    app.keys("ctrl-a backspace");
    assert!(app.sees("record Maps.esp TowelOnFloor"));
    // It stays open beside another plugin and after being worked on again.
    app.click("plugin Maps.esp");
    app.settle();
    assert!(app.sees("record Maps.esp Lighthouse"));
}

#[gpui::test]
fn lists_inside_a_record_open_and_close_as_groups(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Lists.esp");
    app.open_record("Lists.esp", "CONT", "Chest");
    let rows = |app: &mut App, record: [u8; 4]| {
        app.view.read_with(app.cx, |view, _| {
            let nodes = view.field_nodes(record).into_iter();
            nodes
                .skip_while(|node| node.signature != Some(*b"EDID"))
                .map(|node| format!("{}{} {}", "  ".repeat(node.depth), node.label, node.summary))
                .map(|row| row.trim_end().to_owned())
                .collect::<Vec<_>>()
        })
    };
    let chest = rows(&mut app, *b"CONT");
    assert!(
        chest.iter().any(|row| row == "Items 2 entries"),
        "{chest:#?}"
    );
    assert!(
        chest.iter().any(|row| row.starts_with("  #1 ")),
        "{chest:#?}"
    );
    // Folded away, a list takes one row.
    let folded = app.view.read_with(app.cx, |view, _| {
        let nodes = view.field_nodes(*b"CONT");
        let all = nodes.len();
        let items = nodes.iter().find(|node| node.label == "Items").unwrap();
        let fold = HashSet::from([items.key.clone()]);
        all - crate::views::field_tree::visible(nodes, &fold).len()
    });
    assert!(folded >= 6, "{folded} {chest:#?}");
    app.open_record("Lists.esp", "ALCH", "Potion");
    let potion = rows(&mut app, *b"ALCH");
    for row in ["Effects 2 entries", "    Conditions 2 entries"] {
        assert!(
            potion.iter().any(|it| it.starts_with(row)),
            "{row}: {potion:#?}"
        );
    }
    app.open_record("Lists.esp", "OTFT", "Guard");
    let guard = rows(&mut app, *b"OTFT");
    for row in ["Items 2 entries", "  #1", "  #2"] {
        assert!(
            guard.iter().any(|it| it.starts_with(row)),
            "{row}: {guard:#?}"
        );
    }
}

#[gpui::test]
fn parts_of_a_quest_stand_inside_their_stage_and_alias(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Lists.esp");
    app.open_record("Lists.esp", "QUST", "Errand");
    let rows = app.view.read_with(app.cx, |view, _| {
        let nodes = view.field_nodes(*b"QUST").into_iter();
        nodes
            .map(|node| format!("{}{}", "  ".repeat(node.depth), node.label))
            .collect::<Vec<_>>()
    });
    for row in [
        "Stages",
        "Aliases",
        "  #1 Reference Alias",
        "  #2 Location Alias",
    ] {
        assert!(
            rows.iter()
                .any(|it| it.trim_start_matches(' ') == row.trim_start()),
            "{row}: {rows:#?}"
        );
    }
}

#[gpui::test]
fn a_placed_object_says_what_it_is_and_where_it_stands(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Lists.esp");
    app.open_record("Lists.esp", "REFR", "AppleOnTable");
    let rows = app.view.read_with(app.cx, |view, _| {
        let nodes = view.field_nodes(*b"REFR").into_iter();
        nodes
            .map(|node| format!("{}: {}{}", node.label, node.summary, node.value))
            .collect::<Vec<_>>()
    });
    for part in [
        "Apple \"Red apple\" [MISC:00000801]",
        "Position X: 10",
        "Rotation Z: 180",
    ] {
        assert!(
            rows.iter().any(|row| row.contains(part)),
            "{part}: {rows:#?}"
        );
    }
}

#[gpui::test]
fn links_in_a_record_show_what_they_lead_to(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Lists.esp");
    app.open_record("Lists.esp", "CONT", "Chest");
    let items = |app: &mut App, record: [u8; 4]| {
        app.view.read_with(app.cx, |view, _| {
            let nodes = view.field_nodes(record).into_iter();
            nodes
                .map(|node| format!("{} {}{}", node.label, node.summary, node.value))
                .filter(|row| row.starts_with('#'))
                .collect::<Vec<_>>()
        })
    };
    let chest = items(&mut app, *b"CONT");
    let told = |rows: &[String], text: &str| rows.iter().any(|row| row.contains(text));
    assert!(
        told(&chest, "Apple \"Red apple\" [MISC:00000801]"),
        "{chest:#?}"
    );
    assert!(told(&chest, "Bread [MISC:00000802] · 1"), "{chest:#?}");
    // A list of links names every one of them.
    app.open_record("Lists.esp", "OTFT", "Guard");
    let guard = items(&mut app, *b"OTFT");
    assert!(told(&guard, "Boots [ARMO:00000805]"), "{guard:#?}");
    // Each link says the type of the record it leads to.
    // Bread is not something an outfit can hold, so it is not named as if it were.
    assert!(told(&guard, "[MISC:00000802]"), "{guard:#?}");
}

#[gpui::test]
fn conditions_say_what_they_check(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Lists.esp");
    app.open_record("Lists.esp", "ALCH", "Potion");
    let rows = |app: &mut App| {
        app.view.read_with(app.cx, |view, _| {
            let nodes = view.field_nodes(*b"ALCH").into_iter();
            nodes
                .map(|node| format!("{}: {}", node.label, node.value))
                .collect::<Vec<_>>()
        })
    };
    let potion = rows(&mut app);
    for row in [
        ": GetIsID(Guard) = 1 OR",
        ": Reference: GetScriptVariable(00000014, \"::count_var\") >= Boots",
        "Function: GetIsID",
        "Comparison: >= Boots [ARMO:00000805]",
        "Parameter #1: Guard [OTFT:00000804]",
        "Reference: [00000014]",
        "Next condition: OR",
        "Next condition: AND",
    ] {
        assert!(
            potion.iter().any(|it| it.ends_with(row)),
            "{row}: {potion:#?}"
        );
    }
    app.click("open-settings");
    app.click("language-ko");
    app.click("settings-done");
    let korean = rows(&mut app);
    assert!(korean.iter().any(|it| it == "함수: GetIsID"), "{korean:#?}");
}

#[gpui::test]
fn names_from_string_files_follow_the_chosen_language(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Words.esp");
    app.open_record("Words.esp", "WEAP", "Blade");
    let names = |app: &mut App| app.view.read_with(app.cx, |view, _| view.shown_names());
    assert_eq!(names(&mut app), ["Sword"]);
    app.click("open-settings");
    app.click("language-ko");
    app.click("settings-done");
    assert_eq!(names(&mut app), ["검"]);
}

#[gpui::test]
fn unfolding_another_plugin_stays_on_the_record_screen(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    // Look at the screen before the plugin has been read.
    app.view.update(app.cx, |view, cx| {
        view.click_plugin_arrow("Skyrim.esm".into(), cx);
        assert!(view.loading);
        cx.notify();
    });
    app.cx.update(|window, _| window.refresh());
    let (list, waiting) = app.view.read_with(app.cx, |view, _| {
        (view.browser == BrowserView::Plugins, view.tree_rows().len())
    });
    assert!(!list && waiting > 0);
    app.settle();
    assert!(app.sees("group Skyrim.esm KYWD") && !app.sees("reading-plugin"));
}

#[gpui::test]
fn plugins_are_filtered_ticked_and_searched(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    assert!(app.sees("select Outfit.esp") && !app.sees("load-selected"));
    app.click("select-all");
    app.click("select-none");
    app.click("filter-errors");
    assert!(!app.sees("select Outfit.esp"));
    app.click("filter-active");
    app.click("filter-all");
    app.click("select Patch.esp");
    app.click("filter-selected");
    // What a ticked plugin needs is loaded with it.
    assert!(app.sees("select Outfit.esp") && app.sees("select Unused.esm"));
    app.fill("find-text", "Dress");
    app.click("search-selection-editor-ids");
    app.click("result 0");
    assert!(app.shown().contains("Dress"), "{}", app.shown());
    app.click("back-selection-results");
    app.click("search-first-selection-batch");
    app.click("selection-back-plugins");
    app.click("back-to-records");
    app.click("toolbar-plugins");
    app.click("load-selected");
    assert!(app.shown().starts_with("Patch.esp"), "{}", app.shown());
}

#[gpui::test]
fn records_are_found_by_name_and_form_id(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    app.click("tree-search");
    app.fill("find-form-id", "01000801");
    app.click("search-all-form-ids");
    app.click("result 0");
    assert_eq!(app.shown(), "Outfit.esp DressAA");
    app.click("tree-search");
    app.click("back-form-search");
    app.click("tree-search");
    app.fill("find-text", "DressText");
    app.click("search-all-editor-ids");
    app.click("result 0");
    assert_eq!(app.shown(), "Outfit.esp DressText");
    app.click("tree-search");
    app.click("back-plugin-search");
    app.click("tree-search");
    // Or by type.
    app.fill("find-form-id", "");
    let armors = app.view.read_with(app.cx, |view, _| {
        let mut types = view.inspected.as_ref().unwrap().types.iter();
        types.position(|kind| kind.signature == *b"ARMO").unwrap()
    });
    app.click(&format!("result {armors}"));
    app.fill("find-text", "Dress");
    app.click("search-editor-id");
    app.click("clear-editor-results");
    app.fill("find-form-id", "nonsense");
    assert!(!app.sees("result 0"));
    app.fill("find-form-id", "01000800");
    app.click("result 0");
    assert_eq!(app.shown(), "Outfit.esp Dress");
}

#[gpui::test]
fn links_are_followed_in_both_directions(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    app.open_record("Outfit.esp", "ARMA", "DressAA");
    app.click("tab-referrers");
    app.click("open-referrer-0");
    assert_eq!(app.shown(), "Outfit.esp Dress");
    app.click("tab-fields");
    app.click("overview-back-reference");
    assert_eq!(app.shown(), "Outfit.esp DressAA");
    app.click("record-actions");
    app.click("menu-referrers");
    assert!(app.sees("open-referrer-0"));
    app.click("tab-fields");
    app.click("collapse-fields");
    assert!(!app.sees("field Texture"));
    app.click("expand-fields");
    app.drag("explorer-divider", gpui::point(px(80.), px(0.)));
    let width = app
        .view
        .read_with(app.cx, |view, _| view.view.explorer_width);
    assert!(width.is_some());
}

#[gpui::test]
fn two_versions_of_a_record_are_compared(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.click("select Patch.esp");
    app.double_click("select Outfit.esp");
    app.open_record("Outfit.esp", "ARMO", "Dress");
    app.right_click("record Outfit.esp Dress");
    app.click("menu-matches");
    let patched = app.view.read_with(app.cx, |view, _| {
        let mut found = view.override_results.as_ref().unwrap().matches.iter();
        found.position(|it| it.plugin == "Patch.esp").unwrap()
    });
    app.click(&format!("result {patched}"));
    for row in 0..4 {
        app.click(&format!("result {row}"));
    }
    app.click("toggle-comparison-drafts");
    app.click("inspect-compared-record");
    assert_eq!(app.shown(), "Patch.esp Dress");
    app.click("back-override-results");
    app.click("overrides-back-record");
    assert_eq!(app.shown(), "Outfit.esp Dress");
}

#[gpui::test]
fn texture_lists_are_extended_and_made(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    app.open_record("Outfit.esp", "ARMA", "DressAA");
    app.click("field Alternate textures");
    app.click("choose-new-alternate-texture");
    app.fill("pick-text", "nothing like this");
    assert!(!app.sees("alternate-texture-suggestion-0"));
    app.fill("pick-text", "DressText");
    app.click("alternate-texture-suggestion-0");
    assert!(app.sees("remove-alternate-entry-1"));
    app.click("remove-alternate-entry-1");
    assert!(!app.sees("remove-alternate-entry-1"));

    // The dress on the ground has no list yet.
    app.open_record("Outfit.esp", "ARMO", "Dress");
    app.click("field Model filename");
    app.drag("editor-divider", gpui::point(px(0.), px(-200.)));
    app.click("choose-new-alternate-texture");
    app.fill("pick-text", "DressText");
    app.click("alternate-texture-suggestion-0");
    app.click("edit-alternate-entry-0");
    app.fill("alternate-value-0", "Ground");
    app.click("apply-alternate-0");
    app.fill("alternate-value-1", "2");
    app.click("apply-alternate-1");
    app.click("choose-alternate-texture-0");
    app.click("back-overview-fields");
    app.save_everything();
    let list = app.saved(OUTFIT, 0x0100_0800, b"MO2S");
    let mut expected = 1u32.to_le_bytes().to_vec();
    expected.extend(6u32.to_le_bytes());
    expected.extend(b"Ground");
    expected.extend(0x0100_0802u32.to_le_bytes());
    expected.extend(2i32.to_le_bytes());
    assert_eq!(list, expected);
}

#[gpui::test]
fn a_weapon_is_renamed_and_balanced_in_its_rows(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Armory.esp");
    app.open_record("Armory.esp", "WEAP", "Sword");
    app.edit("Name", "Steel sword");
    app.edit("Speed", "1.25");
    app.edit("Reach", "0.75");
    app.edit("Stagger", "0.5");
    app.edit("Value", "40");
    app.edit("% Mult", "1.5");
    // Picked from the list with the mouse.
    app.double_click("field Attack Sound");
    app.keys("ctrl-a");
    app.type_text("SwingNe");
    app.click("row-choice-0");
    // A folder in the list of paths opens, and a file is taken.
    app.double_click("field Model");
    app.keys("ctrl-a");
    app.type_text("bla");
    app.click("row-choice-0");
    app.click("row-choice-0");
    app.keys("enter");
    app.click("field Keywords");
    app.fill("pick-text", "Iron");
    app.click("add-keyword-0");
    app.click("field Description");
    app.fill("long-text", "Sharp");
    app.click("apply-text");
    assert_eq!(app.changes(), 8, "{}", app.status());
    app.save_everything();
    let saved = |field| app.saved("Armory.esp", 0x800, field);
    assert_eq!(saved(b"FULL"), b"Steel sword\0");
    assert_eq!(saved(b"DESC"), b"Sharp\0");
    assert_eq!(saved(b"MODL"), b"blades\\long.nif\0");
    assert_eq!(saved(b"SNAM"), 0x802u32.to_le_bytes());
    let keywords = [0x803u32.to_le_bytes(), 0x804u32.to_le_bytes()].concat();
    assert_eq!(saved(b"KWDA"), keywords);
    assert_eq!(saved(b"KSIZ"), 2u32.to_le_bytes());
    let number =
        |bytes: &[u8], at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let stats = saved(b"DNAM");
    let got = [number(&stats, 4), number(&stats, 8), number(&stats, 96)];
    assert_eq!(got, [1.25, 0.75, 0.5]);
    assert_eq!(saved(b"DATA")[..4], 40u32.to_le_bytes());
    // The rest of the critical data, its effect too, is as it was.
    let critical = saved(b"CRDT");
    assert_eq!((critical.len(), number(&critical, 4)), (24, 1.5));
    assert_eq!(critical[16..20], 0x805u32.to_le_bytes());
}

#[gpui::test]
fn keywords_flags_and_long_texts_have_a_panel(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    app.click("field Keywords");
    app.fill("pick-text", "Jewelry");
    app.click("add-keyword-0");
    app.click("remove-keyword-0");
    app.click("field Biped body template");
    app.click("body-slot-3");
    app.click("armor-type-2");
    app.click("field Description");
    app.fill("long-text", "A long dress");
    app.click("apply-text");
    app.click("toggle-raw-bytes");
    app.click("back-overview-fields");
    app.open_record("Outfit.esp", "ARMA", "DressAA");
    app.click("field Priority and weight");
    app.click("weight-slider-2");
    app.click("weight-slider-3");
    app.click("reset-field");
    assert_eq!(app.changes(), 3);
    app.save_everything();
    let saved = |field| app.saved(OUTFIT, 0x0100_0800, field);
    let mut keywords = 0x901u32.to_le_bytes().to_vec();
    keywords.extend(0x902u32.to_le_bytes());
    assert_eq!(saved(b"KWDA"), keywords);
    let mut body = 12u32.to_le_bytes().to_vec();
    body.extend(2u32.to_le_bytes());
    assert_eq!(saved(b"BOD2"), body);
    assert_eq!(saved(b"DESC"), b"A long dress\0");
}

#[gpui::test]
fn changes_are_listed_taken_back_and_discarded(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let original = app.file(OUTFIT);
    app.edit("Weight", "2");
    app.edit("Name", "Day Dress");
    app.open_record("Outfit.esp", "ARMA", "DressAA");
    app.click("tab-changes");
    app.click("open-session-draft-0");
    assert_eq!(app.shown(), "Outfit.esp Dress");
    app.click("overview-toggle-values");
    app.click("overview-toggle-values");
    app.click("tab-history");
    app.click("history-step-1");
    assert_eq!(app.changes(), 1);
    app.click("redo-draft");
    assert_eq!(app.changes(), 2);
    app.click("tab-changes");
    app.click("discard-session-draft-0");
    assert_eq!(app.changes(), 1);
    app.click("save-plugin-0");
    app.click("save-row-0");
    assert!(!app.sees("save-ticked"));
    app.click("save-cancel");
    app.click("tab-fields");
    app.right_click("record Outfit.esp Dress");
    app.click("menu-discard");
    app.edit("Weight", "3");
    app.click("toolbar-plugins");
    app.click("review-drafts");
    app.click("discard-drafts");
    assert_eq!(app.changes(), 0);
    assert_eq!(app.file(OUTFIT), original);
}

#[gpui::test]
fn an_unused_master_is_removed_and_the_change_dropped(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    let original = fs::read(app.data.path().join("Patch.esp")).unwrap();
    app.double_click("select Patch.esp");
    let clean = |app: &mut App| {
        app.right_click("plugin Patch.esp");
        app.click("menu-check-masters");
        app.click("masters-preview");
    };
    clean(&mut app);
    app.click("masters-back");
    app.click("masters-preview");
    app.click("masters-save");
    assert!(app.sees("save-all"), "{}", app.status());
    // Dropping it asks, since more than one field is lost.
    app.right_click("plugin Patch.esp");
    app.click("menu-drop-plugin");
    app.keys("escape");
    app.right_click("plugin Patch.esp");
    app.click("menu-drop-plugin");
    app.click("unsaved-drop");
    assert!(!app.sees("save-all"));
    assert_eq!(app.file("Patch.esp"), original);

    clean(&mut app);
    app.click("masters-save");
    app.right_click("plugin Patch.esp");
    app.click("menu-save-plugin");
    app.click("save-ticked");
    let saved = app.file("Patch.esp");
    let (_, header) = sesp_service::read_plugin("Patch.esp".into(), &saved[..]).unwrap();
    assert_eq!(header.masters, ["Skyrim.esm", OUTFIT]);
}

#[gpui::test]
fn an_override_goes_into_a_loaded_plugin(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.click("select Patch.esp");
    app.double_click("select Outfit.esp");
    app.open_record("Outfit.esp", "ARMA", "DressAA");
    for item in ["menu-editor-id", "menu-form-id"] {
        app.right_click("record Outfit.esp DressAA");
        app.click(item);
    }
    let copied = app.cx.read_from_clipboard().and_then(|it| it.text());
    assert_eq!(copied.as_deref(), Some("01000801"));
    app.right_click("record Outfit.esp DressAA");
    app.click("menu-override");
    app.click("copy-to-existing");
    app.click("copy-destination-0");
    app.click("copy-preview");
    app.click("copy-back");
    app.click("copy-preview");
    app.click("copy-save");
    app.save_everything();
    assert_eq!(app.saved("Patch.esp", 0x0100_0801, b"EDID"), b"DressAA\0");
    assert!(!app.sees("save-all"));
}

#[gpui::test]
fn windows_are_closed_without_doing_anything(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let original = app.file(OUTFIT);
    let open_copy = |app: &mut App| {
        app.right_click("record Outfit.esp Dress");
        app.click("menu-copy");
    };
    open_copy(&mut app);
    app.click("copy-cancel");
    open_copy(&mut app);
    app.click("copy-to-new");
    app.click("copy-light");
    app.click("copy-linked-records");
    // One linked record is left out, and then all of them.
    app.click("copy-linked-1");
    app.click("copy-linked-records");
    app.click("copy-close");
    app.click("plugin Outfit.esp");
    app.click("plugin-actions");
    app.click("menu-check-masters");
    app.click("masters-close");
    app.right_click("plugin Outfit.esp");
    app.click("menu-restore");
    app.click("restore-close");
    // A click beside a menu only closes it.
    app.right_click("plugin Outfit.esp");
    app.click("tab-fields");
    assert!(!app.sees("menu-restore"));
    app.click("ai-access");
    app.click("ai-entry-only");
    app.click("ai-copy");
    let copied = app.cx.read_from_clipboard().and_then(|it| it.text());
    assert!(copied.unwrap().starts_with("\"sespstudio\""));
    app.click("ai-close");
    assert_eq!(app.changes(), 0);
    assert_eq!(app.file(OUTFIT), original);
}

#[gpui::test]
fn closing_without_saving_leaves_the_file(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let original = app.file(OUTFIT);
    app.edit("Name", "Day Dress");
    app.cx.simulate_close();
    app.settle();
    let position = app.place("close-unsaved").unwrap();
    app.cx.simulate_click(position, Default::default());
    app.cx.run_until_parked();
    assert!(app.cx.windows().is_empty());
    assert_eq!(app.file(OUTFIT), original);
}

#[gpui::test]
fn a_missing_master_is_named_before_saving(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let original = app.file(OUTFIT);
    let game = app.file("Skyrim.esm");
    let master = app.data.path().join("Skyrim.esm");
    app.edit("Weight", "2");
    // Nothing is said while the master is there.
    app.click("save-all");
    assert!(app.sees("save-row-0") && !app.sees("missing-masters-0"));
    // It disappears while the window is open: it is named, and nothing is written.
    fs::remove_file(&master).unwrap();
    app.click("save-ticked");
    assert!(app.sees("missing-masters-0"), "{}", app.status());
    assert!(app.status().contains("a master is missing"));
    assert_eq!(app.file(OUTFIT), original);
    assert!(app.backups().is_empty());
    // It is named at once when the window opens again, and not any more when it is back.
    app.click("save-cancel");
    app.click("save-all");
    assert!(app.sees("missing-masters-0"));
    app.click("save-cancel");
    fs::write(&master, &game).unwrap();
    app.click("save-all");
    assert!(app.sees("save-row-0") && !app.sees("missing-masters-0"));
    app.click("save-cancel");
    // The user can save all the same.
    fs::remove_file(&master).unwrap();
    app.click("save-all");
    app.click("save-ticked");
    assert_eq!(weight(&app.saved(OUTFIT, 0x0100_0800, b"DATA")), 2.);
    assert!(app.sees("missing-masters-0") && app.sees("save-done"));
}

#[gpui::test]
fn a_changed_link_to_a_missing_master_is_not_saved(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let original = app.file(OUTFIT);
    app.click("field Keywords");
    app.fill("pick-text", "Jewelry");
    app.click("add-keyword-0");
    fs::remove_file(app.data.path().join("Skyrim.esm")).unwrap();
    app.click("save-all");
    app.click("save-ticked");
    // The link cannot be checked. The reason is shown, and the edit is kept.
    let reason = app.view.read_with(app.cx, |view, _| {
        let row = &view.view.save.as_ref().unwrap().rows[0];
        row.result.as_ref().unwrap().as_ref().unwrap_err().clone()
    });
    assert!(reason.contains("a changed link points to"), "{reason}");
    assert_eq!(app.file(OUTFIT), original);
    assert!(app.backups().is_empty());
    app.click("save-cancel");
    assert_eq!(app.changes(), 1);
}

#[gpui::test]
fn a_missing_master_is_named_for_new_plugins_and_plugins_with_copies(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let original = app.file(OUTFIT);
    app.right_click("record Outfit.esp Dress");
    app.click("menu-copy");
    app.click("copy-to-new");
    app.click("new-file-name");
    app.type_text("Red Dress");
    app.click("copy-preview");
    app.click("copy-save");
    app.open_record(OUTFIT, "ARMO", "Dress");
    app.right_click("record Outfit.esp Dress");
    app.click("menu-copy");
    app.click("copy-preview");
    app.click("copy-save");
    fs::remove_file(app.data.path().join("Skyrim.esm")).unwrap();
    app.click("save-all");
    // One is new, the other a file that got a copy. Each names its own masters.
    assert!(app.sees("missing-masters-0") && app.sees("missing-masters-1"));
    assert!(!app.data.path().join("Red Dress.esp").exists());
    app.click("save-ticked");
    assert!(app.sees("save-done"), "{}", app.status());
    assert!(app.data.path().join("Red Dress.esp").exists());
    assert_ne!(app.file(OUTFIT), original);
}

#[gpui::test]
fn a_missing_master_is_named_before_writing_a_copy_elsewhere(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let game = app.file("Skyrim.esm");
    let master = app.data.path().join("Skyrim.esm");
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join(OUTFIT);
    app.edit("Weight", "2");
    app.click("tab-changes");
    app.click("prepare-plugin-copy-0");
    assert!(app.sees("choose-copy-destination") && !app.sees("copy-missing-masters"));
    let choose = |app: &mut App| {
        app.click("choose-copy-destination");
        let copy = copy.clone();
        app.cx.simulate_new_path_selection(|_| Some(copy));
        app.settle();
        app.click("confirm-copy-export");
    };
    // It disappears after the preview: nothing is written.
    fs::remove_file(&master).unwrap();
    choose(&mut app);
    assert!(app.status().contains("no longer in the Data folder"));
    assert!(!copy.exists());
    // Prepared again, it is named, and the copy can be written.
    app.click("prepare-plugin-copy-0");
    assert!(app.sees("copy-missing-masters"));
    choose(&mut app);
    assert!(copy.exists(), "{}", app.status());
    fs::write(&master, game).unwrap();
}

#[gpui::test]
fn a_changed_copy_is_written_to_another_folder(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let original = app.file(OUTFIT);
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join(OUTFIT);
    app.edit("Weight", "2");
    app.click("tab-changes");
    app.click("prepare-plugin-copy-0");
    app.click("choose-copy-destination");
    app.cx.simulate_new_path_selection(|_| Some(copy.clone()));
    app.settle();
    app.click("confirm-copy-export");
    assert_ne!(fs::read(&copy).unwrap(), original, "{}", app.status());
    assert_eq!(app.file(OUTFIT), original);
}

#[gpui::test]
fn rows_links_and_bytes_react_to_clicks(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    app.click("field Description");
    app.click("toggle-raw-bytes");
    app.click("next-bytes");
    app.click("previous-bytes");
    app.click("toggle-raw-bytes");
    app.click("back-overview-fields");
    app.click("collapse-fields");
    app.click("field-arrow-0");
    assert!(app.sees("field Data size"));
    app.click("field Record header");
    assert!(!app.sees("field Data size"));
    app.click("expand-fields");
    app.scroll_to("field Race");
    // The link beside the race leads to it.
    let race = app.view.read_with(app.cx, |view, _| {
        let nodes = view.field_nodes(*b"ARMO");
        nodes.iter().position(|node| node.label == "Race").unwrap()
    });
    app.click(&format!("overview-open-reference-{race}"));
    assert_eq!(app.shown(), "Skyrim.esm DefaultRace");
    app.click("overview-back-reference");
    // Records of a plugin beside the open one have the same menu.
    app.click("arrow Skyrim.esm");
    app.click("group Skyrim.esm KYWD");
    app.open_record("Outfit.esp", "ARMO", "Dress");
    app.right_click("record Skyrim.esm ArmorLight");
    assert!(app.sees("menu-editor-id"));
    app.keys("escape");
    app.click("toolbar-plugins");
    let place = app.view.read_with(app.cx, |view, _| {
        let mut lines = view.lines.iter();
        lines.position(|line| line.starts_with(OUTFIT)).unwrap()
    });
    app.click(&format!("inspect-plugin-{place}"));
    assert!(app.sees("plugin-actions"));
}

#[gpui::test]
fn a_changed_texture_entry_is_listed_and_suggestions_are_rejected(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let base = app.local.path().to_owned();
    app.open_record("Outfit.esp", "ARMA", "DressAA");
    app.edit("3D index", "5");
    app.click("tab-changes");
    app.click("open-session-draft-0");
    assert_eq!(app.shown(), "Outfit.esp DressAA");
    app.click("tab-history");
    assert!(app.sees("history-step-1"));
    // A plugin with edits has to be saved before its masters are cleaned.
    app.right_click("plugin Outfit.esp");
    app.click("menu-check-masters");
    app.click("masters-close");
    app.click("tab-changes");
    app.click("discard-session-draft-0");
    assert_eq!(app.changes(), 0);

    app.click("ai-access");
    app.click("ai-toggle");
    app.click("ai-done");
    let copy = SuggestedCopy {
        from: OUTFIT.into(),
        records: vec![
            ("01000800".into(), Some("RedDress".into())),
            ("01000801".into(), Some("RedDressAA".into())),
        ],
        into: OUTFIT.into(),
        new_plugin: false,
        light: false,
        overrides: false,
    };
    let reason = "A red one".into();
    let copied = ask(&base, Request::SuggestCopy { reason, copy });
    assert!(matches!(copied, Ok(Reply::Data(_))), "{copied:?}");
    app.settle();
    app.click("review-suggestions");
    app.click("review-later");
    app.click("review-suggestions");
    app.click("reject-all");
    app.click("review-close");
    assert!(!app.sees("review-suggestions"));
    assert_eq!(app.changes(), 0);
}

#[gpui::test]
fn developer_mode_shows_the_log_and_how_long_work_takes(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let base = app.local.path().to_owned();
    assert!(!app.sees("developer-panel"));
    // Without the mode, F12 does nothing.
    app.keys("f12");
    assert!(!app.sees("developer-log"));
    app.click("open-settings");
    app.click("developer-mode");
    app.click("settings-done");
    assert!(!app.sees("developer-mode") && app.sees("developer-log"));
    assert!(sesp_service::settings::load_developer_mode(&base).unwrap());

    app.open_record(OUTFIT, "ARMA", "DressAA");
    app.click("developer-performance");
    assert!(app.sees("took open record") && app.sees("took draw window"));
    app.click("developer-copy");
    let copied = |app: &mut App| {
        let copied = app.cx.update(|_, cx| cx.read_from_clipboard());
        copied.unwrap().text().unwrap()
    };
    assert!(copied(&mut app).contains("open record: "));

    // Questions are logged, and the key is not.
    app.click("ai-access");
    app.click("ai-toggle");
    app.click("ai-done");
    let key = fs::read_to_string(base.join("SESPstudio").join("ai-access.json")).unwrap();
    let key: serde_json::Value = serde_json::from_str(&key).unwrap();
    let secrets = key.as_object().unwrap().values();
    let secrets: Vec<_> = secrets
        .filter_map(|it| it.as_str().map(str::to_owned))
        .filter(|it| it.len() >= 32)
        .collect();
    assert!(!secrets.is_empty(), "the key has another form now");
    let question = Request::ReadRecord {
        plugin: OUTFIT.into(),
        form_id: "01000FFF".into(),
    };
    assert!(matches!(ask(&base, question), Ok(Reply::Error(_))));
    app.settle();
    app.click("developer-log");
    app.click("developer-copy");
    let log = copied(&mut app);
    let asked = "AI: read record (Outfit.esp 01000FFF), which failed:";
    assert!(log.contains(asked), "{log}");
    assert!(secrets.iter().all(|secret| !log.contains(secret)));

    // The panel is dragged higher, but not over everything.
    let height = |app: &mut App| {
        let view = app
            .view
            .read_with(app.cx, |view, _| view.view.developer.height);
        view.unwrap()
    };
    app.drag("developer-divider", gpui::point(px(0.), px(-60.)));
    let first = height(&mut app);
    assert!((250. ..350.).contains(&first), "{first}");
    app.drag("developer-divider", gpui::point(px(0.), px(-400.)));
    assert!(height(&mut app) > first);
    app.click("developer-close");
    assert!(!app.sees("developer-log") && app.sees("developer-panel"));
    app.keys("f12");
    assert!(app.sees("developer-log"));
    app.click("developer-panel");
    assert!(!app.sees("developer-log"));

    app.click("open-settings");
    app.click("developer-mode");
    app.keys("escape");
    assert!(!app.sees("developer-mode") && !app.sees("developer-panel"));
    assert!(!sesp_service::settings::load_developer_mode(&base).unwrap());
    // A setting that cannot be kept says so and works until the app closes.
    let settings = base.join("SESPstudio").join("settings.json");
    fs::write(&settings, b"something else").unwrap();
    app.click("open-settings");
    app.click("developer-mode");
    let error = app.view.read_with(app.cx, |view, _| {
        view.view.settings.as_ref().unwrap().error.clone()
    });
    assert!(error.unwrap().contains("could not be saved"));
    app.click("settings-close");
    assert!(app.sees("developer-panel"));
    assert_eq!(fs::read(&settings).unwrap(), b"something else");
}

#[gpui::test]
fn the_app_is_switched_to_korean_and_back(cx: &mut TestAppContext) {
    let mut app = App::with_dress(cx);
    let base = app.local.path().to_owned();
    let saved = || sesp_service::settings::load_language(&base).unwrap();
    app.open_record(OUTFIT, "ARMO", "Dress");
    assert!(app.sees("field Name"));

    app.click("open-settings");
    app.click("language-ko");
    assert_eq!(saved().as_deref(), Some("ko"));
    app.click("settings-done");
    // Field names are in Korean; the values stay as in the file.
    assert!(app.sees("field 이름") && !app.sees("field Name"));

    // A message is shown in Korean and logged in English.
    app.edit("이름", "Day Dress");
    assert!(
        app.status().contains("세션에 적용했습니다"),
        "{}",
        app.status()
    );
    app.settle();
    let log = sesp_service::logs::app()
        .recent(500)
        .1
        .into_iter()
        .map(|entry| entry.text)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(log.contains("Text draft applied to this session"), "{log}");
    assert!(!log.contains("세션에"), "{log}");

    app.click("open-settings");
    app.click("language-windows");
    assert_eq!(saved(), None);
    app.click("language-en");
    app.click("settings-done");
    assert!(app.sees("field Name"));
}

#[gpui::test]
fn a_korean_start_still_reads_the_folder_line(cx: &mut TestAppContext) {
    crate::language::choose(Some("ko"), None);
    let app = App::start(cx);
    // The plugin screen builds its one-line summary from these two lines.
    app.view.read_with(app.cx, |view, _| {
        assert!(view.lines[0].starts_with("Directory: "), "{:?}", view.lines);
        assert!(
            view.lines[1].starts_with("Visible plugin files: "),
            "{:?}",
            view.lines
        );
    });
}

#[gpui::test]
fn a_recipe_gets_other_ingredients_and_another_result(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "COBJ", "RecipeSword");
    // The rows of the last ingredient are the ones found by name.
    app.edit("Count", "3");
    app.double_click("field Ingredient");
    app.keys("ctrl-a");
    app.type_text("Strips");
    app.click("row-choice-0");
    assert_eq!(app.changes(), 1, "{}", app.status());
    let shown = app.values("Items#1/1/");
    assert_eq!(shown, ["LeatherStrips [MISC:00000803]", "3"]);
    // Below the rows, one is added and the first is removed.
    app.click("field Ingredient");
    app.fill("pick-text", "Gold");
    app.click("add-ingredient-0");
    app.click("remove-ingredient-0");
    assert_eq!(app.values("Items#1/0/")[1], "3");
    assert_eq!(app.values("Items#1/1/"), ["IngotGold [MISC:00000804]", "1"]);
    // The added one is now the last, and its rows still take changes.
    app.edit("Count", "5");
    // The list of ingredients below the rows closes when another field is taken.
    app.scroll_to("field Editor ID");
    app.click("field Editor ID");
    app.scroll_to("field Workbench keyword");
    app.edit("Created Object Count", "2");
    app.double_click("field Created item");
    app.keys("ctrl-a");
    app.type_text("SwordSteel");
    app.keys("enter");
    app.double_click("field Workbench keyword");
    app.keys("ctrl-a");
    app.type_text("Rack");
    app.click("row-choice-0");
    assert_eq!(app.changes(), 4, "{}", app.status());
    app.save_everything();
    let saved = |field| app.saved("Forge.esp", 0x800, field);
    assert_eq!(saved(b"COCT"), 2u32.to_le_bytes());
    let entry = |item: u32, count: i32| [item.to_le_bytes(), count.to_le_bytes()].concat();
    // The first that is left, then the added one.
    assert_eq!(saved(b"CNTO"), entry(0x803, 3));
    let file = app.file("Forge.esp");
    let written = [
        sub(b"CNTO", &entry(0x803, 3)),
        sub(b"CNTO", &entry(0x804, 5)),
    ]
    .concat();
    assert!(file.windows(written.len()).any(|at| at == written));
    assert_eq!(saved(b"NAM1"), 2u16.to_le_bytes());
    assert_eq!(saved(b"CNAM"), 0x806u32.to_le_bytes());
    assert_eq!(saved(b"BNAM"), 0x808u32.to_le_bytes());
}

#[gpui::test]
fn an_outfit_gets_other_armor(cx: &mut TestAppContext) {
    let mut app = App::start(cx);
    app.double_click("select Forge.esp");
    app.open_record("Forge.esp", "OTFT", "GuardOutfit");
    // A row takes another item, picked with the mouse.
    app.double_click("field #1");
    app.keys("ctrl-a");
    app.type_text("Hood");
    app.click("row-choice-0");
    assert_eq!(app.changes(), 1, "{}", app.status());
    let shown = app.values("INAM#1/");
    assert_eq!(
        shown,
        ["GuardHood [ARMO:0000080D]", "GuardHelmet [ARMO:0000080A]"]
    );
    // One already in the list is refused and nothing changes.
    app.double_click("field #2");
    app.keys("ctrl-a");
    app.type_text("Hood");
    app.click("row-choice-0");
    assert!(app.status().contains("already has"), "{}", app.status());
    app.keys("escape");
    // Below the rows, a leveled list is added and the first piece is removed.
    app.click("field #2");
    app.fill("pick-text", "LootGloves");
    app.click("add-keyword-0");
    app.click("remove-keyword-0");
    let shown = app.values("INAM#1/");
    assert_eq!(
        shown,
        ["GuardHelmet [ARMO:0000080A]", "LootGloves [LVLI:0000080B]"]
    );
    app.save_everything();
    let written = [0x80Au32.to_le_bytes(), 0x80Bu32.to_le_bytes()].concat();
    assert_eq!(app.saved("Forge.esp", 0x80C, b"INAM"), written);
}
