use sesp_service::{
    Plugin, RecordLocation,
    draft::{DraftSource, DraftWorkspace, read_editor_id, read_numeric, read_text},
    draft_export::{prepare_export, write_copy},
};
use std::{fs, hint::black_box, sync::atomic::AtomicBool, time::Instant};
fn main() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Data");
    let output = dir.path().join("Output");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&output).unwrap();
    let mut bytes = vec![0; 24];
    bytes[..4].copy_from_slice(b"TES4");
    let mut first = [0; 24];
    first[..4].copy_from_slice(b"ARMO");
    first[4..8].copy_from_slice(&27u32.to_le_bytes());
    first[12..16].copy_from_slice(&0x800u32.to_le_bytes());
    bytes.extend_from_slice(&first);
    bytes.extend_from_slice(b"EDID\x07\x00Before\x00");
    bytes.extend_from_slice(b"DATA\x08\x00");
    bytes.extend_from_slice(&10i32.to_le_bytes());
    bytes.extend_from_slice(&1.5f32.to_le_bytes());
    let mut blank = [0; 24];
    blank[..4].copy_from_slice(b"MISC");
    for _ in 0..100_000 {
        bytes.extend_from_slice(&blank);
    }
    let texture_offset = bytes.len() as u64;
    let mut texture = [0; 24];
    texture[..4].copy_from_slice(b"TXST");
    texture[4..8].copy_from_slice(&14u32.to_le_bytes());
    texture[12..16].copy_from_slice(&0x801u32.to_le_bytes());
    bytes.extend_from_slice(&texture);
    bytes.extend_from_slice(b"TX00\x08\x00old.dds\x00");
    fs::write(root.join("fixture.esp"), &bytes).unwrap();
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
    let mut workspace = DraftWorkspace::default();
    let snapshot = read_editor_id(&root, &source, &cancel).unwrap();
    let proposal = workspace
        .propose(snapshot.clone(), "NewEditorId".into())
        .unwrap();
    workspace.apply(&proposal, &snapshot).unwrap();
    let numeric = read_numeric(&root, &source, 1, &cancel).unwrap();
    let proposal = workspace
        .propose_numeric(numeric.clone(), "Weight", "2.75")
        .unwrap();
    workspace.apply_numeric(&proposal, &numeric).unwrap();
    let text_source = DraftSource {
        plugin: source.plugin.clone(),
        signature: *b"TXST",
        location: RecordLocation {
            raw_form_id: 0x801,
            offset: texture_offset,
            flags: 0,
        },
    };
    let text = read_text(&root, &text_source, 0, &cancel).unwrap();
    let proposal = workspace
        .propose_text(text.clone(), "textures\\longer.dds")
        .unwrap();
    workspace.apply_text(&proposal, &text).unwrap();
    let request = workspace.export_request("fixture.esp").unwrap();
    let start = Instant::now();
    let plan = prepare_export(&root, &request, &cancel).unwrap();
    let preparation = start.elapsed();
    let start = Instant::now();
    write_copy(
        &root,
        &plan,
        workspace.revision(),
        &output.join("fixture.esp"),
        &cancel,
    )
    .unwrap();
    println!(
        "Prepared {}-byte synthetic plugin (100,003 records) in {:?}; verified and published new copy in {:?}",
        black_box(plan.output_size()),
        preparation,
        start.elapsed()
    );
}
