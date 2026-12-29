use sesp_service::{
    Plugin, RecordLocation,
    draft::{DraftSource, DraftWorkspace, read_editor_id},
    inspect_record,
};
use std::{fs, hint::black_box, sync::atomic::AtomicBool, time::Instant};
fn main() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = vec![0; 24];
    bytes[..4].copy_from_slice(b"TES4");
    let mut record = [0; 24];
    record[..4].copy_from_slice(b"ARMO");
    record[4..8].copy_from_slice(&13u32.to_le_bytes());
    record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
    bytes.extend_from_slice(&record);
    bytes.extend_from_slice(b"EDID\x07\x00Before\x00");
    fs::write(dir.path().join("fixture.esp"), bytes).unwrap();
    let source = DraftSource {
        plugin: Plugin {
            localized: false,
            name: "fixture.esp".into(),
            masters: vec![],
        },
        signature: *b"ARMO",
        location: RecordLocation {
            raw_form_id: 0x800,
            offset: 24,
            flags: 0,
        },
    };
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let mut snapshot = read_editor_id(dir.path(), &source, &cancel).unwrap();
    for _ in 0..1000 {
        snapshot = read_editor_id(dir.path(), &source, &cancel).unwrap();
    }
    println!(
        "Read 1,000 synthetic EditorID source snapshots: {:?}",
        start.elapsed()
    );
    let mut workspace = DraftWorkspace::default();
    let start = Instant::now();
    for index in 0..10000 {
        let proposal = workspace
            .propose(snapshot.clone(), format!("Armor{index}"))
            .unwrap();
        workspace.apply(&proposal, &snapshot).unwrap();
    }
    println!(
        "Prepared and applied {} in-memory synthetic drafts: {:?}",
        black_box(10000),
        start.elapsed()
    );
    let details = inspect_record(dir.path(), "fixture.esp", *b"ARMO", &source.location).unwrap();
    let start = Instant::now();
    for _ in 0..10_000 {
        black_box(workspace.view_subrecord(&source, 0, &details).unwrap());
    }
    println!(
        "Viewed 10,000 synthetic drafted subrecords: {:?}",
        start.elapsed()
    );
    let mut alternate = 20u32.to_le_bytes().to_vec();
    for _ in 0..20 {
        alternate.extend_from_slice(&0u32.to_le_bytes());
        alternate.extend_from_slice(&0x800u32.to_le_bytes());
        alternate.extend_from_slice(&0i32.to_le_bytes());
    }
    let snapshot = sesp_service::draft::NumericSnapshot {
        source: DraftSource {
            signature: *b"ARMA",
            ..source
        },
        subrecord_index: 0,
        subrecord: *b"MO3S",
        bytes: alternate,
    };
    let mut workspace = DraftWorkspace::default();
    let start = Instant::now();
    for index in 1..=10_000 {
        let proposal = workspace
            .propose_alternate(
                snapshot.clone(),
                19,
                sesp_service::AlternateField::Index,
                &index.to_string(),
            )
            .unwrap();
        workspace.apply_alternate(&proposal, &snapshot).unwrap();
    }
    println!(
        "Prepared and applied 10,000 bounded alternate-texture drafts: {:?}",
        start.elapsed()
    );
    let mut workspace = DraftWorkspace::default();
    let start = Instant::now();
    for _ in 0..10_000 {
        let add = workspace
            .propose_alternate(
                snapshot.clone(),
                20,
                sesp_service::AlternateField::Add,
                "00000800",
            )
            .unwrap();
        workspace.apply_alternate(&add, &snapshot).unwrap();
        let remove = workspace
            .propose_alternate(
                snapshot.clone(),
                20,
                sesp_service::AlternateField::Remove,
                "",
            )
            .unwrap();
        workspace.apply_alternate(&remove, &snapshot).unwrap();
    }
    println!(
        "Prepared and applied 10,000 add/remove pairs: {:?}",
        start.elapsed()
    );
    let model = dir.path().join("model.esp");
    let mut bytes = vec![0; 24];
    bytes[..4].copy_from_slice(b"TES4");
    let mut record = [0; 24];
    record[..4].copy_from_slice(b"ARMA");
    record[4..8].copy_from_slice(&16u32.to_le_bytes());
    record[12..16].copy_from_slice(&0x800u32.to_le_bytes());
    bytes.extend_from_slice(&record);
    bytes.extend_from_slice(b"MOD2\x0a\x00model.nif\x00");
    fs::write(model, bytes).unwrap();
    let source = DraftSource {
        plugin: Plugin {
            localized: false,
            name: "model.esp".into(),
            masters: vec![],
        },
        signature: *b"ARMA",
        location: RecordLocation {
            raw_form_id: 0x800,
            offset: 24,
            flags: 0,
        },
    };
    let start = Instant::now();
    let mut snapshot =
        sesp_service::draft::read_alternate_insertion(dir.path(), &source, 0, &cancel).unwrap();
    for _ in 0..1000 {
        snapshot =
            sesp_service::draft::read_alternate_insertion(dir.path(), &source, 0, &cancel).unwrap();
    }
    println!(
        "Read 1,000 synthetic missing-texture-list snapshots: {:?}",
        start.elapsed()
    );
    let mut workspace = DraftWorkspace::default();
    let start = Instant::now();
    for _ in 0..10_000 {
        for (field, value) in [
            (sesp_service::AlternateField::Add, "00000800"),
            (sesp_service::AlternateField::Remove, ""),
        ] {
            let proposal = workspace
                .propose_creation(snapshot.clone(), 0, field, value)
                .unwrap();
            workspace.apply_creation(&proposal, &snapshot).unwrap();
        }
    }
    println!(
        "Created and removed 10,000 new alternate-texture lists: {:?}",
        start.elapsed()
    );
}
