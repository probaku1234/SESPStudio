//! The string files of localized plugins: `.STRINGS`, `.DLSTRINGS` and `.ILSTRINGS`.
use std::{collections::HashMap, io};

/// Longer texts are cut.
const MAX_TEXT: usize = 32 * 1024;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Texts by their ID. `.DLSTRINGS` and `.ILSTRINGS` put a length before each text,
/// which `prefixed` says. Entries that point outside the data are left out.
pub fn parse_string_table(bytes: &[u8], prefixed: bool) -> io::Result<HashMap<u32, String>> {
    let number = |at: usize| {
        let four = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(u32::from_le_bytes(four) as usize)
    };
    let count = number(0).ok_or_else(|| invalid("string file is too short"))?;
    let data = count
        .checked_mul(8)
        .and_then(|directory| directory.checked_add(8))
        .filter(|data| *data <= bytes.len())
        .ok_or_else(|| invalid("string file directory is cut off"))?;
    let mut texts = HashMap::with_capacity(count);
    for entry in bytes[8..data].chunks_exact(8) {
        let id = u32::from_le_bytes(entry[..4].try_into().expect("four"));
        let offset = u32::from_le_bytes(entry[4..].try_into().expect("four")) as usize;
        let Some(mut text) = data.checked_add(offset).and_then(|at| bytes.get(at..)) else {
            continue;
        };
        if prefixed {
            let Some(rest) = text.get(4..) else {
                continue;
            };
            let length = u32::from_le_bytes(text[..4].try_into().expect("four")) as usize;
            text = &rest[..length.min(rest.len())];
        }
        let text = &text[..text.len().min(MAX_TEXT)];
        let text = text.split(|byte| *byte == 0).next().unwrap_or_default();
        texts.insert(id, decode(text));
    }
    Ok(texts)
}

/// UTF-8 when it is that, and otherwise the Western European code page of the game.
fn decode(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes
            .iter()
            .map(|byte| match byte {
                0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
                _ => char::from(*byte),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(entries: &[(u32, u32)], data: &[u8]) -> Vec<u8> {
        let mut out = (entries.len() as u32).to_le_bytes().to_vec();
        out.extend((data.len() as u32).to_le_bytes());
        for (id, offset) in entries {
            out.extend(id.to_le_bytes());
            out.extend(offset.to_le_bytes());
        }
        out.extend(data);
        out
    }

    #[test]
    fn texts_are_read_in_utf8_or_the_western_code_page() {
        let data = "철 검\0".as_bytes();
        let western = [data, b"Caf\xe9 \x93x\x94\0"].concat();
        let entries = [(1, 0), (2, data.len() as u32), (3, 9999)];
        let texts = parse_string_table(&table(&entries, &western), false).unwrap();
        assert_eq!(texts.len(), 2);
        assert_eq!(texts[&1], "철 검");
        assert_eq!(texts[&2], "Café \u{201c}x\u{201d}");
    }

    #[test]
    fn descriptions_have_their_length_in_front() {
        let data = [
            &5u32.to_le_bytes()[..],
            b"Book\0",
            &99u32.to_le_bytes(),
            b"cut",
        ]
        .concat();
        let entries = [(1, 0), (2, 9), (3, data.len() as u32 - 2), (4, u32::MAX)];
        let texts = parse_string_table(&table(&entries, &data), true).unwrap();
        assert_eq!(texts.len(), 2);
        assert_eq!((texts[&1].as_str(), texts[&2].as_str()), ("Book", "cut"));
    }

    #[test]
    fn damaged_tables_are_refused() {
        assert!(parse_string_table(&[1, 0], false).is_err());
        assert!(parse_string_table(&u32::MAX.to_le_bytes(), false).is_err());
        assert!(parse_string_table(&table(&[(1, 0)], b"")[..12], false).is_err());
    }
}
