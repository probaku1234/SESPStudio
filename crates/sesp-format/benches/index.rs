use sesp_format::index_plugin;
use std::{hint::black_box, io::Cursor, time::Instant};

fn main() {
    let mut file = Vec::with_capacity(24 * 100_001);
    let mut header = [0; 24];
    header[..4].copy_from_slice(b"TES4");
    file.extend_from_slice(&header);
    header[..4].copy_from_slice(b"ARMO");
    for _ in 0..100_000 {
        file.extend_from_slice(&header);
    }
    let start = Instant::now();
    let index = index_plugin(&mut Cursor::new(black_box(&file)), 100_001).unwrap();
    println!(
        "Indexed {} synthetic record headers: {:?}",
        black_box(index.len()),
        start.elapsed()
    );
}
