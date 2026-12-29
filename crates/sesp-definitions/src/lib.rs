// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Descriptions of Skyrim SE/AE record types. New types are meant to be data only.

mod condition_table;
mod conditions;
mod groups;
mod ported;
mod skyrim;
pub use skyrim::NPC_CONFIGURATION_BY_PLAYER;

pub use conditions::{Condition, Value as ConditionValue, condition};
pub use groups::{Node, arrange};
pub use ported::RECORDS as PORTED_RECORDS;
pub use skyrim::{COMMON_TITLES, RECORDS};

pub type Signature = [u8; 4];
/// Bit or value and its name.
pub type Names = &'static [(u32, &'static str)];

/// One record type.
#[derive(Debug)]
pub struct Record {
    pub signature: Signature,
    pub name: &'static str,
    /// Every link this record can hold is described here. Only then may a subrecord be
    /// treated as free of links.
    pub complete: bool,
    pub members: &'static [Member],
}

/// A subrecord, or subrecords that belong together.
#[derive(Debug)]
pub enum Member {
    One(Subrecord),
    Group(Group),
    /// Only one of these stands at this place.
    Choice(&'static [Member]),
}

/// Subrecords that belong together. The first member starts the group, and a group that
/// repeats starts again each time that subrecord appears.
#[derive(Debug)]
pub struct Group {
    pub name: &'static str,
    pub repeats: bool,
    pub members: &'static [Member],
}

#[derive(Debug)]
pub struct Subrecord {
    pub signature: Signature,
    /// Shown name, when it differs from the one in `COMMON_TITLES`.
    pub title: Option<&'static str>,
    pub data: Data,
    /// Record type that the links here must point to.
    pub target: Option<Signature>,
    /// For links that may point to records of several types, those types.
    pub any_of: &'static [Signature],
}

/// What a subrecord's bytes are.
#[derive(Clone, Copy, Debug)]
pub enum Data {
    /// Only the name is known. The bytes may hold anything.
    Unknown,
    /// Bytes that hold no link and are not decoded.
    NoLinks,
    /// Values at fixed places.
    Struct {
        size: Size,
        fields: &'static [Field],
    },
    /// NUL-terminated text stored in the plugin.
    Text(Text),
    /// Text that a localized plugin keeps in string tables. It is edited under this
    /// label, with the rules of the named TES4 subrecord.
    LocalString {
        label: &'static str,
        rules: Signature,
    },
    /// One link at this byte.
    Link(usize),
    /// A list of links and nothing else.
    Links,
    AlternateTextures,
}

#[derive(Clone, Copy, Debug)]
pub enum Size {
    Exact(usize),
    /// At least this long. What follows is not decoded.
    Prefix(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct Text {
    pub label: &'static str,
    pub editable: bool,
    pub multiline: bool,
    pub file: Option<File>,
}

/// The kind of game file a path names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    /// A face morph file.
    Morph,
    Texture,
    Model,
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub name: &'static str,
    pub offset: usize,
    pub kind: Kind,
    pub edit: Edit,
}

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Signed16,
    Signed32,
    Unsigned8,
    Unsigned16,
    Unsigned32,
    Float32,
    /// An angle stored in radians and shown in degrees.
    Angle,
    Hex32,
    FormId,
    /// A signed number stored times 100.
    Hundredths,
    /// An unsigned 16-bit number stored times 1000.
    Thousandths,
    /// A color channel stored from 0 to 1, shown from 0 to 255 as SSEEdit does.
    Channel,
    /// One byte that holds one of the named values.
    Enum8(Names),
    Flags8(Names),
    Flags16(Names),
    Flags32(Names),
    Enum32(Names),
}

/// Whether and how a value may be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Locked,
    /// Any value of its kind. Floats and 32-bit signed numbers must not be negative.
    Allowed,
    /// A float that may be negative.
    Negative,
    /// Flags of which only these bits may change.
    Bits(u32),
    /// A whole number no larger than this.
    AtMost(u32),
}

pub fn record(signature: Signature) -> Option<&'static Record> {
    RECORDS.iter().find(|record| record.signature == signature)
}

