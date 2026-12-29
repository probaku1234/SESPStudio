// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Skyrim SE/AE record types, checked against SSEEdit's definitions.

use crate::{
    Data, Edit, Field, File, Group, Kind, Member, Record, Signature, Size, Subrecord, Text,
};

/// Names that hold for a subrecord in any record type that does not name it itself.
pub const COMMON_TITLES: &[(Signature, &str)] = &[
    (*b"EDID", "Editor ID"),
    (*b"OBND", "Object bounds"),
    (*b"FULL", "Name"),
    (*b"DESC", "Description"),
    (*b"KSIZ", "Keyword count"),
    (*b"KWDA", "Keywords"),
];

const ALLOWED: Edit = Edit::Allowed;
const LOCKED: Edit = Edit::Locked;

const fn field(name: &'static str, offset: usize, kind: Kind, edit: Edit) -> Field {
    Field {
        name,
        offset,
        kind,
        edit,
    }
}

const fn sub(signature: &[u8; 4], data: Data) -> Subrecord {
    Subrecord {
        signature: *signature,
        title: None,
        data,
        target: None,
        any_of: &[],
    }
}

impl Subrecord {
    const fn titled(mut self, title: &'static str) -> Self {
        self.title = Some(title);
        self
    }

    const fn to(mut self, target: &[u8; 4]) -> Self {
        self.target = Some(*target);
        self
    }

    const fn any(mut self, targets: &'static [[u8; 4]]) -> Self {
        self.any_of = targets;
        self
    }

    const fn member(self) -> Member {
        Member::One(self)
    }
}

const fn group(name: &'static str, repeats: bool, members: &'static [Member]) -> Member {
    Member::Group(Group {
        name,
        repeats,
        members,
    })
}

const fn record(
    signature: &[u8; 4],
    name: &'static str,
    complete: bool,
    members: &'static [Member],
) -> Record {
    Record {
        signature: *signature,
        name,
        complete,
        members,
    }
}

const fn values(size: usize, fields: &'static [Field]) -> Data {
    Data::Struct {
        size: Size::Exact(size),
        fields,
    }
}

const fn text(label: &'static str) -> Data {
    Data::Text(Text {
        label,
        editable: false,
        multiline: false,
        file: None,
    })
}

const fn editable_text(label: &'static str, multiline: bool) -> Data {
    Data::Text(Text {
        label,
        editable: true,
        multiline,
        file: None,
    })
}

const fn path(label: &'static str, file: File) -> Data {
    Data::Text(Text {
        label,
        editable: true,
        multiline: false,
        file: Some(file),
    })
}

/// One link that may be changed.
macro_rules! link {
    ($name:literal) => {
        values(4, &[field($name, 0, Kind::FormId, ALLOWED)])
    };
}

macro_rules! link_to {
    ($signature:literal, $name:literal, $target:literal) => {
        sub($signature, link!($name))
            .titled($name)
            .to($target)
            .member()
    };
}

/// A model path with its hashes and alternate textures.
macro_rules! model {
    ($name:literal, $path:literal, $hash:literal, $alternate:literal, $title:literal) => {
        group(
            $name,
            false,
            &[
                sub($path, path($name, File::Model)).titled($name).member(),
                sub($hash, Data::NoLinks)
                    .titled("Model information")
                    .member(),
                sub($alternate, Data::AlternateTextures)
                    .titled($title)
                    .to(b"TXST")
                    .member(),
            ],
        )
    };
}

/// One entry of a list, with its optional ownership data.
macro_rules! entry {
    ($name:literal, $signature:literal, $data:expr) => {
        group(
            $name,
            true,
            &[
                sub($signature, $data).titled($name).member(),
                sub(b"COED", Data::Unknown).member(),
            ],
        )
    };
}

const BODY_SLOTS: &[(u32, &str)] = &[
    (1 << 0, "30 - Head"),
    (1 << 1, "31 - Hair"),
    (1 << 2, "32 - Body"),
    (1 << 3, "33 - Hands"),
    (1 << 4, "34 - Forearms"),
    (1 << 5, "35 - Amulet"),
    (1 << 6, "36 - Ring"),
    (1 << 7, "37 - Feet"),
    (1 << 8, "38 - Calves"),
    (1 << 9, "39 - Shield"),
    (1 << 10, "40 - Tail"),
    (1 << 11, "41 - Long hair"),
    (1 << 12, "42 - Circlet"),
    (1 << 13, "43 - Ears"),
    (1 << 14, "44 - Unnamed"),
    (1 << 15, "45 - Unnamed"),
    (1 << 16, "46 - Unnamed"),
    (1 << 17, "47 - Unnamed"),
    (1 << 18, "48 - Unnamed"),
    (1 << 19, "49 - Unnamed"),
    (1 << 20, "50 - Decapitate head"),
    (1 << 21, "51 - Decapitate"),
    (1 << 22, "52 - Unnamed"),
    (1 << 23, "53 - Unnamed"),
    (1 << 24, "54 - Unnamed"),
    (1 << 25, "55 - Unnamed"),
    (1 << 26, "56 - Unnamed"),
    (1 << 27, "57 - Unnamed"),
    (1 << 28, "58 - Unnamed"),
    (1 << 29, "59 - Unnamed"),
    (1 << 30, "60 - Unnamed"),
    (1 << 31, "61 - FX01"),
];

