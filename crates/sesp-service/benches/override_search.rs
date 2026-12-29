use sesp_service::{
    OverrideRequest, Plugin, find_overrides, inspect_plugin, open_override_comparison,
};
use std::{fs, hint::black_box, sync::atomic::AtomicBool, time::Instant};
fn main() {
    let dir = tempfile::tempdir().unwrap();
    let mut master = vec![0; 24];
    master[..4].copy_from_slice(b"TES4");
    let mut record = [0; 24];
    record[..4].copy_from_slice(b"ARMO");
    record[4..8].copy_from_slice(&14u32.to_le_bytes());
    record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
    let mut data = b"DATA\x08\x00".to_vec();
    data.extend_from_slice(&10i32.to_le_bytes());
    data.extend_from_slice(&1.5f32.to_le_bytes());
    master.extend_from_slice(&record);
    master.extend_from_slice(&data);
    fs::write(dir.path().join("master.esm"), &master).unwrap();
    let mut payload = b"MAST".to_vec();
    payload.extend_from_slice(&11u16.to_le_bytes());
    payload.extend_from_slice(b"master.esm\0");
    let mut plugin = vec![0; 24];
    plugin[..4].copy_from_slice(b"TES4");
    plugin[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    plugin.extend_from_slice(&payload);
    plugin.extend_from_slice(&record);
    plugin.extend_from_slice(&data);
    let mut names = vec!["master.esm".to_string()];
    for i in 0..500 {
        let name = format!("mod{i:03}.esp");
        fs::write(dir.path().join(&name), &plugin).unwrap();
        names.push(name);
    }
    let cancel = AtomicBool::new(false);
    let index = inspect_plugin(dir.path(), "master.esm", &cancel).unwrap();
    let location = index
        .types
        .iter()
        .find(|kind| kind.signature == *b"ARMO")
        .unwrap()
        .records[0]
        .clone();
    let request = OverrideRequest {
        source: Plugin {
            localized: false,
            name: "master.esm".into(),
            masters: vec![],
        },
        signature: *b"ARMO",
        location,
        allowed_plugins: names,
    };
    let start = Instant::now();
    let found = find_overrides(dir.path(), &request, &cancel).unwrap();
    println!(
        "Indexed {} synthetic plugins and found {} matching records: {:?}",
        found.searched,
        black_box(found.matches.len()),
        start.elapsed()
    );
    let (target, comparison) =
        open_override_comparison(dir.path(), &request, &found.matches[1], &cancel).unwrap();
    let start = Instant::now();
    for _ in 0..10_000 {
        black_box(comparison.field_comparison(&target.details, 0).unwrap());
    }
    println!(
        "Decoded 10,000 synthetic compared subrecords: {:?}",
        start.elapsed()
    );
}
