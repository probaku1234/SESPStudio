//! Bounded building blocks for inspecting and rewriting Skyrim plugin copies.

mod bsa;
mod strings;
pub use bsa::read_bsa_file;
pub use strings::parse_string_table;
pub mod rewrite;

use std::io::{self, Read, Seek, SeekFrom};

/// The fixed-size Skyrim record header, before its subrecords.
pub const RECORD_HEADER_SIZE: usize = 24;

/// Maximum TES4 payload accepted by the discovery reader.
pub const MAX_HEADER_PAYLOAD: usize = 16 * 1024 * 1024;

/// A Skyrim SE/AE record or group header. Payloads are not decoded here.
#[derive(Debug, PartialEq, Eq)]
pub enum NodeHeader {
    Record {
        signature: [u8; 4],
        payload_size: u32,
        flags: u32,
        form_id: u32,
    },
    Group {
        total_size: u32,
        label: [u8; 4],
        group_type: i32,
    },
}

/// The version fields that end a 24-byte record header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordVersion {
    pub version_control: [u8; 4],
    pub form_version: u16,
    pub version_control_2: [u8; 2],
}

/// Decode the version fields of a complete record header.
pub fn decode_record_version(header: &[u8; RECORD_HEADER_SIZE]) -> RecordVersion {
    let [.., a, b, c, d, version_low, version_high, e, f] = *header;
    RecordVersion {
        version_control: [a, b, c, d],
        form_version: u16::from_le_bytes([version_low, version_high]),
        version_control_2: [e, f],
    }
}

/// A node's byte location and nesting depth, without decoded record contents.
#[derive(Debug, PartialEq, Eq)]
pub struct IndexedNode {
    pub offset: u64,
    pub depth: usize,
    pub header: NodeHeader,
}

/// Builds a bounded structural index without reading record payloads. Every
/// node must fit its enclosing group and the first record must be TES4. This
/// validates structure only; fields, compression and semantic data remain unchecked.
pub fn index_plugin(input: impl Read + Seek, max_nodes: usize) -> io::Result<Vec<IndexedNode>> {
    index_plugin_cancellable(input, max_nodes, || false)
}

fn check_cancel(cancelled: &mut dyn FnMut() -> bool) -> io::Result<()> {
    if cancelled() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "indexing cancelled",
        ))
    } else {
        Ok(())
    }
}

/// Like [`index_plugin`], but stops between nodes when cancellation is requested.
pub fn index_plugin_cancellable(
    mut input: impl Read + Seek,
    max_nodes: usize,
    mut cancelled: impl FnMut() -> bool,
) -> io::Result<Vec<IndexedNode>> {
    check_cancel(&mut cancelled)?;
    let file_end = input.seek(SeekFrom::End(0))?;
    input.seek(SeekFrom::Start(0))?;
    let mut index = Vec::new();
    let mut groups: Vec<u64> = Vec::new();
    let mut offset = 0_u64;
    while offset < file_end {
        check_cancel(&mut cancelled)?;
        while groups.last() == Some(&offset) {
            groups.pop();
        }
        let boundary = groups.last().copied().unwrap_or(file_end);
        if boundary.saturating_sub(offset) < RECORD_HEADER_SIZE as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "truncated node header",
            ));
        }
        if index.len() >= max_nodes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "node limit exceeded",
            ));
        }
        let header = read_node_header(&mut input)?;
        if index.is_empty()
            && !matches!(&header, NodeHeader::Record { signature, .. } if signature == b"TES4")
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected initial TES4 record",
            ));
        }
        let span = match &header {
            NodeHeader::Record { payload_size, .. } => {
                RECORD_HEADER_SIZE as u64 + u64::from(*payload_size)
            }
            NodeHeader::Group { total_size, .. } => u64::from(*total_size),
        };
        if span > boundary - offset {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "node exceeds enclosing boundary",
            ));
        }
        let end = offset + span;
        let is_group = matches!(&header, NodeHeader::Group { .. });
        index.push(IndexedNode {
            offset,
            depth: groups.len(),
            header,
        });
        if is_group && span > RECORD_HEADER_SIZE as u64 {
            groups.push(end);
            offset += RECORD_HEADER_SIZE as u64;
        } else {
            offset = end;
            // The header read has already advanced to the next node when there
            // is no payload; avoid invalidating a buffered reader unnecessarily.
            if span > RECORD_HEADER_SIZE as u64 {
                input.seek(SeekFrom::Start(offset))?;
            }
        }
    }
    check_cancel(&mut cancelled)?;
    if index.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "missing TES4 record",
        ));
    }
    Ok(index)
}