const OBJECT_BOUNDS: &[Field] = &[
    field("X1", 0, Kind::Signed16, ALLOWED),
    field("Y1", 2, Kind::Signed16, ALLOWED),
    field("Z1", 4, Kind::Signed16, ALLOWED),
    field("X2", 6, Kind::Signed16, ALLOWED),
    field("Y2", 8, Kind::Signed16, ALLOWED),
    field("Z2", 10, Kind::Signed16, ALLOWED),
];

const WEAPON_FLAGS: &[(u32, &str)] = &[
    (1, "Ignores Normal Weapon Resistance"),
    (2, "Automatic (unused)"),
    (4, "Has Scope (unused)"),
    (8, "Can't Drop"),
    (16, "Hide Backpack (unused)"),
    (32, "Embedded Weapon"),
    (64, "Don't Use 1st Person IS Anim (unused)"),
    (128, "Non-playable"),
];

const ON_HIT: &[(u32, &str)] = &[
    (0, "No formula behaviour"),
    (1, "Dismember only"),
    (2, "Explode only"),
    (3, "No dismember/explode"),
];

const WEAPON_FLAGS_2: &[(u32, &str)] = &[
    (1, "Player Only"),
    (2, "NPCs Use Ammo"),
    (4, "No Jam After Reload (unused)"),
    (8, "Unknown 4"),
    (16, "Minor Crime"),
    (32, "Range Fixed"),
    (64, "Not Used in Normal Combat"),
    (128, "Override - Damage to Weapon Mult"),
    (256, "Don't Use 3rd Person IS Anim (unused)"),
    (512, "Burst Shot"),
    (1024, "Rumble - Alternate"),
    (2048, "Long Bursts"),
    (4096, "Non-hostile"),
    (8192, "Bound Weapon"),
];

const SLIDER: &[(u32, &str)] = &[(1, "Unknown 0"), (2, "Enabled")];

const ARMOR_TYPES: &[(u32, &str)] = &[(0, "Light Armor"), (1, "Heavy Armor"), (2, "Clothing")];

const BIPED: Data = values(
    8,
    &[
        field("Body slots", 0, Kind::Flags32(BODY_SLOTS), ALLOWED),
        field("Armor type", 4, Kind::Enum32(ARMOR_TYPES), ALLOWED),
    ],
);

/// The older body template. General flags stand between the slots and the armor type,
/// and the oldest records end before the armor type.
const BIPED_OLD: Data = Data::Struct {
    size: Size::Prefix(8),
    fields: &[
        field("Body slots", 0, Kind::Flags32(BODY_SLOTS), ALLOWED),
        field("Armor type", 8, Kind::Enum32(ARMOR_TYPES), ALLOWED),
    ],
};

const ARMO: &[Member] = &[
    sub(b"EDID", Data::NoLinks).member(),
    sub(b"BODT", BIPED_OLD).titled("Body template").member(),
    sub(b"BMCT", Data::NoLinks).member(),
    sub(b"KSIZ", Data::NoLinks).member(),
    sub(b"ICON", path("Icon Image", File::Texture))
        .titled("Icon Image")
        .member(),
    sub(b"MICO", path("Message Icon", File::Texture))
        .titled("Message Icon")
        .member(),
    sub(b"ICO2", path("Icon Image", File::Texture))
        .titled("Icon Image")
        .member(),
    sub(b"MIC2", path("Message Icon", File::Texture))
        .titled("Message Icon")
        .member(),
    sub(b"OBND", values(12, OBJECT_BOUNDS)).member(),
    sub(
        b"FULL",
        Data::LocalString {
            label: "Name",
            rules: *b"CNAM",
        },
    )
    .member(),
    sub(
        b"DESC",
        Data::LocalString {
            label: "Description",
            rules: *b"SNAM",
        },
    )
    .member(),
    sub(b"BOD2", BIPED).titled("Biped body template").member(),
    sub(
        b"DATA",
        values(
            8,
            &[
                field("Value", 0, Kind::Signed32, ALLOWED),
                field("Weight", 4, Kind::Float32, ALLOWED),
            ],
        ),
    )
    .titled("Value and weight")
    .member(),
    sub(
        b"DNAM",
        values(4, &[field("Armor rating", 0, Kind::Hundredths, ALLOWED)]),
    )
    .titled("Armor rating")
    .member(),
    link_to!(b"EITM", "Object Effect", b"ENCH"),
    link_to!(b"YNAM", "Sound - Pick Up", b"SNDR"),
    link_to!(b"ZNAM", "Sound - Put Down", b"SNDR"),
    link_to!(b"ETYP", "Equipment Type", b"EQUP"),
    link_to!(b"BIDS", "Bash Impact Data Set", b"IPDS"),
    link_to!(b"BAMT", "Alternate Block Material", b"MATT"),
    sub(b"RNAM", link!("Race"))
        .titled("Race")
        .to(b"RACE")
        .member(),
    sub(b"MODL", link!("Armor addon"))
        .titled("Armature")
        .to(b"ARMA")
        .member(),
    sub(b"TNAM", link!("Template armor"))
        .titled("Template armor")
        .to(b"ARMO")
        .member(),
    sub(b"KWDA", Data::Links).to(b"KYWD").member(),
    model!(
        "Male world model",
        b"MOD2",
        b"MO2T",
        b"MO2S",
        "Male alternate texture"
    ),
    model!(
        "Female world model",
        b"MOD4",
        b"MO4T",
        b"MO4S",
        "Female alternate texture"
    ),
    sub(b"MO3T", Data::Unknown)
        .titled("Model information")
        .member(),
    sub(b"MO5T", Data::Unknown)
        .titled("Model information")
        .member(),
];

