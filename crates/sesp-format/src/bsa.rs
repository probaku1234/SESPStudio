//! Reading one file out of a Skyrim SE archive (BSA version 105).
use std::io::{self, Read, Seek, SeekFrom};

/// Archives with more entries than this are refused.
const MAX_ENTRIES: u32 = 500_000;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn array<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn number(input: &mut impl Read) -> io::Result<u32> {
    Ok(u32::from_le_bytes(array(input)?))
}

/// The content of `folder\file`, compared without case. `None` when the archive does
/// not have it. Compressed files and files larger than `limit` are refused.
pub fn read_bsa_file(
    mut input: impl Read + Seek,
    folder: &str,
    file: &str,
    limit: usize,
) -> io::Result<Option<Vec<u8>>> {
    if array::<4>(&mut input)? != *b"BSA\0" || number(&mut input)? != 105 {
        return Err(invalid("not a Skyrim Special Edition archive"));
    }
    let records_at = number(&mut input)?;
    let flags = number(&mut input)?;
    let folders = number(&mut input)?;
    let files = number(&mut input)?;
    let _folder_names = number(&mut input)?;
    let name_bytes = number(&mut input)?;
    if flags & 3 != 3 {
        return Err(invalid("archive without folder and file names"));
    }
    if folders > MAX_ENTRIES || files > MAX_ENTRIES || name_bytes > MAX_ENTRIES * 64 {
        return Err(invalid("archive has too many entries"));
    }
    input.seek(SeekFrom::Start(u64::from(records_at)))?;
    let mut counts = Vec::new();
    for _ in 0..folders {
        let record = array::<24>(&mut input)?;
        counts.push(u32::from_le_bytes(record[8..12].try_into().expect("four")));
    }
    if counts.iter().map(|count| u64::from(*count)).sum::<u64>() != u64::from(files) {
        return Err(invalid("archive file count does not add up"));
    }
    // For each file, in the order of the name list: whether its folder is the one.
    let mut records = Vec::new();
    for count in counts {
        let [length] = array::<1>(&mut input)?;
        let mut name = vec![0; usize::from(length)];
        input.read_exact(&mut name)?;
        let name = name.strip_suffix(&[0]).unwrap_or(&name);
        let wanted = name.eq_ignore_ascii_case(folder.as_bytes());
        for _ in 0..count {
            let record = array::<16>(&mut input)?;
            let size = u32::from_le_bytes(record[8..12].try_into().expect("four"));
            let offset = u32::from_le_bytes(record[12..].try_into().expect("four"));
            records.push((wanted, size, offset));
        }
    }
    let mut names = vec![0; name_bytes as usize];
    input.read_exact(&mut names)?;
    let found = names
        .split(|byte| *byte == 0)
        .zip(records)
        .find(|(name, record)| record.0 && name.eq_ignore_ascii_case(file.as_bytes()));
    let Some((_, (_, size, offset))) = found else {
        return Ok(None);
    };
    // Bit 30 of the size turns the archive's compression setting around.
    if (flags & 4 != 0) != (size & 0x4000_0000 != 0) {
        return Err(invalid("compressed archive files are not supported"));
    }
    let mut size = (size & 0x3FFF_FFFF) as usize;
    input.seek(SeekFrom::Start(u64::from(offset)))?;
    // Some archives repeat the path before the content.
    if flags & 0x100 != 0 {
        let [length] = array::<1>(&mut input)?;
        input.seek(SeekFrom::Current(i64::from(length)))?;
        size = size
            .checked_sub(usize::from(length) + 1)
            .ok_or_else(|| invalid("archive file is too short"))?;
    }
    if size > limit {
        return Err(invalid("archive file is too large"));
    }
    let mut content = vec![0; size];
    input.read_exact(&mut content)?;
    Ok(Some(content))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// An archive with these files, each as (folder, name, content).
    fn archive(flags: u32, files: &[(&str, &str, &[u8])]) -> Vec<u8> {
        let mut folders: Vec<&str> = files.iter().map(|file| file.0).collect();
        folders.dedup();
        let names: usize = files.iter().map(|file| file.1.len() + 1).sum();
        let folder_names: usize = folders.iter().map(|folder| folder.len() + 1).sum();
        let records = 36 + folders.len() * 24;
        let mut at = records + folder_names + folders.len() + files.len() * 16 + names;
        let mut out = b"BSA\0".to_vec();
        for value in [105, 36, flags, folders.len() as u32, files.len() as u32] {
            out.extend(value.to_le_bytes());
        }
        for value in [folder_names as u32, names as u32, 0] {
            out.extend(value.to_le_bytes());
        }
        for folder in &folders {
            let count = files.iter().filter(|file| file.0 == *folder).count() as u32;
            out.extend([0; 8]);
            out.extend(count.to_le_bytes());
            out.extend([0; 12]);
        }
        for folder in &folders {
            out.push(folder.len() as u8 + 1);
            out.extend(folder.as_bytes());
            out.push(0);
            for file in files.iter().filter(|file| file.0 == *folder) {
                let path = if flags & 0x100 != 0 {
                    file.1.len() + 1
                } else {
                    0
                };
                out.extend([0; 8]);
                out.extend(((file.2.len() + path) as u32).to_le_bytes());
                out.extend((at as u32).to_le_bytes());
                at += file.2.len() + path;
            }
        }
        for file in files {
            out.extend(file.1.as_bytes());
            out.push(0);
        }
        for file in files {
            if flags & 0x100 != 0 {
                out.push(file.1.len() as u8);
                out.extend(file.1.as_bytes());
            }
            out.extend(file.2);
        }
        out
    }

    fn read(bytes: &[u8], folder: &str, file: &str) -> io::Result<Option<Vec<u8>>> {
        read_bsa_file(Cursor::new(bytes), folder, file, 16)
    }

    #[test]
    fn one_file_is_found_by_folder_and_name_without_case() {
        let files: [(&str, &str, &[u8]); 3] = [
            ("meshes", "a.strings", b"mesh"),
            ("strings", "b.strings", b"other"),
            ("strings", "a.strings", b"wanted"),
        ];
        for flags in [3, 0x103] {
            let bytes = archive(flags, &files);
            let found = read(&bytes, "Strings", "A.STRINGS").unwrap();
            assert_eq!(found.as_deref(), Some(b"wanted".as_slice()), "{flags:x}");
            assert_eq!(read(&bytes, "strings", "c.strings").unwrap(), None);
            assert_eq!(read(&bytes, "sound", "a.strings").unwrap(), None);
        }
    }

    #[test]
    fn archives_that_cannot_be_read_safely_are_refused() {
        let files: [(&str, &str, &[u8]); 1] = [("strings", "a", b"content")];
        let good = archive(3, &files);
        let refused = |bytes: &[u8]| read(bytes, "strings", "a").unwrap_err().to_string();
        let changed = |at: usize, value: u32| {
            let mut bytes = good.clone();
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            refused(&bytes)
        };
        assert!(changed(0, 0).contains("not a Skyrim"));
        assert!(changed(4, 104).contains("not a Skyrim"));
        assert!(changed(12, 1).contains("names"));
        assert!(changed(16, u32::MAX).contains("too many"));
        assert!(changed(20, 2).contains("add up"));
        assert!(changed(28, u32::MAX).contains("too many"));
        assert!(changed(12, 7).contains("compressed"));
        // The size of the only file, then its marker for compression.
        let size = 36 + 24 + 1 + "strings".len() + 1 + 8;
        assert!(changed(size, 7 | 0x4000_0000).contains("compressed"));
        assert!(changed(size, 17).contains("too large"));
        let mut short = archive(0x103, &files);
        short[size..size + 4].copy_from_slice(&1u32.to_le_bytes());
        assert!(refused(&short).contains("too short"));
        assert!(!refused(&good[..good.len() - 1]).is_empty());
    }
}