/// Reads one 24-byte record/group header. The caller must validate that the
/// declared size fits within its enclosing file or group before advancing.
pub fn read_node_header(mut input: impl Read) -> io::Result<NodeHeader> {
    let mut bytes = [0; RECORD_HEADER_SIZE];
    input.read_exact(&mut bytes)?;
    let signature: [u8; 4] = bytes[..4].try_into().expect("fixed slice");
    let size = u32::from_le_bytes(bytes[4..8].try_into().expect("fixed slice"));
    if &signature == b"GRUP" {
        if size < RECORD_HEADER_SIZE as u32 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "group size smaller than header",
            ));
        }
        Ok(NodeHeader::Group {
            total_size: size,
            label: bytes[8..12].try_into().expect("fixed slice"),
            group_type: i32::from_le_bytes(bytes[12..16].try_into().expect("fixed slice")),
        })
    } else {
        Ok(NodeHeader::Record {
            signature,
            payload_size: size,
            flags: u32::from_le_bytes(bytes[8..12].try_into().expect("fixed slice")),
            form_id: u32::from_le_bytes(bytes[12..16].try_into().expect("fixed slice")),
        })
    }
}

/// The three on-disk fields of a Skyrim TES4 HEDR subrecord.
#[derive(Debug, PartialEq)]
pub struct HedrFields {
    pub version: f32,
    pub declared_records_and_groups: u32,
    pub next_object_id: u32,
}

/// Decode exactly one 12-byte HEDR. Invalid floating-point versions are refused.
pub fn decode_hedr(bytes: &[u8]) -> io::Result<HedrFields> {
    let data: [u8; 12] = bytes
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "HEDR must be 12 bytes"))?;
    let version = f32::from_le_bytes(data[0..4].try_into().expect("fixed slice"));
    if !version.is_finite() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "HEDR version is not finite",
        ));
    }
    Ok(HedrFields {
        version,
        declared_records_and_groups: u32::from_le_bytes(
            data[4..8].try_into().expect("fixed slice"),
        ),
        next_object_id: u32::from_le_bytes(data[8..12].try_into().expect("fixed slice")),
    })
}

/// Value and weight stored in a Skyrim ARMO DATA subrecord.
#[derive(Debug, PartialEq)]
pub struct ArmorData {
    pub value: i32,
    pub weight: f32,
}

/// Decode the fixed-size ARMO DATA fields without changing the source bytes.
pub fn decode_armor_data(bytes: &[u8]) -> io::Result<ArmorData> {
    let data: [u8; 8] = bytes
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "ARMO DATA must be 8 bytes"))?;
    let weight = f32::from_le_bytes(data[4..8].try_into().expect("fixed slice"));
    if !weight.is_finite() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "armor weight is not finite",
        ));
    }
    Ok(ArmorData {
        value: i32::from_le_bytes(data[0..4].try_into().expect("fixed slice")),
        weight,
    })
}

/// Decode ARMO DNAM's signed hundredths of an armor-rating point.
pub fn decode_armor_rating(bytes: &[u8]) -> io::Result<i32> {
    let data: [u8; 4] = bytes
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "ARMO DNAM must be 4 bytes"))?;
    Ok(i32::from_le_bytes(data))
}

/// The fixed Skyrim WEAP DATA fields.
#[derive(Debug, PartialEq)]
pub struct WeaponData {
    pub value: u32,
    pub weight: f32,
    pub damage: u16,
}

/// Decode a WEAP DATA subrecord, leaving source bytes unchanged.
pub fn decode_weapon_data(bytes: &[u8]) -> io::Result<WeaponData> {
    let data: [u8; 10] = bytes
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "WEAP DATA must be 10 bytes"))?;
    let weight = f32::from_le_bytes(data[4..8].try_into().expect("fixed slice"));
    if !weight.is_finite() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "weapon weight is not finite",
        ));
    }
    Ok(WeaponData {
        value: u32::from_le_bytes(data[..4].try_into().expect("fixed slice")),
        weight,
        damage: u16::from_le_bytes(data[8..10].try_into().expect("fixed slice")),
    })
}

/// Selected fields from the beginning of a Skyrim WEAP DNAM subrecord.
#[derive(Debug, PartialEq)]
pub struct WeaponHandling {
    pub speed: f32,
    pub reach: f32,
}

/// Decode the first 12 bytes only; remaining DNAM fields are not validated.
pub fn decode_weapon_handling(bytes: &[u8]) -> io::Result<WeaponHandling> {
    let prefix = bytes.get(..12).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "WEAP DNAM needs at least 12 bytes",
        )
    })?;
    let speed = f32::from_le_bytes(prefix[4..8].try_into().expect("fixed slice"));
    let reach = f32::from_le_bytes(prefix[8..12].try_into().expect("fixed slice"));
    if !speed.is_finite() || !reach.is_finite() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "weapon speed or reach is not finite",
        ));
    }
    Ok(WeaponHandling { speed, reach })
}