const ARMA: &[Member] = &[
    sub(b"EDID", Data::NoLinks).member(),
    sub(b"BODT", BIPED_OLD).titled("Body template").member(),
    sub(b"BOD2", BIPED).titled("Biped body template").member(),
    sub(
        b"DNAM",
        Data::Struct {
            size: Size::Prefix(12),
            fields: &[
                field("Male priority", 0, Kind::Unsigned8, ALLOWED),
                field("Female priority", 1, Kind::Unsigned8, ALLOWED),
                field("Male weight slider", 2, Kind::Flags8(SLIDER), Edit::Bits(2)),
                field(
                    "Female weight slider",
                    3,
                    Kind::Flags8(SLIDER),
                    Edit::Bits(2),
                ),
                field("Detection sound value", 6, Kind::Unsigned8, ALLOWED),
                field("Weapon adjust", 8, Kind::Float32, Edit::Negative),
            ],
        },
    )
    .titled("Priority and weight")
    .member(),
    sub(b"RNAM", link!("Race"))
        .titled("Race")
        .to(b"RACE")
        .member(),
    sub(b"MODL", link!("Additional race"))
        .titled("Additional race")
        .to(b"RACE")
        .member(),
    sub(b"NAM0", link!("Male skin texture"))
        .to(b"TXST")
        .member(),
    sub(b"NAM1", link!("Female skin texture"))
        .to(b"TXST")
        .member(),
    link_to!(b"NAM2", "Male Skin Texture Swap List", b"FLST"),
    link_to!(b"NAM3", "Female Skin Texture Swap List", b"FLST"),
    link_to!(b"SNDD", "Footstep Sound", b"FSTS"),
    link_to!(b"ONAM", "Art Object", b"ARTO"),
    model!(
        "Male world model",
        b"MOD2",
        b"MO2T",
        b"MO2S",
        "Male alternate texture"
    ),
    model!(
        "Female world model",
        b"MOD3",
        b"MO3T",
        b"MO3S",
        "Female alternate texture"
    ),
    model!(
        "Male first-person model",
        b"MOD4",
        b"MO4T",
        b"MO4S",
        "Male first-person texture"
    ),
    model!(
        "Female first-person model",
        b"MOD5",
        b"MO5T",
        b"MO5S",
        "Female first-person texture"
    ),
];

/// Decal settings of a texture set. The last byte and two before the color are unused.
const DECAL: Data = values(
    36,
    &[
        field("Min Width", 0, Kind::Float32, ALLOWED),
        field("Max Width", 4, Kind::Float32, ALLOWED),
        field("Min Height", 8, Kind::Float32, ALLOWED),
        field("Max Height", 12, Kind::Float32, ALLOWED),
        field("Depth", 16, Kind::Float32, ALLOWED),
        field("Shininess", 20, Kind::Float32, ALLOWED),
        field("Parallax scale", 24, Kind::Float32, ALLOWED),
        field("Parallax passes", 28, Kind::Unsigned8, Edit::AtMost(30)),
        field(
            "Decal flags",
            29,
            Kind::Flags8(&[
                (1, "Parallax"),
                (2, "Alpha blending"),
                (4, "Alpha testing"),
                (8, "No subtextures"),
            ]),
            Edit::Bits(15),
        ),
        field("Red", 32, Kind::Unsigned8, ALLOWED),
        field("Green", 33, Kind::Unsigned8, ALLOWED),
        field("Blue", 34, Kind::Unsigned8, ALLOWED),
    ],
);

