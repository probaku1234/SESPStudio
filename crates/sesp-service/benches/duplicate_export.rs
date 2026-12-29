use sesp_service::{
    Plugin, RecordLocation,
    draft::DraftSource,
    draft_export::{
        prepare_duplicate_export, prepare_existing_plugin_copy, prepare_new_plugin_copy,
    },
    inspect_record,
};
use std::{fs, hint::black_box, sync::atomic::AtomicBool, time::Instant};
fn main() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = vec![0; 24];
    bytes[..4].copy_from_slice(b"TES4");
    bytes[4..8].copy_from_slice(&18u32.to_le_bytes());
    bytes.extend_from_slice(b"HEDR\x0c\x00");
    bytes.extend_from_slice(&1.7f32.to_le_bytes());
    bytes.extend_from_slice(&20002u32.to_le_bytes());
    bytes.extend_from_slice(&0x5621u32.to_le_bytes());
    let mut group = vec![0; 24];
    group[..4].copy_from_slice(b"GRUP");
    group[8..12].copy_from_slice(b"ARMO");
    let offset = (bytes.len() + 24) as u64;
    let mut record = vec![0; 24];
    record[..4].copy_from_slice(b"ARMO");
    record[4..8].copy_from_slice(&36u32.to_le_bytes());
    record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
    record.extend_from_slice(b"EDID\x04\x00Old\x00");
    record.extend_from_slice(
        b"MO2S\x14\x00\x01\x00\x00\x00\x04\x00\x00\x00body\x01\x08\x00\x00\x00\x00\x00\x00",
    );
    group.extend_from_slice(&record);
    let mut blank = [0; 24];
    blank[..4].copy_from_slice(b"ARMO");
    for i in 1..=20000u32 {
        blank[12..16].copy_from_slice(&(0x800 + i).to_le_bytes());
        group.extend_from_slice(&blank);
    }
    let group_len = group.len() as u32;
    group[4..8].copy_from_slice(&group_len.to_le_bytes());
    bytes.extend_from_slice(&group);
    fs::write(dir.path().join("fixture.esp"), &bytes).unwrap();
    let source = DraftSource {
        plugin: Plugin {
            name: "fixture.esp".into(),
            masters: vec![],
            localized: false,
        },
        signature: *b"ARMO",
        location: RecordLocation {
            raw_form_id: 0x800,
            offset,
            flags: 0,
        },
    };
    let expected = inspect_record(dir.path(), "fixture.esp", *b"ARMO", &source.location).unwrap();
    let start = Instant::now();
    let (_, id) = prepare_duplicate_export(
        dir.path(),
        &source,
        &expected,
        "NewArmor",
        0,
        &AtomicBool::new(false),
    )
    .unwrap();
    println!(
        "Prepared duplicate {:#x} while checking 20,001 synthetic records in {:?}",
        black_box(id),
        start.elapsed()
    );
    let start = Instant::now();
    let (_, id, _) = prepare_new_plugin_copy(
        dir.path(),
        &source,
        &expected,
        ("NewArmor", "new.esp", true),
        0,
        &AtomicBool::new(false),
    )
    .unwrap();
    println!(
        "Prepared new plugin record {:#x} from 20,001 synthetic records in {:?}",
        black_box(id),
        start.elapsed()
    );
    let mut dest = bytes[..42].to_vec();
    dest.extend_from_slice(b"MAST\x0a\x00extra.esm\0DATA\x08\x00\0\0\0\0\0\0\0\0");
    dest.extend_from_slice(b"MAST\x0c\x00fixture.esp\0DATA\x08\x00\0\0\0\0\0\0\0\0");
    let header_size = (dest.len() - 24) as u32;
    dest[4..8].copy_from_slice(&header_size.to_le_bytes());
    let mut dest_group = group.clone();
    dest_group[36..40].copy_from_slice(&0x02000800u32.to_le_bytes());
    for i in 1..=20000u32 {
        let offset = 24 + record.len() + (i as usize - 1) * 24 + 12;
        dest_group[offset..offset + 4].copy_from_slice(&(0x02000800 + i).to_le_bytes());
    }
    dest.extend_from_slice(&dest_group);
    fs::write(dir.path().join("target.esp"), dest).unwrap();
    let start = Instant::now();
    let (_, id) = prepare_existing_plugin_copy(
        dir.path(),
        &source,
        &expected,
        "NewArmor",
        "target.esp",
        0,
        &AtomicBool::new(false),
    )
    .unwrap();
    println!(
        "Prepared cross-plugin record {:#x} from two 20,001-record synthetic plugins in {:?}",
        black_box(id),
        start.elapsed()
    );
    let mut independent = vec![0; 24];
    independent[..4].copy_from_slice(b"TES4");
    independent[4..8].copy_from_slice(&18u32.to_le_bytes());
    independent.extend_from_slice(b"HEDR\x0c\x00");
    independent.extend_from_slice(&1.7f32.to_le_bytes());
    independent.extend_from_slice(&5001u32.to_le_bytes());
    independent.extend_from_slice(&0x1b88u32.to_le_bytes());
    let mut group = vec![0; 24];
    group[..4].copy_from_slice(b"GRUP");
    group[8..12].copy_from_slice(b"ARMO");
    for i in 0..5000u32 {
        let mut payload = b"EDID\x05\x00Item\x00".to_vec();
        if i < 64 {
            payload.extend_from_slice(b"MODL\x04\x00\x00\x08\x00\x00");
        }
        let mut rec = vec![0; 24];
        rec[..4].copy_from_slice(b"ARMO");
        rec[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        rec[12..16].copy_from_slice(&(0x800 + i).to_le_bytes());
        rec.extend_from_slice(&payload);
        group.extend_from_slice(&rec);
    }
    let size = group.len() as u32;
    group[4..8].copy_from_slice(&size.to_le_bytes());
    independent.extend_from_slice(&group);
    fs::write(dir.path().join("independent.esp"), independent).unwrap();
    let start = Instant::now();
    let (_, id) = prepare_existing_plugin_copy(
        dir.path(),
        &source,
        &expected,
        "NewArmor",
        "independent.esp",
        0,
        &AtomicBool::new(false),
    )
    .unwrap();
    println!(
        "Prepared copy {:#x} with a new master, 5,000 destination records and 64 reference rewrites in {:?}",
        black_box(id),
        start.elapsed()
    );
}
