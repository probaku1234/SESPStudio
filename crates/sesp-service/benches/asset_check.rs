use sesp_service::assets::{AssetKind, check_loose_asset, suggest_loose_assets};
use std::{fs, hint::black_box, time::Instant};
fn main() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("meshes").join("armor").join("fixture")).unwrap();
    fs::write(
        dir.path()
            .join("meshes")
            .join("armor")
            .join("fixture")
            .join("body.nif"),
        b"fixture",
    )
    .unwrap();
    let start = Instant::now();
    for _ in 0..1000 {
        black_box(
            check_loose_asset(dir.path(), AssetKind::Model, "armor/fixture/body.nif").unwrap(),
        );
    }
    println!(
        "Checked 1,000 synthetic loose asset paths in {:?}",
        start.elapsed()
    );
    for index in 0..500 {
        fs::write(
            dir.path()
                .join("meshes")
                .join("armor")
                .join("fixture")
                .join(format!("part{index:03}.nif")),
            b"fixture",
        )
        .unwrap();
    }
    let start = Instant::now();
    for _ in 0..25 {
        black_box(
            suggest_loose_assets(dir.path(), AssetKind::Model, "armor/fixture/part").unwrap(),
        );
    }
    println!(
        "Searched a synthetic 501-file directory 25 times in {:?}",
        start.elapsed()
    );
}