const TXST: &[Member] = &[
    sub(b"EDID", Data::NoLinks).member(),
    sub(b"OBND", values(12, OBJECT_BOUNDS)).member(),
    sub(b"DODT", DECAL).titled("Decal data").member(),
    sub(
        b"DNAM",
        values(
            2,
            &[field(
                "Texture flags",
                0,
                Kind::Flags16(&[
                    (1, "No Specular Map"),
                    (2, "Facegen Textures"),
                    (4, "Has Model Space Normal Map"),
                ]),
                Edit::Bits(7),
            )],
        ),
    )
    .titled("Flags")
    .member(),
    sub(b"TX00", path("Diffuse", File::Texture))
        .titled("Diffuse")
        .member(),
    sub(b"TX01", path("Normal/Gloss", File::Texture))
        .titled("Normal/Gloss")
        .member(),
    sub(
        b"TX02",
        path("Environment Mask/Subsurface Tint", File::Texture),
    )
    .titled("Environment mask")
    .member(),
    sub(b"TX03", path("Glow/Detail Map", File::Texture))
        .titled("Glow/Detail")
        .member(),
    sub(b"TX04", path("Height", File::Texture))
        .titled("Height")
        .member(),
    sub(b"TX05", path("Environment", File::Texture))
        .titled("Environment")
        .member(),
    sub(b"TX06", path("Multilayer", File::Texture))
        .titled("Multilayer")
        .member(),
    sub(b"TX07", path("Backlight Mask/Specular", File::Texture))
        .titled("Specular")
        .member(),
];

/// What a recipe may use up, and what it may make, as SSEEdit allows.
const INGREDIENT_TYPES: &[Signature] = &[
    *b"ARMO", *b"AMMO", *b"APPA", *b"MISC", *b"WEAP", *b"BOOK", *b"LVLI", *b"KEYM", *b"ALCH",
    *b"INGR", *b"LIGH", *b"SLGM", *b"SCRL",
];
const CREATED_TYPES: &[Signature] = &[
    *b"ALCH", *b"AMMO", *b"ARMO", *b"BOOK", *b"INGR", *b"KEYM", *b"LIGH", *b"MISC", *b"SCRL",
    *b"SLGM", *b"WEAP",
];

const COBJ: &[Member] = &[
    group(
        "Ingredient",
        true,
        &[
            sub(
                b"CNTO",
                values(
                    8,
                    &[
                        field("Ingredient", 0, Kind::FormId, LOCKED),
                        field("Count", 4, Kind::Signed32, LOCKED),
                    ],
                ),
            )
            .titled("Ingredient")
            .any(INGREDIENT_TYPES)
            .member(),
            sub(b"COED", Data::Unknown).member(),
        ],
    ),
    sub(
        b"CNAM",
        values(4, &[field("Created object", 0, Kind::FormId, ALLOWED)]),
    )
    .titled("Created item")
    .any(CREATED_TYPES)
    .member(),
    sub(
        b"BNAM",
        values(4, &[field("Workbench keyword", 0, Kind::FormId, ALLOWED)]),
    )
    .titled("Workbench keyword")
    .to(b"KYWD")
    .member(),
    sub(
        b"NAM1",
        values(
            2,
            &[field("Created object count", 0, Kind::Unsigned16, ALLOWED)],
        ),
    )
    .member(),
];

const TES4: &[Member] = &[
    sub(
        b"HEDR",
        values(
            12,
            &[
                field("Version", 0, Kind::Float32, LOCKED),
                field("Declared records/groups", 4, Kind::Unsigned32, LOCKED),
                field("Next object ID", 8, Kind::Hex32, LOCKED),
            ],
        ),
    )
    .titled("Header")
    .member(),
    sub(b"CNAM", editable_text("Author", false))
        .titled("Author")
        .member(),
    sub(b"SNAM", editable_text("Description", true))
        .titled("Description")
        .member(),
    sub(b"MAST", text("Master")).titled("Master").member(),
    sub(b"DATA", Data::Unknown).titled("Unknown").member(),
    sub(b"INTV", Data::Unknown).titled("Unknown").member(),
    sub(b"INCC", Data::Unknown)
        .titled("Interior cell count")
        .member(),
    sub(b"ONAM", Data::Unknown)
        .titled("Overridden forms")
        .member(),
];