/// A subrecord in decoded payload order. Extended-size markers are represented
/// by the size of the following subrecord, not as fields themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubrecordInfo {
    pub signature: [u8; 4],
    pub size: usize,
    /// Offset in the decoded record payload, not necessarily the file.
    pub payload_offset: usize,
}

/// Read-only record metadata; unknown subrecords are not interpreted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordDetails {
    pub editor_id: Option<Vec<u8>>,
    pub subrecords: Vec<SubrecordInfo>,
    payload: Vec<u8>,
}

impl RecordDetails {
    /// Returns the exact decoded subrecord bytes, without interpreting them.
    pub fn subrecord_bytes(&self, index: usize) -> Option<&[u8]> {
        let item = self.subrecords.get(index)?;
        self.payload
            .get(item.payload_offset..item.payload_offset.checked_add(item.size)?)
    }
}

/// Reads an individual record payload on demand. Both stored and decoded sizes
/// are bounded; compressed records must contain exactly one complete zlib stream.
pub fn record_editor_id(input: impl Read, header: &NodeHeader) -> io::Result<Option<Vec<u8>>> {
    Ok(read_record_details(input, header)?.editor_id)
}

/// Read a bounded record and enumerate its subrecords without interpreting unknown data.
pub fn read_record_details(mut input: impl Read, header: &NodeHeader) -> io::Result<RecordDetails> {
    use flate2::{Decompress, FlushDecompress, Status};
    const LIMIT: usize = 16 * 1024 * 1024;
    let NodeHeader::Record {
        payload_size,
        flags,
        ..
    } = header
    else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected record",
        ));
    };
    let size = *payload_size as usize;
    if size > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "record exceeds size limit",
        ));
    }
    let mut stored = vec![0; size];
    input.read_exact(&mut stored)?;
    let payload = if flags & 0x0004_0000 != 0 {
        if size < 4 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "truncated compressed record",
            ));
        }
        let expected = u32::from_le_bytes(stored[..4].try_into().expect("fixed slice")) as usize;
        if expected > LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "decoded record exceeds size limit",
            ));
        }
        let mut output = vec![0; expected.saturating_add(1)];
        let mut decoder = Decompress::new(true);
        let status = decoder
            .decompress(&stored[4..], &mut output, FlushDecompress::Finish)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid zlib stream"))?;
        if status != Status::StreamEnd
            || decoder.total_in() != (size - 4) as u64
            || decoder.total_out() != expected as u64
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "compressed record size or stream mismatch",
            ));
        }
        output.truncate(expected);
        output
    } else {
        stored
    };
    let mut cursor = 0usize;
    let mut extended = None;
    let mut editor_id = None;
    let mut subrecords = Vec::new();
    while cursor < payload.len() {
        let header = payload.get(cursor..cursor + 6).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "truncated subrecord header")
        })?;
        let short_size = u16::from_le_bytes([header[4], header[5]]) as usize;
        cursor += 6;
        if &header[..4] == b"XXXX" {
            if extended.is_some() || short_size != 4 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid extended size marker",
                ));
            }
            let value = payload.get(cursor..cursor + 4).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "truncated extended size")
            })?;
            extended = Some(u32::from_le_bytes(value.try_into().expect("fixed slice")) as usize);
            cursor += 4;
            continue;
        }
        let size = extended.take().unwrap_or(short_size);
        let end = cursor
            .checked_add(size)
            .filter(|end| *end <= payload.len())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "truncated subrecord"))?;
        if subrecords.len() >= 100_000 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "subrecord limit exceeded",
            ));
        }
        subrecords.push(SubrecordInfo {
            signature: header[..4].try_into().expect("fixed slice"),
            size,
            payload_offset: cursor,
        });
        if &header[..4] == b"EDID" {
            let value = &payload[cursor..end];
            if editor_id.is_some()
                || value.last() != Some(&0)
                || value[..value.len().saturating_sub(1)].contains(&0)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid or duplicate EditorID",
                ));
            }
            editor_id = Some(value[..value.len() - 1].to_vec());
        }
        cursor = end;
    }
    if extended.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "orphaned extended size",
        ));
    }
    Ok(RecordDetails {
        editor_id,
        subrecords,
        payload,
    })
}

/// Basic information from a plugin's initial TES4 record.
#[derive(Debug, PartialEq, Eq)]
pub struct PluginHeader {
    /// Size of the TES4 record's payload, excluding the record header.
    pub payload_size: u32,
    /// Raw record flags; their interpretation depends on the game profile.
    pub flags: u32,
}

