//! Reads and narrowly edits subrecords as `sesp-definitions` describes them.
//! Unknown fields are never interpreted as references.

use std::io;

use sesp_definitions::{Data, Edit, Field, Kind, Size};

mod alternate_textures;
mod references;
pub use alternate_textures::{
    AlternateField, AlternateTexture, MAX_ALTERNATE_TEXTURES, alternate_textures,
    edit_alternate_texture, is_alternate_texture_layout,
};
pub use references::{known_link_offsets, reference_offsets};
pub use sesp_definitions as definitions;

/// A decoded value; raw reference interpretation is intentionally absent.
#[derive(Debug, PartialEq)]
pub enum Value {
    Signed(i32),
    Unsigned(u32),
    Float(f32),
    Hex(u32),
    /// Raw on-disk file-relative reference; no resolution or coverage is implied.
    FormId(u32),
    Scaled(f64),
    Text(String),
    Flags {
        raw: u32,
        names: Vec<&'static str>,
        unknown: u32,
    },
    Enum {
        raw: u32,
        name: Option<&'static str>,
    },
}
/// One field and its user-facing name.
#[derive(Debug, PartialEq)]
pub struct DecodedField {
    pub name: &'static str,
    pub value: Value,
}
/// Partial schemas explicitly do not validate or decode the rest of the subrecord.
#[derive(Debug, PartialEq)]
pub struct Decoded {
    pub fields: Vec<DecodedField>,
    pub partial: bool,
}

/// Decode known layouts. None means unknown, not a validation success.
pub fn decode(record: [u8; 4], subrecord: [u8; 4], bytes: &[u8]) -> io::Result<Option<Decoded>> {
    let described = sesp_definitions::subrecord(record, subrecord);
    // Where ours only says where a link is, the converted one also has the values next
    // to it.
    let only_link = matches!(described.map(|found| found.data), Some(Data::Link(_)));
    if by_player_level(record, subrecord, bytes) {
        let fields = sesp_definitions::NPC_CONFIGURATION_BY_PLAYER;
        return decode_struct(Size::Exact(24), fields, bytes).map(Some);
    }
    if let Some(found) = described
        && !only_link
    {
        return decode_data(found.data, bytes);
    }
    // Converted definitions are for showing only and do not cover every version of a
    // record, so bytes that do not fit them are left undecoded rather than refused.
    // Their fields may not account for every byte, so the result is always partial.
    Ok(sesp_definitions::converted(record, subrecord)
        .and_then(|found| decode_data(found.data, bytes).ok().flatten())
        .map(|decoded| Decoded {
            partial: true,
            ..decoded
        }))
}

/// The links of a subrecord that is nothing but a list of them.
pub fn link_list(record: [u8; 4], subrecord: [u8; 4], bytes: &[u8]) -> Option<Vec<u32>> {
    let found = sesp_definitions::shown(record, subrecord)?;
    if !matches!(found.data, Data::Links) || bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let links = bytes.chunks_exact(4);
    Some(
        links
            .map(|raw| u32::from_le_bytes(raw.try_into().expect("four")))
            .collect(),
    )
}

fn decode_data(data: Data, bytes: &[u8]) -> io::Result<Option<Decoded>> {
    match data {
        Data::Struct { size, fields } => decode_struct(size, fields, bytes).map(Some),
        Data::Text(text) => decode_text(text.label, bytes).map(Some),
        _ => Ok(None),
    }
}

/// Whether an NPC's level is a multiplier of the player's, which "PC Level Mult" says.
pub fn by_player_level(record: [u8; 4], subrecord: [u8; 4], bytes: &[u8]) -> bool {
    record == *b"NPC_" && subrecord == *b"ACBS" && bytes.len() == 24 && bytes[0] & 0x80 != 0
}

fn described(record: [u8; 4], subrecord: [u8; 4], bytes: &[u8]) -> &'static [Field] {
    if by_player_level(record, subrecord, bytes) {
        return sesp_definitions::NPC_CONFIGURATION_BY_PLAYER;
    }
    match sesp_definitions::subrecord(record, subrecord).map(|found| found.data) {
        Some(Data::Struct { fields, .. }) => fields,
        _ => &[],
    }
}

/// Fields explicitly approved for numeric editing. Unknown or malformed layouts are rejected.
pub fn editable_numeric_fields(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
) -> io::Result<Vec<&'static str>> {
    if decode(record, subrecord, bytes)?.is_none() {
        return Ok(Vec::new());
    }
    Ok(described(record, subrecord, bytes)
        .iter()
        // Older, shorter forms of a record end before some fields.
        .filter(|field| field.edit != Edit::Locked && field.offset < bytes.len())
        .map(|field| field.name)
        .collect())
}
fn editable_text(record: [u8; 4], subrecord: [u8; 4]) -> Option<sesp_definitions::Text> {
    match sesp_definitions::subrecord(record, subrecord)?.data {
        Data::Text(text) if text.editable => Some(text),
        _ => None,
    }
}
/// Whether this record and subrecord layout is approved for text editing.
pub fn is_editable_text_layout(record: [u8; 4], subrecord: [u8; 4]) -> bool {
    editable_text(record, subrecord).is_some()
}
/// Returns the approved text field, if the existing value is safe to edit.
pub fn editable_text_field(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
) -> io::Result<Option<&'static str>> {
    if !is_editable_text_layout(record, subrecord) {
        return Ok(None);
    }
    checked_text_schema(record, subrecord, bytes, decode(record, subrecord, bytes)?)
}
fn checked_text_schema(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
    decoded: Option<Decoded>,
) -> io::Result<Option<&'static str>> {
    let decoded = decoded
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "text schema unavailable"))?;
    if bytes.len() > 256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "text exceeds the 255-byte editing limit",
        ));
    }
    let field = decoded
        .fields
        .first()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "text field unavailable"))?;
    let Value::Text(text) = &field.value else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "text field unavailable",
        ));
    };
    validate_text_input(record, subrecord, text)?;
    Ok(Some(field.name))
}
fn validate_text_input(record: [u8; 4], subrecord: [u8; 4], value: &str) -> io::Result<()> {
    let multiline = editable_text(record, subrecord).is_some_and(|text| text.multiline);
    if value.len() > 255
        || !value
            .bytes()
            .all(|b| matches!(b, b' '..=b'~') || (multiline && matches!(b, b'\r' | b'\n' | b'\t')))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "text must be ASCII, at most 255 bytes; line breaks are supported only in descriptions",
        ));
    }
    Ok(())
}
/// Replaces one approved text field, without editing masters or other string layouts.
pub fn set_text_field(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
    field_name: &str,
    text: &str,
) -> io::Result<Vec<u8>> {
    if editable_text_field(record, subrecord, bytes)? != Some(field_name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "field is not approved for text editing",
        ));
    }
    validate_text_input(record, subrecord, text)?;
    let mut result = text.as_bytes().to_vec();
    result.push(0);
    Ok(result)
}