/// Every subrecord of a record type, in order, including the ones inside groups.
pub fn subrecords(members: &'static [Member]) -> Vec<&'static Subrecord> {
    let mut found = Vec::new();
    for member in members {
        match member {
            Member::One(one) => found.push(one),
            Member::Group(group) => found.extend(subrecords(group.members)),
            Member::Choice(alternatives) => found.extend(subrecords(alternatives)),
        }
    }
    found
}

fn find(members: &'static [Member], signature: Signature) -> Option<&'static Subrecord> {
    members.iter().find_map(|member| match member {
        Member::One(one) => (one.signature == signature).then_some(one),
        Member::Group(group) => find(group.members, signature),
        Member::Choice(alternatives) => find(alternatives, signature),
    })
}

pub fn subrecord(record_type: Signature, signature: Signature) -> Option<&'static Subrecord> {
    find(record(record_type)?.members, signature)
}

// The entries in `RECORDS` are the ones that editing, copying and cleaning rely on, and
// `record` and `subrecord` answer from them alone. The functions below also answer from
// the entries converted from SSEEdit, which are only good for showing a record.

fn ported(signature: Signature) -> Option<&'static Record> {
    PORTED_RECORDS
        .iter()
        .find(|record| record.signature == signature)
}

fn ported_subrecord(record_type: Signature, signature: Signature) -> Option<&'static Subrecord> {
    find(ported(record_type)?.members, signature)
}

/// The description converted from SSEEdit, also where there is one of our own.
pub fn converted(record_type: Signature, signature: Signature) -> Option<&'static Subrecord> {
    ported_subrecord(record_type, signature)
}

/// How the subrecords of a record type are grouped on screen.
pub fn layout(signature: Signature) -> &'static [Member] {
    ported(signature)
        .or_else(|| record(signature))
        .map_or(&[], |found| found.members)
}

/// The description to show a subrecord by.
pub fn shown(record_type: Signature, signature: Signature) -> Option<&'static Subrecord> {
    subrecord(record_type, signature).or_else(|| ported_subrecord(record_type, signature))
}

/// The shown name of a record type, when one is known.
pub fn name(signature: Signature) -> Option<&'static str> {
    record(signature)
        .or_else(|| ported(signature))
        .map(|found| found.name)
}

/// The shown name of a subrecord, when one is known.
pub fn title(record_type: Signature, signature: Signature) -> Option<&'static str> {
    subrecord(record_type, signature)
        .and_then(|found| found.title)
        .or_else(|| ported_subrecord(record_type, signature).and_then(|found| found.title))
        .or_else(|| {
            COMMON_TITLES
                .iter()
                .find_map(|(common, name)| (*common == signature).then_some(*name))
        })
}

/// The hash and alternate texture subrecords that belong to a model path, in the group
/// that the path starts.
pub fn model_companions(
    record_type: Signature,
    model: Signature,
) -> Option<(Signature, Signature)> {
    record(record_type)?.members.iter().find_map(|member| {
        let Member::Group(group) = member else {
            return None;
        };
        match group.members {
            [Member::One(path), Member::One(hash), Member::One(alternate)]
                if path.signature == model && matches!(alternate.data, Data::AlternateTextures) =>
            {
                Some((hash.signature, alternate.signature))
            }
            _ => None,
        }
    })
}

/// The fields that a record may lack and that can then be added to it.
pub fn addable_fields(record: [u8; 4]) -> &'static [[u8; 4]] {
    const NPC: &[[u8; 4]] = &[*b"WNAM", *b"HCLF", *b"FTST", *b"DOFT", *b"SOFT"];
    const ARMO: &[[u8; 4]] = &[
        *b"EITM", *b"YNAM", *b"ZNAM", *b"ETYP", *b"BIDS", *b"BAMT", *b"TNAM",
    ];
    const ARMA: &[[u8; 4]] = &[*b"NAM0", *b"NAM1", *b"NAM2", *b"NAM3", *b"SNDD", *b"ONAM"];
    const TXST: &[[u8; 4]] = &[
        *b"TX00", *b"TX01", *b"TX02", *b"TX03", *b"TX04", *b"TX05", *b"TX06", *b"TX07",
    ];
    match &record {
        b"NPC_" => NPC,
        b"ARMO" => ARMO,
        b"ARMA" => ARMA,
        b"TXST" => TXST,
        _ => &[],
    }
}

