use sesp_service::settings::{load_data_directory, save_data_directory};
use std::{hint::black_box, time::Instant};

fn main() {
    let base = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    save_data_directory(base.path(), data.path()).unwrap();
    let start = Instant::now();
    for _ in 0..1_000 {
        black_box(load_data_directory(base.path()).unwrap());
    }
    println!("1,000 warm settings reads: {:?}", start.elapsed());
}