/// A name or description that the game shows, stored in UTF-8. `rules` is the header
/// field that says whether it may have several lines.
pub fn read_shown_text(rules: [u8; 4], bytes: &[u8]) -> io::Result<String> {
    let invalid = |message: &'static str| io::Error::new(io::ErrorKind::InvalidData, message);
    if bytes.len() > 256 {
        return Err(invalid("text exceeds the 255-byte editing limit"));
    }
    let text = bytes
        .strip_suffix(&[0])
        .ok_or_else(|| invalid("text is not NUL-terminated"))?;
    let text = std::str::from_utf8(text)
        .map_err(|_| invalid("text contains unsupported bytes or encoding"))?;
    check_shown_text(rules, text)?;
    Ok(text.to_owned())
}

/// Replace such a text, leaving one that cannot be read as it is.
pub fn write_shown_text(rules: [u8; 4], bytes: &[u8], text: &str) -> io::Result<Vec<u8>> {
    read_shown_text(rules, bytes)?;
    check_shown_text(rules, text)?;
    let mut result = text.as_bytes().to_vec();
    result.push(0);
    Ok(result)
}

fn check_shown_text(rules: [u8; 4], text: &str) -> io::Result<()> {
    let multiline = editable_text(*b"TES4", rules).is_some_and(|text| text.multiline);
    let allowed = |c: char| !c.is_control() || (multiline && matches!(c, '\r' | '\n' | '\t'));
    if text.len() > 255 || !text.chars().all(allowed) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "text can be at most 255 bytes (85 Korean letters); line breaks only in descriptions",
        ));
    }
    Ok(())
}

/// Rewrite one approved numeric field, preserving every other byte of the subrecord.
pub fn set_numeric_field(
    record: [u8; 4],
    subrecord: [u8; 4],
    bytes: &[u8],
    field_name: &str,
    text: &str,
) -> io::Result<Vec<u8>> {
    if !editable_numeric_fields(record, subrecord, bytes)?.contains(&field_name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "field is not approved for numeric editing",
        ));
    }
    let field = described(record, subrecord, bytes)
        .iter()
        .find(|field| field.name == field_name)
        .expect("validated field");
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "enter a valid finite value within the field's range",
        )
    };
    let mut output = bytes.to_vec();
    let encoded: Vec<u8> = match field.kind {
        Kind::FormId => {
            let value = text.trim();
            if value.len() != 8 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            u32::from_str_radix(value, 16)
                .map_err(|_| invalid())?
                .to_le_bytes()
                .to_vec()
        }
        Kind::Signed16 => {
            // Object bounds are signed, so negative values are valid here.
            let v: i16 = text.trim().parse().map_err(|_| invalid())?;
            v.to_le_bytes().to_vec()
        }
        Kind::Signed32 => {
            let v: i32 = text.trim().parse().map_err(|_| invalid())?;
            if v < 0 {
                return Err(invalid());
            }
            v.to_le_bytes().to_vec()
        }
        Kind::Unsigned32 | Kind::Flags32(_) => {
            let v: u32 = text.trim().parse().map_err(|_| invalid())?;
            v.to_le_bytes().to_vec()
        }
        Kind::Unsigned8 => {
            let v: u8 = text.trim().parse().map_err(|_| invalid())?;
            if matches!(field.edit, Edit::AtMost(most) if u32::from(v) > most) {
                return Err(invalid());
            }
            vec![v]
        }
        Kind::Flags8(_) => {
            let v: u8 = text.trim().parse().map_err(|_| invalid())?;
            vec![v]
        }
        Kind::Flags16(_) => {
            let v: u16 = text.trim().parse().map_err(|_| invalid())?;
            v.to_le_bytes().to_vec()
        }
        Kind::Enum32(names) => {
            let v: u32 = text.trim().parse().map_err(|_| invalid())?;
            if !names.iter().any(|(allowed, _)| *allowed == v) {
                return Err(invalid());
            }
            v.to_le_bytes().to_vec()
        }
        Kind::Unsigned16 => {
            let v: u16 = text.trim().parse().map_err(|_| invalid())?;
            v.to_le_bytes().to_vec()
        }
        Kind::Float32 => {
            let v: f32 = text.trim().parse().map_err(|_| invalid())?;
            if !v.is_finite() || (v < 0.0 && field.edit != Edit::Negative) {
                return Err(invalid());
            }
            v.to_le_bytes().to_vec()
        }
        Kind::Channel => {
            let v: u8 = text.trim().parse().map_err(|_| invalid())?;
            (f32::from(v) / 255.0).to_le_bytes().to_vec()
        }
        Kind::Hundredths => {
            let v: f64 = text.trim().parse().map_err(|_| invalid())?;
            let scaled = v * 100.0;
            if !scaled.is_finite()
                || v < 0.0
                || scaled > f64::from(i32::MAX)
                || (scaled - scaled.round()).abs() > 0.000_001
            {
                return Err(invalid());
            }
            (scaled.round() as i32).to_le_bytes().to_vec()
        }
        Kind::Enum8(names) => {
            let v: u8 = text.trim().parse().map_err(|_| invalid())?;
            if !names.iter().any(|(allowed, _)| *allowed == u32::from(v)) {
                return Err(invalid());
            }
            vec![v]
        }
        Kind::Thousandths => {
            let v: f64 = text.trim().parse().map_err(|_| invalid())?;
            let scaled = v * 1000.0;
            if !scaled.is_finite()
                || v < 0.0
                || scaled > f64::from(u16::MAX)
                || (scaled - scaled.round()).abs() > 0.000_001
            {
                return Err(invalid());
            }
            level_multiplier(scaled.round() as u16)
                .to_le_bytes()
                .to_vec()
        }
        _ => return Err(invalid()),
    };
    let end = field.offset + encoded.len();
    if let Edit::Bits(mask) = field.edit {
        let changed = bytes[field.offset..end]
            .iter()
            .zip(&encoded)
            .zip(mask.to_le_bytes())
            .any(|((old, new), allowed)| (old ^ new) & !allowed != 0);
        if changed {
            return Err(invalid());
        }
    }
    output[field.offset..end].copy_from_slice(&encoded);
    // The level's number now means a multiplier, so it has to be one.
    if by_player_level(record, subrecord, &output) && !by_player_level(record, subrecord, bytes) {
        let stored = u16::from_le_bytes([output[8], output[9]]);
        output[8..10].copy_from_slice(&level_multiplier(stored).to_le_bytes());
    }
    Ok(output)
}

/// SSEEdit keeps a level multiplier, stored in thousandths, from 0.1 to 10.
fn level_multiplier(stored: u16) -> u16 {
    stored.clamp(100, 10_000)
}

const MAX_TEXT: usize = 4096;

fn wrong_size() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "subrecord size does not match schema",
    )
}