/// Reads the first record header. This does not validate the payload or the rest
/// of the plugin, so success must not be interpreted as full file validation.
pub fn read_plugin_header(mut input: impl Read) -> io::Result<PluginHeader> {
    let mut bytes = [0; RECORD_HEADER_SIZE];
    input.read_exact(&mut bytes)?;
    if &bytes[..4] != b"TES4" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected TES4 record",
        ));
    }
    Ok(PluginHeader {
        payload_size: u32::from_le_bytes(bytes[4..8].try_into().expect("fixed slice")),
        flags: u32::from_le_bytes(bytes[8..12].try_into().expect("fixed slice")),
    })
}

/// Extracts raw, NUL-terminated master names from a complete TES4 payload.
/// Unknown subrecords are skipped. Malformed extended-size subrecords fail.
/// Name bytes are returned without the terminator and are not decoded.
pub fn master_names(payload: &[u8]) -> io::Result<Vec<Vec<u8>>> {
    let mut cursor = 0;
    let mut masters = Vec::new();
    let mut extended = None;
    while cursor < payload.len() {
        let header = payload.get(cursor..cursor + 6).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "truncated subrecord header")
        })?;
        let short_size = usize::from(u16::from_le_bytes([header[4], header[5]]));
        cursor += 6;
        if &header[..4] == b"XXXX" {
            if extended.is_some() || short_size != 4 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid extended size marker",
                ));
            }
            let bytes = payload.get(cursor..cursor + 4).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "truncated extended size")
            })?;
            extended = Some(u32::from_le_bytes(bytes.try_into().expect("fixed slice")) as usize);
            cursor += 4;
            continue;
        }
        let size = extended.take().unwrap_or(short_size);
        if size > payload.len() - cursor {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "truncated subrecord payload",
            ));
        }
        let end = cursor + size;
        let value = &payload[cursor..end];
        if &header[..4] == b"MAST" {
            if value.len() < 2 || value.last() != Some(&0) || value[..value.len() - 1].contains(&0)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid master name",
                ));
            }
            masters.push(value[..value.len() - 1].to_vec());
        }
        cursor = end;
    }
    if extended.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "extended size without subrecord",
        ));
    }
    Ok(masters)
}

/// Reads a plugin's TES4 header and master names with a fixed allocation limit.
/// It does not validate the remaining records in the file.
pub fn read_plugin_masters(mut input: impl Read) -> io::Result<(PluginHeader, Vec<Vec<u8>>)> {
    let header = read_plugin_header(&mut input)?;
    if header.payload_size > MAX_HEADER_PAYLOAD as u32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "TES4 payload exceeds limit",
        ));
    }
    let size = header.payload_size as usize;
    let mut payload = vec![0; size];
    input.read_exact(&mut payload)?;
    let masters = master_names(&payload)?;
    Ok((header, masters))
}