/// The record types that an entry of a list may point to, for entries that have no other
/// typed description.
pub fn entry_targets(record: [u8; 4], subrecord: [u8; 4]) -> &'static [[u8; 4]] {
    const FACTIONS: &[[u8; 4]] = &[*b"FACT"];
    const SPELLS: &[[u8; 4]] = &[*b"SPEL", *b"SHOU", *b"LVSP"];
    const ITEMS: &[[u8; 4]] = &[
        *b"ARMO", *b"AMMO", *b"APPA", *b"MISC", *b"WEAP", *b"BOOK", *b"LVLI", *b"KEYM", *b"ALCH",
        *b"INGR", *b"LIGH", *b"SLGM", *b"SCRL",
    ];
    match (&record, &subrecord) {
        (b"NPC_", b"SNAM") => FACTIONS,
        (b"NPC_", b"SPLO") => SPELLS,
        (b"NPC_", b"CNTO") => ITEMS,
        _ => &[],
    }
}

/// The subrecords that come after a field in a record of this type, in the game's order.
/// An added field goes before the first of them that the record has.
pub fn fields_after(record: [u8; 4], field: [u8; 4]) -> &'static [[u8; 4]] {
    const NPC: &[[u8; 4]] = &[
        *b"SNAM", *b"INAM", *b"VTCK", *b"TPLT", *b"RNAM", *b"SPCT", *b"SPLO", *b"DEST", *b"DSTD",
        *b"DMDL", *b"DMDT", *b"DSTF", *b"WNAM", *b"ANAM", *b"ATKR", *b"ATKD", *b"ATKE", *b"SPOR",
        *b"OCOR", *b"GWOR", *b"ECOR", *b"PRKZ", *b"PRKR", *b"COCT", *b"CNTO", *b"COED", *b"AIDT",
        *b"PKID", *b"KSIZ", *b"KWDA", *b"CNAM", *b"FULL", *b"SHRT", *b"DATA", *b"DNAM", *b"PNAM",
        *b"HCLF", *b"ZNAM", *b"GNAM", *b"NAM5", *b"NAM6", *b"NAM7", *b"NAM8", *b"CSDT", *b"CSDI",
        *b"CSDC", *b"CSCR", *b"DOFT", *b"SOFT", *b"DPLT", *b"CRIF", *b"FTST", *b"QNAM", *b"NAM9",
        *b"NAMA", *b"TINI", *b"TINC", *b"TINV", *b"TIAS",
    ];
    const ARMO: &[[u8; 4]] = &[
        *b"FULL", *b"EITM", *b"EAMT", *b"MOD2", *b"MO2T", *b"MO2S", *b"ICON", *b"MICO", *b"MOD4",
        *b"MO4T", *b"MO4S", *b"ICO2", *b"MIC2", *b"BODT", *b"BOD2", *b"DEST", *b"DSTD", *b"DMDL",
        *b"DMDT", *b"DMDS", *b"DSTF", *b"YNAM", *b"ZNAM", *b"BMCT", *b"ETYP", *b"BIDS", *b"BAMT",
        *b"RNAM", *b"KSIZ", *b"KWDA", *b"DESC", *b"MODL", *b"DATA", *b"DNAM", *b"TNAM",
    ];
    const ARMA: &[[u8; 4]] = &[
        *b"BODT", *b"BOD2", *b"RNAM", *b"DNAM", *b"MOD2", *b"MO2T", *b"MO2S", *b"MOD3", *b"MO3T",
        *b"MO3S", *b"MOD4", *b"MO4T", *b"MO4S", *b"MOD5", *b"MO5T", *b"MO5S", *b"NAM0", *b"NAM1",
        *b"NAM2", *b"NAM3", *b"MODL", *b"SNDD", *b"ONAM",
    ];
    const TXST: &[[u8; 4]] = &[
        *b"TX00", *b"TX01", *b"TX02", *b"TX03", *b"TX04", *b"TX05", *b"TX06", *b"TX07", *b"DODT",
        *b"DNAM",
    ];
    let order = match &record {
        b"NPC_" => NPC,
        b"ARMO" => ARMO,
        b"ARMA" => ARMA,
        b"TXST" => TXST,
        _ => return &[],
    };
    order
        .iter()
        .position(|signature| *signature == field)
        .map_or(&[], |at| &order[at + 1..])
}

#[cfg(test)]
mod tests;