fn decode_text(label: &'static str, bytes: &[u8]) -> io::Result<Decoded> {
    if bytes.is_empty() || bytes.len() > MAX_TEXT {
        return Err(wrong_size());
    }
    let text = bytes
        .strip_suffix(&[0])
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "text is not NUL-terminated"))?;
    if text
        .iter()
        .any(|b| !matches!(*b, b' '..=b'~' | b'\r' | b'\n' | b'\t'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "text contains unsupported bytes or encoding",
        ));
    }
    Ok(Decoded {
        fields: vec![DecodedField {
            name: label,
            value: Value::Text(
                std::str::from_utf8(text)
                    .expect("ASCII is UTF-8")
                    .to_owned(),
            ),
        }],
        partial: false,
    })
}

fn decode_struct(size: Size, described: &[Field], bytes: &[u8]) -> io::Result<Decoded> {
    let valid = match size {
        Size::Exact(size) => bytes.len() == size,
        Size::Prefix(size) => bytes.len() >= size,
    };
    if !valid {
        return Err(wrong_size());
    }
    let mut fields = Vec::with_capacity(described.len());
    for field in described {
        // A shorter, older form of the struct ends before its last fields.
        if matches!(size, Size::Prefix(_)) && field.offset >= bytes.len() {
            continue;
        }
        let value = {
            let width = match field.kind {
                Kind::Signed16 | Kind::Unsigned16 | Kind::Flags16(_) | Kind::Thousandths => 2,
                Kind::Flags8(_) | Kind::Unsigned8 | Kind::Enum8(_) => 1,
                _ => 4,
            };
            let end = field.offset.checked_add(width).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "schema field offset overflow")
            })?;
            let data = bytes.get(field.offset..end).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "schema field exceeds payload")
            })?;
            match field.kind {
                Kind::Unsigned8 => Value::Unsigned(u32::from(data[0])),
                Kind::Unsigned16 => {
                    Value::Unsigned(u16::from_le_bytes(data.try_into().expect("fixed width")) as u32)
                }
                Kind::Unsigned32 => {
                    Value::Unsigned(u32::from_le_bytes(data.try_into().expect("fixed width")))
                }
                Kind::Signed16 => Value::Signed(i32::from(i16::from_le_bytes(
                    data.try_into().expect("fixed width"),
                ))),
                Kind::Signed32 => {
                    Value::Signed(i32::from_le_bytes(data.try_into().expect("fixed width")))
                }
                Kind::Hex32 => {
                    Value::Hex(u32::from_le_bytes(data.try_into().expect("fixed width")))
                }
                Kind::FormId => {
                    Value::FormId(u32::from_le_bytes(data.try_into().expect("fixed width")))
                }
                Kind::Thousandths => Value::Scaled(
                    f64::from(u16::from_le_bytes(data.try_into().expect("fixed width"))) / 1000.0,
                ),
                Kind::Enum8(names) => {
                    let raw = u32::from(data[0]);
                    Value::Enum {
                        raw,
                        name: names
                            .iter()
                            .find_map(|(value, name)| (*value == raw).then_some(*name)),
                    }
                }
                Kind::Hundredths => Value::Scaled(
                    f64::from(i32::from_le_bytes(data.try_into().expect("fixed width"))) / 100.0,
                ),
                Kind::Float32 | Kind::Angle | Kind::Channel => {
                    let value = f32::from_le_bytes(data.try_into().expect("fixed width"));
                    if !value.is_finite() {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "non-finite float in subrecord",
                        ));
                    }
                    Value::Float(match field.kind {
                        Kind::Angle => (value.to_degrees() * 10_000.0).round() / 10_000.0,
                        Kind::Channel => (value * 255.0).round(),
                        _ => value,
                    })
                }
                Kind::Flags8(names) | Kind::Flags16(names) | Kind::Flags32(names) => {
                    let raw = match width {
                        1 => u32::from(data[0]),
                        2 => u32::from(u16::from_le_bytes(data.try_into().expect("fixed width"))),
                        _ => u32::from_le_bytes(data.try_into().expect("fixed width")),
                    };
                    let known = names.iter().fold(0, |mask, (bit, _)| mask | bit);
                    let active = names
                        .iter()
                        .filter_map(|(bit, name)| (raw & bit != 0).then_some(*name))
                        .collect();
                    Value::Flags {
                        raw,
                        names: active,
                        unknown: raw & !known,
                    }
                }
                Kind::Enum32(names) => {
                    let raw = u32::from_le_bytes(data.try_into().expect("fixed width"));
                    Value::Enum {
                        raw,
                        name: names
                            .iter()
                            .find_map(|(value, name)| (*value == raw).then_some(*name)),
                    }
                }
            }
        };
        fields.push(DecodedField {
            name: field.name,
            value,
        });
    }
    Ok(Decoded {
        fields,
        partial: matches!(size, Size::Prefix(_)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_text_takes_any_letters_in_utf8() {
        let (name, description) = (*b"CNAM", *b"SNAM");
        let korean = "강철 주괴 é";
        let written = write_shown_text(name, b"Iron\0", korean).unwrap();
        assert_eq!(written, [korean.as_bytes(), &[0]].concat());
        assert_eq!(read_shown_text(name, &written).unwrap(), korean);
        assert!(write_shown_text(name, &written, &"가".repeat(85)).is_ok());
        assert!(write_shown_text(name, &written, &"가".repeat(86)).is_err());
        assert!(write_shown_text(name, &written, "a\0b").is_err());
        assert!(write_shown_text(name, &written, "a\nb").is_err());
        assert!(write_shown_text(description, &written, "a\nb").is_ok());
        // Another encoding is not overwritten, and neither is a broken value.
        assert!(write_shown_text(name, b"\xc7\xd1\0", "new").is_err());
        assert!(read_shown_text(name, b"no end").is_err());
        assert!(read_shown_text(name, &[b'a'; 257]).is_err());
    }

    fn set(bytes: &[u8], field: &str, value: &str) -> io::Result<Vec<u8>> {
        set_numeric_field(*b"NPC_", *b"ACBS", bytes, field, value)
    }

    #[test]
    fn an_npc_level_multiplier_stays_in_the_range_sseedit_keeps() {
        let mut plain = [0u8; 24];
        plain[8] = 12;
        let by_player = set(&plain, "Flags", "128").expect("turn the flag on");
        assert_eq!(by_player[8..10], 100u16.to_le_bytes());
        for (typed, stored) in [("1.5", 1500u16), ("0", 100), ("50", 10_000)] {
            let changed = set(&by_player, "Level", typed).expect("a multiplier");
            assert_eq!(changed[8..10], stored.to_le_bytes(), "{typed}");
        }
        for wrong in ["-1", "1.0001", "70000", "x", "NaN"] {
            assert!(set(&by_player, "Level", wrong).is_err(), "{wrong}");
        }
        // A number already stored outside the range is kept by other changes.
        let mut odd = by_player.clone();
        odd[8..10].copy_from_slice(&7u16.to_le_bytes());
        let changed = set(&odd, "Flags", "129").expect("another flag");
        assert_eq!(changed[8..10], 7u16.to_le_bytes());
    }

    #[test]
    fn one_byte_choices_take_only_a_byte() {
        let data = [0u8; 20];
        let choose = |value| set_numeric_field(*b"NPC_", *b"AIDT", &data, "Aggression", value);
        assert_eq!(choose("2").expect("a choice")[0], 2);
        assert!(choose("300").is_err());
        assert!(choose("x").is_err());
    }

    #[test]
    fn editable_text_refuses_missing_or_inconsistent_schema_definitions() {
        assert!(checked_text_schema(*b"TXST", *b"TX00", b"x\0", None).is_err());
        let empty = Decoded {
            fields: vec![],
            partial: false,
        };
        assert!(checked_text_schema(*b"TXST", *b"TX00", b"x\0", Some(empty)).is_err());
        let wrong = Decoded {
            fields: vec![DecodedField {
                name: "Diffuse",
                value: Value::Unsigned(1),
            }],
            partial: false,
        };
        assert!(checked_text_schema(*b"TXST", *b"TX00", b"x\0", Some(wrong)).is_err());
    }

    #[test]
    fn text_edits_are_limited_to_known_ascii_layouts() {
        let path = b"textures\\old.dds\0";
        assert_eq!(
            editable_text_field(*b"TXST", *b"TX00", path).unwrap(),
            Some("Diffuse")
        );
        assert_eq!(
            set_text_field(*b"TXST", *b"TX00", path, "Diffuse", "textures\\new.dds").unwrap(),
            b"textures\\new.dds\0"
        );
        assert_eq!(
            set_text_field(*b"TXST", *b"TX00", path, "Diffuse", "").unwrap(),
            b"\0"
        );
        assert!(set_text_field(*b"TXST", *b"TX00", path, "Diffuse", "bad\npath").is_err());
        assert!(set_text_field(*b"TXST", *b"TX00", path, "Diffuse", "비ASCII").is_err());
        assert!(set_text_field(*b"TXST", *b"TX00", path, "Diffuse", "a\0b").is_err());
        assert!(set_text_field(*b"TXST", *b"TX00", path, "Diffuse", &"a".repeat(256)).is_err());
        assert!(set_text_field(*b"TXST", *b"TX00", path, "Normal/Gloss", "ok").is_err());
        assert_eq!(
            editable_text_field(*b"TES4", *b"MAST", b"master.esm\0").unwrap(),
            None
        );
        assert_eq!(
            set_text_field(*b"TES4", *b"SNAM", b"old\0", "Description", "line1\nline2").unwrap(),
            b"line1\nline2\0"
        );
        assert!(set_text_field(*b"TES4", *b"CNAM", b"old\0", "Author", "line1\nline2").is_err());
        assert!(
            editable_text_field(*b"TES4", *b"CNAM", &[vec![b'a'; 256], vec![0]].concat()).is_err()
        );
        assert!(editable_text_field(*b"TXST", *b"TX00", b"unterminated").is_err());
    }
    proptest::proptest! {
        #[test]
        fn text_fields_round_trip_ascii(value in "[A-Za-z0-9_/.]{0,100}") {
            let changed = set_text_field(*b"TXST", *b"TX00", b"old\0", "Diffuse", &value).unwrap();
            let decoded = decode(*b"TXST", *b"TX00", &changed).unwrap().unwrap();
            proptest::prop_assert_eq!(&decoded.fields[0].value, &Value::Text(value));
        }
    }

    #[test]
    fn numeric_edits_preserve_other_fields_and_refuse_invalid_values() {
        let mut armor = [0u8; 8];
        armor[..4].copy_from_slice(&25i32.to_le_bytes());
        armor[4..].copy_from_slice(&1.5f32.to_le_bytes());
        assert_eq!(
            editable_numeric_fields(*b"ARMO", *b"DATA", &armor).unwrap(),
            ["Value", "Weight"]
        );
        let weight = set_numeric_field(*b"ARMO", *b"DATA", &armor, "Weight", "2.75").unwrap();
        assert_eq!(&weight[..4], &armor[..4]);
        assert_eq!(f32::from_le_bytes(weight[4..8].try_into().unwrap()), 2.75);
        let value = set_numeric_field(*b"ARMO", *b"DATA", &armor, "Value", "120").unwrap();
        assert_eq!(&value[4..], &armor[4..]);
        assert_eq!(i32::from_le_bytes(value[..4].try_into().unwrap()), 120);
        for invalid in ["-1", "nan", "inf", "no", "999999999999999999999"] {
            assert!(set_numeric_field(*b"ARMO", *b"DATA", &armor, "Value", invalid).is_err());
        }
        for invalid in ["-1", "NaN", "inf", "1e1000"] {
            assert!(set_numeric_field(*b"ARMO", *b"DATA", &armor, "Weight", invalid).is_err());
        }
        assert!(set_numeric_field(*b"ARMO", *b"DATA", &armor, "Next object ID", "2").is_err());
        assert!(
            editable_numeric_fields(*b"TES4", *b"HEDR", &[0; 12])
                .unwrap()
                .is_empty()
        );
        assert!(editable_numeric_fields(*b"ARMO", *b"DATA", &[0; 7]).is_err());
        assert!(
            editable_numeric_fields(*b"UNKN", *b"DATA", &[0; 4])
                .unwrap()
                .is_empty()
        );
        let mut weapon = [0u8; 10];
        weapon[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        weapon[8..].copy_from_slice(&2u16.to_le_bytes());
        let updated = set_numeric_field(*b"WEAP", *b"DATA", &weapon, "Value", "400").unwrap();
        assert_eq!(u32::from_le_bytes(updated[..4].try_into().unwrap()), 400);
        assert!(set_numeric_field(*b"ARMO", *b"DATA", &armor, "Weight", "bad").is_err());
        assert!(set_numeric_field(*b"ARMO", *b"DNAM", &[0; 4], "Armor rating", "bad").is_err());
        let changed = set_numeric_field(*b"WEAP", *b"DATA", &weapon, "Damage", "65535").unwrap();
        assert_eq!(&changed[..8], &weapon[..8]);
        assert_eq!(
            u16::from_le_bytes(changed[8..].try_into().unwrap()),
            u16::MAX
        );
        assert!(set_numeric_field(*b"WEAP", *b"DATA", &weapon, "Damage", "65536").is_err());
        assert!(set_numeric_field(*b"WEAP", *b"DATA", &weapon, "Value", "-1").is_err());
        let rating =
            set_numeric_field(*b"ARMO", *b"DNAM", &[0; 4], "Armor rating", "12.34").unwrap();
        assert_eq!(i32::from_le_bytes(rating.try_into().unwrap()), 1234);
        assert!(set_numeric_field(*b"ARMO", *b"DNAM", &[0; 4], "Armor rating", "12.345").is_err());
        assert!(
            set_numeric_field(*b"ARMO", *b"DNAM", &[0; 4], "Armor rating", "9999999999").is_err()
        );
    }
    proptest::proptest! {
        #[test]
        fn numeric_edit_keeps_other_bytes(value in 0i32..=i32::MAX, weight in 0f32..100000f32) {
            let mut bytes = [0u8; 8]; bytes[..4].copy_from_slice(&value.to_le_bytes()); bytes[4..].copy_from_slice(&weight.to_le_bytes());
            let changed = set_numeric_field(*b"MISC", *b"DATA", &bytes, "Value", "123").unwrap();
            proptest::prop_assert_eq!(&changed[4..], &bytes[4..]);
        }
    }

    #[test]
    fn decodes_known_fields_and_preserves_signedness_and_scaling() {
        let mut hedr = [0; 12];
        hedr[..4].copy_from_slice(&1.7f32.to_le_bytes());
        hedr[4..8].copy_from_slice(&42u32.to_le_bytes());
        hedr[8..].copy_from_slice(&0x800u32.to_le_bytes());
        let got = decode(*b"TES4", *b"HEDR", &hedr).unwrap().unwrap();
        let old = sesp_format::decode_hedr(&hedr).unwrap();
        assert_eq!(
            got.fields,
            vec![
                DecodedField {
                    name: "Version",
                    value: Value::Float(old.version)
                },
                DecodedField {
                    name: "Declared records/groups",
                    value: Value::Unsigned(old.declared_records_and_groups)
                },
                DecodedField {
                    name: "Next object ID",
                    value: Value::Hex(old.next_object_id)
                }
            ]
        );
        assert!(!got.partial);
        let mut armor = [0; 8];
        armor[..4].copy_from_slice(&(-25i32).to_le_bytes());
        armor[4..].copy_from_slice(&1.5f32.to_le_bytes());
        let previous = sesp_format::decode_armor_data(&armor).unwrap();
        let got = decode(*b"ARMO", *b"DATA", &armor).unwrap().unwrap();
        assert_eq!(got.fields[0].value, Value::Signed(previous.value));
        assert_eq!(got.fields[1].value, Value::Float(previous.weight));
        let misc = decode(*b"MISC", *b"DATA", &armor).unwrap().unwrap();
        assert_eq!(misc.fields, got.fields);
        assert!(!misc.partial);
        assert_eq!(
            decode(*b"ARMO", *b"DNAM", &(-125i32).to_le_bytes())
                .unwrap()
                .unwrap()
                .fields[0]
                .value,
            Value::Scaled(-1.25)
        );
        let mut weapon = [0; 10];
        weapon[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        weapon[4..8].copy_from_slice(&8.5f32.to_le_bytes());
        weapon[8..].copy_from_slice(&u16::MAX.to_le_bytes());
        let previous = sesp_format::decode_weapon_data(&weapon).unwrap();
        let got = decode(*b"WEAP", *b"DATA", &weapon).unwrap().unwrap();
        assert_eq!(got.fields[0].value, Value::Unsigned(previous.value));
        assert_eq!(got.fields[1].value, Value::Float(previous.weight));
        assert_eq!(got.fields[2].value, Value::Unsigned(previous.damage.into()));
        let mut handling = [0; 100];
        handling[4..8].copy_from_slice(&1.25f32.to_le_bytes());
        handling[8..12].copy_from_slice(&0.75f32.to_le_bytes());
        let prior = sesp_format::decode_weapon_handling(&handling).unwrap();
        let got = decode(*b"WEAP", *b"DNAM", &handling).unwrap().unwrap();
        assert!(got.partial);
        let named = |name| {
            &got.fields
                .iter()
                .find(|field| field.name == name)
                .unwrap()
                .value
        };
        assert_eq!(named("Speed"), &Value::Float(prior.speed));
        assert_eq!(named("Reach"), &Value::Float(prior.reach));
        assert!(decode(*b"ARMO", *b"HEDR", &hedr).unwrap().is_none());
    }
    #[test]
    fn body_slots_decode_and_edit_preserving_armor_type() {
        for signature in [*b"ARMO", *b"ARMA"] {
            let original = [4, 0, 0, 128, 2, 0, 0, 0];
            let decoded = decode(signature, *b"BOD2", &original).unwrap().unwrap();
            assert_eq!(
                decoded.fields[0].value,
                Value::Flags {
                    raw: 0x80000004,
                    names: vec!["32 - Body", "61 - FX01"],
                    unknown: 0
                }
            );
            assert_eq!(
                decoded.fields[1].value,
                Value::Enum {
                    raw: 2,
                    name: Some("Clothing")
                }
            );
            assert_eq!(
                editable_numeric_fields(signature, *b"BOD2", &original).unwrap(),
                ["Body slots", "Armor type"]
            );
            let updated =
                set_numeric_field(signature, *b"BOD2", &original, "Body slots", "2147483664")
                    .unwrap();
            assert_eq!(&updated[..4], &0x80000010u32.to_le_bytes());
            assert_eq!(&updated[4..], &original[4..]);
            assert!(
                set_numeric_field(signature, *b"BOD2", &original, "Body slots", "4294967296")
                    .is_err()
            );
            let changed_type =
                set_numeric_field(signature, *b"BOD2", &original, "Armor type", "0").unwrap();
            assert_eq!(&changed_type[..4], &original[..4]);
            assert_eq!(&changed_type[4..], &[0, 0, 0, 0]);
            assert!(set_numeric_field(signature, *b"BOD2", &original, "Armor type", "3").is_err());
            assert!(decode(signature, *b"BOD2", &original[..4]).is_err());
        }
        assert!(decode(*b"WEAP", *b"BOD2", &[0; 8]).unwrap().is_none());
    }

    #[test]
    fn outfit_references_are_typed_only_for_known_layouts() {
        for (record, subrecord, label) in [
            (*b"ARMO", *b"MODL", "Armor addon"),
            (*b"ARMO", *b"RNAM", "Race"),
            (*b"ARMO", *b"TNAM", "Template armor"),
            (*b"ARMA", *b"MODL", "Additional race"),
        ] {
            let fields = decode(record, subrecord, &0x01000800u32.to_le_bytes())
                .unwrap()
                .unwrap();
            assert_eq!(
                fields.fields,
                vec![DecodedField {
                    name: label,
                    value: Value::FormId(0x01000800)
                }]
            );
            assert!(decode(record, subrecord, &[0; 3]).is_err());
            assert!(decode(record, subrecord, &[0; 5]).is_err());
            assert_eq!(
                editable_numeric_fields(record, subrecord, &[0; 4]).unwrap(),
                [label]
            );
            assert_eq!(
                set_numeric_field(record, subrecord, &[0; 4], label, "01000800").unwrap(),
                0x01000800u32.to_le_bytes()
            );
            for invalid in ["1000800", "0x01000800", "FFFFFFFFF", "hello123"] {
                assert!(set_numeric_field(record, subrecord, &[0; 4], label, invalid).is_err());
            }
        }
        assert!(decode(*b"WEAP", *b"ZZZZ", &[0; 4]).unwrap().is_none());
    }

    #[test]
    fn armor_addon_numeric_edits_preserve_unknown_bytes() {
        let original = [
            10, 20, 0x81, 0x40, 0xa1, 0xa2, 7, 0xa3, 0, 0, 0, 0, 0xf1, 0xf2,
        ];
        let fields = editable_numeric_fields(*b"ARMA", *b"DNAM", &original).unwrap();
        assert_eq!(fields.len(), 6);
        for (field, value, offset, expected) in [
            ("Male priority", "255", 0, 255),
            ("Female priority", "0", 1, 0),
            ("Male weight slider", "131", 2, 0x83),
            ("Female weight slider", "66", 3, 0x42),
            ("Detection sound value", "9", 6, 9),
        ] {
            let changed = set_numeric_field(*b"ARMA", *b"DNAM", &original, field, value).unwrap();
            let mut expected_bytes = original;
            expected_bytes[offset] = expected;
            assert_eq!(changed, expected_bytes);
        }
        let changed =
            set_numeric_field(*b"ARMA", *b"DNAM", &original, "Weapon adjust", "-1.5").unwrap();
        assert_eq!(&changed[..8], &original[..8]);
        assert_eq!(&changed[8..12], &(-1.5f32).to_le_bytes());
        assert_eq!(&changed[12..], &original[12..]);
        assert!(set_numeric_field(*b"ARMA", *b"DNAM", &original, "Male priority", "256").is_err());
        assert!(
            set_numeric_field(*b"ARMA", *b"DNAM", &original, "Male weight slider", "0").is_err()
        );
        assert!(set_numeric_field(*b"ARMA", *b"DNAM", &original, "Weapon adjust", "NaN").is_err());
        assert!(editable_numeric_fields(*b"ARMA", *b"DNAM", &original[..11]).is_err());
    }

    #[test]
    fn outfit_model_paths_decode_and_edit_only_supported_layouts() {
        for (record, subrecord, label) in [
            (*b"ARMO", *b"MOD2", "Male world model"),
            (*b"ARMO", *b"MOD4", "Female world model"),
            (*b"ARMA", *b"MOD2", "Male world model"),
            (*b"ARMA", *b"MOD3", "Female world model"),
            (*b"ARMA", *b"MOD4", "Male first-person model"),
            (*b"ARMA", *b"MOD5", "Female first-person model"),
        ] {
            let original = b"armor\\old.nif\0";
            assert_eq!(
                editable_text_field(record, subrecord, original).unwrap(),
                Some(label)
            );
            assert_eq!(
                set_text_field(record, subrecord, original, label, "armor\\new.nif").unwrap(),
                b"armor\\new.nif\0"
            );
            assert!(set_text_field(record, subrecord, original, label, "bad\npath").is_err());
            assert!(editable_text_field(record, subrecord, b"unterminated").is_err());
            assert!(editable_text_field(record, subrecord, &[0xff, 0]).is_err());
            assert!(set_text_field(record, subrecord, original, "Wrong", "new.nif").is_err());
        }
        assert!(!is_editable_text_layout(*b"ARMO", *b"MOD3"));
        assert!(!is_editable_text_layout(*b"MISC", *b"MOD2"));
    }

    #[test]
    fn text_schemas_decode_only_bounded_ascii_nul_strings() {
        for (sig, label) in [
            (*b"CNAM", "Author"),
            (*b"SNAM", "Description"),
            (*b"MAST", "Master"),
        ] {
            let result = decode(*b"TES4", sig, b"Example\0").unwrap().unwrap();
            assert_eq!(
                result.fields,
                vec![DecodedField {
                    name: label,
                    value: Value::Text("Example".into())
                }]
            );
        }
        let labels = [
            "Diffuse",
            "Normal/Gloss",
            "Environment Mask/Subsurface Tint",
            "Glow/Detail Map",
            "Height",
            "Environment",
            "Multilayer",
            "Backlight Mask/Specular",
        ];
        for (number, label) in labels.iter().enumerate() {
            let signature = [b'T', b'X', b'0', b'0' + number as u8];
            let value = decode(*b"TXST", signature, b"textures\\example.dds\0")
                .unwrap()
                .unwrap();
            assert_eq!(value.fields[0].name, *label);
            assert_eq!(
                value.fields[0].value,
                Value::Text("textures\\example.dds".into())
            );
        }
        for bad in [
            &[][..],
            &b"missing"[..],
            &b"a\0b\0"[..],
            &b"\xff\0"[..],
            &b"\x01\0"[..],
        ] {
            assert!(decode(*b"TXST", *b"TX00", bad).is_err());
        }
        assert_eq!(
            decode(*b"TXST", *b"TX00", b"\0").unwrap().unwrap().fields[0].value,
            Value::Text(String::new())
        );
        let mut long = vec![b'a'; 4096];
        long.push(0);
        assert!(decode(*b"TXST", *b"TX00", &long).is_err());
        let mut boundary = vec![b'a'; 4095];
        boundary.push(0);
        assert_eq!(
            decode(*b"TXST", *b"TX00", &boundary)
                .unwrap()
                .unwrap()
                .fields[0]
                .value,
            Value::Text("a".repeat(4095))
        );
        assert!(decode(*b"ARMO", *b"TX00", b"x\0").unwrap().is_none());
    }
    #[test]
    fn armor_addon_schema_handles_priorities_flags_and_references() {
        let mut data = [0; 12];
        data[0] = 12;
        data[1] = 13;
        data[2] = 2;
        data[3] = 0x80;
        data[6] = 6;
        data[8..].copy_from_slice(&1.5f32.to_le_bytes());
        let fields = decode(*b"ARMA", *b"DNAM", &data).unwrap().unwrap();
        assert!(fields.partial);
        assert_eq!(fields.fields[0].value, Value::Unsigned(12));
        assert_eq!(fields.fields[1].value, Value::Unsigned(13));
        assert_eq!(
            fields.fields[2].value,
            Value::Flags {
                raw: 2,
                names: vec!["Enabled"],
                unknown: 0
            }
        );
        assert_eq!(
            fields.fields[3].value,
            Value::Flags {
                raw: 0x80,
                names: vec![],
                unknown: 0x80
            }
        );
        assert_eq!(fields.fields[4].value, Value::Unsigned(6));
        assert_eq!(fields.fields[5].value, Value::Float(1.5));
        for n in 0..12 {
            assert!(decode(*b"ARMA", *b"DNAM", &data[..n]).is_err());
        }
        data[8..].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode(*b"ARMA", *b"DNAM", &data).is_err());
        for sub in [*b"RNAM", *b"NAM0", *b"NAM1"] {
            assert_eq!(
                decode(*b"ARMA", sub, &0x0100_0800u32.to_le_bytes())
                    .unwrap()
                    .unwrap()
                    .fields[0]
                    .value,
                Value::FormId(0x0100_0800)
            );
            assert!(decode(*b"ARMA", sub, &[0; 3]).is_err());
        }
    }

    #[test]
    fn constructible_object_schemas_show_only_known_references() {
        let mut component = [0; 8];
        component[..4].copy_from_slice(&0x01000800u32.to_le_bytes());
        component[4..].copy_from_slice(&(-3i32).to_le_bytes());
        let fields = decode(*b"COBJ", *b"CNTO", &component)
            .unwrap()
            .unwrap()
            .fields;
        assert_eq!(
            fields,
            vec![
                DecodedField {
                    name: "Ingredient",
                    value: Value::FormId(0x01000800)
                },
                DecodedField {
                    name: "Count",
                    value: Value::Signed(-3)
                }
            ]
        );
        for (sub, name) in [
            (*b"CNAM", "Created object"),
            (*b"BNAM", "Workbench keyword"),
        ] {
            let decoded = decode(*b"COBJ", sub, &0u32.to_le_bytes()).unwrap().unwrap();
            assert_eq!(
                decoded.fields,
                vec![DecodedField {
                    name,
                    value: Value::FormId(0)
                }]
            );
            for size in [0, 3, 5] {
                assert!(decode(*b"COBJ", sub, &vec![0; size]).is_err());
            }
        }
        assert_eq!(
            decode(*b"COBJ", *b"NAM1", &u16::MAX.to_le_bytes())
                .unwrap()
                .unwrap()
                .fields[0]
                .value,
            Value::Unsigned(u16::MAX.into())
        );
        assert!(decode(*b"COBJ", *b"CNTO", &component[..7]).is_err());
        assert!(decode(*b"COBJ", *b"NAM1", &[0]).is_err());
        assert!(decode(*b"WEAP", *b"CNTO", &component).unwrap().is_none());
    }

    #[test]
    fn flags_and_enums_keep_unknown_values_visible() {
        let data = decode(*b"TXST", *b"DNAM", &0x8005u16.to_le_bytes())
            .unwrap()
            .unwrap();
        assert_eq!(
            data.fields[0].value,
            Value::Flags {
                raw: 0x8005,
                names: vec!["No Specular Map", "Has Model Space Normal Map"],
                unknown: 0x8000
            }
        );
        let empty = decode(*b"HDPT", *b"DATA", &[0]).unwrap().unwrap();
        assert_eq!(
            empty.fields[0].value,
            Value::Flags {
                raw: 0,
                names: vec![],
                unknown: 0
            }
        );
        let all = decode(*b"HDPT", *b"DATA", &[0xff]).unwrap().unwrap();
        assert_eq!(
            all.fields[0].value,
            Value::Flags {
                raw: 0xff,
                names: vec![
                    "Playable",
                    "Male",
                    "Female",
                    "Is Extra Part",
                    "Use Solid Tint"
                ],
                unknown: 0xe0
            }
        );
        let known = decode(*b"HDPT", *b"PNAM", &3u32.to_le_bytes())
            .unwrap()
            .unwrap();
        assert_eq!(
            known.fields[0].value,
            Value::Enum {
                raw: 3,
                name: Some("Hair")
            }
        );
        let unknown = decode(*b"HDPT", *b"PNAM", &u32::MAX.to_le_bytes())
            .unwrap()
            .unwrap();
        assert_eq!(
            unknown.fields[0].value,
            Value::Enum {
                raw: u32::MAX,
                name: None
            }
        );
        for (record, sub, bytes) in [
            (*b"TXST", *b"DNAM", &[][..]),
            (*b"HDPT", *b"DATA", &[0, 0][..]),
            (*b"HDPT", *b"PNAM", &[0; 3][..]),
        ] {
            assert!(decode(record, sub, bytes).is_err());
        }
        assert!(decode(*b"ARMO", *b"PNAM", &[0; 4]).unwrap().is_none());
    }

    #[test]
    fn texture_flag_edit_refuses_changes_to_unknown_bits() {
        assert_eq!(
            editable_numeric_fields(*b"TXST", *b"DNAM", &[5, 128]).unwrap(),
            ["Texture flags"]
        );
        assert_eq!(
            set_numeric_field(*b"TXST", *b"DNAM", &[5, 128], "Texture flags", "32774").unwrap(),
            [6, 128]
        );
        for text in ["6", "65536", "-1", "bad"] {
            assert!(
                set_numeric_field(*b"TXST", *b"DNAM", &[5, 128], "Texture flags", text).is_err()
            );
        }
        assert!(editable_numeric_fields(*b"TXST", *b"DNAM", &[0]).is_err());
    }
    #[test]
    fn rejects_wrong_lengths_nonfinite_numbers_and_invalid_schema() {
        for (record, sub, len) in [
            (*b"TES4", *b"HEDR", 12),
            (*b"ARMO", *b"DATA", 8),
            (*b"ARMO", *b"DNAM", 4),
            (*b"WEAP", *b"DATA", 10),
        ] {
            for n in 0..len {
                assert!(decode(record, sub, &vec![0; n]).is_err());
            }
            assert!(decode(record, sub, &vec![0; len + 1]).is_err());
        }
        assert!(decode(*b"WEAP", *b"DNAM", &[0; 99]).is_err());
        assert!(
            decode(*b"WEAP", *b"DNAM", &[0; 100])
                .unwrap()
                .unwrap()
                .partial
        );
        let mut value = [0; 8];
        value[4..].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode(*b"ARMO", *b"DATA", &value).is_err());
        let past_the_end = [Field {
            name: "bad",
            offset: 0,
            kind: Kind::Unsigned32,
            edit: Edit::Locked,
        }];
        assert!(decode_struct(Size::Exact(1), &past_the_end, &[0]).is_err());
        let overflow = [Field {
            offset: usize::MAX,
            ..past_the_end[0]
        }];
        assert!(decode_struct(Size::Exact(1), &overflow, &[0]).is_err());
    }
    proptest::proptest! {
        #[test]
        fn arbitrary_data_never_panics(bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..100)) {
            for record in sesp_definitions::RECORDS {
                for one in sesp_definitions::subrecords(record.members) {
                    let _ = decode(record.signature, one.signature, &bytes);
                }
            }
        }
        #[test]
        fn recipe_references_keep_exact_raw_bits(raw in proptest::prelude::any::<u32>(), count in proptest::prelude::any::<i32>()) {
            let mut bytes = [0;8]; bytes[..4].copy_from_slice(&raw.to_le_bytes()); bytes[4..].copy_from_slice(&count.to_le_bytes());
            let result = decode(*b"COBJ", *b"CNTO", &bytes).unwrap().unwrap();
            proptest::prop_assert_eq!(&result.fields[0].value, &Value::FormId(raw));
            proptest::prop_assert_eq!(&result.fields[1].value, &Value::Signed(count));
        }
        #[test]
        fn texture_flags_preserve_every_input_bit(raw in proptest::prelude::any::<u16>()) {
            let decoded = decode(*b"TXST", *b"DNAM", &raw.to_le_bytes()).unwrap().unwrap();
            if let Value::Flags { raw: actual, unknown, .. } = &decoded.fields[0].value {
                proptest::prop_assert_eq!(*actual, u32::from(raw));
                proptest::prop_assert_eq!(*unknown, u32::from(raw) & !7);
            } else { proptest::prop_assert!(false, "expected flags"); }
        }
        #[test]
        fn texture_flag_edits_preserve_unknown_bits(raw in proptest::prelude::any::<u16>(), mask in 0u16..8) {
            let new = (raw & !7) | mask;
            let result = set_numeric_field(*b"TXST", *b"DNAM", &raw.to_le_bytes(), "Texture flags", &new.to_string()).unwrap();
            proptest::prop_assert_eq!(u16::from_le_bytes(result.try_into().unwrap()), new);
        }
        #[test]
        fn armor_scaling_matches_reference(value in proptest::prelude::any::<i32>()) {
            let result = decode(*b"ARMO", *b"DNAM", &value.to_le_bytes()).unwrap().unwrap();
            proptest::prop_assert_eq!(&result.fields[0].value, &Value::Scaled(f64::from(value) / 100.0));
        }
    }

    #[test]
    fn converted_records_are_shown_but_never_edited_or_trusted() {
        // AMMO comes only from the converted definitions.
        assert!(sesp_definitions::record(*b"AMMO").is_none());
        let bounds = [1u8; 12];
        let shown = decode(*b"AMMO", *b"OBND", &bounds).unwrap().unwrap();
        assert_eq!(shown.fields.len(), 6);
        assert!(shown.partial);
        assert!(
            editable_numeric_fields(*b"AMMO", *b"OBND", &bounds)
                .unwrap()
                .is_empty()
        );
        assert!(set_numeric_field(*b"AMMO", *b"OBND", &bounds, "X1", "1").is_err());
        assert!(reference_offsets(*b"AMMO", *b"OBND", &bounds).is_none());
        assert!(known_link_offsets(*b"AMMO", *b"YNAM", &[0; 4]).is_empty());
        assert!(!is_editable_text_layout(*b"AMMO", *b"EDID"));
        // Bytes that do not fit a converted layout are left alone, not refused.
        assert!(decode(*b"AMMO", *b"OBND", &[0]).unwrap().is_none());
        assert!(decode(*b"AMMO", *b"EDID", b"\xff\0").unwrap().is_none());
        // A described entry is not replaced by a converted one.
        assert!(decode(*b"ARMO", *b"EDID", b"a\0").unwrap().is_none());
    }

    #[test]
    fn every_converted_entry_decodes_arbitrary_bytes_safely() {
        for record in sesp_definitions::PORTED_RECORDS {
            for one in sesp_definitions::subrecords(record.members) {
                for length in [0, 1, 2, 4, 8, 12, 64, 512] {
                    let bytes = vec![0; length];
                    assert!(
                        decode(record.signature, one.signature, &bytes).is_ok()
                            || sesp_definitions::subrecord(record.signature, one.signature)
                                .is_some()
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;

    #[test]
    fn rotations_of_placed_objects_are_told_in_degrees() {
        use std::f32::consts::PI;
        let bytes: Vec<u8> = [1.0, 2.0, 3.0, PI, PI / 2.0, 0.0]
            .iter()
            .flat_map(|value: &f32| value.to_le_bytes())
            .collect();
        let decoded = decode(*b"REFR", *b"DATA", &bytes).unwrap().unwrap();
        let told: Vec<_> = decoded.fields.iter().map(|field| &field.value).collect();
        assert!(matches!(told[0], Value::Float(x) if *x == 1.0), "{told:?}");
        assert!(
            matches!(told[3], Value::Float(x) if *x == 180.0),
            "{told:?}"
        );
        assert!(matches!(told[4], Value::Float(x) if *x == 90.0), "{told:?}");
    }

    /// Older records stop before the values that were added later.
    #[test]
    fn a_shorter_older_form_still_reads() {
        let one = decode(*b"CELL", *b"DATA", &[1]).unwrap().unwrap();
        assert_eq!(one.fields.len(), 1);
        let two = decode(*b"CELL", *b"DATA", &[1, 1]).unwrap().unwrap();
        assert_eq!(two.fields.len(), 2);
        let water = decode(*b"REFR", *b"XPWR", &7u32.to_le_bytes())
            .unwrap()
            .unwrap();
        assert_eq!(water.fields.len(), 1);
    }

    #[test]
    fn a_link_with_values_beside_it_is_decoded_in_full_outside_armor() {
        let item = [1u32.to_le_bytes(), 5u32.to_le_bytes()].concat();
        let decoded = decode(*b"CONT", *b"CNTO", &item).unwrap().unwrap();
        assert_eq!(decoded.fields.len(), 2);
        assert!(decoded.partial);
        let sound = decode(*b"ARMO", *b"YNAM", &item[..4]).unwrap().unwrap();
        assert_eq!(sound.fields.len(), 1);
    }

    #[test]
    fn only_whole_lists_of_links_are_split() {
        let two = [7u32.to_le_bytes(), 8u32.to_le_bytes()].concat();
        assert_eq!(link_list(*b"OTFT", *b"INAM", &two), Some(vec![7, 8]));
        assert_eq!(link_list(*b"OTFT", *b"INAM", &two[..6]), None);
        assert_eq!(link_list(*b"OTFT", *b"INAM", &[]), None);
        assert_eq!(link_list(*b"OTFT", *b"EDID", &two), None);
        assert_eq!(link_list(*b"OTFT", *b"ZZZZ", &two), None);
    }
}

#[cfg(test)]
mod old_body_template_tests {
    use super::*;

    #[test]
    fn the_older_body_template_is_read_and_changed_in_both_lengths() {
        let whole = [4, 0, 0, 0, 16, 9, 9, 9, 2, 0, 0, 0];
        for record in [*b"ARMO", *b"ARMA"] {
            assert_eq!(
                editable_numeric_fields(record, *b"BODT", &whole).unwrap(),
                ["Body slots", "Armor type"]
            );
            let changed = set_numeric_field(record, *b"BODT", &whole, "Armor type", "1").unwrap();
            assert_eq!(changed, [4, 0, 0, 0, 16, 9, 9, 9, 1, 0, 0, 0]);
            // The oldest form ends before the armor type.
            assert_eq!(
                editable_numeric_fields(record, *b"BODT", &whole[..8]).unwrap(),
                ["Body slots"]
            );
            let slots = set_numeric_field(record, *b"BODT", &whole[..8], "Body slots", "6");
            assert_eq!(slots.unwrap(), [6, 0, 0, 0, 16, 9, 9, 9]);
            assert!(set_numeric_field(record, *b"BODT", &whole[..8], "Armor type", "1").is_err());
        }
    }
}