/// A link that may be changed to another record of one type.
const WEAP: &[Member] = &[
    sub(b"OBND", values(12, OBJECT_BOUNDS)).member(),
    sub(
        b"FULL",
        Data::LocalString {
            label: "Name",
            rules: *b"CNAM",
        },
    )
    .member(),
    sub(b"MODL", path("Model", File::Model))
        .titled("Model")
        .member(),
    link_to!(b"EITM", "Object Effect", b"ENCH"),
    sub(
        b"EAMT",
        values(
            2,
            &[field("Enchantment Amount", 0, Kind::Unsigned16, ALLOWED)],
        ),
    )
    .titled("Enchantment Amount")
    .member(),
    link_to!(b"ETYP", "Equipment Type", b"EQUP"),
    link_to!(b"BIDS", "Block Bash Impact Data Set", b"IPDS"),
    link_to!(b"BAMT", "Alternate Block Material", b"MATT"),
    link_to!(b"YNAM", "Sound - Pick Up", b"SNDR"),
    link_to!(b"ZNAM", "Sound - Put Down", b"SNDR"),
    sub(b"KWDA", Data::Links).to(b"KYWD").member(),
    sub(
        b"DESC",
        Data::LocalString {
            label: "Description",
            rules: *b"SNAM",
        },
    )
    .member(),
    link_to!(b"INAM", "Impact Data Set", b"IPDS"),
    link_to!(b"WNAM", "1st Person Model Object", b"STAT"),
    link_to!(b"SNAM", "Attack Sound", b"SNDR"),
    link_to!(b"XNAM", "Attack Sound 2D", b"SNDR"),
    link_to!(b"NAM7", "Attack Loop Sound", b"SNDR"),
    link_to!(b"TNAM", "Attack Fail Sound", b"SNDR"),
    link_to!(b"UNAM", "Idle Sound", b"SNDR"),
    link_to!(b"NAM9", "Equip Sound", b"SNDR"),
    link_to!(b"NAM8", "Unequip Sound", b"SNDR"),
    sub(
        b"DATA",
        values(
            10,
            &[
                field("Value", 0, Kind::Unsigned32, ALLOWED),
                field("Weight", 4, Kind::Float32, ALLOWED),
                field("Damage", 8, Kind::Unsigned16, ALLOWED),
            ],
        ),
    )
    .titled("Game Data")
    .member(),
    sub(
        b"DNAM",
        Data::Struct {
            size: Size::Prefix(100),
            // Types, skills and flags are shown from SSEEdit's description and are
            // not offered for typing as bare numbers.
            fields: &[
                field("Animation Type", 0, Kind::Unsigned8, LOCKED),
                field("Speed", 4, Kind::Float32, ALLOWED),
                field("Reach", 8, Kind::Float32, ALLOWED),
                field("Flags", 12, Kind::Flags16(WEAPON_FLAGS), LOCKED),
                field("Sight FOV", 16, Kind::Float32, ALLOWED),
                field("Base VATS To-Hit Chance", 24, Kind::Unsigned8, ALLOWED),
                field("Attack Animation", 25, Kind::Unsigned8, LOCKED),
                field("# Projectiles", 26, Kind::Unsigned8, ALLOWED),
                field("Embedded Weapon Actor Value", 27, Kind::Unsigned8, LOCKED),
                field("Range Min", 28, Kind::Float32, ALLOWED),
                field("Range Max", 32, Kind::Float32, ALLOWED),
                field("On Hit", 36, Kind::Enum32(ON_HIT), LOCKED),
                field("Flags2", 40, Kind::Flags32(WEAPON_FLAGS_2), LOCKED),
                field("Animation Attack Mult", 44, Kind::Float32, ALLOWED),
                field("Fire Rate", 48, Kind::Float32, ALLOWED),
                field("Rumble - Left Motor Strength", 52, Kind::Float32, ALLOWED),
                field("Rumble - Right Motor Strength", 56, Kind::Float32, ALLOWED),
                field("Rumble - Duration", 60, Kind::Float32, ALLOWED),
                field(
                    "Override - Damage to Weapon Mult",
                    64,
                    Kind::Float32,
                    ALLOWED,
                ),
                field("Attack Shots/Sec", 68, Kind::Float32, ALLOWED),
                field("Skill", 76, Kind::Signed32, LOCKED),
                field("Resist", 88, Kind::Signed32, LOCKED),
                field("Stagger", 96, Kind::Float32, ALLOWED),
            ],
        },
    )
    .titled("Data")
    .member(),
    sub(
        b"CRDT",
        Data::Struct {
            // The critical effect stands at a different place in older records.
            size: Size::Prefix(9),
            fields: &[
                field("Damage", 0, Kind::Unsigned16, ALLOWED),
                field("% Mult", 4, Kind::Float32, ALLOWED),
                field("On Death", 8, Kind::Unsigned8, LOCKED),
            ],
        },
    )
    .titled("Critical Data")
    .member(),
    link_to!(b"CNAM", "Template", b"WEAP"),
];

const MISC: &[Member] = &[sub(
    b"DATA",
    values(
        8,
        &[
            field("Value", 0, Kind::Signed32, ALLOWED),
            field("Weight", 4, Kind::Float32, ALLOWED),
        ],
    ),
)
.member()];

const HEAD_PART_FLAGS: &[(u32, &str)] = &[
    (1, "Playable"),
    (2, "Male"),
    (4, "Female"),
    (8, "Is Extra Part"),
    (16, "Use Solid Tint"),
];

const HEAD_PART_TYPES: &[(u32, &str)] = &[
    (0, "Misc"),
    (1, "Face"),
    (2, "Eyes"),
    (3, "Hair"),
    (4, "Facial Hair"),
    (5, "Scar"),
    (6, "Eyebrows"),
];

const MORPH_TYPES: &[(u32, &str)] = &[(0, "Race Morph"), (1, "Tri"), (2, "Chargen Morph")];

