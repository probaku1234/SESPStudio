//! Which bytes of a subrecord hold FormIDs, as `sesp-definitions` describes them.

use sesp_definitions::{Data, Kind, Size};

/// Offsets of every FormID in one subrecord. `None` means the layout is not verified,
/// so it must not be assumed to be free of references.
pub fn reference_offsets(record: [u8; 4], subrecord: [u8; 4], bytes: &[u8]) -> Option<Vec<usize>> {
    let described = sesp_definitions::record(record).filter(|record| record.complete)?;
    match sesp_definitions::subrecord(described.signature, subrecord)?.data {
        Data::Unknown => None,
        Data::NoLinks | Data::Text(_) | Data::LocalString { .. } => Some(Vec::new()),
        Data::Struct { size, fields } => {
            let offsets: Vec<_> = fields
                .iter()
                .filter(|field| matches!(field.kind, Kind::FormId))
                .map(|field| field.offset)
                .collect();
            let fits = match size {
                Size::Exact(size) => bytes.len() == size,
                Size::Prefix(size) => bytes.len() >= size,
            };
            (offsets.is_empty() || fits).then_some(offsets)
        }
        Data::Link(offset) => (bytes.len() == offset + 4).then(|| vec![offset]),
        Data::Links => bytes
            .len()
            .is_multiple_of(4)
            .then(|| (0..bytes.len()).step_by(4).collect()),
        Data::AlternateTextures => {
            let entries = crate::alternate_textures(bytes).ok()?;
            let mut position = 4;
            let mut offsets = Vec::with_capacity(entries.len());
            for entry in entries {
                position += 4 + entry.name.len();
                offsets.push(position);
                position += 8;
            }
            Some(offsets)
        }
    }
}

/// Offsets of the links that are known to be there, for searching. Unlike
/// [`reference_offsets`] this also answers for record types that are only partly
/// described, so an empty answer never means that there are no links.
pub fn known_link_offsets(record: [u8; 4], subrecord: [u8; 4], bytes: &[u8]) -> Vec<usize> {
    let Some(described) = sesp_definitions::record(record) else {
        return Vec::new();
    };
    if described.complete {
        return reference_offsets(record, subrecord, bytes).unwrap_or_default();
    }
    match sesp_definitions::subrecord(record, subrecord).map(|found| found.data) {
        Some(Data::Struct { fields, .. }) => fields
            .iter()
            .filter(|field| matches!(field.kind, Kind::FormId))
            .map(|field| field.offset)
            .collect(),
        Some(Data::Link(offset)) => vec![offset],
        Some(Data::Links) => (0..bytes.len() / 4).map(|item| item * 4).collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_reference_and_refuses_unknown_layouts() {
        assert_eq!(
            reference_offsets(*b"ARMO", *b"MO2T", &[1; 24]),
            Some(vec![])
        );
        assert_eq!(
            reference_offsets(*b"ARMO", *b"ETYP", &[1; 4]),
            Some(vec![0])
        );
        assert_eq!(
            reference_offsets(*b"ARMA", *b"SNDD", &[1; 4]),
            Some(vec![0])
        );
        assert_eq!(
            reference_offsets(*b"ARMO", *b"KWDA", &[1; 8]),
            Some(vec![0, 4])
        );
        let mut textures = 2_u32.to_le_bytes().to_vec();
        for name in [&b"a"[..], b"bcd"] {
            textures.extend((name.len() as u32).to_le_bytes());
            textures.extend(name);
            textures.extend(0x800_u32.to_le_bytes());
            textures.extend(0_i32.to_le_bytes());
        }
        let offsets = reference_offsets(*b"ARMA", *b"MO3S", &textures).unwrap();
        assert_eq!(offsets.len(), 2);
        for offset in offsets {
            assert_eq!(textures[offset..offset + 4], 0x800_u32.to_le_bytes());
        }
        for (record, sub, len) in [
            (b"ARMO", b"VMAD", 4),
            (b"ARMO", b"DEST", 8),
            (b"ARMO", b"RNAM", 3),
            (b"ARMO", b"KWDA", 6),
            (b"ARMA", b"MO2S", 3),
            (b"TXST", b"MODL", 4),
            (b"WEAP", b"EDID", 4),
        ] {
            assert_eq!(reference_offsets(*record, *sub, &vec![0; len]), None);
        }
    }
}
