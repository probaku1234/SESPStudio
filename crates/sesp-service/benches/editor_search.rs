use sesp_service::{
    Plugin,
    draft::{DraftSource, DraftWorkspace, read_editor_id},
    inspect_plugin, search_editor_ids, search_plugin_editor_ids,
    search_plugin_editor_ids_with_drafts, search_selected_editor_ids,
    search_selected_editor_ids_page,
};
use std::{fs, hint::black_box, sync::atomic::AtomicBool, time::Instant};
fn main() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = vec![0; 24];
    file[..4].copy_from_slice(b"TES4");
    let mut record = [0; 24];
    record[..4].copy_from_slice(b"ARMO");
    record[4..8].copy_from_slice(&14u32.to_le_bytes());
    for _ in 0..20_000 {
        file.extend_from_slice(&record);
        file.extend_from_slice(b"EDID\x08\x00Example\x00");
    }
    fs::write(dir.path().join("fixture.esp"), &file).unwrap();
    fs::write(dir.path().join("second.esp"), &file).unwrap();
    let cancel = AtomicBool::new(false);
    let index = inspect_plugin(dir.path(), "fixture.esp", &cancel).unwrap();
    let kind = index
        .types
        .iter()
        .find(|k| k.signature == *b"ARMO")
        .unwrap();
    let start = Instant::now();
    let result = search_editor_ids(
        dir.path(),
        "fixture.esp",
        *b"ARMO",
        &kind.records,
        "nomatch",
        &cancel,
    )
    .unwrap();
    println!(
        "Searched {} synthetic uncompressed EditorIDs: {:?}",
        black_box(result.scanned),
        start.elapsed()
    );
    let start = Instant::now();
    let result = search_editor_ids(
        dir.path(),
        "fixture.esp",
        *b"ARMO",
        &kind.records,
        "Example",
        &cancel,
    )
    .unwrap();
    println!(
        "Searched {} synthetic records and captured {} bounded previews: {:?}",
        result.scanned,
        black_box(result.matches.len()),
        start.elapsed()
    );
    let start = Instant::now();
    let result =
        search_plugin_editor_ids(dir.path(), "fixture.esp", &index, "nomatch", &cancel).unwrap();
    println!(
        "Searched {} synthetic records across plugin types: {:?}",
        black_box(result.scanned),
        start.elapsed()
    );
    let start = Instant::now();
    let result = search_selected_editor_ids(
        dir.path(),
        &["fixture.esp".into(), "second.esp".into()],
        "nomatch",
        &cancel,
    )
    .unwrap();
    println!(
        "Indexed and searched {} records in {} synthetic plugins: {:?}",
        black_box(result.records_scanned),
        result.plugins_searched,
        start.elapsed()
    );
    let names = ["fixture.esp".to_string()];
    let start = Instant::now();
    let first = search_selected_editor_ids(dir.path(), &names, "Example", &cancel).unwrap();
    let second =
        search_selected_editor_ids_page(dir.path(), &names, "Example", &cancel, first.next)
            .unwrap();
    println!(
        "Indexed and searched two pages with {} matching records: {:?}",
        black_box(first.matches.len() + second.matches.len()),
        start.elapsed()
    );
    let mut workspace = DraftWorkspace::default();
    for (i, location) in kind.records.iter().take(128).enumerate() {
        let source = DraftSource {
            plugin: Plugin {
                localized: false,
                name: "fixture.esp".into(),
                masters: vec![],
            },
            signature: *b"ARMO",
            location: location.clone(),
        };
        let snapshot = read_editor_id(dir.path(), &source, &cancel).unwrap();
        let proposal = workspace
            .propose(snapshot.clone(), format!("Changed{i}"))
            .unwrap();
        workspace.apply(&proposal, &snapshot).unwrap();
    }
    let drafts = workspace.editor_drafts_snapshot();
    let start = Instant::now();
    let found = search_plugin_editor_ids_with_drafts(
        dir.path(),
        "fixture.esp",
        &index,
        "Changed",
        &cancel,
        &drafts,
    )
    .unwrap();
    println!(
        "Validated 128 drafts and searched {} synthetic records, finding {} drafts: {:?}",
        found.scanned,
        black_box(found.matches.len()),
        start.elapsed()
    );
}