const HDPT: &[Member] = &[
    sub(
        b"FULL",
        Data::LocalString {
            label: "Name",
            rules: *b"CNAM",
        },
    )
    .member(),
    sub(b"MODL", path("Model", File::Model))
        .titled("Model")
        .member(),
    sub(
        b"DATA",
        values(
            1,
            &[field(
                "Head part flags",
                0,
                Kind::Flags8(HEAD_PART_FLAGS),
                ALLOWED,
            )],
        ),
    )
    .member(),
    sub(
        b"PNAM",
        values(
            4,
            &[field(
                "Head part type",
                0,
                Kind::Enum32(HEAD_PART_TYPES),
                ALLOWED,
            )],
        ),
    )
    .member(),
    link_to!(b"HNAM", "Part", b"HDPT"),
    sub(
        b"NAM0",
        values(
            4,
            &[field("Part Type", 0, Kind::Enum32(MORPH_TYPES), ALLOWED)],
        ),
    )
    .titled("Part Type")
    .member(),
    sub(b"NAM1", path("Filename", File::Morph))
        .titled("Filename")
        .member(),
    link_to!(b"TNAM", "Texture Set", b"TXST"),
    link_to!(b"CNAM", "Color", b"CLFM"),
    link_to!(b"RNAM", "Valid Races", b"FLST"),
];

const OUTFIT_TYPES: &[[u8; 4]] = &[*b"ARMO", *b"LVLI"];

const OTFT: &[Member] = &[sub(b"INAM", Data::Links)
    .titled("Items")
    .any(OUTFIT_TYPES)
    .member()];

const LVLI: &[Member] = &[entry!("List entry", b"LVLO", Data::Link(4))];

const FLST: &[Member] = &[sub(b"LNAM", Data::Link(0)).titled("List entry").member()];

const CONT: &[Member] = &[entry!("Inventory", b"CNTO", Data::Link(0))];

const NPC_FLAGS: &[(u32, &str)] = &[
    (0x1, "Female"),
    (0x2, "Essential"),
    (0x4, "Is CharGen Face Preset"),
    (0x8, "Respawn"),
    (0x10, "Auto-calc stats"),
    (0x20, "Unique"),
    (0x40, "Doesn't affect stealth meter"),
    (0x80, "PC Level Mult"),
    (0x100, "Use Template?"),
    (0x800, "Protected"),
    (0x4000, "Summonable"),
    (0x10000, "Doesn't bleed"),
    (0x40000, "Bleedout Override"),
    (0x80000, "Opposite Gender Anims"),
    (0x100000, "Simple Actor"),
    (0x200000, "looped script?"),
    (0x10000000, "looped audio?"),
    (0x20000000, "Is Ghost"),
    (0x80000000, "Invulnerable"),
];
const TEMPLATE_FLAGS: &[(u32, &str)] = &[
    (0x1, "Traits"),
    (0x2, "Stats"),
    (0x4, "Factions"),
    (0x8, "Spell List"),
    (0x10, "AI Data"),
    (0x20, "AI Packages"),
    (0x40, "Model/Animation"),
    (0x80, "Base Data"),
    (0x100, "Inventory"),
    (0x200, "Script"),
    (0x400, "Def Pack List"),
    (0x800, "Attack Data"),
    (0x1000, "Keywords"),
];
const AGGRESSION: &[(u32, &str)] = &[
    (0, "Unaggressive"),
    (1, "Aggressive"),
    (2, "Very Aggressive"),
    (3, "Frenzied"),
];
const CONFIDENCE: &[(u32, &str)] = &[
    (0, "Cowardly"),
    (1, "Cautious"),
    (2, "Average"),
    (3, "Brave"),
    (4, "Foolhardy"),
];
const MORALITY: &[(u32, &str)] = &[
    (0, "Any Crime"),
    (1, "Violence Against Enemies"),
    (2, "Property Crime Only"),
    (3, "No Crime"),
];
const MOOD: &[(u32, &str)] = &[
    (0, "Neutral"),
    (1, "Angry"),
    (2, "Fear"),
    (3, "Happy"),
    (4, "Sad"),
    (5, "Surprised"),
    (6, "Puzzled"),
    (7, "Disgusted"),
];
const ASSISTANCE: &[(u32, &str)] = &[
    (0, "Helps Nobody"),
    (1, "Helps Allies"),
    (2, "Helps Friends and Allies"),
];
const YES_NO: &[(u32, &str)] = &[(0, "False"), (1, "True")];