/// Length and CRC-32 of everything left in a reader.
pub fn crc32(
    mut reader: impl Read,
    mut is_cancelled: impl FnMut() -> bool,
) -> io::Result<(u64, u32)> {
    let mut crc = flate2::Crc::new();
    let mut buffer = vec![0; 1 << 20];
    let mut length = 0;
    loop {
        if is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        match reader.read(&mut buffer) {
            Ok(0) => return Ok((length, crc.sum())),
            Ok(count) => {
                crc.update(&buffer[..count]);
                length += count as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod crc_tests {
    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(
            super::crc32(&b"123456789"[..], || false).unwrap(),
            (9, 0xCBF4_3926)
        );
        assert_eq!(super::crc32(&b""[..], || false).unwrap(), (0, 0));
        let error = super::crc32(&b"1"[..], || true).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn arbitrary_payloads_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
            let _ = master_names(&bytes);
        }

        #[test]
        fn master_names_round_trip(name in proptest::collection::vec(1u8..=255, 1..200)) {
            let mut payload = b"MAST".to_vec();
            payload.extend_from_slice(&((name.len() + 1) as u16).to_le_bytes());
            payload.extend_from_slice(&name);
            payload.push(0);
            prop_assert_eq!(master_names(&payload).unwrap(), vec![name]);
        }

        #[test]
        fn arbitrary_node_headers_never_panic(bytes in proptest::array::uniform24(any::<u8>())) {
            let _ = read_node_header(&bytes[..]);
        }

        #[test]
        fn arbitrary_file_bytes_do_not_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
            let _ = index_plugin(&mut std::io::Cursor::new(bytes), 100);
        }
    }

    #[test]
    fn reads_tes4_header_fields() {
        let mut bytes = [0; RECORD_HEADER_SIZE];
        bytes[..4].copy_from_slice(b"TES4");
        bytes[4..8].copy_from_slice(&123_u32.to_le_bytes());
        bytes[8..12].copy_from_slice(&0x201_u32.to_le_bytes());
        assert_eq!(
            read_plugin_header(&bytes[..]).unwrap(),
            PluginHeader {
                payload_size: 123,
                flags: 0x201
            }
        );
    }

    #[test]
    fn reads_record_and_group_headers_without_decoding_their_payloads() {
        let mut bytes = [0; RECORD_HEADER_SIZE];
        bytes[..4].copy_from_slice(b"ARMO");
        bytes[4..8].copy_from_slice(&42_u32.to_le_bytes());
        bytes[8..12].copy_from_slice(&0x40000_u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&0x1234_u32.to_le_bytes());
        assert_eq!(
            read_node_header(&bytes[..]).unwrap(),
            NodeHeader::Record {
                signature: *b"ARMO",
                payload_size: 42,
                flags: 0x40000,
                form_id: 0x1234
            }
        );
        bytes[..4].copy_from_slice(b"GRUP");
        bytes[4..8].copy_from_slice(&24_u32.to_le_bytes());
        bytes[8..12].copy_from_slice(b"ARMO");
        bytes[12..16].copy_from_slice(&(-1_i32).to_le_bytes());
        assert_eq!(
            read_node_header(&bytes[..]).unwrap(),
            NodeHeader::Group {
                total_size: 24,
                label: *b"ARMO",
                group_type: -1
            }
        );
        bytes[4..8].copy_from_slice(&23_u32.to_le_bytes());
        assert_eq!(
            read_node_header(&bytes[..]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        for length in 0..RECORD_HEADER_SIZE {
            assert_eq!(
                read_node_header(&bytes[..length]).unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
        }
    }

    #[test]
    fn indexes_nested_groups_and_skips_record_payloads() {
        let mut file = vec![0; 24];
        file[..4].copy_from_slice(b"TES4");
        let mut group = [0; 24];
        group[..4].copy_from_slice(b"GRUP");
        group[4..8].copy_from_slice(&76_u32.to_le_bytes());
        group[8..12].copy_from_slice(b"ARMO");
        file.extend_from_slice(&group);
        let mut nested = group;
        nested[4..8].copy_from_slice(&52_u32.to_le_bytes());
        file.extend_from_slice(&nested);
        let mut record = [0; 24];
        record[..4].copy_from_slice(b"ARMO");
        record[4..8].copy_from_slice(&4_u32.to_le_bytes());
        file.extend_from_slice(&record);
        file.extend_from_slice(b"data");
        let index = index_plugin(&mut std::io::Cursor::new(&file), 4).unwrap();
        assert_eq!(
            index
                .iter()
                .map(|entry| (entry.offset, entry.depth))
                .collect::<Vec<_>>(),
            [(0, 0), (24, 0), (48, 1), (72, 2)]
        );
        assert_eq!(
            index_plugin(&mut std::io::Cursor::new(&file), 3)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        file.pop();
        assert_eq!(
            index_plugin(&mut std::io::Cursor::new(&file), 10)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn rejects_bad_file_structure_and_accepts_empty_group() {
        assert_eq!(
            index_plugin(&mut std::io::Cursor::new([]), 5)
                .unwrap_err()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(
            index_plugin(&mut std::io::Cursor::new([0; 24]), 5)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        let mut file = [0; 48];
        file[..4].copy_from_slice(b"TES4");
        file[24..28].copy_from_slice(b"GRUP");
        file[28..32].copy_from_slice(&24_u32.to_le_bytes());
        assert_eq!(
            index_plugin(&mut std::io::Cursor::new(file), 2)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            index_plugin(&mut std::io::Cursor::new(&file[..47]), 2)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        file[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            index_plugin(&mut std::io::Cursor::new(file), 2)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn rejects_a_child_group_that_escapes_its_parent_even_if_file_is_long_enough() {
        let mut file = vec![0; 96];
        file[..4].copy_from_slice(b"TES4");
        file[24..28].copy_from_slice(b"GRUP");
        file[28..32].copy_from_slice(&48_u32.to_le_bytes());
        file[48..52].copy_from_slice(b"GRUP");
        file[52..56].copy_from_slice(&48_u32.to_le_bytes());
        assert_eq!(
            index_plugin(&mut std::io::Cursor::new(file), 10)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn indexing_cancellation_returns_no_partial_index() {
        let mut file = [0; 48];
        file[..4].copy_from_slice(b"TES4");
        file[24..28].copy_from_slice(b"ARMO");
        let mut calls = 0;
        let error = index_plugin_cancellable(std::io::Cursor::new(file), 5, || {
            calls += 1;
            calls >= 3
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert_eq!(
            index_plugin_cancellable(std::io::Cursor::new(file), 5, || true)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        let mut calls = 0;
        assert_eq!(
            index_plugin_cancellable(std::io::Cursor::new(&file[..24]), 5, || {
                calls += 1;
                calls >= 3
            })
            .unwrap_err()
            .kind(),
            io::ErrorKind::Interrupted
        );
    }

    #[test]
    fn resumes_at_parent_level_after_a_group_ends() {
        let mut file = vec![0; 96];
        file[..4].copy_from_slice(b"TES4");
        file[24..28].copy_from_slice(b"GRUP");
        file[28..32].copy_from_slice(&48_u32.to_le_bytes());
        file[48..52].copy_from_slice(b"ARMO");
        file[72..76].copy_from_slice(b"WEAP");
        let entries = index_plugin(std::io::Cursor::new(file), 4).unwrap();
        assert_eq!(
            entries.iter().map(|item| item.depth).collect::<Vec<_>>(),
            [0, 0, 1, 0]
        );
    }

    #[test]
    fn avoids_unnecessary_seeks_for_empty_records() {
        struct CountingSource {
            inner: std::io::Cursor<Vec<u8>>,
            seeks: usize,
        }
        impl Read for CountingSource {
            fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
                self.inner.read(bytes)
            }
        }
        impl Seek for CountingSource {
            fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
                self.seeks += 1;
                self.inner.seek(position)
            }
        }
        let mut file = vec![0; 72];
        file[..4].copy_from_slice(b"TES4");
        file[24..28].copy_from_slice(b"ARMO");
        file[48..52].copy_from_slice(b"WEAP");
        let mut source = CountingSource {
            inner: std::io::Cursor::new(file),
            seeks: 0,
        };
        assert_eq!(index_plugin(&mut source, 3).unwrap().len(), 3);
        assert_eq!(source.seeks, 2); // Determine file end, then rewind.
    }

    #[test]
    fn indexes_real_disposable_files_and_rejects_malformed_files() {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        let mut bytes = vec![0; 48];
        bytes[..4].copy_from_slice(b"TES4");
        bytes[24..28].copy_from_slice(b"GRUP");
        bytes[28..32].copy_from_slice(&24_u32.to_le_bytes());
        file.write_all(&bytes).unwrap();
        assert_eq!(index_plugin(&mut file, 2).unwrap().len(), 2);
        assert_eq!(
            index_plugin(&mut file, 1).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        file.set_len(47).unwrap();
        assert_eq!(
            index_plugin(&mut file, 2).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn rejects_every_truncated_header() {
        let bytes = [0; RECORD_HEADER_SIZE];
        for length in 0..RECORD_HEADER_SIZE {
            assert_eq!(
                read_plugin_header(&bytes[..length]).unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
        }
    }

    #[test]
    fn rejects_other_record_signatures() {
        let bytes = [0; RECORD_HEADER_SIZE];
        assert_eq!(
            read_plugin_header(&bytes[..]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn extracts_raw_master_names_and_skips_unknown_subrecords() {
        let payload = b"HEDR\x02\x00abMAST\x06\x00A.esm\0DATA\x00\x00MAST\x03\x00\xffx\0";
        assert_eq!(
            master_names(payload).unwrap(),
            vec![b"A.esm".to_vec(), vec![0xff, b'x']]
        );
        assert!(master_names(&[]).unwrap().is_empty());
    }

    #[test]
    fn refuses_incomplete_subrecords_and_bad_master_names() {
        for payload in [
            &b"MAST\x03"[..],
            &b"MAST\x03\x00ab"[..],
            &b"MAST\x00\x00"[..],
            &b"MAST\x02\x00ab"[..],
            &b"MAST\x03\x00a\0\0"[..],
        ] {
            assert_eq!(
                master_names(payload).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
        for payload in [
            &b"XXXX\x04\x00\0\0\0\0"[..],
            &b"XXXX\x03\x00abc"[..],
            &b"XXXX\x04\x00\0"[..],
            &b"XXXX\x04\x00\x01\0\0\0XXXX\x04\0\0\0\0\0"[..],
        ] {
            assert_eq!(
                master_names(payload).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn reads_extended_subrecord_lengths_and_rejects_truncation() {
        let mut payload = b"XXXX\x04\0\x06\0\0\0MAST\0\0A.esm\0".to_vec();
        assert_eq!(master_names(&payload).unwrap(), [b"A.esm".to_vec()]);
        payload.pop();
        assert_eq!(
            master_names(&payload).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn reads_bounded_master_payload_and_rejects_truncation() {
        let payload = b"MAST\x06\x00A.esm\0";
        let mut file = [0; RECORD_HEADER_SIZE].to_vec();
        file[..4].copy_from_slice(b"TES4");
        file[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        file.extend_from_slice(payload);
        assert_eq!(
            read_plugin_masters(&file[..]).unwrap().1,
            vec![b"A.esm".to_vec()]
        );
        file.pop();
        assert_eq!(
            read_plugin_masters(&file[..]).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        file[4..8].copy_from_slice(&((MAX_HEADER_PAYLOAD as u32) + 1).to_le_bytes());
        assert_eq!(
            read_plugin_masters(&file[..]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}

#[cfg(test)]
mod record_detail_tests {
    use super::*;
    use std::io::Write;
    fn header(size: usize, flags: u32) -> NodeHeader {
        NodeHeader::Record {
            signature: *b"WEAP",
            payload_size: size as u32,
            flags,
            form_id: 1,
        }
    }
    fn sub(sig: &[u8; 4], value: &[u8]) -> Vec<u8> {
        let mut v = sig.to_vec();
        v.extend_from_slice(&(value.len() as u16).to_le_bytes());
        v.extend_from_slice(value);
        v
    }
    fn compressed(payload: &[u8]) -> Vec<u8> {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(payload).unwrap();
        let mut result = (payload.len() as u32).to_le_bytes().to_vec();
        result.extend(encoder.finish().unwrap());
        result
    }
    #[test]
    fn weapon_handling_decodes_only_prefix_and_rejects_bad_input() {
        let mut bytes = [0xff; 24];
        bytes[4..8].copy_from_slice(&1.25f32.to_le_bytes());
        bytes[8..12].copy_from_slice(&0.75f32.to_le_bytes());
        assert_eq!(
            decode_weapon_handling(&bytes).unwrap(),
            WeaponHandling {
                speed: 1.25,
                reach: 0.75
            }
        );
        for len in 0..12 {
            assert!(decode_weapon_handling(&bytes[..len]).is_err());
        }
        for offset in [4, 8] {
            let original = bytes;
            for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
                assert!(decode_weapon_handling(&bytes).is_err());
            }
            bytes = original;
        }
        assert!(decode_weapon_handling(&bytes[..12]).is_ok());
    }
    #[test]
    fn weapon_data_decodes_unsigned_values_and_rejects_invalid_input() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&12.5f32.to_le_bytes());
        bytes.extend_from_slice(&u16::MAX.to_le_bytes());
        assert_eq!(
            decode_weapon_data(&bytes).unwrap(),
            WeaponData {
                value: u32::MAX,
                weight: 12.5,
                damage: u16::MAX
            }
        );
        for len in 0..10 {
            assert!(decode_weapon_data(&bytes[..len]).is_err());
        }
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(decode_weapon_data(&extra).is_err());
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            bytes[4..8].copy_from_slice(&value.to_le_bytes());
            assert!(decode_weapon_data(&bytes).is_err());
        }
    }
    #[test]
    fn armor_data_and_rating_enforce_layout_and_finite_weight() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(-25i32).to_le_bytes());
        bytes.extend_from_slice(&1.5f32.to_le_bytes());
        assert_eq!(
            decode_armor_data(&bytes).unwrap(),
            ArmorData {
                value: -25,
                weight: 1.5
            }
        );
        for size in 0..8 {
            assert!(decode_armor_data(&bytes[..size]).is_err());
        }
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(decode_armor_data(&extra).is_err());
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            bytes[4..].copy_from_slice(&value.to_le_bytes());
            assert!(decode_armor_data(&bytes).is_err());
        }
        assert_eq!(decode_armor_rating(&(-125i32).to_le_bytes()).unwrap(), -125);
        for size in [0, 1, 2, 3, 5] {
            assert!(decode_armor_rating(&vec![0; size]).is_err());
        }
    }
    #[test]
    fn hedr_requires_twelve_bytes_and_finite_version() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1.7f32.to_le_bytes());
        bytes.extend_from_slice(&123u32.to_le_bytes());
        bytes.extend_from_slice(&0x800u32.to_le_bytes());
        let fields = decode_hedr(&bytes).unwrap();
        assert_eq!(
            fields,
            HedrFields {
                version: 1.7,
                declared_records_and_groups: 123,
                next_object_id: 0x800
            }
        );
        for len in 0..12 {
            assert!(decode_hedr(&bytes[..len]).is_err());
        }
        bytes.push(0);
        assert!(decode_hedr(&bytes).is_err());
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            bytes.truncate(12);
            bytes[..4].copy_from_slice(&value.to_le_bytes());
            assert!(decode_hedr(&bytes).is_err());
        }
    }
    #[test]
    fn reads_plain_compressed_extended_and_missing() {
        let mut payload = sub(b"UNKN", &[1, 2, 3]);
        payload.extend(sub(b"EDID", b"Example\0"));
        assert_eq!(
            record_editor_id(&payload[..], &header(payload.len(), 0)).unwrap(),
            Some(b"Example".to_vec())
        );
        let packed = compressed(&payload);
        assert_eq!(
            record_editor_id(&packed[..], &header(packed.len(), 0x40000)).unwrap(),
            Some(b"Example".to_vec())
        );
        let mut extended = sub(b"XXXX", &8u32.to_le_bytes());
        extended.extend_from_slice(b"EDID\0\0Example\0");
        assert_eq!(
            record_editor_id(&extended[..], &header(extended.len(), 0)).unwrap(),
            Some(b"Example".to_vec())
        );
        assert_eq!(record_editor_id(&[][..], &header(0, 0)).unwrap(), None);
    }
    #[test]
    fn lists_unknown_repeated_and_extended_subrecords_in_order() {
        let mut payload = sub(b"UNKN", &[1, 2, 3]);
        payload.extend(sub(b"UNKN", &[]));
        payload.extend(sub(b"XXXX", &8u32.to_le_bytes()));
        payload.extend_from_slice(b"EDID\0\0Example\0");
        for (bytes, flags) in [(payload.clone(), 0), (compressed(&payload), 0x40000)] {
            let result = read_record_details(&bytes[..], &header(bytes.len(), flags)).unwrap();
            assert_eq!(result.editor_id, Some(b"Example".to_vec()));
            assert_eq!(result.subrecord_bytes(0), Some(&[1, 2, 3][..]));
            assert_eq!(result.subrecord_bytes(1), Some(&[][..]));
            assert_eq!(result.subrecord_bytes(2), Some(&b"Example\0"[..]));
            assert_eq!(result.subrecord_bytes(3), None);
            assert_eq!(
                result.subrecords,
                vec![
                    SubrecordInfo {
                        signature: *b"UNKN",
                        payload_offset: 6,
                        size: 3
                    },
                    SubrecordInfo {
                        signature: *b"UNKN",
                        payload_offset: 15,
                        size: 0
                    },
                    SubrecordInfo {
                        signature: *b"EDID",
                        payload_offset: 31,
                        size: 8
                    },
                ]
            );
        }
    }
    #[test]
    fn caps_subrecord_count() {
        let payload = sub(b"UNKN", &[]).repeat(100_001);
        assert!(read_record_details(&payload[..], &header(payload.len(), 0)).is_err());
    }
    proptest::proptest! {
        #[test]
        fn arbitrary_detail_payload_never_panics(bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512)) {
            let _ = read_record_details(&bytes[..], &header(bytes.len(), 0));
        }
    }
    #[test]
    fn rejects_bad_records_and_compressed_streams() {
        let group = NodeHeader::Group {
            total_size: 24,
            label: [0; 4],
            group_type: 0,
        };
        assert!(record_editor_id(&[][..], &group).is_err());
        assert!(record_editor_id(&[][..], &header(16 * 1024 * 1024 + 1, 0)).is_err());
        assert!(record_editor_id(&[][..], &header(1, 0)).is_err());
        for payload in [
            vec![1],
            sub(b"EDID", b"bad"),
            sub(b"EDID", b"a\0b\0"),
            sub(b"XXXX", &[1]),
            sub(b"XXXX", &3u32.to_le_bytes()),
        ] {
            assert!(record_editor_id(&payload[..], &header(payload.len(), 0)).is_err());
        }
        let mut duplicate = sub(b"EDID", b"a\0");
        duplicate.extend(sub(b"EDID", b"b\0"));
        assert!(record_editor_id(&duplicate[..], &header(duplicate.len(), 0)).is_err());
        let mut packed = compressed(b"hello");
        packed.push(0);
        assert!(record_editor_id(&packed[..], &header(packed.len(), 0x40000)).is_err());
        packed.pop();
        packed.pop();
        assert!(record_editor_id(&packed[..], &header(packed.len(), 0x40000)).is_err());
        let huge = (16u32 * 1024 * 1024 + 1).to_le_bytes();
        assert!(record_editor_id(&huge[..], &header(4, 0x40000)).is_err());
        assert!(record_editor_id(&[0, 1][..], &header(2, 0x40000)).is_err());
        assert!(record_editor_id(&[0, 0, 0, 0, 1, 2, 3][..], &header(7, 0x40000)).is_err());
    }
}
