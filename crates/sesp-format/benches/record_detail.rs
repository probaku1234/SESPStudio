use sesp_format::{NodeHeader, record_editor_id};
use std::time::Instant;
fn main() {
    let payload = b"EDID\x08\x00Example\x00";
    let header = NodeHeader::Record {
        signature: *b"WEAP",
        payload_size: payload.len() as u32,
        flags: 0,
        form_id: 1,
    };
    let start = Instant::now();
    for _ in 0..100_000 {
        std::hint::black_box(record_editor_id(&payload[..], &header).unwrap());
    }
    println!(
        "100,000 synthetic uncompressed EditorID reads: {:?}",
        start.elapsed()
    );
}