const NPC_CONFIGURATION: &[Field] = &[
    field("Flags", 0, Kind::Flags32(NPC_FLAGS), Edit::Bits(0xB03D49FF)),
    field("Magicka Offset", 4, Kind::Signed16, ALLOWED),
    field("Stamina Offset", 6, Kind::Signed16, ALLOWED),
    field("Level", 8, Kind::Unsigned16, ALLOWED),
    field("Calc min level", 10, Kind::Unsigned16, ALLOWED),
    field("Calc max level", 12, Kind::Unsigned16, ALLOWED),
    field("Speed Multiplier", 14, Kind::Unsigned16, ALLOWED),
    field(
        "Template Flags",
        18,
        Kind::Flags16(TEMPLATE_FLAGS),
        Edit::Bits(0x1FFF),
    ),
    field("Health Offset", 20, Kind::Signed16, ALLOWED),
    field("Bleedout Override", 22, Kind::Unsigned16, ALLOWED),
];
/// The same with "PC Level Mult" on, where the level is a multiplier of the player's.
pub const NPC_CONFIGURATION_BY_PLAYER: &[Field] = &[
    field("Flags", 0, Kind::Flags32(NPC_FLAGS), Edit::Bits(0xB03D49FF)),
    field("Magicka Offset", 4, Kind::Signed16, ALLOWED),
    field("Stamina Offset", 6, Kind::Signed16, ALLOWED),
    field("Level", 8, Kind::Thousandths, ALLOWED),
    field("Calc min level", 10, Kind::Unsigned16, ALLOWED),
    field("Calc max level", 12, Kind::Unsigned16, ALLOWED),
    field("Speed Multiplier", 14, Kind::Unsigned16, ALLOWED),
    field(
        "Template Flags",
        18,
        Kind::Flags16(TEMPLATE_FLAGS),
        Edit::Bits(0x1FFF),
    ),
    field("Health Offset", 20, Kind::Signed16, ALLOWED),
    field("Bleedout Override", 22, Kind::Unsigned16, ALLOWED),
];

const NPC_AI: &[Field] = &[
    field("Aggression", 0, Kind::Enum8(AGGRESSION), ALLOWED),
    field("Confidence", 1, Kind::Enum8(CONFIDENCE), ALLOWED),
    field("Energy Level", 2, Kind::Unsigned8, ALLOWED),
    field("Morality", 3, Kind::Enum8(MORALITY), ALLOWED),
    field("Mood", 4, Kind::Enum8(MOOD), ALLOWED),
    field("Assistance", 5, Kind::Enum8(ASSISTANCE), ALLOWED),
    field("Aggro Radius Behavior", 6, Kind::Enum8(YES_NO), ALLOWED),
    field("Warn", 8, Kind::Unsigned32, ALLOWED),
    field("Warn/Attack", 12, Kind::Unsigned32, ALLOWED),
    field("Attack", 16, Kind::Unsigned32, ALLOWED),
];

const NPC_SKILLS: &[Field] = &[
    field("OneHanded", 0, Kind::Unsigned8, ALLOWED),
    field("TwoHanded", 1, Kind::Unsigned8, ALLOWED),
    field("Marksman", 2, Kind::Unsigned8, ALLOWED),
    field("Block", 3, Kind::Unsigned8, ALLOWED),
    field("Smithing", 4, Kind::Unsigned8, ALLOWED),
    field("HeavyArmor", 5, Kind::Unsigned8, ALLOWED),
    field("LightArmor", 6, Kind::Unsigned8, ALLOWED),
    field("Pickpocket", 7, Kind::Unsigned8, ALLOWED),
    field("Lockpicking", 8, Kind::Unsigned8, ALLOWED),
    field("Sneak", 9, Kind::Unsigned8, ALLOWED),
    field("Alchemy", 10, Kind::Unsigned8, ALLOWED),
    field("Speechcraft", 11, Kind::Unsigned8, ALLOWED),
    field("Alteration", 12, Kind::Unsigned8, ALLOWED),
    field("Conjuration", 13, Kind::Unsigned8, ALLOWED),
    field("Destruction", 14, Kind::Unsigned8, ALLOWED),
    field("Illusion", 15, Kind::Unsigned8, ALLOWED),
    field("Restoration", 16, Kind::Unsigned8, ALLOWED),
    field("Enchanting", 17, Kind::Unsigned8, ALLOWED),
    field("OneHanded offset", 18, Kind::Unsigned8, ALLOWED),
    field("TwoHanded offset", 19, Kind::Unsigned8, ALLOWED),
    field("Marksman offset", 20, Kind::Unsigned8, ALLOWED),
    field("Block offset", 21, Kind::Unsigned8, ALLOWED),
    field("Smithing offset", 22, Kind::Unsigned8, ALLOWED),
    field("HeavyArmor offset", 23, Kind::Unsigned8, ALLOWED),
    field("LightArmor offset", 24, Kind::Unsigned8, ALLOWED),
    field("Pickpocket offset", 25, Kind::Unsigned8, ALLOWED),
    field("Lockpicking offset", 26, Kind::Unsigned8, ALLOWED),
    field("Sneak offset", 27, Kind::Unsigned8, ALLOWED),
    field("Alchemy offset", 28, Kind::Unsigned8, ALLOWED),
    field("Speechcraft offset", 29, Kind::Unsigned8, ALLOWED),
    field("Alteration offset", 30, Kind::Unsigned8, ALLOWED),
    field("Conjuration offset", 31, Kind::Unsigned8, ALLOWED),
    field("Destruction offset", 32, Kind::Unsigned8, ALLOWED),
    field("Illusion offset", 33, Kind::Unsigned8, ALLOWED),
    field("Restoration offset", 34, Kind::Unsigned8, ALLOWED),
    field("Enchanting offset", 35, Kind::Unsigned8, ALLOWED),
    field("Health", 36, Kind::Unsigned16, ALLOWED),
    field("Magicka", 38, Kind::Unsigned16, ALLOWED),
    field("Stamina", 40, Kind::Unsigned16, ALLOWED),
    field("Far away model distance", 44, Kind::Float32, ALLOWED),
    field("Geared up weapons", 48, Kind::Unsigned8, ALLOWED),
];

