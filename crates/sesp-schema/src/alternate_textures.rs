use std::io;

/// Largest list that can be edited, matching what the plugin rewriter accepts.
pub const MAX_ALTERNATE_TEXTURES: usize = 4096;

/// An alternate texture entry. Names are kept as bytes to preserve their encoding.
#[derive(Debug, PartialEq, Eq)]
pub struct AlternateTexture<'a> {
    pub name: &'a [u8],
    pub texture: u32,
    pub index: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlternateField {
    Name,
    Texture,
    Index,
    Add,
    Remove,
}

pub fn is_alternate_texture_layout(record: [u8; 4], subrecord: [u8; 4]) -> bool {
    sesp_definitions::subrecord(record, subrecord)
        .is_some_and(|found| matches!(found.data, sesp_definitions::Data::AlternateTextures))
}

/// Edit one entry in a bounded array, preserving every other byte.
pub fn edit_alternate_texture(
    bytes: &[u8],
    entry: usize,
    field: AlternateField,
    value: &str,
) -> io::Result<Vec<u8>> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid alternate texture value",
        )
    };
    if bytes.len() > MAX_ALTERNATE_TEXTURES {
        return Err(invalid());
    }
    let entries = alternate_textures(bytes)?;
    if field == AlternateField::Add {
        if entry != entries.len() {
            return Err(invalid());
        }
        let value = value.trim();
        if value.len() != 8 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let texture = u32::from_str_radix(value, 16).map_err(|_| invalid())?;
        let mut out = bytes.to_vec();
        let count = u32::try_from(entries.len() + 1).map_err(|_| invalid())?;
        out[..4].copy_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&texture.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        if out.len() > MAX_ALTERNATE_TEXTURES {
            return Err(invalid());
        }
        alternate_textures(&out)?;
        return Ok(out);
    }
    let selected = entries.get(entry).ok_or_else(invalid)?;
    let mut position = 4usize;
    for previous in &entries[..entry] {
        position += 4 + previous.name.len() + 8;
    }
    let name_start = position + 4;
    let name_end = name_start + selected.name.len();
    let mut out = bytes.to_vec();
    match field {
        AlternateField::Name => {
            if value.len() > 128 || !value.bytes().all(|b| matches!(b, b' '..=b'~')) {
                return Err(invalid());
            }
            let size = value.len() as u32;
            out[position..name_start].copy_from_slice(&size.to_le_bytes());
            out.splice(name_start..name_end, value.bytes());
        }
        AlternateField::Texture => {
            let value = value.trim();
            if value.len() != 8 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            let raw = u32::from_str_radix(value, 16).map_err(|_| invalid())?;
            out[name_end..name_end + 4].copy_from_slice(&raw.to_le_bytes());
        }
        AlternateField::Index => {
            let number: i32 = value.trim().parse().map_err(|_| invalid())?;
            out[name_end + 4..name_end + 8].copy_from_slice(&number.to_le_bytes());
        }
        AlternateField::Remove => {
            out.drain(position..name_end + 8);
            out[..4].copy_from_slice(&((entries.len() - 1) as u32).to_le_bytes());
        }
        AlternateField::Add => unreachable!("handled above"),
    }
    if out.len() > MAX_ALTERNATE_TEXTURES {
        return Err(invalid());
    }
    alternate_textures(&out)?;
    Ok(out)
}

