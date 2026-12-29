use std::{hint::black_box, time::Instant};
fn main() {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&250i32.to_le_bytes());
    bytes[4..].copy_from_slice(&2.5f32.to_le_bytes());
    let started = Instant::now();
    for _ in 0..100_000 {
        black_box(sesp_schema::decode(*b"MISC", *b"DATA", black_box(&bytes)).unwrap());
    }
    println!(
        "100,000 synthetic MISC DATA schema decodes: {:?}",
        started.elapsed()
    );
    let text = b"textures\\armor\\example.dds\0";
    let started = Instant::now();
    for _ in 0..100_000 {
        black_box(sesp_schema::decode(*b"TXST", *b"TX00", black_box(text)).unwrap());
    }
    println!(
        "100,000 synthetic texture path schema decodes: {:?}",
        started.elapsed()
    );
    let started = Instant::now();
    for _ in 0..100_000 {
        black_box(sesp_schema::decode(*b"TXST", *b"DNAM", black_box(&[5, 0])).unwrap());
    }
    println!(
        "100,000 synthetic texture flag schema decodes: {:?}",
        started.elapsed()
    );
    let started = Instant::now();
    for _ in 0..100_000 {
        black_box(sesp_schema::decode(*b"COBJ", *b"CNTO", black_box(&[0; 8])).unwrap());
    }
    println!(
        "100,000 synthetic recipe ingredient schema decodes: {:?}",
        started.elapsed()
    );
    let started = Instant::now();
    for _ in 0..100_000 {
        black_box(sesp_schema::decode(*b"ARMA", *b"DNAM", black_box(&[0; 12])).unwrap());
    }
    println!(
        "100,000 synthetic armor addon schema decodes: {:?}",
        started.elapsed()
    );
}
