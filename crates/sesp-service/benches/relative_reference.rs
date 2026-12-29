use sesp_service::{Plugin, resolve_relative_reference};
use std::{hint::black_box, time::Instant};
fn main() {
    let plugin = Plugin {
        localized: false,
        name: "fixture.esp".into(),
        masters: (0..40).map(|i| format!("master{i}.esm")).collect(),
    };
    let now = Instant::now();
    for _ in 0..100_000 {
        black_box(resolve_relative_reference(
            black_box(&plugin),
            black_box(0x1f001234),
        ));
    }
    println!(
        "100,000 synthetic file-relative reference mappings (40 masters): {:?}",
        now.elapsed()
    );
}