/// Parse the complete counted array, rejecting incomplete or excessive input.
pub fn alternate_textures(bytes: &[u8]) -> io::Result<Vec<AlternateTexture<'_>>> {
    fn invalid() -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, "malformed alternate textures")
    }
    fn take_u32(bytes: &mut &[u8]) -> io::Result<u32> {
        let (head, rest) = bytes.split_at_checked(4).ok_or_else(invalid)?;
        *bytes = rest;
        Ok(u32::from_le_bytes(head.try_into().map_err(|_| invalid())?))
    }
    let mut remaining = bytes;
    let count = take_u32(&mut remaining)? as usize;
    if count > 4096 || count > remaining.len() / 12 {
        return Err(invalid());
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let size = take_u32(&mut remaining)? as usize;
        let (name, rest) = remaining.split_at_checked(size).ok_or_else(invalid)?;
        remaining = rest;
        let texture = take_u32(&mut remaining)?;
        let index = take_u32(&mut remaining)? as i32;
        entries.push(AlternateTexture {
            name,
            texture,
            index,
        });
    }
    if !remaining.is_empty() {
        return Err(invalid());
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn rejects_truncation_excessive_counts_lengths_and_trailing_bytes() {
        let mut data = 1u32.to_le_bytes().to_vec();
        data.extend(3u32.to_le_bytes());
        data.extend(b"abc");
        data.extend(0x01000800u32.to_le_bytes());
        data.extend((-1i32).to_le_bytes());
        for end in 0..data.len() {
            assert!(alternate_textures(&data[..end]).is_err());
        }
        assert_eq!(
            alternate_textures(&data).unwrap()[0],
            AlternateTexture {
                name: b"abc",
                texture: 0x01000800,
                index: -1
            }
        );
        data.push(0);
        assert!(alternate_textures(&data).is_err());
        assert!(alternate_textures(&4097u32.to_le_bytes()).is_err());
        assert!(
            alternate_textures(&[1, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0]).is_err()
        );
        assert!(alternate_textures(&0u32.to_le_bytes()).unwrap().is_empty());
    }

    #[test]
    fn edits_each_field_without_touching_other_entries() {
        let bytes = [
            2u32.to_le_bytes().as_slice(),
            3u32.to_le_bytes().as_slice(),
            b"one",
            0x800u32.to_le_bytes().as_slice(),
            1i32.to_le_bytes().as_slice(),
            3u32.to_le_bytes().as_slice(),
            b"two",
            0x801u32.to_le_bytes().as_slice(),
            (-1i32).to_le_bytes().as_slice(),
        ]
        .concat();
        let renamed =
            edit_alternate_texture(&bytes, 0, AlternateField::Name, "longer shape").unwrap();
        let entries = alternate_textures(&renamed).unwrap();
        assert_eq!(
            (entries[0].name, entries[0].texture, entries[0].index),
            (&b"longer shape"[..], 0x800, 1)
        );
        assert_eq!(
            (entries[1].name, entries[1].texture, entries[1].index),
            (&b"two"[..], 0x801, -1)
        );
        let changed =
            edit_alternate_texture(&renamed, 1, AlternateField::Texture, "01000802").unwrap();
        let changed =
            edit_alternate_texture(&changed, 1, AlternateField::Index, "-2147483648").unwrap();
        let entries = alternate_textures(&changed).unwrap();
        assert_eq!(
            (entries[1].name, entries[1].texture, entries[1].index),
            (&b"two"[..], 0x01000802, i32::MIN)
        );
        for (entry, field, value) in [
            (2, AlternateField::Name, "x"),
            (0, AlternateField::Name, "bad\n"),
            (0, AlternateField::Texture, "800"),
            (0, AlternateField::Index, "2147483648"),
        ] {
            assert!(edit_alternate_texture(&bytes, entry, field, value).is_err());
        }
        assert!(
            edit_alternate_texture(
                &[0; MAX_ALTERNATE_TEXTURES + 1],
                0,
                AlternateField::Name,
                "x"
            )
            .is_err()
        );
        assert!(is_alternate_texture_layout(*b"ARMA", *b"MO5S"));
        assert!(!is_alternate_texture_layout(*b"ARMO", *b"MO5S"));
    }

    #[test]
    fn adds_and_removes_entries_with_bounded_lengths() {
        let empty = 0u32.to_le_bytes();
        let first = edit_alternate_texture(&empty, 0, AlternateField::Add, "00000800").unwrap();
        let first = edit_alternate_texture(&first, 0, AlternateField::Name, "shape").unwrap();
        let two = edit_alternate_texture(&first, 1, AlternateField::Add, "01000801").unwrap();
        let entries = alternate_textures(&two).unwrap();
        assert_eq!(
            (entries[0].name, entries[0].texture),
            (&b"shape"[..], 0x800)
        );
        assert_eq!(
            (entries[1].name, entries[1].texture, entries[1].index),
            (&b""[..], 0x01000801, 0)
        );
        assert_eq!(
            edit_alternate_texture(&two, 1, AlternateField::Remove, "").unwrap(),
            first
        );
        let remaining = edit_alternate_texture(&two, 0, AlternateField::Remove, "").unwrap();
        assert_eq!(
            alternate_textures(&remaining).unwrap()[0].texture,
            0x01000801
        );
        assert_eq!(
            edit_alternate_texture(&remaining, 0, AlternateField::Remove, "").unwrap(),
            empty
        );
        assert!(edit_alternate_texture(&empty, 1, AlternateField::Add, "00000800").is_err());
        assert!(edit_alternate_texture(&empty, 0, AlternateField::Remove, "").is_err());
        assert!(edit_alternate_texture(&empty, 0, AlternateField::Add, "invalid").is_err());
        let mut max = empty.to_vec();
        for index in 0..341 {
            max = edit_alternate_texture(&max, index, AlternateField::Add, "00000800").unwrap();
        }
        assert_eq!(max.len(), MAX_ALTERNATE_TEXTURES);
        assert!(edit_alternate_texture(&max, 341, AlternateField::Add, "00000800").is_err());
    }

    proptest! {
        #[test]
        fn round_trip_entries(entries in prop::collection::vec((prop::collection::vec(any::<u8>(), 0..80), any::<u32>(), any::<i32>()), 0..20)) {
            let mut bytes = (entries.len() as u32).to_le_bytes().to_vec();
            for (name, id, index) in &entries {
                bytes.extend((name.len() as u32).to_le_bytes());
                bytes.extend(name);
                bytes.extend(id.to_le_bytes());
                bytes.extend(index.to_le_bytes());
            }
            let parsed = alternate_textures(&bytes).unwrap();
            for (actual, (name, id, index)) in parsed.iter().zip(&entries) {
                prop_assert_eq!(actual.name, name.as_slice());
                prop_assert_eq!(actual.texture, *id);
                prop_assert_eq!(actual.index, *index);
            }
        }
        #[test]
        fn index_edits_preserve_name_and_texture(name in prop::collection::vec(any::<u8>(), 0..100), texture in any::<u32>(), old in any::<i32>(), new in any::<i32>()) {
            let mut bytes = 1u32.to_le_bytes().to_vec();
            bytes.extend((name.len() as u32).to_le_bytes()); bytes.extend(&name); bytes.extend(texture.to_le_bytes()); bytes.extend(old.to_le_bytes());
            let changed = edit_alternate_texture(&bytes, 0, AlternateField::Index, &new.to_string()).unwrap();
            let entries = alternate_textures(&changed).unwrap();
            prop_assert_eq!(entries[0].name, name.as_slice()); prop_assert_eq!(entries[0].texture, texture); prop_assert_eq!(entries[0].index, new);
        }
        #[test]
        fn appending_then_removing_restores_exact_bytes(entries in prop::collection::vec((prop::collection::vec(any::<u8>(), 0..12), any::<u32>(), any::<i32>()), 0..8), raw in any::<u32>()) {
            let mut bytes = (entries.len() as u32).to_le_bytes().to_vec();
            for (name, texture, index) in &entries { bytes.extend((name.len() as u32).to_le_bytes()); bytes.extend(name); bytes.extend(texture.to_le_bytes()); bytes.extend(index.to_le_bytes()); }
            let added = edit_alternate_texture(&bytes, entries.len(), AlternateField::Add, &format!("{raw:08X}")).unwrap();
            let restored = edit_alternate_texture(&added, entries.len(), AlternateField::Remove, "").unwrap();
            prop_assert_eq!(restored, bytes);
        }
    }
}