const NPC_LIGHTING: &[Field] = &[
    field("Red", 0, Kind::Channel, ALLOWED),
    field("Green", 4, Kind::Channel, ALLOWED),
    field("Blue", 8, Kind::Channel, ALLOWED),
];

const NPC: &[Member] = &[
    sub(
        b"FULL",
        Data::LocalString {
            label: "Name",
            rules: *b"CNAM",
        },
    )
    .member(),
    sub(
        b"SHRT",
        Data::LocalString {
            label: "Short Name",
            rules: *b"CNAM",
        },
    )
    .titled("Short Name")
    .member(),
    sub(b"ACBS", values(24, NPC_CONFIGURATION))
        .titled("Configuration")
        .member(),
    sub(b"AIDT", values(20, NPC_AI)).titled("AI Data").member(),
    sub(b"DNAM", values(52, NPC_SKILLS))
        .titled("Player Skills")
        .member(),
    link_to!(b"CNAM", "Class", b"CLAS"),
    link_to!(b"RNAM", "Race", b"RACE"),
    entry!("Inventory", b"CNTO", Data::Link(0)),
    group(
        "Head Parts",
        true,
        &[link_to!(b"PNAM", "Head Part", b"HDPT")],
    ),
    link_to!(b"HCLF", "Hair Color", b"CLFM"),
    sub(
        b"NAM6",
        values(4, &[field("Height", 0, Kind::Float32, ALLOWED)]),
    )
    .titled("Height")
    .member(),
    sub(
        b"NAM7",
        values(4, &[field("Weight", 0, Kind::Float32, ALLOWED)]),
    )
    .titled("Weight")
    .member(),
    link_to!(b"FTST", "Head texture", b"TXST"),
    sub(b"QNAM", values(12, NPC_LIGHTING))
        .titled("Texture lighting")
        .member(),
    link_to!(b"DOFT", "Default outfit", b"OTFT"),
    link_to!(b"SOFT", "Sleeping outfit", b"OTFT"),
    link_to!(b"WNAM", "Skin", b"ARMO"),
];

const RACE: &[Member] = &[sub(b"WNAM", Data::Link(0)).titled("Skin").member()];

pub const RECORDS: &[Record] = &[
    record(b"ARMO", "Armor", true, ARMO),
    record(b"ARMA", "Armor addon", true, ARMA),
    record(b"TXST", "Texture set", true, TXST),
    record(b"WEAP", "Weapon", false, WEAP),
    record(b"MISC", "MISC", false, MISC),
    record(b"COBJ", "Recipe", false, COBJ),
    record(b"KYWD", "Keyword", false, &[]),
    record(b"RACE", "Race", false, RACE),
    record(b"HDPT", "Head part", false, HDPT),
    record(b"FLST", "Form list", false, FLST),
    record(b"TES4", "File header", false, TES4),
    record(b"OTFT", "Outfit", false, OTFT),
    record(b"LVLI", "Leveled item", false, LVLI),
    record(b"CONT", "Container", false, CONT),
    record(b"NPC_", "NPC", false, NPC),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The builders normally run while compiling; this checks what they build.
    #[test]
    fn builders_record_what_they_are_given() {
        let value = field("Value", 4, Kind::Float32, LOCKED);
        assert_eq!((value.name, value.offset, value.edit), ("Value", 4, LOCKED));
        let plain = sub(b"DATA", values(8, OBJECT_BOUNDS));
        assert!(plain.title.is_none() && plain.target.is_none());
        let named = sub(b"RNAM", Data::Links).titled("Race").to(b"RACE");
        assert_eq!((named.title, named.target), (Some("Race"), Some(*b"RACE")));
        assert!(matches!(named.member(), Member::One(one) if one.signature == *b"RNAM"));
        let Member::Group(made) = group("List", true, &[]) else {
            panic!("expected a group");
        };
        assert!(made.name == "List" && made.repeats && made.members.is_empty());
        let made = record(b"TEST", "Test", true, &[]);
        assert!(made.complete && made.name == "Test" && made.members.is_empty());
        let flags = |data| match data {
            Data::Text(text) => (text.editable, text.multiline, text.file),
            _ => panic!("expected text"),
        };
        assert_eq!(flags(text("Master")), (false, false, None));
        assert_eq!(flags(editable_text("Note", true)), (true, true, None));
        assert_eq!(
            flags(path("Model", File::Model)),
            (true, false, Some(File::Model))
        );
    }
}
