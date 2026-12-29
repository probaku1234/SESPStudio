//! Readable names for record types and subrecords, shared by everything that shows them.

use sesp_schema::definitions;

/// The signature as text, or as hexadecimal bytes when it is not text.
pub fn signature_label(signature: [u8; 4]) -> String {
    match std::str::from_utf8(&signature) {
        Ok(text) if signature.iter().all(u8::is_ascii_graphic) => text.to_owned(),
        _ => signature.map(|byte| format!("{byte:02X}")).join(" "),
    }
}

/// A readable name for a record type, or its signature.
pub fn record_name(signature: [u8; 4]) -> String {
    definitions::name(signature).map_or_else(|| signature_label(signature), Into::into)
}

/// A readable name for a subrecord of a record type, or its signature.
pub fn field_name(record: [u8; 4], subrecord: [u8; 4]) -> String {
    definitions::title(record, subrecord).map_or_else(|| signature_label(subrecord), Into::into)
}

/// The subrecords of one record, in file order, arranged into lists and groups.
pub fn field_groups(record: [u8; 4], signatures: &[[u8; 4]]) -> Vec<FieldGroup> {
    definitions::arrange(definitions::layout(record), signatures)
}

/// A subrecord by its position in the record, or a group of them.
pub use definitions::Node as FieldGroup;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_names_are_readable_and_unknown_ones_keep_their_signature() {
        assert_eq!(record_name(*b"ARMO"), "Armor");
        assert_eq!(record_name(*b"ZZZZ"), "ZZZZ");
        assert_eq!(field_name(*b"ARMA", *b"MO3S"), "Female alternate texture");
        assert_eq!(field_name(*b"TXST", *b"EDID"), "Editor ID");
        assert_eq!(field_name(*b"ARMO", *b"ZZZZ"), "ZZZZ");
        // Fields that the editor knows have a name wherever they occur.
        for (record, fields) in [
            (b"TES4", &["SNAM", "INCC", "ONAM"][..]),
            (b"ARMO", &["DESC", "MOD4", "MO4S", "DNAM", "TNAM"]),
            (b"ARMA", &["MO2S", "MOD4", "MO4S", "MOD5", "MO5S", "DNAM"]),
            (b"TXST", &["TX02", "TX03", "TX04", "TX05", "TX06", "TX07"]),
            (b"NPC_", &["CNTO", "DOFT", "SOFT", "WNAM"]),
            (b"COBJ", &["CNTO", "BNAM"]),
            (b"LVLI", &["LVLO"]),
            (b"FLST", &["LNAM"]),
        ] {
            assert_ne!(record_name(*record), "", "{record:?}");
            for field in fields {
                let signature = field.as_bytes().try_into().unwrap();
                assert_ne!(field_name(*record, signature), *field);
            }
        }
        assert_eq!(signature_label([0, 1, b'A', 255]), "00 01 41 FF");
    }
}
