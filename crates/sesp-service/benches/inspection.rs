use sesp_service::{inspect_plugin, search_plugin_form_id};
use std::{fs, hint::black_box, sync::atomic::AtomicBool, time::Instant};

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = Vec::with_capacity(24 * 100_001);
    let mut header = [0; 24];
    header[..4].copy_from_slice(b"TES4");
    file.extend_from_slice(&header);
    header[..4].copy_from_slice(b"ARMO");
    for _ in 0..100_000 {
        file.extend_from_slice(&header);
    }
    fs::write(dir.path().join("fixture.esp"), file).unwrap();
    let now = Instant::now();
    let summary = inspect_plugin(dir.path(), "fixture.esp", &AtomicBool::new(false)).unwrap();
    println!(
        "Inspected and grouped {} synthetic records: {:?}",
        black_box(summary.records),
        now.elapsed()
    );
    let now = Instant::now();
    for _ in 0..100 {
        black_box(search_plugin_form_id(&summary, 0));
    }
    println!(
        "100 synthetic plugin-wide raw FormID lookups (10,000 match cap): {:?}",
        now.elapsed()
    );
}
