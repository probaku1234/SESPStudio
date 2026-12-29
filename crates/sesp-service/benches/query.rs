//! Searching and reading a large synthetic plugin as an AI app does.
use sesp_service::query::{Reader, RecordQuery, View};
use std::{fs, sync::atomic::AtomicBool, time::Instant};

fn record(signature: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = signature.to_vec();
    out.extend((payload.len() as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(id.to_le_bytes());
    out.extend([0; 8]);
    out.extend(payload);
    out
}

fn main() {
    const NAMED: u32 = 150_000;
    const PLACED: u32 = 700_000;
    let mut bytes = record(b"TES4", 0, &[]);
    for (signature, first, count) in [(b"ARMO", 0x800, NAMED), (b"REFR", 0x100_000, PLACED)] {
        let mut body = Vec::new();
        for id in 0..count {
            let mut payload = Vec::new();
            if signature == b"ARMO" {
                let name = format!("Armor{id}\0");
                payload.extend(b"EDID");
                payload.extend((name.len() as u16).to_le_bytes());
                payload.extend(name.as_bytes());
            }
            payload.extend(b"ZZZZ\x64\x00");
            payload.extend([0; 100]);
            body.extend(record(signature, first + id, &payload));
        }
        bytes.extend(b"GRUP");
        bytes.extend((body.len() as u32 + 24).to_le_bytes());
        bytes.extend(signature);
        bytes.extend([0; 12]);
        bytes.extend(body);
    }
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("big.esm"), &bytes).unwrap();
    let view = View {
        root: dir.path().to_owned(),
        plugins: vec!["big.esm".into()],
        ..View::default()
    };
    let (reader, go) = (Reader::default(), AtomicBool::new(false));
    let query = RecordQuery {
        text: "armor14999".into(),
        limit: 50,
        ..RecordQuery::default()
    };
    println!("{} MB, {} records", bytes.len() >> 20, NAMED + PLACED);
    for turn in ["First", "Next"] {
        let start = Instant::now();
        let found = reader.search(&view, &query, &go).unwrap();
        println!(
            "{turn} search, {} matches: {:?}",
            found.total,
            start.elapsed()
        );
    }
    let start = Instant::now();
    reader.read_record(&view, "big.esm", "900", &go).unwrap();
    println!("One record: {:?}", start.elapsed());
}
