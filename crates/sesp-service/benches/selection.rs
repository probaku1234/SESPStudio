use sesp_service::{Plugin, required_by, selection_states};
use std::{hint::black_box, time::Instant};

fn main() {
    let plugins: Vec<_> = (0..2_000)
        .map(|index| Plugin {
            localized: false,
            name: format!("plugin{index}.esp"),
            masters: if index == 0 {
                vec![]
            } else {
                vec!["plugin0.esp".into()]
            },
        })
        .collect();
    let targets: Vec<_> = (0..1_000)
        .map(|index| format!("plugin{index}.esp"))
        .collect();
    let runs = 100;
    let start = Instant::now();
    for _ in 0..runs {
        black_box(selection_states(black_box(&plugins), black_box(&targets)).unwrap());
    }
    println!(
        "{runs} selections of 1,000 targets across 2,000 synthetic plugins: {:?}",
        start.elapsed()
    );
    let start = Instant::now();
    for _ in 0..runs {
        black_box(required_by(black_box(&plugins), black_box(&targets)).unwrap());
    }
    println!(
        "{runs} dependency explanations for the same synthetic workspace: {:?}",
        start.elapsed()
    );
}
