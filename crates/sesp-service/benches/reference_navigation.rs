use sesp_service::{
    ReferenceRequest,
    draft::{DraftSource, validate_reference_target},
    follow_reference, inspect_plugin, inspect_record_with_context,
    reference_search::{load_reference_targets, search_reference_suggestions},
};
use std::{fs, hint::black_box, sync::atomic::AtomicBool, time::Instant};
fn record(sig: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
    let mut h = vec![0; 24];
    h[..4].copy_from_slice(sig);
    h[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    h[12..16].copy_from_slice(&id.to_le_bytes());
    h.extend_from_slice(payload);
    h
}
fn sub(sig: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = sig.to_vec();
    v.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    v.extend_from_slice(payload);
    v
}
fn main() {
    let dir = tempfile::tempdir().unwrap();
    let mut target = record(b"TES4", 0, &[]);
    target.extend(record(b"ARMO", 0x800, &sub(b"EDID", b"BenchmarkTarget\0")));
    for id in 0x1000..0x1000 + 10_000 {
        target.extend(record(b"ARMO", id, &[]));
    }
    let mut source = record(b"TES4", 0, &sub(b"MAST", b"target.esm\0"));
    source.extend(record(
        b"COBJ",
        0x01000800,
        &sub(b"CNAM", &0x800u32.to_le_bytes()),
    ));
    fs::write(dir.path().join("source.esp"), source).unwrap();
    fs::write(dir.path().join("target.esm"), target).unwrap();
    let cancel = AtomicBool::new(false);
    let index = inspect_plugin(dir.path(), "source.esp", &cancel).unwrap();
    let kind = index
        .types
        .iter()
        .find(|k| k.signature == *b"COBJ")
        .unwrap();
    let (_, context) =
        inspect_record_with_context(dir.path(), "source.esp", *b"COBJ", &kind.records[0]).unwrap();
    let request = ReferenceRequest {
        source: context,
        source_signature: *b"COBJ",
        source_location: kind.records[0].clone(),
        subrecord_index: 0,
        subrecord_signature: *b"CNAM",
        raw: 0x800,
        allowed_plugins: vec!["source.esp".into(), "target.esm".into()],
    };
    let start = Instant::now();
    for _ in 0..10 {
        black_box(follow_reference(dir.path(), &request, &cancel).unwrap());
    }
    println!(
        "10 reference navigations indexing 10,002 synthetic records: {:?}",
        start.elapsed()
    );
    let draft_source = DraftSource {
        plugin: request.source.clone(),
        signature: *b"ARMO",
        location: request.source_location.clone(),
    };
    let start = Instant::now();
    for _ in 0..10 {
        validate_reference_target(dir.path(), &draft_source, *b"TNAM", 0x800, &cancel).unwrap();
    }
    println!(
        "10 proposed reference checks indexing 10,002 synthetic records: {:?}",
        start.elapsed()
    );
    let start = Instant::now();
    for _ in 0..10 {
        black_box(
            search_reference_suggestions(
                dir.path(),
                &draft_source,
                *b"TNAM",
                "BenchmarkTarget",
                &cancel,
            )
            .unwrap(),
        );
    }
    println!(
        "10 target searches across 10,002 synthetic records: {:?}",
        start.elapsed()
    );
    large_master(&cancel);
}

fn group(label: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut out = b"GRUP".to_vec();
    out.extend_from_slice(&(content.len() as u32 + 24).to_le_bytes());
    out.extend_from_slice(label);
    out.extend_from_slice(&[0; 12]);
    out.extend_from_slice(content);
    out
}

/// Picking an armor addon while typing, with a master of about 230 MB.
fn large_master(cancel: &AtomicBool) {
    let dir = tempfile::tempdir().unwrap();
    let mut other = Vec::new();
    for id in 0..900_000 {
        other.extend(record(b"REFR", 0x10_0000 + id, &[0; 230]));
    }
    let mut addons = Vec::new();
    for id in 0..3_000 {
        let mut body = sub(b"EDID", format!("SyntheticAddon{id:04}\0").as_bytes());
        body.extend(sub(b"DNAM", &[0; 200]));
        addons.extend(record(b"ARMA", 0x1000 + id, &body));
    }
    let mut master = record(b"TES4", 0, &[]);
    master.extend(group(b"CELL", &other));
    master.extend(group(b"ARMA", &addons));
    fs::write(dir.path().join("large.esm"), master).unwrap();
    let plugin = record(b"TES4", 0, &sub(b"MAST", b"large.esm\0"));
    fs::write(dir.path().join("own.esp"), plugin).unwrap();
    let source = DraftSource {
        plugin: sesp_service::Plugin {
            name: "own.esp".into(),
            masters: vec!["large.esm".into()],
            localized: false,
        },
        signature: *b"ARMO",
        location: sesp_service::RecordLocation {
            raw_form_id: 0x0100_0800,
            offset: 0,
            flags: 0,
        },
    };
    let start = Instant::now();
    let targets = load_reference_targets(dir.path(), &source, *b"MODL", cancel).unwrap();
    println!(
        "Read 3,000 targets behind 900,000 other records: {:?}",
        start.elapsed()
    );
    let start = Instant::now();
    for _ in 0..100 {
        black_box(targets.find("addon12"));
    }
    println!("100 searches of those targets: {:?}", start.elapsed());
    let start = Instant::now();
    validate_reference_target(dir.path(), &source, *b"MODL", 0x1000, cancel).unwrap();
    println!("Full check of one picked target: {:?}", start.elapsed());
}
