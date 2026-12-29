//! Renders every screen against synthetic fixtures. GPUI draws dirty test
//! windows, so a layout or styling panic fails these tests.
use crate::*;
use std::fs;

mod e2e;

fn blank(root: &Path) -> ProofOfConcept {
    ProofOfConcept {
        lines: vec![
            "Directory: test".into(),
            "Visible plugin files: 2".into(),
            "Filename order".into(),
            "source.esp: TES4 header, flags 0x200, 0 masters [marked active in plugins.txt]".into(),
            "broken.esp: bad header".into(),
        ],
        plugins: vec![sesp_service::Plugin {
            localized: false,
            name: "source.esp".into(),
            masters: vec![],
        }],
        targets: vec![],
        error: None,
        unavailable: 0,
        filter: ListFilter::All,
        query: String::new(),
        search: None,
        _search_subscription: None,
        record_query: String::new(),
        record_search: None,
        _record_search_subscription: None,
        editor_query: String::new(),
        editor_input: None,
        _editor_subscription: None,
        editor_results: None,
        plugin_editor_results: None,
        plugin_form_results: None,
        selection_editor_results: None,
        selection_next_cursor: None,
        selection_status: None,
        view: Default::default(),
        override_request: None,
        override_results: None,
        override_status: None,
        override_comparison: None,
        override_target: None,
        override_compare_hit: None,
        comparison_uses_drafts: true,
        selected_comparison_field: None,
        show_session_values: true,
        draft_workspace: sesp_service::draft::DraftWorkspace::default(),
        draft_input: None,
        _draft_subscription: None,
        draft_text: String::new(),
        draft_proposal: None,
        numeric_proposal: None,
        alternate_proposal: None,
        list_proposal: None,
        alternate_picker_entry: None,
        creation_proposal: None,
        text_draft_input: None,
        _text_draft_subscription: None,
        text_draft_value: String::new(),
        text_proposal: None,
        export_plan: None,
        export_destination: None,
        loading: false,
        saving: false,
        cancelled: Arc::new(AtomicBool::new(false)),
        candidate: None,
        data_root: Some(root.to_path_buf()),
        inspection: None,
        inspected: None,
        inspected_name: None,
        details: None,
        record_context: None,
        current_location: None,
        reference_history: None,
        selected_subrecord: None,
        byte_offset: 0,
        browser: BrowserView::Plugins,
    }
}

fn sub(signature: &[u8; 4], value: &[u8]) -> Vec<u8> {
    let mut out = signature.to_vec();
    out.extend_from_slice(&(value.len() as u16).to_le_bytes());
    out.extend_from_slice(value);
    out
}

fn record(signature: &[u8; 4], id: u32, data: &[u8]) -> Vec<u8> {
    let mut out = signature.to_vec();
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(data);
    out
}

/// What saving a plugin of the save window gave.
fn saved_row(
    view: &ProofOfConcept,
    at: usize,
) -> &Result<sesp_service::draft_export::SavedPlugin, String> {
    let dialog = view.view.save.as_ref().unwrap();
    dialog.rows[at].result.as_ref().unwrap()
}

fn step(
    view: &Entity<ProofOfConcept>,
    cx: &mut gpui::VisualTestContext,
    action: impl FnOnce(&mut ProofOfConcept, &mut Window, &mut Context<ProofOfConcept>),
) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            action(view, window, cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
}

#[gpui::test]
fn every_screen_renders_and_the_tree_drives_editing(cx: &mut gpui::TestAppContext) {
    use super::pending::PendingKind;
    use super::tree::TreeRow;
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut body = vec![];
    body.extend(sub(b"EDID", b"IronBody\0"));
    body.extend(sub(b"BOD2", &[4, 0, 0, 0, 0, 0, 0, 0]));
    body.extend(sub(b"FULL", b"Iron\0"));
    body.extend(sub(b"RNAM", &0x19u32.to_le_bytes()));
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"ARMO", 0x800, &body));
    bytes.extend(record(b"ARMA", 0x801, &sub(b"MOD2", b"model.nif\0")));
    bytes.extend(record(b"TXST", 0x802, &sub(b"EDID", b"Fabric\0")));
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();

    let (view, cx) = cx.add_window_view(|window, cx| blank(dir.path()).with_search(window, cx));
    cx.run_until_parked();
    step(&view, cx, |view, _, _| {
        assert!(view.tree_rows().is_empty());
        view.toggle("source.esp");
    });
    step(&view, cx, |view, _, cx| {
        view.inspect_named("source.esp".into(), cx)
    });

    let armor = view.read_with(cx, |view, _| {
        view.tree_rows()
            .into_iter()
            .find_map(|row| match row {
                TreeRow::Record(kind, 0) => Some(kind),
                _ => None,
            })
            .unwrap()
    });
    view.read_with(cx, |view, _| {
        assert_eq!(view.record_label(armor, 0).as_deref(), Some("IronBody"));
        assert_eq!(
            view.record_full_name(armor, 0),
            Some(("Iron".to_owned(), false))
        );
    });
    // The filter also matches in-game names.
    step(&view, cx, |view, _, _| view.view.filter = "iron".into());
    view.read_with(cx, |view, _| assert_eq!(view.tree_rows().len(), 3));
    step(&view, cx, |view, _, _| view.view.filter = "fabric".into());
    view.read_with(cx, |view, _| {
        let rows = view.tree_rows();
        assert_eq!(rows.len(), 3, "{rows:?}");
    });
    step(&view, cx, |view, _, _| view.view.filter = "00000800".into());
    view.read_with(cx, |view, _| assert_eq!(view.tree_rows().len(), 3));
    step(&view, cx, |view, _, _| view.view.filter.clear());

    step(&view, cx, |view, _, cx| view.inspect_record(armor, 0, cx));
    for row in 0..4 {
        step(&view, cx, |view, window, cx| {
            view.select_field(row, window, cx)
        });
    }
    step(&view, cx, |view, window, cx| {
        view.select_field(0, window, cx);
        view.view.raw_open = true;
    });
    view.read_with(cx, |view, _| {
        assert_eq!(view.draft_text, "IronBody");
        assert!(view.pending_change().is_none());
    });
    step(&view, cx, |view, window, cx| {
        view.select_field(2, window, cx)
    });
    view.read_with(cx, |view, _| assert_eq!(view.text_draft_value, "Iron"));
    // A drafted name replaces the file's name in the explorer.
    step(&view, cx, |view, _, cx| {
        view.text_draft_value = "Steel".into();
        view.prepare_text_draft(cx);
    });
    step(&view, cx, |view, _, cx| view.apply_text_draft(cx));
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.record_full_name(armor, 0),
            Some(("Steel".to_owned(), false))
        );
    });
    step(&view, cx, |view, _, _| {
        view.draft_workspace = Default::default();
    });

    step(&view, cx, |view, window, cx| {
        view.select_field(1, window, cx);
        view.preview_numeric_value("Body slots", "12".into(), window, cx);
    });
    view.read_with(cx, |view, _| {
        let (kind, text) = view.pending_change().expect("a preview");
        assert_eq!(kind, PendingKind::Numeric);
        assert!(text.starts_with("Proposed Body slots"), "{text}");
    });
    step(&view, cx, |view, _, _| view.reject_pending());
    view.read_with(cx, |view, _| {
        assert!(view.pending_change().is_none());
        assert!(view.draft_workspace.is_empty());
    });
    step(&view, cx, |view, window, cx| {
        view.preview_numeric_value("Body slots", "12".into(), window, cx);
    });
    step(&view, cx, |view, _, cx| view.apply_numeric_draft(cx));
    view.read_with(cx, |view, _| assert_eq!(view.draft_workspace.len(), 1));

    step(&view, cx, |view, _, _| view.browser = BrowserView::Drafts);
    step(&view, cx, |view, _, cx| {
        view.prepare_draft_export("source.esp".into(), cx)
    });
    step(&view, cx, |view, _, _| view.browser = BrowserView::Types);
    step(&view, cx, |view, _, cx| {
        view.find_record_overrides(armor, cx)
    });
    step(&view, cx, |view, _, _| {
        view.browser = BrowserView::Comparison
    });
    step(&view, cx, |view, _, _| {
        view.browser = BrowserView::SelectionResults
    });
    step(&view, cx, |view, _, _| {
        view.browser = BrowserView::Records(armor)
    });
    step(&view, cx, |view, _, _| view.browser = BrowserView::Plugins);
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);
}

#[gpui::test]
fn keywords_are_named_previewed_applied_and_listed(cx: &mut gpui::TestAppContext) {
    use super::pending::PendingKind;
    use sesp_service::draft::ListChange;
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut body = sub(b"EDID", b"IronBody\0");
    body.extend(sub(b"KSIZ", &1u32.to_le_bytes()));
    body.extend(sub(b"KWDA", &0x801u32.to_le_bytes()));
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"KYWD", 0x801, &sub(b"EDID", b"KwLight\0")));
    bytes.extend(record(b"KYWD", 0x802, &sub(b"EDID", b"KwBody\0")));
    bytes.extend(record(b"ARMO", 0x800, &body));
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();

    let (view, cx) = cx.add_window_view(|window, cx| blank(dir.path()).with_search(window, cx));
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    let armor = view.read_with(cx, |view, _| {
        let index = view.inspected.as_ref().unwrap();
        index
            .types
            .iter()
            .position(|kind| kind.signature == *b"ARMO")
            .unwrap()
    });
    step(&view, cx, |view, _, cx| view.inspect_record(armor, 0, cx));
    step(&view, cx, |view, window, cx| {
        view.select_field(2, window, cx)
    });
    view.read_with(cx, |view, _| {
        assert_eq!(view.linked_label(0x801), "KwLight")
    });

    step(&view, cx, |view, _, cx| {
        view.preview_list(ListChange::Add(0x802), cx)
    });
    view.read_with(cx, |view, _| {
        let (kind, text) = view.pending_change().expect("a preview");
        assert_eq!(kind, PendingKind::Keywords);
        assert!(text.contains("add KwBody"), "{text}");
    });
    step(&view, cx, |view, _, cx| view.apply_list_draft(cx));
    view.read_with(cx, |view, _| {
        assert_eq!(view.draft_workspace.len(), 1, "{:?}", view.inspection);
        assert!(view.pending_change().is_none());
    });
    // The changes list and reopening a keyword draft both render.
    step(&view, cx, |view, _, _| view.browser = BrowserView::Drafts);
    step(&view, cx, |view, _, cx| {
        let edit = view.draft_workspace.all_edits()[0].clone();
        view.open_draft(edit, cx);
    });
    view.read_with(cx, |view, _| assert_eq!(view.selected_subrecord, Some(2)));

    step(&view, cx, |view, _, cx| {
        view.preview_list(ListChange::Remove(0x802), cx)
    });
    step(&view, cx, |view, _, _| view.reject_pending());
    view.read_with(cx, |view, _| {
        assert!(view.pending_change().is_none());
        assert_eq!(view.draft_workspace.len(), 1);
    });
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);
}

#[gpui::test]
fn unused_masters_are_checked_previewed_and_written_as_a_copy(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut header = sub(b"HEDR", &[0; 12]);
    header.extend(sub(b"MAST", b"unused.esm\0"));
    header.extend(sub(b"DATA", &[0; 8]));
    let mut plugin = record(b"TES4", 0, &header);
    plugin.extend(b"GRUP");
    let body = record(b"ARMO", 0x0100_0800, &sub(b"EDID", b"IronBody\0"));
    plugin.extend((body.len() as u32 + 24).to_le_bytes());
    plugin.extend(b"ARMO");
    plugin.extend([0; 12]);
    plugin.extend(body);
    fs::write(dir.path().join("source.esp"), &plugin).unwrap();

    let (view, cx) = cx.add_window_view(|window, cx| blank(dir.path()).with_search(window, cx));
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    let open = |cx: &mut gpui::VisualTestContext| {
        step(&view, cx, |view, window, cx| {
            view.open_plugin_menu("source.esp".into(), Default::default(), window);
            assert!(view.view.plugin_menu.is_some());
            view.open_masters("source.esp".into(), window, cx);
            assert!(view.view.plugin_menu.is_none());
        });
    };
    // Escape closes the menu, and the window from the report.
    step(&view, cx, |view, window, _| {
        view.open_plugin_menu("source.esp".into(), Default::default(), window)
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |view, _| assert!(view.view.plugin_menu.is_none()));
    let shown = view.read_with(cx, |view, _| view.browser);
    open(cx);
    view.read_with(cx, |view, _| {
        // What was shown behind the window stays there.
        assert!(view.browser == shown);
        let report = view.view.masters.as_ref().unwrap().report.as_ref();
        assert_eq!(report.unwrap().removable(), ["unused.esm"]);
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |view, _| assert!(view.view.masters.is_none()));
    // A check that fails says why; closing during a check cancels it.
    step(&view, cx, |view, window, cx| {
        view.open_masters("missing.esp".into(), window, cx)
    });
    step(&view, cx, |view, window, cx| {
        let error = view.view.masters.as_ref().unwrap().error.clone();
        assert!(error.unwrap().contains("Cannot check masters"));
        view.close_masters(window);
        view.open_masters("source.esp".into(), window, cx);
        view.close_masters(window);
    });
    view.read_with(cx, |view, _| {
        assert!(view.view.masters.is_none() && !view.loading)
    });
    open(cx);
    step(&view, cx, |view, _, cx| view.prepare_master_cleanup(cx));
    view.read_with(cx, |view, _| {
        assert!(view.browser == shown, "{:?}", view.inspection);
        let plan = view.export_plan.as_ref().expect("a plan");
        assert_eq!(plan.removed_masters(), ["unused.esm"]);
    });
    let out = tempfile::tempdir().unwrap();
    let target = out.path().join("source.esp");
    let destination = target.clone();
    step(&view, cx, |view, _, cx| {
        view.export_destination = Some(destination);
        view.write_draft_export(cx);
    });
    assert!(fs::read(&target).unwrap().len() < plugin.len());
    step(&view, cx, |view, window, _| view.close_masters(window));
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), plugin);
}

#[gpui::test]
fn saving_over_the_original_needs_confirmation_and_clears_its_drafts(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut plugin = record(b"TES4", 0, &[]);
    plugin.extend(record(b"ARMO", 0x800, &sub(b"EDID", b"IronBody\0")));
    fs::write(dir.path().join("source.esp"), &plugin).unwrap();
    let base = tempfile::tempdir().unwrap();

    let (view, cx) = cx.add_window_view(|window, cx| blank(dir.path()).with_search(window, cx));
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    step(&view, cx, |view, _, cx| view.inspect_record(0, 0, cx));
    step(&view, cx, |view, _, cx| {
        view.draft_text = "IronBodyNew".into();
        view.prepare_draft(cx);
    });
    step(&view, cx, |view, _, cx| view.apply_draft(cx));
    let local = base.path().as_os_str().to_owned();
    // Nothing is saved before the window was opened, or with nothing ticked.
    let unasked = local.clone();
    step(&view, cx, |view, window, cx| {
        view.save_ticked(Some(unasked.clone()), window, cx);
        view.open_save(Some("source.esp"), false, window, cx);
        view.toggle_save(0);
        view.save_ticked(Some(unasked), window, cx);
        assert!(!view.loading);
        view.toggle_save(0);
    });
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), plugin);
    // A missing backup location refuses the save.
    step(&view, cx, |view, window, cx| {
        view.save_ticked(None, window, cx)
    });
    view.read_with(cx, |view, _| {
        let error = saved_row(view, 0).as_ref().unwrap_err();
        assert!(error.contains("no backup"), "{error}");
        assert_eq!(view.draft_workspace.len(), 1);
    });
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), plugin);
    step(&view, cx, |view, window, cx| {
        view.save_ticked(Some(local), window, cx)
    });
    view.read_with(cx, |view, _| {
        assert!(saved_row(view, 0).is_ok());
        assert!(view.draft_workspace.is_empty());
        assert!(!view.draft_workspace.can_undo());
        // The same record is open again, now read from the saved file.
        let details = view.details.as_ref().unwrap();
        assert_eq!(details.editor_id.as_deref(), Some(&b"IronBodyNew"[..]));
    });
    assert_ne!(fs::read(dir.path().join("source.esp")).unwrap(), plugin);
    let backups = base.path().join("SESPstudio").join("backups");
    let backup = fs::read_dir(backups).unwrap().next().unwrap().unwrap();
    assert_eq!(fs::read(backup.path()).unwrap(), plugin);
}

#[gpui::test]
fn double_click_opens_the_plugin_and_selected_filter_lists_what_loads(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("source.esp"), record(b"TES4", 0, &[])).unwrap();
    fs::write(dir.path().join("other.esp"), record(b"TES4", 0, &[])).unwrap();

    let (view, cx) = cx.add_window_view(|window, cx| blank(dir.path()).with_search(window, cx));
    // A double click with no earlier single click does nothing.
    step(&view, cx, |view, _, cx| {
        view.click_plugin("source.esp", 2, cx)
    });
    view.read_with(cx, |view, _| assert!(view.targets.is_empty()));

    step(&view, cx, |view, _, cx| {
        view.click_plugin("source.esp", 1, cx)
    });
    view.update(cx, |view, _| {
        view.filter = ListFilter::Selected;
        let shown: Vec<_> = view
            .visible_rows()
            .into_iter()
            .filter(|i| *i >= 3)
            .collect();
        assert_eq!(shown.len(), 1);
        assert!(view.lines[shown[0]].starts_with("source.esp: "));
        view.filter = ListFilter::All;
    });
    // Double clicking a ticked plugin unticks then reopens the same one,
    // even if another row has moved under the pointer.
    step(&view, cx, |view, _, cx| {
        view.click_plugin("source.esp", 1, cx)
    });
    step(&view, cx, |view, _, cx| {
        view.click_plugin("other.esp", 2, cx)
    });
    view.read_with(cx, |view, _| {
        assert_eq!(view.targets, ["source.esp"]);
        assert_eq!(view.inspected_name.as_deref(), Some("source.esp"));
    });
}

#[gpui::test]
fn the_field_tree_nests_names_and_folds(cx: &mut gpui::TestAppContext) {
    use super::tree::TreeRow;
    cx.update(gpui_component::init);
    let group = |label: &[u8; 4], content: Vec<u8>| {
        let mut out = b"GRUP".to_vec();
        out.extend((content.len() as u32 + 24).to_le_bytes());
        out.extend(label);
        out.extend([0; 12]);
        out.extend(content);
        out
    };
    let dir = tempfile::tempdir().unwrap();
    let mut alternate = 1u32.to_le_bytes().to_vec();
    alternate.extend(4u32.to_le_bytes());
    alternate.extend(b"Body");
    alternate.extend(0x802u32.to_le_bytes());
    alternate.extend(3i32.to_le_bytes());
    let mut body = sub(b"EDID", b"IronBody\0");
    body.extend(sub(b"OBND", &[1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0]));
    body.extend(sub(b"MOD2", b"iron.nif\0"));
    body.extend(sub(b"MO2T", &[0; 12]));
    body.extend(sub(b"MO2S", &alternate));
    body.extend(sub(b"BOD2", &[5, 0, 0, 0, 0, 0, 0, 0]));
    body.extend(sub(b"KSIZ", &2u32.to_le_bytes()));
    let mut keywords = 0x801u32.to_le_bytes().to_vec();
    keywords.extend(0x899u32.to_le_bytes());
    body.extend(sub(b"KWDA", &keywords));
    body.extend(sub(b"MODL", &0x803u32.to_le_bytes()));
    body.extend(sub(b"MODL", &0u32.to_le_bytes()));
    body.extend(sub(b"ZZZZ", &[1, 2]));
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(group(
        b"KYWD",
        record(b"KYWD", 0x801, &sub(b"EDID", b"KwLight\0")),
    ));
    let mut armor = record(b"ARMO", 0x800, &body);
    armor[20] = 44;
    bytes.extend(group(b"ARMO", armor));
    bytes.extend(group(
        b"TXST",
        record(b"TXST", 0x802, &sub(b"EDID", b"Fabric\0")),
    ));
    bytes.extend(group(
        b"ARMA",
        record(b"ARMA", 0x803, &sub(b"EDID", b"IronAA\0")),
    ));
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();

    let (view, cx) = cx.add_window_view(|window, cx| blank(dir.path()).with_search(window, cx));
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    let armor = view.read_with(cx, |view, _| {
        let index = view.inspected.as_ref().unwrap();
        index
            .types
            .iter()
            .position(|kind| kind.signature == *b"ARMO")
            .unwrap()
    });
    // Folding the plugin row hides its records; a filter still finds them.
    view.update(cx, |view, _| {
        assert!(view.tree_rows().len() > 1);
        view.view.folded_plugin = true;
        assert!(matches!(view.tree_rows().as_slice(), [TreeRow::Plugin(_)]));
        view.view.filter = "803".into();
        assert!(view.tree_rows().len() > 1);
        view.view.filter.clear();
    });
    step(&view, cx, |view, _, cx| view.inspect_record(armor, 0, cx));
    view.read_with(cx, |view, _| {
        let shown: Vec<_> = view
            .field_nodes(*b"ARMO")
            .iter()
            .map(|node| format!("{}{}={}", "-".repeat(node.depth), node.label, node.value))
            .collect();
        for wanted in [
            "Record header=",
            "-Form version=44",
            "-FormID=IronBody [ARMO:00000800]",
            "Object bounds=",
            "-Z2=6",
            "Male world model=",
            "-Model filename=iron.nif",
            "-Model information=12 bytes",
            "-Alternate textures=",
            "--Alternate texture=",
            "---3D name=Body",
            "---New texture=Fabric [TXST:00000802]",
            "---3D index=3",
            "-Body slots=30 - Head, 32 - Body",
            "--32 - Body=Set",
            "-Armor type=Light Armor",
            "-Keyword=KwLight [KYWD:00000801]",
            "-Keyword=[KYWD:00000899]",
            "Armature=",
            "-#1=IronAA [ARMA:00000803]",
            "-#2=None",
        ] {
            assert!(
                shown.iter().any(|row| row == wanted),
                "{wanted}: {shown:#?}"
            );
        }
        let addons = shown.iter().filter(|row| row.starts_with("Armature"));
        assert_eq!(addons.count(), 1, "{shown:#?}");
        // Fields the record lacks and can be given come after all of its own.
        let own = shown.iter().position(|row| row.starts_with("ZZZZ=Unknown"));
        let after = &shown[own.unwrap() + 1..];
        assert!(after.iter().all(|row| row.ends_with("=None")), "{after:?}");
        let keys: HashSet<_> = view
            .field_nodes(*b"ARMO")
            .into_iter()
            .map(|node| node.key)
            .collect();
        assert_eq!(keys.len(), shown.len(), "keys must be unique");
    });
    // A list entry opens its own target.
    step(&view, cx, |view, _, cx| {
        view.selected_subrecord = Some(4);
        view.follow_listed_reference(armor, Some(0x802), cx);
    });
    view.read_with(cx, |view, _| {
        let details = view.details.as_ref().unwrap();
        assert_eq!(details.editor_id.as_deref(), Some(b"Fabric".as_slice()));
    });
}

#[gpui::test]
fn apply_drafts_in_one_step_and_reset_restores_the_file_value(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut body = vec![];
    body.extend(sub(b"EDID", b"Fabric\0"));
    body.extend(sub(b"OBND", &[0; 12]));
    body.extend(sub(b"TX00", b"a\\old.dds\0"));
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"TXST", 0x802, &body));
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    fs::create_dir_all(dir.path().join("textures/a")).unwrap();
    fs::write(dir.path().join("textures/a/old.dds"), b"fixture").unwrap();

    let (view, cx) = cx.add_window_view(|window, cx| blank(dir.path()).with_search(window, cx));
    cx.run_until_parked();
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    let textures = view.read_with(cx, |view, _| {
        view.inspected
            .as_ref()
            .unwrap()
            .types
            .iter()
            .position(|kind| kind.signature == *b"TXST")
            .unwrap()
    });
    step(&view, cx, |view, _, cx| {
        view.inspect_record(textures, 0, cx)
    });
    step(&view, cx, |view, window, cx| {
        view.select_field(2, window, cx)
    });
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.asset_note().unwrap(),
            ("✓ Found in Data".into(), false)
        );
    });

    // Typing is checked without pressing anything.
    let type_text = |value: &'static str, cx: &mut gpui::VisualTestContext| {
        step(&view, cx, move |view, window, cx| {
            view.set_text_value(value.into(), window, cx)
        });
    };
    type_text("a\\old.ddsx", cx);
    step(&view, cx, |view, _, cx| view.submit_text(cx));
    view.read_with(cx, |view, _| {
        assert!(view.draft_workspace.is_empty());
        assert!(view.view.edit_error.is_some());
    });
    type_text("a\\new.dds", cx);
    view.read_with(cx, |view, _| assert!(view.asset_note().unwrap().1));
    step(&view, cx, |view, _, cx| view.submit_text(cx));
    view.read_with(cx, |view, _| {
        assert_eq!(view.draft_workspace.len(), 1, "{:?}", view.inspection);
        assert!(view.pending_change().is_none());
        assert!(view.view.edit_error.is_none());
        let changed: Vec<_> = view
            .field_nodes(*b"TXST")
            .into_iter()
            .filter(|node| node.changed)
            .map(|node| node.label)
            .collect();
        assert_eq!(changed, ["Textures", "Diffuse"]);
        assert!(view.changed_records().len() == 1);
    });

    // Undo puts the file's value back into the box.
    step(&view, cx, |view, _, _| {
        assert!(view.draft_workspace.undo().unwrap());
    });
    view.read_with(cx, |view, _| {
        assert_eq!(view.text_draft_value, "a\\old.dds");
    });

    // A value that cannot be applied says why and drafts nothing.
    type_text("é.dds", cx);
    step(&view, cx, |view, _, cx| view.submit_text(cx));
    view.read_with(cx, |view, _| {
        assert!(view.draft_workspace.is_empty());
        assert!(view.view.edit_error.is_some());
    });

    // Number boxes apply one field each, and Reset discards the draft.
    step(&view, cx, |view, window, cx| {
        view.select_field(1, window, cx)
    });
    step(&view, cx, |view, window, cx| {
        let input = view.view.value_inputs[2].clone();
        input.update(cx, |input, cx| input.set_value("7", window, cx));
        view.submit_box(2, cx);
    });
    view.read_with(cx, |view, cx| {
        assert_eq!(view.draft_workspace.len(), 1, "{:?}", view.view.edit_error);
        assert_eq!(view.view.value_inputs[2].read(cx).value(), "7");
        assert!(view.field_draft().is_some());
    });
    step(&view, cx, |view, window, cx| view.reset_field(window, cx));
    view.read_with(cx, |view, cx| {
        assert!(view.draft_workspace.is_empty());
        assert_eq!(view.view.value_inputs[2].read(cx).value(), "0");
    });
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);

    // The tabs show the same session, and a history step returns to it.
    step(&view, cx, |view, window, cx| {
        view.select_field(1, window, cx)
    });
    for value in ["5", "6"] {
        step(&view, cx, move |view, window, cx| {
            view.view.value_inputs[0].update(cx, |input, cx| input.set_value(value, window, cx));
            view.submit_box(0, cx);
        });
    }
    let record_view = view.read_with(cx, |view, _| view.browser);
    step(&view, cx, |view, _, cx| {
        view.open_tab(BrowserView::Drafts, cx)
    });
    view.read_with(cx, |view, _| {
        assert!(view.browser == BrowserView::Drafts);
        assert_eq!(view.draft_workspace.len(), 1);
    });
    step(&view, cx, |view, _, cx| {
        view.open_tab(BrowserView::History, cx)
    });
    step(&view, cx, |view, _, cx| view.go_to_step(0, cx));
    view.read_with(cx, |view, _| {
        assert!(view.browser == BrowserView::History);
        assert!(view.draft_workspace.is_empty());
        assert!(!view.draft_workspace.history().is_empty());
    });
    step(&view, cx, |view, _, cx| {
        view.open_tab(BrowserView::Types, cx)
    });
    view.read_with(cx, |view, _| assert!(view.browser == record_view));

    // Referenced by searches when opened; nothing here uses the texture set.
    step(&view, cx, |view, _, cx| {
        view.open_tab(BrowserView::Referrers, cx)
    });
    view.read_with(cx, |view, _| {
        let (_, _, found) = view.view.referrers.as_ref().unwrap();
        assert!(found.matches.is_empty(), "{found:?}");
        assert!(view.browser == BrowserView::Referrers);
    });
}

#[gpui::test]
fn values_and_paths_are_typed_in_their_row(cx: &mut gpui::TestAppContext) {
    use super::row_edit::RowTarget;
    use sesp_service::assets::AssetKind;
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut body = vec![];
    body.extend(sub(b"EDID", b"Fabric\0"));
    body.extend(sub(b"OBND", &[0; 12]));
    body.extend(sub(b"TX00", b"a\\old.dds\0"));
    body.extend(sub(b"TX01", b"a\\gone.dds\0"));
    body.extend(sub(b"DNAM", &[0; 2]));
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"TXST", 0x802, &body));
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    fs::create_dir_all(dir.path().join("textures/a/new")).unwrap();
    for name in ["a/old.dds", "a/notes.txt", "a/new/one.dds", "a/new/two.dds"] {
        fs::write(dir.path().join("textures").join(name), b"fixture").unwrap();
    }

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_component::Root::new(
            cx.new(|cx| blank(dir.path()).with_search(window, cx)),
            window,
            cx,
        )
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    let kind = view.read_with(cx, |view, _| {
        let types = &view.inspected.as_ref().unwrap().types;
        types
            .iter()
            .position(|kind| kind.signature == *b"TXST")
            .unwrap()
    });
    step(&view, cx, |view, _, cx| view.inspect_record(kind, 0, cx));

    let node = |label: &str, cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.field_nodes(*b"TXST")
                .into_iter()
                .find(|node| node.label == label)
                .unwrap()
        })
    };
    let mark = |label: &str, cx: &mut gpui::VisualTestContext| {
        let node = node(label, cx);
        view.read_with(cx, |view, _| view.path_state(&node).map(|state| state.0))
    };
    assert_eq!(node("Editor ID", cx).edit, Some(RowTarget::EditorId));
    assert_eq!(node("Z1", cx).edit, Some(RowTarget::Number(2)));
    assert_eq!(node("Object bounds", cx).edit, None);
    let diffuse = node("Diffuse", cx);
    assert_eq!(
        diffuse.edit,
        Some(RowTarget::Text(Some(AssetKind::Texture)))
    );
    assert_eq!(mark("Diffuse", cx), Some("✓"));
    assert_eq!(
        view.read_with(cx, |view, _| {
            view.field_nodes(*b"TXST")
                .iter()
                .filter_map(|node| view.path_state(node))
                .map(|state| state.0)
                .collect::<Vec<_>>()
        }),
        ["✓", "!"]
    );

    let open = |label: &str, cx: &mut gpui::VisualTestContext| {
        let node = node(label, cx);
        step(&view, cx, move |view, window, cx| {
            view.select_field(node.field.unwrap(), window, cx);
            view.view.selected_node = Some(node.key);
            view.edit_selected_row(window, cx);
        });
    };
    let editing = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| view.view.row_edit.is_some())
    };

    // The old value is selected, so typing replaces it. Escape keeps the file's value.
    open("Z1", cx);
    cx.simulate_input("9");
    view.read_with(cx, |view, cx| {
        assert_eq!(view.view.value_inputs[2].read(cx).value(), "9");
    });
    cx.simulate_keystrokes("escape");
    assert!(!editing(cx));
    view.read_with(cx, |view, cx| {
        assert_eq!(view.view.value_inputs[2].read(cx).value(), "0");
        assert!(view.draft_workspace.is_empty());
    });

    // F2 reopens the row, and Enter applies.
    cx.simulate_keystrokes("f2");
    assert!(editing(cx));
    cx.simulate_input("x");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(view.view.row_edit.is_some(), "a refused value stays open");
        assert!(view.view.edit_error.is_some());
        assert!(view.draft_workspace.is_empty());
    });
    cx.simulate_keystrokes("backspace");
    cx.simulate_input("7");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!editing(cx));
    assert_eq!(node("Z1", cx).value, "7");
    assert!(node("Z1", cx).changed && !node("X1", cx).changed);

    // Enter without a change adds nothing.
    let revision = view.read_with(cx, |view, _| view.draft_workspace.revision());
    open("Diffuse", cx);
    cx.simulate_keystrokes("enter");
    assert!(!editing(cx));
    assert_eq!(
        view.read_with(cx, |view, _| view.draft_workspace.revision()),
        revision
    );

    // Folders open level by level, and only matching files are offered.
    let typed = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| view.text_draft_value.clone())
    };
    open("Diffuse", cx);
    cx.simulate_input("a\\");
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(typed(cx), "a\\new\\");
    cx.simulate_keystrokes("down down up down enter");
    cx.run_until_parked();
    assert_eq!(typed(cx), "a\\new\\two.dds");
    assert!(editing(cx), "picking fills the box without applying");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!editing(cx));
    assert_eq!(node("Diffuse", cx).value, "a\\new\\two.dds");
    assert_eq!(mark("Diffuse", cx), Some("✓"));

    // Escape closes the list before it cancels.
    open("Diffuse", cx);
    cx.simulate_input("a");
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    assert!(editing(cx));
    cx.simulate_keystrokes("escape");
    assert!(!editing(cx));
    assert_eq!(typed(cx), "a\\new\\two.dds");

    // The panel can open under the second press of a double click.
    let press = |clicks: usize, cx: &mut gpui::VisualTestContext| {
        step(&view, cx, move |view, window, cx| {
            let event = gpui::MouseDownEvent {
                click_count: clicks,
                ..Default::default()
            };
            view.panel_pressed(&event, window, cx);
        });
    };
    step(&view, cx, |view, _, _| view.view.row_clicked = true);
    press(2, cx);
    assert!(editing(cx));
    cx.simulate_keystrokes("escape");
    press(1, cx);
    press(2, cx);
    assert!(
        !editing(cx),
        "a double click in the panel itself does nothing"
    );

    // A click elsewhere cancels, and flags keep their panel.
    open("Editor ID", cx);
    cx.simulate_input("Other");
    cx.simulate_click(gpui::point(px(5.), px(5.)), Default::default());
    assert!(!editing(cx));
    assert_eq!(node("Editor ID", cx).value, "Fabric");
    // The strip and the full panel are resized separately.
    step(&view, cx, |view, _, _| {
        assert_eq!(view.editor_height(), None);
        view.resize_editor(0.3);
        assert_eq!(view.editor_height(), Some(0.3));
        view.view.raw_open = true;
        assert_eq!(view.editor_height(), Some(0.5));
        view.resize_editor(0.99);
        assert_eq!(view.editor_height(), Some(0.85));
    });
    step(&view, cx, |view, _, _| {
        view.view.raw_open = false;
        assert_eq!(view.editor_height(), Some(0.3));
    });
    step(&view, cx, |view, window, cx| {
        assert!(!view.needs_panel());
        view.select_field(4, window, cx);
        assert!(view.needs_panel());
        view.edit_selected_row(window, cx);
        assert!(view.view.row_edit.is_none());
    });
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);
}

#[gpui::test]
fn long_names_and_values_widen_their_lists(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let long = "LongOutfitName".repeat(8);
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"ARMO", 0x800, &sub(b"EDID", b"Short\0")));
    let mut body = sub(b"EDID", format!("{long}\0").as_bytes());
    body.extend(sub(b"FULL", b"Iron\0"));
    bytes.extend(record(b"ARMO", 0x801, &body));
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| blank(dir.path()).with_search(window, cx));
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    let armor = view.read_with(cx, |view, _| {
        let types = &view.inspected.as_ref().unwrap().types;
        types
            .iter()
            .position(|kind| kind.signature == *b"ARMO")
            .unwrap()
    });
    step(&view, cx, |view, _, cx| view.inspect_record(armor, 1, cx));
    let shown = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| {
            super::widths::list_width(&view.view.tree_scroll)
        })
    };
    let (editor_id, _, row) = view.read_with(cx, |view, _| view.tree_columns());
    assert!(
        editor_id > 400. && row > shown(cx) + 100.,
        "{editor_id} {row}"
    );

    // Scrolling the fields sideways lasts until another record opens.
    step(&view, cx, |view, _, _| {
        view.view.explorer_width = Some(5000.)
    });
    step(&view, cx, |_, _, _| {});
    let fields = view.read_with(cx, |view, _| view.view.lists.fields.clone());
    let slide = |cx: &mut gpui::VisualTestContext| {
        step(&view, cx, |view, _, _| {
            let handle = view.view.lists.fields.0.borrow().base_handle.clone();
            handle.set_offset(gpui::point(px(-100.), px(0.)));
        });
    };
    slide(cx);
    assert_eq!(super::widths::scrolled_left(&fields), -100.);
    step(&view, cx, |view, _, cx| view.inspect_record(armor, 0, cx));
    assert_eq!(super::widths::scrolled_left(&fields), 0.);

    // Only the rows left by the filter are measured.
    step(&view, cx, |view, _, _| view.view.filter = "short".into());
    let (_, _, row) = view.read_with(cx, |view, _| view.tree_columns());
    assert!((row - shown(cx)).abs() < 1., "{row}");
}

#[gpui::test]
fn references_are_picked_in_their_row(cx: &mut gpui::TestAppContext) {
    use super::row_edit::RowTarget;
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut body = sub(b"EDID", b"IronBody\0");
    body.extend(sub(b"RNAM", &0x810u32.to_le_bytes()));
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"ARMO", 0x800, &body));
    for (id, name) in [(0x810, "NordRace"), (0x811, "ElfRace"), (0x812, "OrcRace")] {
        let mut race = sub(b"EDID", format!("{name}\0").as_bytes());
        race.extend(sub(b"FULL", format!("{}\0", &name[..3]).as_bytes()));
        bytes.extend(record(b"RACE", id, &race));
    }
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| blank(dir.path()).with_search(window, cx));
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    let armor = view.read_with(cx, |view, _| {
        let types = &view.inspected.as_ref().unwrap().types;
        types
            .iter()
            .position(|kind| kind.signature == *b"ARMO")
            .unwrap()
    });
    step(&view, cx, |view, _, cx| view.inspect_record(armor, 0, cx));
    let race = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.field_nodes(*b"ARMO")
                .into_iter()
                .find(|node| node.label == "Race")
                .unwrap()
        })
    };
    let open = |cx: &mut gpui::VisualTestContext| {
        step(&view, cx, |view, window, cx| {
            view.select_field(1, window, cx);
            assert!(!view.needs_panel());
            view.edit_selected_row(window, cx);
        });
    };
    let editing = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| view.view.row_edit.is_some())
    };
    assert_eq!(race(cx).edit, Some(RowTarget::Reference("Race")));
    assert_eq!(race(cx).value, "NordRace \"Nor\" [RACE:00000810]");

    // The box starts with the name. Enter without a change adds nothing.
    open(cx);
    view.read_with(cx, |view, _| assert_eq!(view.draft_text, "NordRace"));
    cx.simulate_keystrokes("enter");
    assert!(!editing(cx));

    // Several matches need a pick; the arrow keys and Enter apply one.
    open(cx);
    cx.simulate_input("race");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |view, _| {
        assert!(view.view.edit_error.is_some());
        assert!(view.draft_workspace.is_empty());
    });
    cx.simulate_keystrokes("down down enter");
    cx.run_until_parked();
    assert!(!editing(cx));
    assert_eq!(race(cx).value, "ElfRace \"Elf\" [RACE:00000811]");
    assert!(race(cx).changed);

    // A name, an EditorID or a FormID that fits one record needs no pick.
    for (typed, value) in [
        ("orc", "OrcRace \"Orc\" [RACE:00000812]"),
        ("ELFRACE", "ElfRace \"Elf\" [RACE:00000811]"),
        ("00000812", "OrcRace \"Orc\" [RACE:00000812]"),
    ] {
        open(cx);
        cx.simulate_input(typed);
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(!editing(cx), "{typed}");
        assert_eq!(race(cx).value, value);
    }

    // Picking the current record again adds nothing, and Escape leaves in two steps.
    let revision = view.read_with(cx, |view, _| view.draft_workspace.revision());
    open(cx);
    cx.simulate_input("orc");
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert!(!editing(cx));
    open(cx);
    cx.simulate_input("elf");
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    assert!(editing(cx));
    cx.simulate_keystrokes("escape");
    assert!(!editing(cx));
    view.read_with(cx, |view, _| {
        assert_eq!(view.draft_workspace.revision(), revision);
        assert_eq!(view.draft_text, "00000812");
    });

    // A record that disappeared after it was listed is refused.
    open(cx);
    cx.simulate_input("nord");
    cx.run_until_parked();
    let mut damaged = bytes.clone();
    let at = damaged.windows(4).position(|part| part == b"RACE").unwrap();
    damaged[at + 8] = 0x20;
    fs::write(dir.path().join("source.esp"), &damaged).unwrap();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(editing(cx));
    view.read_with(cx, |view, _| {
        assert!(view.view.edit_error.is_some());
        assert_eq!(view.draft_workspace.revision(), revision);
    });
    step(&view, cx, |view, window, cx| {
        view.cancel_row_edit(window, cx);
        view.reset_field(window, cx);
        assert!(view.draft_workspace.is_empty());
    });
}

#[gpui::test]
fn alternate_textures_are_edited_in_their_rows(cx: &mut gpui::TestAppContext) {
    use super::row_edit::RowTarget;
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    // More than 256 bytes, as real outfits with many shapes have.
    let count = 12u32;
    let mut list = count.to_le_bytes().to_vec();
    for entry in 0..count {
        let name = format!("Outfit shape number {entry:02}");
        list.extend((name.len() as u32).to_le_bytes());
        list.extend(name.as_bytes());
        list.extend(0x820u32.to_le_bytes());
        list.extend(entry.to_le_bytes());
    }
    assert!(list.len() > 256);
    let mut body = sub(b"EDID", b"Addon\0");
    body.extend(sub(b"MOD3", b"a.nif\0"));
    body.extend(sub(b"MO3S", &list));
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"ARMA", 0x800, &body));
    for (id, name) in [(0x820, "Leather"), (0x821, "Velvet"), (0x822, "Velour")] {
        let id_field = sub(b"EDID", format!("{name}\0").as_bytes());
        bytes.extend(record(b"TXST", id, &id_field));
    }
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| blank(dir.path()).with_search(window, cx));
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    let addon = view.read_with(cx, |view, _| {
        let types = &view.inspected.as_ref().unwrap().types;
        types
            .iter()
            .position(|kind| kind.signature == *b"ARMA")
            .unwrap()
    });
    step(&view, cx, |view, _, cx| view.inspect_record(addon, 0, cx));
    // Rows of the list in order: name, texture and index of each entry.
    let rows = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.field_nodes(*b"ARMA")
                .into_iter()
                .filter(|node| {
                    ["3D name", "New texture", "3D index"].contains(&node.label.as_str())
                })
                .collect::<Vec<_>>()
        })
    };
    let open = |row: usize, cx: &mut gpui::VisualTestContext| {
        let node = rows(cx).swap_remove(row);
        step(&view, cx, move |view, window, cx| {
            view.select_field(node.field.unwrap(), window, cx);
            view.view.selected_node = Some(node.key);
            view.edit_selected_row(window, cx);
        });
    };
    let editing = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| view.view.row_edit.is_some())
    };
    let targets: Vec<_> = rows(cx)[3..6].iter().map(|node| node.edit).collect();
    assert_eq!(
        targets,
        [
            Some(RowTarget::AlternateName(1)),
            Some(RowTarget::AlternateTexture(1)),
            Some(RowTarget::AlternateIndex(1)),
        ]
    );

    // Name and index are typed over; the texture is picked from a list.
    open(3, cx);
    cx.simulate_input("Skirt");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!editing(cx));
    open(5, cx);
    cx.simulate_input("x");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(editing(cx), "a refused index stays open");
    cx.simulate_keystrokes("backspace");
    cx.simulate_input("-7");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!editing(cx));
    open(4, cx);
    view.read_with(cx, |view, _| assert_eq!(view.draft_text, "Leather"));
    cx.simulate_input("vel");
    cx.run_until_parked();
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert!(!editing(cx));

    let now = rows(cx);
    let values: Vec<_> = now[3..6].iter().map(|node| node.value.as_str()).collect();
    assert_eq!(values, ["Skirt", "Velvet [TXST:00000821]", "-7"]);
    // Only the edited entry changed.
    for (row, node) in now.iter().enumerate() {
        assert_eq!(node.changed, (3..6).contains(&row), "{row}");
    }

    // An unchanged value adds nothing, and Escape restores the typed one.
    let revision = view.read_with(cx, |view, _| view.draft_workspace.revision());
    open(3, cx);
    cx.simulate_keystrokes("enter");
    assert!(!editing(cx));
    open(4, cx);
    cx.simulate_input("velvet");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    assert!(!editing(cx));
    open(5, cx);
    cx.simulate_input("9");
    cx.simulate_keystrokes("escape");
    assert!(!editing(cx));
    assert_eq!(rows(cx)[5].value, "-7");

    // The original's entries are not offered while the session's list differs.
    step(&view, cx, |view, _, _| {
        assert_eq!(view.draft_workspace.revision(), revision);
        view.show_session_values = false;
    });
    assert!(rows(cx).iter().all(|node| node.edit.is_none()));
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);
}

#[gpui::test]
fn several_records_are_selected_and_have_a_menu(cx: &mut gpui::TestAppContext) {
    use super::record_menu::RecordAction;
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = record(b"TES4", 0, &[]);
    for row in 0..5u32 {
        let mut body = sub(b"EDID", format!("Armor{row}\0").as_bytes());
        body.extend(sub(b"DATA", &[0; 8]));
        bytes.extend(record(b"ARMO", 0x800 + row, &body));
    }
    bytes.extend(record(b"MISC", 0x900, &[]));
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| blank(dir.path()).with_search(window, cx));
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    let kind = |signature: &[u8; 4], cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| {
            let types = &view.inspected.as_ref().unwrap().types;
            types
                .iter()
                .position(|kind| kind.signature == *signature)
                .unwrap()
        })
    };
    let (armor, misc) = (kind(b"ARMO", cx), kind(b"MISC", cx));
    let rows = |cx: &mut gpui::VisualTestContext| -> Vec<usize> {
        view.read_with(cx, |view, _| {
            view.picked_records().into_iter().map(|at| at.1).collect()
        })
    };
    let click = |row: usize, toggle: bool, range: bool, cx: &mut gpui::VisualTestContext| {
        step(&view, cx, move |view, _, cx| {
            view.click_record((armor, row), toggle, range, cx)
        });
    };
    let opened = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.current_location.as_ref().map(|at| at.raw_form_id)
        })
    };

    // A click opens and selects; Ctrl and Shift only change the selection.
    click(1, false, false, cx);
    assert_eq!((rows(cx), opened(cx)), (vec![1], Some(0x801)));
    click(3, false, true, cx);
    assert_eq!(rows(cx), [1, 2, 3]);
    click(0, false, true, cx);
    assert_eq!(rows(cx), [0, 1], "the range starts at the same record");
    click(4, true, false, cx);
    click(1, true, false, cx);
    assert_eq!((rows(cx), opened(cx)), (vec![0, 4], Some(0x801)));
    view.read_with(cx, |view, _| {
        let records = view.picked_records();
        assert_eq!(view.record_ids(&records, false), "Armor0\nArmor4");
        assert_eq!(view.record_ids(&records, true), "00000800\n00000804");
    });

    // Hidden rows do not take part.
    step(&view, cx, |view, _, _| view.view.filter = "armor4".into());
    assert_eq!(rows(cx), [4]);
    step(&view, cx, |view, _, _| view.view.filter.clear());

    // Right-click keeps a selection that contains the record, else selects it.
    let at = gpui::point(px(100.), px(200.));
    step(&view, cx, |view, window, _| {
        view.open_record_menu((armor, 4), at, window)
    });
    assert_eq!(rows(cx), [0, 4]);
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |view, _| assert!(view.view.picks.menu.is_none()));
    step(&view, cx, |view, window, _| {
        view.open_record_menu((armor, 2), at, window)
    });
    assert_eq!(rows(cx), [2]);
    cx.simulate_click(gpui::point(px(900.), px(700.)), Default::default());
    view.read_with(cx, |view, _| assert!(view.view.picks.menu.is_none()));

    // An action opens its record first.
    step(&view, cx, |view, _, cx| {
        view.start_record_action((armor, 0), RecordAction::Referrers, cx)
    });
    step(&view, cx, |_, _, _| {});
    view.read_with(cx, |view, _| {
        assert!(view.browser == BrowserView::Referrers);
        assert!(view.view.referrers.is_some());
    });
    step(&view, cx, |view, _, cx| {
        view.start_record_action((armor, 1), RecordAction::Matches, cx)
    });
    step(&view, cx, |_, _, _| {});
    view.read_with(cx, |view, _| {
        assert!(view.browser == BrowserView::Overrides);
    });

    // The menu draws for one record, another type and several records.
    step(&view, cx, |view, _, _| {
        view.view.expand(misc);
    });
    for at_record in [(armor, 0), (misc, 0)] {
        step(&view, cx, |view, window, _| {
            view.open_record_menu(at_record, at, window)
        });
        assert!(view.read_with(cx, |view, _| view.view.picks.menu.is_some()));
    }

    // Discarding covers every selected record and can be undone step by step.
    for row in [0, 1] {
        click(row, false, false, cx);
        step(&view, cx, |view, window, cx| {
            view.select_field(0, window, cx);
        });
        step(&view, cx, |view, _, cx| {
            view.draft_text = format!("Changed{row}");
            view.submit_value(cx);
        });
        step(&view, cx, |_, _, _| {});
    }
    view.read_with(cx, |view, _| assert_eq!(view.draft_workspace.len(), 2));
    step(&view, cx, |view, _, cx| {
        view.discard_records(&[(armor, 0), (armor, 1), (armor, 2)], cx)
    });
    view.read_with(cx, |view, _| {
        assert!(view.draft_workspace.is_empty());
        assert!(view.draft_workspace.can_undo());
        assert_eq!(view.record_ids(&[(armor, 0)], false), "Armor0");
    });
    // The button above the fields opens the menu for the open record.
    step(&view, cx, |view, window, _| {
        view.open_record_actions(at, window)
    });
    assert_eq!(rows(cx), [1]);
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);
}

#[gpui::test]
fn several_records_are_copied_in_their_own_window(cx: &mut gpui::TestAppContext) {
    use super::copy::CopyPlace;
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let group = |signature: &[u8; 4], records: Vec<Vec<u8>>| {
        let content = records.concat();
        let mut bytes = b"GRUP".to_vec();
        bytes.extend((content.len() as u32 + 24).to_le_bytes());
        bytes.extend(signature);
        bytes.extend([0; 12]);
        bytes.extend(content);
        bytes
    };
    let header = |count: u32, next: u32| {
        let mut values = 1.7f32.to_le_bytes().to_vec();
        values.extend(count.to_le_bytes());
        values.extend(next.to_le_bytes());
        record(b"TES4", 0, &sub(b"HEDR", &values))
    };
    let named = |name: &str| sub(b"EDID", format!("{name}\0").as_bytes());
    let mut body = named("Body");
    body.extend(sub(b"MODL", &0x801u32.to_le_bytes()));
    let mut bytes = header(4, 0x810);
    bytes.extend(group(b"ARMO", vec![record(b"ARMO", 0x800, &body)]));
    bytes.extend(group(
        b"ARMA",
        vec![record(b"ARMA", 0x801, &named("Addon"))],
    ));
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    let mut other = header(2, 0x900);
    other.extend(group(
        b"ARMO",
        vec![record(b"ARMO", 0x850, &named("Body_Copy"))],
    ));
    fs::write(dir.path().join("other.esp"), &other).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| blank(dir.path()).with_search(window, cx));
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    step(&view, cx, |view, _, cx| {
        view.plugins.push(sesp_service::Plugin {
            localized: false,
            name: "other.esp".into(),
            masters: vec![],
        });
        view.targets = vec!["source.esp".into(), "other.esp".into()];
        view.inspect_named("source.esp".into(), cx);
    });
    let records = view.read_with(cx, |view, _| {
        let types = &view.inspected.as_ref().unwrap().types;
        [b"ARMO", b"ARMA"].map(|signature| {
            let kind = types.iter().position(|kind| kind.signature == *signature);
            (kind.unwrap(), 0)
        })
    });
    let names = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.view.copy.as_ref().unwrap().typed_names(cx)
        })
    };
    let blocked =
        |cx: &mut gpui::VisualTestContext| view.read_with(cx, |view, cx| view.copy_blocker(cx));

    // The names start with a suffix, and typing in the focused box changes them all.
    step(&view, cx, |view, window, cx| {
        view.open_copy(&records, window, cx)
    });
    assert_eq!(names(cx), ["Body_Copy", "Addon_Copy"]);
    assert_eq!(blocked(cx), None);
    cx.simulate_keystrokes("backspace backspace backspace backspace");
    cx.simulate_input("B");
    cx.run_until_parked();
    assert_eq!(names(cx), ["Body_B", "Addon_B"]);

    // Problems are found while typing, and names typed by hand are kept.
    step(&view, cx, |view, window, cx| {
        let dialog = view.view.copy.as_ref().unwrap();
        dialog.type_names(&["addon"], window, cx);
    });
    let problems = view.read_with(cx, |view, cx| {
        view.view.copy.as_ref().unwrap().name_problems(cx)
    });
    assert_eq!(
        problems,
        [Some("already used in source.esp".to_owned()), None]
    );
    assert!(blocked(cx).is_some());
    cx.simulate_input("2");
    cx.run_until_parked();
    assert_eq!(names(cx), ["addon", "Addon_B2"]);
    step(&view, cx, |view, window, cx| {
        let dialog = view.view.copy.as_ref().unwrap();
        dialog.type_names(&["Same", "same"], window, cx);
    });
    assert!(blocked(cx).unwrap().contains('2'));

    // A name can be free in one plugin and used in another.
    step(&view, cx, |view, window, cx| {
        let dialog = view.view.copy.as_ref().unwrap();
        dialog.type_names(&["Body_Copy", "Addon_B"], window, cx);
        view.choose_copy_place(CopyPlace::Existing, None, cx);
    });
    assert!(blocked(cx).unwrap().contains("Choose"));
    step(&view, cx, |view, _, cx| {
        view.choose_copy_place(CopyPlace::Existing, Some("other.esp".into()), cx)
    });
    assert!(blocked(cx).unwrap().contains("One"));
    step(&view, cx, |view, _, cx| {
        view.choose_copy_place(CopyPlace::New, None, cx)
    });
    assert!(blocked(cx).unwrap().contains("filename"));

    // A refused preview explains itself, and a good one lists the links.
    step(&view, cx, |view, window, cx| {
        let file_name = view.view.copy.as_ref().unwrap().file_name.clone();
        file_name.update(cx, |input, cx| input.set_value("other", window, cx));
    });
    step(&view, cx, |view, _, cx| view.preview_copy(cx));
    view.read_with(cx, |view, _| {
        let dialog = view.view.copy.as_ref().unwrap();
        assert!(dialog.summary.is_none());
        assert!(dialog.error.as_ref().unwrap().contains("already exists"));
    });
    step(&view, cx, |view, window, cx| {
        let file_name = view.view.copy.as_ref().unwrap().file_name.clone();
        file_name.update(cx, |input, cx| input.set_value("mine", window, cx));
    });
    step(&view, cx, |view, _, cx| view.preview_copy(cx));
    view.read_with(cx, |view, _| {
        let summary = view.view.copy.as_ref().unwrap().summary.as_ref().unwrap();
        assert_eq!((summary.records.len(), summary.links.len()), (2, 1));
        assert_eq!(view.export_plan.as_ref().unwrap().name(), "mine.esp");
    });

    // Going back keeps the names; leaving drops the prepared copy.
    step(&view, cx, |view, _, _| view.edit_copy());
    assert_eq!(names(cx), ["Body_Copy", "Addon_B"]);
    step(&view, cx, |view, _, cx| {
        view.choose_copy_place(CopyPlace::Same, None, cx)
    });
    step(&view, cx, |view, _, cx| view.preview_copy(cx));
    view.read_with(cx, |view, _| {
        assert_eq!(view.export_plan.as_ref().unwrap().count(), 2);
    });
    step(&view, cx, |view, window, _| view.close_copy(window));
    view.read_with(cx, |view, _| {
        assert!(view.view.copy.is_none() && view.export_plan.is_none());
    });

    // Closing during a preview cancels it, and Escape closes from an input.
    step(&view, cx, |view, window, cx| {
        view.open_copy(&records, window, cx)
    });
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.preview_copy(cx);
            view.close_copy(window);
        })
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(!view.loading && view.export_plan.is_none());
    });
    step(&view, cx, |view, window, cx| {
        view.open_copy(&records, window, cx)
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |view, _| assert!(view.view.copy.is_none()));

    // Linked records join the list, and can be left out one by one or all together.
    step(&view, cx, |view, window, cx| {
        view.open_copy(&records[..1], window, cx)
    });
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.toggle_linked(window, cx);
            assert!(view.copy_blocker(cx).unwrap().contains("Finding"));
            // Clearing the box at once drops the search.
            view.toggle_linked(window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(names(cx), ["Body_Copy"]);
    step(&view, cx, |view, window, cx| view.toggle_linked(window, cx));
    assert_eq!(names(cx), ["Body_Copy", "Addon_Copy"]);
    cx.simulate_input("3");
    cx.run_until_parked();
    assert_eq!(names(cx), ["Body_Copy3", "Addon_Copy3"]);
    step(&view, cx, |view, _, _| view.toggle_linked_row(1));
    assert_eq!(names(cx), ["Body_Copy3"]);
    step(&view, cx, |view, _, cx| view.preview_copy(cx));
    view.read_with(cx, |view, _| {
        let summary = view.view.copy.as_ref().unwrap().summary.as_ref().unwrap();
        assert_eq!((summary.records.len(), summary.links.len()), (1, 0));
    });
    step(&view, cx, |view, _, _| {
        view.edit_copy();
        view.toggle_linked_row(1);
    });
    step(&view, cx, |view, _, cx| view.preview_copy(cx));
    view.read_with(cx, |view, _| {
        let summary = view.view.copy.as_ref().unwrap().summary.as_ref().unwrap();
        assert_eq!((summary.records.len(), summary.links.len()), (2, 1));
    });
    step(&view, cx, |view, _, _| view.edit_copy());
    step(&view, cx, |view, window, cx| view.toggle_linked(window, cx));
    assert_eq!(names(cx), ["Body_Copy3"]);
    step(&view, cx, |view, window, cx| view.toggle_linked(window, cx));
    assert_eq!(names(cx), ["Body_Copy3", "Addon_Copy3"]);
    step(&view, cx, |view, window, _| view.close_copy(window));

    // A window closed during the search does not add rows to the next one.
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.open_copy(&records[..1], window, cx);
            view.toggle_linked(window, cx);
            view.close_copy(window);
            view.open_copy(&records[..1], window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(names(cx), ["Body_Copy"]);

    // A search that fails says why and clears the box.
    fs::remove_file(dir.path().join("source.esp")).unwrap();
    step(&view, cx, |view, window, cx| view.toggle_linked(window, cx));
    view.read_with(cx, |view, _| {
        let error = view.view.copy.as_ref().unwrap().error.clone().unwrap();
        assert!(error.contains("Linked records were not added"));
    });
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    step(&view, cx, |view, window, _| view.close_copy(window));

    // Overrides need another plugin and no names, and Escape works without an input.
    step(&view, cx, |view, window, cx| {
        view.open_override(&records, window, cx)
    });
    assert!(blocked(cx).unwrap().contains("Choose"));
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |view, _| assert!(view.view.copy.is_none()));
    step(&view, cx, |view, window, cx| {
        view.open_override(&records, window, cx);
        view.choose_copy_place(CopyPlace::Existing, Some("other.esp".into()), cx);
    });
    // The name is taken in other.esp by another record, which does not matter here.
    assert_eq!(blocked(cx), None);
    step(&view, cx, |view, _, cx| view.preview_copy(cx));
    view.read_with(cx, |view, _| {
        let summary = view.view.copy.as_ref().unwrap().summary.as_ref().unwrap();
        let names = summary.records.iter().map(|r| r.new_editor_id.as_str());
        assert_eq!(names.collect::<Vec<_>>(), ["Body", "Addon"]);
        assert_eq!(summary.masters, ["source.esp"]);
        assert_eq!(view.export_plan.as_ref().unwrap().name(), "other.esp");
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |view, _| {
        assert!(view.view.copy.is_none() && view.export_plan.is_none());
    });
    // Without another plugin, the window starts at a new one.
    step(&view, cx, |view, window, cx| {
        view.targets = vec!["source.esp".into()];
        view.open_override(&records, window, cx);
        assert!(view.view.copy.as_ref().unwrap().place == CopyPlace::New);
        view.targets.push("other.esp".into());
        view.close_copy(window);
    });

    // Unsaved changes are part of what is copied.
    step(&view, cx, |view, _, cx| {
        view.inspect_record(records[0].0, 0, cx)
    });
    step(&view, cx, |view, window, cx| {
        view.select_field(0, window, cx)
    });
    step(&view, cx, |view, _, cx| {
        view.draft_text = "Changed".into();
        view.submit_value(cx);
    });
    step(&view, cx, |view, window, cx| {
        assert_eq!(view.draft_workspace.len(), 1);
        view.open_copy(&records, window, cx);
    });
    assert_eq!(names(cx), ["Changed_Copy", "Addon_Copy"]);
    assert_eq!(blocked(cx), None);
    step(&view, cx, |view, _, cx| view.preview_copy(cx));
    view.read_with(cx, |view, _| {
        let summary = view.view.copy.as_ref().unwrap().summary.as_ref().unwrap();
        assert_eq!(summary.records[0].old_editor_id, "Changed");
    });
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);
    assert_eq!(fs::read(dir.path().join("other.esp")).unwrap(), other);
}

#[gpui::test]
fn selecting_a_plugin_shows_its_file_header(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut payload = sub(
        b"HEDR",
        &[
            1.71f32.to_le_bytes(),
            0u32.to_le_bytes(),
            0x1306u32.to_le_bytes(),
        ]
        .concat(),
    );
    payload.extend(sub(b"CNAM", b"DEFAULT\0"));
    payload.extend(sub(b"MAST", b"base.esm\0"));
    payload.extend(sub(b"DATA", &[0; 8]));
    payload.extend(sub(b"INTV", &[1, 0, 0, 0]));
    let mut bytes = record(b"TES4", 0, &payload);
    bytes[8..12].copy_from_slice(&0x200u32.to_le_bytes());
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| blank(dir.path()).with_search(window, cx));
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    let click = |cx: &mut gpui::VisualTestContext, clicks| {
        step(&view, cx, |view, _, cx| {
            view.click_plugin_row("source.esp".into(), clicks, cx)
        });
    };
    step(&view, cx, |view, _, _| {
        view.targets = vec!["source.esp".into()]
    });
    // Opening it shows the header, and the second half of a double click does not fold.
    click(cx, 1);
    click(cx, 2);
    view.read_with(cx, |view, _| {
        assert!(
            view.header_is_open(),
            "{:?} {:?}",
            view.inspection,
            view.view.header_wanted
        );
        assert!(!view.view.folded_plugin);
        let nodes = view.field_nodes(*b"TES4");
        let value = |label: &str| {
            let node = nodes.iter().find(|node| node.label == label);
            node.unwrap_or_else(|| panic!("{label}")).value.clone()
        };
        assert_eq!(value("Record flags"), "ESL");
        assert_eq!(value("Next object ID"), "00001306");
        assert_eq!(value("Author"), "DEFAULT");
        assert_eq!(value("Master"), "base.esm");
        let masters = nodes.iter().find(|node| node.label == "Master files");
        assert_eq!(masters.unwrap().summary, "base.esm");
        let unknown = nodes.iter().filter(|node| node.label == "Unknown");
        let unknown: Vec<_> = unknown.map(|node| node.value.as_str()).collect();
        assert_eq!(unknown, ["00 00 00 00 00 00 00 00", "01 00 00 00"]);
        let info = view.view.file_info.as_ref().unwrap().info.clone().unwrap();
        assert_eq!(info.unwrap().size, bytes.len() as u64);
        assert!(view.file_info_text().starts_with("CRC32 "));
    });
    // Nothing can link to a header, so nothing is searched.
    step(&view, cx, |view, _, cx| {
        view.open_tab(BrowserView::Referrers, cx)
    });
    view.read_with(cx, |view, _| assert!(view.view.referrers.is_none()));
    step(&view, cx, |view, _, cx| {
        view.open_tab(BrowserView::Types, cx)
    });
    // A double click on the open plugin and its arrow fold it.
    click(cx, 1);
    click(cx, 2);
    view.read_with(cx, |view, _| assert!(view.view.folded_plugin));
    step(&view, cx, |view, _, cx| {
        view.click_plugin_arrow("source.esp".into(), cx)
    });
    view.read_with(cx, |view, _| assert!(!view.view.folded_plugin));
    // Opening something that cannot be read leaves nothing waiting.
    fs::remove_file(dir.path().join("source.esp")).unwrap();
    step(&view, cx, |view, _, cx| {
        view.open_plugin("source.esp".into(), cx)
    });
    view.read_with(cx, |view, _| {
        assert!(view.view.header_wanted.is_none() && !view.header_is_open());
        assert!(view.view.file_info.is_none());
    });
}

#[gpui::test]
fn a_new_plugin_can_be_edited_saved_and_removed_from_the_list(cx: &mut gpui::TestAppContext) {
    use super::{copy::CopyPlace, unsaved::UnsavedAction};
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = record(
        b"TES4",
        0,
        &sub(
            b"HEDR",
            &[
                1.7f32.to_le_bytes(),
                2u32.to_le_bytes(),
                0x810u32.to_le_bytes(),
            ]
            .concat(),
        ),
    );
    let armor = record(b"ARMO", 0x800, &sub(b"EDID", b"Body\0"));
    bytes.extend(b"GRUP");
    bytes.extend((armor.len() as u32 + 24).to_le_bytes());
    bytes.extend(b"ARMO");
    bytes.extend([0; 12]);
    bytes.extend(armor);
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| blank(dir.path()).with_search(window, cx));
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    step(&view, cx, |view, _, cx| {
        view.targets = vec!["source.esp".into()];
        view.inspect_named("source.esp".into(), cx);
    });
    let armors = |view: &ProofOfConcept| {
        let types = &view.inspected.as_ref().unwrap().types;
        let kind = types.iter().position(|kind| kind.signature == *b"ARMO");
        (kind.unwrap(), 0)
    };
    let add = |cx: &mut gpui::VisualTestContext, file: &'static str| {
        step(&view, cx, |view, _, cx| {
            view.inspect_named("source.esp".into(), cx)
        });
        step(&view, cx, |view, window, cx| {
            let record = armors(view);
            view.open_copy(&[record], window, cx);
            view.choose_copy_place(CopyPlace::New, None, cx);
            let input = view.view.copy.as_ref().unwrap().file_name.clone();
            input.update(cx, |input, cx| input.set_value(file, window, cx));
        });
        step(&view, cx, |view, _, cx| view.preview_copy(cx));
        step(&view, cx, |view, _, cx| {
            let note = view.copy_note();
            view.apply_prepared(note, cx);
        });
    };
    add(cx, "patch.esp");
    let path = dir.path().join("patch.esp");
    view.read_with(cx, |view, _| {
        // It is listed, ticked, open at its header, and still not a file.
        assert_eq!(view.unsaved_names(), ["patch.esp"]);
        assert_eq!(view.targets, ["source.esp", "patch.esp"]);
        assert!(view.header_is_open() && view.view.copy.is_none());
        assert_eq!(view.inspected_name.as_deref(), Some("patch.esp"));
        assert!(view.lines.last().unwrap().ends_with("[not saved]"));
    });
    assert!(!path.exists());

    // Its records are edited like any other, also while more are copied into it.
    let at = view.read_with(cx, |view, _| armors(view));
    step(&view, cx, |view, _, cx| view.inspect_record(at.0, 0, cx));
    step(&view, cx, |view, window, cx| {
        view.select_field(0, window, cx)
    });
    step(&view, cx, |view, _, cx| {
        view.draft_text = "Renamed".into();
        view.submit_value(cx);
    });
    step(&view, cx, |view, window, cx| {
        assert!(view.has_edits("PATCH.esp") && !view.has_edits("source.esp"));
        view.open_copy(&[at], window, cx);
        assert_eq!(view.copy_blocker(cx), None);
        view.close_copy(window);
        // Escape leaves the question without doing anything.
        view.open_save(Some("patch.esp"), false, window, cx);
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |view, _| assert!(view.view.save.is_none()));

    // A file that appeared meanwhile is kept, and so are the edits.
    fs::write(&path, b"other").unwrap();
    step(&view, cx, |view, window, cx| {
        view.open_save(Some("patch.esp"), false, window, cx);
        view.save_ticked(None, window, cx);
    });
    view.read_with(cx, |view, _| {
        let error = saved_row(view, 0).as_ref().unwrap_err();
        assert!(error.contains("already in"), "{error}");
        assert!(view.has_edits("patch.esp"));
    });
    fs::remove_file(&path).unwrap();
    step(&view, cx, |view, window, cx| {
        view.save_ticked(None, window, cx)
    });
    let written = fs::read(&path).unwrap();
    assert!(written.windows(8).any(|part| part == b"Renamed\0"));
    step(&view, cx, |view, window, _| {
        assert!(view.unsaved_names().is_empty() && view.draft_workspace.is_empty());
        assert!(view.lines.last().unwrap().ends_with("[new file]"));
        view.close_save(window);
        assert!(view.view.save.is_none());
    });

    // Removing drops one that was never saved, and only that.
    add(cx, "second.esp");
    step(&view, cx, |view, window, cx| {
        // A saved plugin has no such question.
        view.open_unsaved("patch.esp".into(), UnsavedAction::Drop, window, cx);
        assert!(view.view.unsaved.is_none());
        view.open_unsaved("second.esp".into(), UnsavedAction::Drop, window, cx);
    });
    step(&view, cx, |view, window, cx| view.drop_unsaved(window, cx));
    view.read_with(cx, |view, _| {
        assert!(view.unsaved_names().is_empty() && view.view.unsaved.is_none());
        assert_eq!(view.targets, ["source.esp", "patch.esp"]);
        assert!(
            view.lines
                .iter()
                .all(|line| !line.starts_with("second.esp"))
        );
        assert!(view.inspected.is_none());
    });
    assert_eq!(fs::read(&path).unwrap(), written);
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);
}

#[gpui::test]
fn copying_into_an_existing_plugin_is_undone_and_saved_in_the_session(
    cx: &mut gpui::TestAppContext,
) {
    use super::unsaved::UnsavedAction;
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    let hedr = [
        1.7f32.to_le_bytes(),
        2u32.to_le_bytes(),
        0x810u32.to_le_bytes(),
    ];
    let mut bytes = record(b"TES4", 0, &sub(b"HEDR", &hedr.concat()));
    let armor = record(b"ARMO", 0x800, &sub(b"EDID", b"Body\0"));
    bytes.extend(b"GRUP");
    bytes.extend((armor.len() as u32 + 24).to_le_bytes());
    bytes.extend(b"ARMO");
    bytes.extend([0; 12]);
    bytes.extend(armor);
    let path = dir.path().join("source.esp");
    fs::write(&path, &bytes).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| blank(dir.path()).with_search(window, cx));
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    let armors = |view: &ProofOfConcept| {
        let types = &view.inspected.as_ref().unwrap().types;
        let kind = types.iter().position(|kind| kind.signature == *b"ARMO");
        (kind.unwrap(), 0)
    };
    let count = |view: &ProofOfConcept| {
        let types = &view.inspected.as_ref().unwrap().types;
        types[armors(view).0].records.len()
    };
    let name = || "source.esp".to_owned();
    step(&view, cx, |view, _, cx| {
        view.targets = vec![name()];
        view.inspect_named(name(), cx);
    });
    // Edit the armor, then copy it inside the plugin without saving first.
    step(&view, cx, |view, _, cx| {
        let at = armors(view);
        view.inspect_record(at.0, 0, cx);
    });
    step(&view, cx, |view, window, cx| {
        view.select_field(0, window, cx)
    });
    step(&view, cx, |view, _, cx| {
        view.draft_text = "Edited".into();
        view.submit_value(cx);
    });
    let copy = |cx: &mut gpui::VisualTestContext| {
        step(&view, cx, |view, window, cx| {
            let at = armors(view);
            view.open_copy(&[at], window, cx);
            view.preview_copy(cx);
        });
        step(&view, cx, |view, _, cx| {
            let note = view.copy_note();
            assert_eq!(note, "Copied inside source.esp: Edited_Copy");
            view.apply_prepared(note, cx);
        });
    };
    copy(cx);
    view.read_with(cx, |view, _| {
        assert_eq!(count(view), 2, "{:?}", view.inspection);
        assert_eq!(view.unsaved_names(), ["source.esp"]);
        assert!(view.draft_workspace.is_empty() && view.header_is_open());
        // The copy, the edit it took in, and both records marked as changed.
        assert_eq!((view.change_count(), view.changed_records().len()), (2, 2));
        assert_eq!(view.unsaved_steps("source.esp").len(), 1);
    });
    // Both tabs show the step; undo brings the edit back as an edit.
    step(&view, cx, |view, _, cx| {
        view.open_tab(BrowserView::Drafts, cx)
    });
    step(&view, cx, |view, _, cx| {
        view.open_tab(BrowserView::History, cx)
    });
    step(&view, cx, |view, _, cx| {
        view.view.filter = "body".into();
        view.history_step(false, cx)
    });
    view.read_with(cx, |view, _| {
        assert_eq!(count(view), 1);
        // The tab stays, and the filter sees the names of every group again.
        assert!(view.browser == BrowserView::History);
        let types = view.inspected.as_ref().unwrap().types.len();
        assert_eq!((types, view.view.labels.len()), (2, 2));
        assert!(view.unsaved_names().is_empty());
        assert_eq!((view.draft_workspace.len(), view.change_count()), (1, 1));
    });
    step(&view, cx, |view, _, cx| view.go_to_step(2, cx));
    view.read_with(cx, |view, _| {
        assert_eq!((count(view), view.change_count()), (2, 2));
    });
    assert_eq!(fs::read(&path).unwrap(), bytes);

    // Discarding goes back to the file, for one plugin or for everything.
    step(&view, cx, |view, window, cx| {
        view.open_unsaved(name(), UnsavedAction::Drop, window, cx)
    });
    step(&view, cx, |view, window, cx| view.drop_unsaved(window, cx));
    view.read_with(cx, |view, _| {
        assert_eq!((count(view), view.change_count()), (1, 0));
        assert!(!view.draft_workspace.can_undo() && !view.has_unsaved_work());
    });
    let again = |cx: &mut gpui::VisualTestContext| {
        step(&view, cx, |view, window, cx| {
            let at = armors(view);
            view.open_copy(&[at], window, cx);
            view.preview_copy(cx);
        });
        step(&view, cx, |view, _, cx| {
            view.apply_prepared("again".into(), cx)
        });
    };
    again(cx);
    step(&view, cx, |view, window, cx| {
        view.open_unsaved(String::new(), UnsavedAction::DropAll, window, cx)
    });
    step(&view, cx, |view, window, cx| view.drop_unsaved(window, cx));
    view.read_with(cx, |view, _| assert_eq!(count(view), 1));

    // Saving needs a place for the backup, and then replaces the file.
    again(cx);
    step(&view, cx, |view, window, cx| {
        view.open_save(None, false, window, cx);
        view.save_ticked(None, window, cx);
    });
    step(&view, cx, |view, window, cx| {
        let error = saved_row(view, 0).as_ref().unwrap_err();
        assert!(error.contains("no backup"), "{error}");
        view.save_ticked(Some(local.path().as_os_str().to_owned()), window, cx);
    });
    step(&view, cx, |view, window, _| {
        let saved = saved_row(view, 0).as_ref().unwrap();
        assert_eq!(fs::read(saved.backup.as_ref().unwrap()).unwrap(), bytes);
        view.close_save(window);
        assert!(!view.has_unsaved_work() && !view.draft_workspace.can_undo());
        assert_eq!(count(view), 2);
    });
    let written = fs::read(&path).unwrap();
    assert!(written.windows(10).any(|part| part == b"Body_Copy\0"));
}

#[gpui::test]
fn several_plugins_stay_open_in_the_explorer(cx: &mut gpui::TestAppContext) {
    use super::tree::TreeRow;
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let group = |signature: &[u8; 4], records: Vec<u8>| {
        let mut out = b"GRUP".to_vec();
        out.extend((records.len() as u32 + 24).to_le_bytes());
        out.extend(signature);
        out.extend([0; 12]);
        out.extend(records);
        out
    };
    let write = |name: &str, first: &str, more: bool| {
        let mut armors = record(
            b"ARMO",
            0x800,
            &sub(b"EDID", format!("{first}\0").as_bytes()),
        );
        if more {
            armors.extend(record(b"ARMO", 0x801, &sub(b"EDID", b"Added\0")));
        }
        let mut bytes = record(b"TES4", 0, &[]);
        bytes.extend(group(b"ARMO", armors));
        let keyword = record(
            b"KYWD",
            0x810,
            &sub(b"EDID", format!("Kw{first}\0").as_bytes()),
        );
        bytes.extend(group(b"KYWD", keyword));
        fs::write(dir.path().join(name), bytes).unwrap();
    };
    let names = ["source.esp", "second.esp", "third.esp"];
    for (name, first) in names.iter().zip(["Iron", "Steel", "Glass"]) {
        write(name, first, false);
    }
    let (view, cx) = cx.add_window_view(|window, cx| {
        let mut view = blank(dir.path());
        for name in &names[1..] {
            let mut plugin = view.plugins[0].clone();
            plugin.name = name.to_string();
            view.plugins.push(plugin);
        }
        view.targets = names.map(String::from).to_vec();
        view.with_search(window, cx)
    });
    // Every record shown, by plugin and EditorID.
    let shown = |view: &ProofOfConcept| -> Vec<String> {
        let mut plugin = 0;
        let mut found = vec![];
        for row in view.tree_rows() {
            match row {
                TreeRow::Plugin(at) => plugin = at,
                TreeRow::Record(kind, row) | TreeRow::OtherRecord(_, kind, row) => {
                    let tree = view.tree_of(names[plugin]).unwrap();
                    let label = tree.labels.get(&kind).and_then(|rows| rows.get(row));
                    let id = label.and_then(|label| label.editor_id.clone());
                    found.push(format!("{plugin}:{}", id.unwrap_or_default()));
                }
                _ => {}
            }
        }
        found
    };
    let row = |cx: &mut gpui::VisualTestContext, name: &'static str| {
        step(&view, cx, |view, _, cx| {
            view.click_plugin_row(name.into(), 1, cx)
        })
    };
    let arrow = |cx: &mut gpui::VisualTestContext, name: &'static str| {
        step(&view, cx, |view, _, cx| {
            view.click_plugin_arrow(name.into(), cx)
        })
    };
    row(cx, "source.esp");
    arrow(cx, "second.esp");
    view.read_with(cx, |view, _| {
        assert_eq!(shown(view), ["0:Iron", "1:Steel"]);
        assert_eq!(view.inspected_name.as_deref(), Some("second.esp"));
    });
    // Groups and plugins fold on their own, without changing what is worked on.
    let kinds = view.read_with(cx, |view, _| {
        let types = &view.inspected.as_ref().unwrap().types;
        let kind = |wanted: &[u8; 4]| types.iter().position(|it| it.signature == *wanted);
        (kind(b"ARMO").unwrap(), kind(b"KYWD").unwrap())
    });
    step(&view, cx, |view, _, cx| {
        view.toggle_group("source.esp", kinds.1, cx)
    });
    view.read_with(cx, |view, _| {
        assert_eq!(shown(view), ["0:Iron", "0:KwIron", "1:Steel"])
    });
    arrow(cx, "source.esp");
    view.read_with(cx, |view, _| {
        assert_eq!(shown(view), ["1:Steel"]);
        assert_eq!(view.inspected_name.as_deref(), Some("second.esp"));
    });
    // A filter looks into every open plugin, folded ones included.
    step(&view, cx, |view, _, cx| {
        view.view.filter = "kw".into();
        view.load_shown_labels(cx);
    });
    view.read_with(cx, |view, _| {
        assert_eq!(shown(view), ["0:KwIron", "1:KwSteel"])
    });
    step(&view, cx, |view, _, _| view.view.filter.clear());
    arrow(cx, "source.esp");
    // Ctrl+click does not mix plugins; a click opens the record in its plugin.
    let click = |cx: &mut gpui::VisualTestContext, plain| {
        step(&view, cx, |view, _, cx| {
            view.click_other_record("source.esp", (kinds.0, 0), plain, cx)
        })
    };
    click(cx, false);
    view.read_with(cx, |view, _| {
        assert_eq!(view.inspected_name.as_deref(), Some("second.esp"))
    });
    click(cx, true);
    view.read_with(cx, |view, _| {
        assert_eq!(view.inspected_name.as_deref(), Some("source.esp"));
        assert_eq!(view.record_context.as_ref().unwrap().name, "source.esp");
        assert_eq!(view.current_location.as_ref().unwrap().raw_form_id, 0x800);
        assert_eq!(view.picked_records(), [(kinds.0, 0)]);
        assert_eq!(shown(view), ["0:Iron", "0:KwIron", "1:Steel"]);
    });
    // The menu of a record elsewhere works on that record.
    step(&view, cx, |view, window, cx| {
        let position = gpui::point(px(50.), px(50.));
        view.open_other_record_menu("second.esp", (kinds.0, 0), position, window, cx)
    });
    view.read_with(cx, |view, _| {
        assert_eq!(view.inspected_name.as_deref(), Some("second.esp"));
        assert!(view.view.picks.menu.is_some());
        assert_eq!(view.record_ids(&view.picked_records(), false), "Steel");
    });
    step(&view, cx, |view, _, _| view.view.picks.menu = None);
    // A plugin that changed is read again, and keeps its unfolded groups.
    write("source.esp", "Iron", true);
    step(&view, cx, |view, _, cx| {
        view.refresh_trees(&["source.esp".into(), "third.esp".into()], cx);
        view.refresh_trees(&["SOURCE.esp".into()], cx);
    });
    view.read_with(cx, |view, _| {
        assert_eq!(shown(view), ["0:Iron", "0:Added", "0:KwIron", "1:Steel"])
    });
    // One replaced by another program is read again when it is clicked.
    write("source.esp", "Leather", false);
    row(cx, "source.esp");
    view.read_with(cx, |view, _| {
        assert!(view.header_is_open());
        assert_eq!(shown(view), ["0:Leather", "0:KwLeather", "1:Steel"]);
    });
    // Following a link shows its plugin, which does not stay open afterwards.
    let index = sesp_service::inspect_plugin(dir.path(), "third.esp", &AtomicBool::new(false));
    step(&view, cx, |view, _, _| {
        view.inspected = Some(Arc::new(index.unwrap()));
        view.inspected_name = Some("third.esp".into());
        view.details = None;
    });
    view.read_with(cx, |view, _| {
        assert_eq!(
            shown(view),
            ["0:Leather", "0:KwLeather", "1:Steel", "2:Glass"]
        )
    });
    row(cx, "source.esp");
    view.read_with(cx, |view, _| {
        assert_eq!(shown(view), ["0:Leather", "0:KwLeather", "1:Steel"])
    });
    // One that is gone, or not selected any more, leaves the explorer.
    fs::remove_file(dir.path().join("second.esp")).unwrap();
    step(&view, cx, |view, _, cx| {
        view.refresh_trees(&["second.esp".into()], cx)
    });
    arrow(cx, "third.esp");
    view.read_with(cx, |view, _| {
        assert_eq!(shown(view), ["0:Leather", "0:KwLeather", "2:Glass"])
    });
    step(&view, cx, |view, _, _| view.toggle("source.esp"));
    view.read_with(cx, |view, _| {
        assert_eq!(shown(view), ["2:Glass"]);
        assert_eq!(view.view.others.len(), 1);
    });
}

#[gpui::test]
fn closing_asks_which_changed_plugins_to_save(cx: &mut gpui::TestAppContext) {
    use super::unsaved::UnsavedAction;
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"ARMO", 0x800, &sub(b"EDID", b"IronBody\0")));
    let names = ["source.esp", "second.esp", "third.esp"];
    for name in names {
        fs::write(dir.path().join(name), &bytes).unwrap();
    }
    let read = |name: &str| fs::read(dir.path().join(name)).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut view = blank(dir.path());
            for name in &names[1..] {
                let mut plugin = view.plugins[0].clone();
                plugin.name = name.to_string();
                view.plugins.push(plugin);
            }
            view.targets = names.map(String::from).to_vec();
            view.with_search(window, cx)
        });
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    cx.update(|window, cx| install_draft_close_guard(window, cx, view.clone()));
    assert!(cx.simulate_close());
    for name in names {
        step(&view, cx, |view, _, cx| view.inspect_named(name.into(), cx));
        let at = view.read_with(cx, |view, _| {
            let types = &view.inspected.as_ref().unwrap().types;
            let kind = types.iter().position(|kind| kind.signature == *b"ARMO");
            kind.unwrap()
        });
        step(&view, cx, |view, _, cx| view.inspect_record(at, 0, cx));
        step(&view, cx, |view, window, cx| {
            view.select_field(0, window, cx)
        });
        step(&view, cx, |view, _, cx| {
            view.draft_text = "Edited".into();
            view.submit_value(cx);
        });
    }
    // A plugin that was only edited can be saved or dropped from its menu as well.
    step(&view, cx, |view, window, cx| {
        assert_eq!(view.changed_plugins(), names);
        view.open_plugin_menu("third.esp".into(), Default::default(), window);
        view.open_unsaved("third.esp".into(), UnsavedAction::Drop, window, cx);
    });
    step(&view, cx, |view, window, cx| view.drop_unsaved(window, cx));
    view.read_with(cx, |view, _| {
        assert_eq!(view.changed_plugins(), names[..2]);
        assert!(view.view.unsaved.is_none());
    });
    // The keyboard shortcut lists them all without any focus, and Escape goes back.
    step(&view, cx, |_, window, _| window.blur());
    cx.simulate_keystrokes("secondary-s");
    view.read_with(cx, |view, _| {
        let dialog = view.view.save.as_ref().unwrap();
        let rows: Vec<_> = dialog
            .rows
            .iter()
            .map(|row| (row.wanted, row.changes))
            .collect();
        assert_eq!((rows, dialog.closing), (vec![(true, 1), (true, 1)], false));
    });
    cx.simulate_keystrokes("escape");

    // Closing asks. One plugin cannot be saved, so the app stays open.
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    let mut other = bytes.clone();
    let last = other.len() - 2;
    other[last] = b'!';
    fs::write(dir.path().join("second.esp"), &other).unwrap();
    let local = || Some(base.path().as_os_str().to_owned());
    step(&view, cx, |view, window, cx| {
        assert!(view.view.save.as_ref().unwrap().closing);
        view.save_ticked(local(), window, cx);
        // Not while files are being written.
        assert!(!view.may_close(window, cx));
        view.close_save(window);
        view.toggle_save(0);
    });
    view.read_with(cx, |view, _| {
        assert!(saved_row(view, 0).is_ok() && saved_row(view, 1).is_err());
        assert_eq!(view.changed_plugins(), ["second.esp"]);
        assert_eq!(view.inspection.as_deref(), Some("1 saved, 1 not saved."));
    });
    assert!(
        read("source.esp")
            .windows(7)
            .any(|part| part == b"Edited\0")
    );
    assert_eq!(
        (read("second.esp"), read("third.esp")),
        (other, bytes.clone())
    );

    // The next try works, and then the window closes.
    fs::write(dir.path().join("second.esp"), &bytes).unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            // A saved row cannot be ticked again.
            view.toggle_save(0);
            assert!(view.view.save.as_ref().unwrap().rows[0].wanted);
            view.save_ticked(local(), window, cx);
        })
    });
    cx.run_until_parked();
    assert!(
        read("second.esp")
            .windows(7)
            .any(|part| part == b"Edited\0")
    );
    assert!(cx.windows().is_empty());
}

#[gpui::test]
fn a_backup_is_restored_from_the_plugin_menu(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"ARMO", 0x800, &sub(b"EDID", b"IronBody\0")));
    let path = dir.path().join("source.esp");
    fs::write(&path, &bytes).unwrap();
    let local = || Some(base.path().as_os_str().to_owned());
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| blank(dir.path()).with_search(window, cx));
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    let open = |cx: &mut gpui::VisualTestContext| {
        step(&view, cx, |view, window, cx| {
            view.open_plugin_menu("source.esp".into(), Default::default(), window);
            view.open_restore("source.esp".into(), local(), window, cx);
            assert!(view.view.plugin_menu.is_none());
        })
    };
    // Nothing was saved yet; Escape closes the window.
    open(cx);
    view.read_with(cx, |view, _| {
        let dialog = view.view.restore.as_ref().unwrap();
        assert!(dialog.backups.is_empty() && dialog.error.is_none());
    });
    cx.simulate_keystrokes("escape");
    step(&view, cx, |view, window, cx| {
        assert!(view.view.restore.is_none());
        view.open_restore("source.esp".into(), None, window, cx);
        let error = view.view.restore.as_ref().unwrap().error.clone();
        assert!(error.unwrap().contains("LOCALAPPDATA"));
        view.close_restore(window);
    });
    let rename = |cx: &mut gpui::VisualTestContext, name: &'static str| {
        step(&view, cx, |view, _, cx| {
            let types = &view.inspected.as_ref().unwrap().types;
            let kind = types.iter().position(|kind| kind.signature == *b"ARMO");
            view.inspect_record(kind.unwrap(), 0, cx)
        });
        step(&view, cx, |view, window, cx| {
            view.select_field(0, window, cx)
        });
        step(&view, cx, |view, _, cx| {
            view.draft_text = name.into();
            view.submit_value(cx);
        });
    };
    rename(cx, "Second");
    step(&view, cx, |view, window, cx| {
        view.open_save(None, false, window, cx);
        view.save_ticked(local(), window, cx);
    });
    step(&view, cx, |view, window, _| view.close_save(window));
    let saved = fs::read(&path).unwrap();
    assert_ne!(saved, bytes);

    // The newest backup is compared at once. Restoring replaces the later edit.
    rename(cx, "Third");
    open(cx);
    step(&view, cx, |view, _, cx| {
        let dialog = view.view.restore.as_ref().unwrap();
        let changes = &dialog.plan.as_ref().unwrap().changes;
        assert_eq!((changes.changed, changes.replaced_edits), (1, 1));
        view.restore_picked(cx);
    });
    view.read_with(cx, |view, _| {
        assert!(view.view.restore.is_none() && view.header_is_open());
        assert_eq!(view.changed_plugins(), ["source.esp"]);
        assert!(view.draft_workspace.is_empty());
        let steps = view.unsaved_steps("source.esp");
        assert!(steps[0].starts_with("Restored source.esp from the backup of 20"));
        assert!(steps[0].ends_with("(replaces 1 change)"), "{steps:?}");
    });
    assert_eq!(fs::read(&path).unwrap(), saved);
    // The same backup again would change nothing, which is said and refused.
    open(cx);
    step(&view, cx, |view, window, cx| {
        view.restore_picked(cx);
        let dialog = view.view.restore.as_ref().unwrap();
        assert!(dialog.plan.as_ref().unwrap().changes.identical);
        assert!(dialog.error.as_ref().unwrap().contains("the same"));
        view.close_restore(window);
    });
    step(&view, cx, |view, _, cx| view.history_step(false, cx));
    view.read_with(cx, |view, _| {
        assert!(view.unsaved_names().is_empty());
        assert_eq!(view.draft_workspace.edits()[0].value, "Third");
    });
    // A damaged backup is refused with a reason.
    let backups = base.path().join("SESPstudio").join("backups");
    let backup = fs::read_dir(backups).unwrap().next().unwrap().unwrap();
    fs::write(backup.path(), b"TES4").unwrap();
    open(cx);
    view.read_with(cx, |view, _| {
        let dialog = view.view.restore.as_ref().unwrap();
        assert!(dialog.plan.is_none());
        assert!(
            dialog
                .error
                .as_ref()
                .unwrap()
                .contains("Cannot use this backup")
        );
    });
}

#[gpui::test]
fn ai_access_is_off_until_allowed_and_only_lists_what_is_loaded(cx: &mut gpui::TestAppContext) {
    use sesp_ipc::{AskError, Reply, Request, ask};
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"ARMO", 0x800, &sub(b"EDID", b"IronBody\0")));
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    let local = || Some(base.path().as_os_str().to_owned());
    let list = || match ask(base.path(), Request::ListPlugins) {
        Ok(Reply::Plugins(list)) => Some(list),
        Err(AskError::NotRunning) => None,
        other => panic!("{other:?}"),
    };
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut view = blank(dir.path());
            let mut other = view.plugins[0].clone();
            other.name = "other.esp".into();
            view.plugins.push(other);
            view.with_search(window, cx)
        });
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    step(&view, cx, |view, window, cx| {
        view.open_ai_access(window, cx);
        view.toggle_ai_access(None, cx);
        let error = view.view.ai_dialog.as_ref().unwrap().error.clone();
        assert!(error.unwrap().contains("LOCALAPPDATA"));
        assert!(!view.ai_is_on());
    });
    assert_eq!(list(), None);
    step(&view, cx, |view, _, cx| view.toggle_ai_access(local(), cx));
    view.read_with(cx, |view, _| {
        assert!(view.ai_is_on());
        assert!(view.view.ai_dialog.as_ref().unwrap().error.is_none());
    });
    let nothing = list().unwrap();
    assert!(nothing.plugins.is_empty() && nothing.shown.is_none());
    assert_eq!(nothing.not_loaded, 2);
    cx.simulate_keystrokes("escape");
    // It follows what the app shows, unsaved changes included.
    step(&view, cx, |view, _, cx| {
        assert!(view.view.ai_dialog.is_none());
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
    });
    step(&view, cx, |view, _, cx| {
        let types = &view.inspected.as_ref().unwrap().types;
        let kind = types.iter().position(|kind| kind.signature == *b"ARMO");
        view.inspect_record(kind.unwrap(), 0, cx)
    });
    step(&view, cx, |view, window, cx| {
        view.select_field(0, window, cx)
    });
    step(&view, cx, |view, _, cx| {
        view.draft_text = "Edited".into();
        view.submit_value(cx);
    });
    let loaded = list().unwrap();
    assert_eq!(loaded.shown.as_deref(), Some("source.esp"));
    assert_eq!((loaded.plugins.len(), loaded.not_loaded), (1, 1));
    let plugin = &loaded.plugins[0];
    assert_eq!(plugin.name, "source.esp");
    assert!(plugin.selected && !plugin.is_new);
    assert_eq!(plugin.unsaved_changes, 1);
    let shown = loaded.shown_record.unwrap();
    assert_eq!(
        (shown.form_id.as_str(), shown.r#type.as_str()),
        ("00000800", "ARMO")
    );
    // Records are read with the change, and nothing outside the loaded plugins is.
    let data = |request| match ask(base.path(), request).unwrap() {
        Reply::Data(data) => data,
        other => panic!("{other:?}"),
    };
    let search = |text: &str, plugin: Option<&str>| Request::SearchRecords {
        text: text.into(),
        plugin: plugin.map(String::from),
        record_type: None,
        limit: 10,
        offset: 0,
    };
    assert_eq!(
        data(search("edit", None))["records"][0]["form_id"],
        "00000800"
    );
    let read = data(Request::ReadRecord {
        plugin: "source.esp".into(),
        form_id: "800".into(),
    });
    assert_eq!(read["fields"][0]["value"], "Edited");
    assert_eq!(read["fields"][0]["saved_value"], "IronBody");
    let contents = data(Request::PluginContents {
        plugin: "source.esp".into(),
    });
    assert_eq!(contents["record_types"][0]["type"], "ARMO");
    let users = data(Request::FindReferences {
        plugin: "source.esp".into(),
        form_id: "800".into(),
    });
    assert_eq!(users["used_by"].as_array().unwrap().len(), 0);
    let refused = ask(base.path(), search("edit", Some("other.esp"))).unwrap();
    assert!(matches!(refused, Reply::Error(text) if text.contains("not loaded")));
    // The setup text can be only the entry.
    step(&view, cx, |view, window, cx| {
        view.open_ai_access(window, cx);
        view.view.ai_dialog.as_mut().unwrap().entry_only = true;
    });
    step(&view, cx, |view, window, _| view.close_ai_access(window));
    // Turning it off, or closing the app, ends it at once.
    step(&view, cx, |view, _, cx| view.toggle_ai_access(local(), cx));
    assert_eq!(list(), None);
    // Another window that has it on is not replaced.
    let other = sesp_ipc::Server::start(base.path(), |_| Reply::Plugins(Default::default()));
    step(&view, cx, |view, window, cx| {
        view.open_ai_access(window, cx);
        view.toggle_ai_access(local(), cx);
        let error = view.view.ai_dialog.as_ref().unwrap().error.clone();
        assert!(error.unwrap().contains("another SESPstudio window"));
        assert!(!view.ai_is_on());
        view.close_ai_access(window);
    });
    drop(other);
    step(&view, cx, |view, _, cx| view.toggle_ai_access(local(), cx));
    assert!(list().is_some());
    cx.update(|_, cx| cx.quit());
    step(&view, cx, |view, _, _| view.view.ai = None);
    assert_eq!(list(), None);
}

#[gpui::test]
fn suggested_changes_wait_until_the_user_approves_them(cx: &mut gpui::TestAppContext) {
    use sesp_ipc::{Action, LinkedRecord, Reply, Request, SuggestedChange, ask};
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let mut data = 25i32.to_le_bytes().to_vec();
    data.extend(4f32.to_le_bytes());
    let mut body = sub(b"EDID", b"IronBody\0");
    body.extend(sub(b"DATA", &data));
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"ARMO", 0x800, &body));
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| blank(dir.path()).with_search(window, cx));
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
        view.toggle_ai_access(Some(base.path().as_os_str().to_owned()), cx);
    });
    let one = |field: &str, part: Option<&str>, value: &str| SuggestedChange {
        plugin: "source.esp".into(),
        form_id: "800".into(),
        field: field.into(),
        number: None,
        entry: None,
        part: part.map(Into::into),
        action: Action::Set,
        value: Some(value.into()),
        record: None,
    };
    let suggest = |changes| {
        let reason = "Lighter armor".into();
        ask(base.path(), Request::SuggestChanges { reason, changes }).unwrap()
    };
    let states = || match ask(base.path(), Request::ListSuggestions).unwrap() {
        Reply::Data(list) => {
            let items = list["suggestions"].as_array().unwrap().iter();
            items
                .map(|it| it["state"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        }
        other => panic!("{other:?}"),
    };
    // What cannot be meant is refused before anything is read.
    let link = || {
        Some(LinkedRecord {
            plugin: "source.esp".into(),
            form_id: "800".into(),
        })
    };
    for (action, value, record) in [
        (Action::Set, None, None),
        (Action::Set, Some("1".to_owned()), link()),
        (Action::Add, Some("1".to_owned()), None),
        (Action::Add, None, link()),
        (Action::Remove, None, link()),
        (Action::Set, None, link()),
    ] {
        let wrong = SuggestedChange {
            action,
            value,
            record,
            ..one("DATA", Some("Weight"), "")
        };
        let answer = suggest(vec![one("EDID", None, "A"), wrong]);
        assert!(matches!(&answer, Reply::Error(text) if text.contains("change 2")));
    }
    assert!(states().is_empty());
    let answer = suggest(vec![
        one("DATA", Some("Weight"), "2"),
        one("DATA", Some("Value"), "30"),
        one("EDID", None, "LightBody"),
    ]);
    assert!(matches!(&answer, Reply::Data(data) if data["ids"].as_array().unwrap().len() == 3));

    step(&view, cx, |view, window, cx| {
        assert!(view.draft_workspace.is_empty());
        assert!(view.review_badge(cx).is_some());
        view.open_review(window, cx);
    });
    // Later is a decision too: closing keeps them.
    cx.simulate_keystrokes("escape");
    step(&view, cx, |view, window, cx| {
        assert!(view.view.review.is_none());
        view.open_review(window, cx);
        view.reject_suggestions(&[2]);
        let waiting: Vec<_> = view.view.suggestions.lock().waiting().cloned().collect();
        assert_eq!(waiting.len(), 2);
        view.approve_suggestions(waiting, cx);
        // Nothing can be decided while the changes are checked.
        view.reject_suggestions(&[3]);
    });
    assert_eq!(states(), ["approved", "rejected", "approved"]);
    step(&view, cx, |view, _, cx| {
        assert_eq!(view.draft_workspace.len(), 2);
        assert!(view.review_badge(cx).is_none());
        assert!(view.inspection.as_ref().unwrap().contains("not saved yet"));
        view.history_step(false, cx);
        assert_eq!(view.draft_workspace.len(), 1);
    });
    // Approving did not touch the file.
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);

    // A plugin that is no longer readable: the suggestion stays, with the reason.
    suggest(vec![one("DATA", Some("Value"), "31")]);
    fs::write(dir.path().join("source.esp"), b"broken").unwrap();
    step(&view, cx, |view, _, cx| {
        let waiting = view.view.suggestions.lock().waiting().cloned().collect();
        view.approve_suggestions(waiting, cx);
    });
    step(&view, cx, |view, window, _| {
        let waiting: Vec<_> = view.view.suggestions.lock().waiting().cloned().collect();
        assert!(waiting[0].problem.is_some());
        view.close_review(window);
        // Another Data directory: the suggestions were not made for it.
        view.data_root = Some(base.path().into());
    });
    assert!(states().is_empty());
}

#[gpui::test]
fn plugins_of_the_game_can_be_read_but_not_changed(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = record(b"TES4", 0, &[]);
    bytes.extend(record(b"ARMO", 0x800, &sub(b"EDID", b"IronBody\0")));
    fs::write(dir.path().join("Update.esm"), &bytes).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut view = blank(dir.path());
            view.plugins[0].name = "Update.esm".into();
            view.with_search(window, cx)
        });
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    step(&view, cx, |view, _, cx| {
        view.toggle("Update.esm");
        view.inspect_named("Update.esm".into(), cx);
    });
    step(&view, cx, |view, _, cx| {
        let types = &view.inspected.as_ref().unwrap().types;
        let kind = types.iter().position(|kind| kind.signature == *b"ARMO");
        view.inspect_record(kind.unwrap(), 0, cx)
    });
    step(&view, cx, |view, window, cx| {
        assert!(view.game_file_is_open());
        let details = view.details.clone().unwrap();
        assert!(view.row_targets(0, &details, true).is_empty());
        view.select_field(0, window, cx);
        assert!(!view.needs_panel());
    });
    // Even a change that gets past the window is refused.
    step(&view, cx, |view, _, cx| {
        view.draft_text = "Edited".into();
        view.submit_value(cx);
    });
    step(&view, cx, |view, window, cx| {
        assert!(view.draft_workspace.is_empty());
        let status = view.inspection.clone().unwrap();
        assert!(status.contains("belongs to the game"), "{status}");
        view.open_plugin_menu("Update.esm".into(), Default::default(), window);
        assert!(view.plugin_menu(cx).is_some());
        // Its records can be copied, but not into itself.
        let types = &view.inspected.as_ref().unwrap().types;
        let kind = types.iter().position(|kind| kind.signature == *b"ARMO");
        view.open_copy(&[(kind.unwrap(), 0)], window, cx);
        let copy = view.view.copy.as_ref().unwrap();
        assert!(copy.place == super::CopyPlace::Existing);
    });
}

#[gpui::test]
fn suggested_copies_are_made_in_order_and_undone(cx: &mut gpui::TestAppContext) {
    use sesp_ipc::{Action, Reply, Request, SuggestedChange, SuggestedCopy, ask};
    cx.update(gpui_component::init);
    let dir = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let mut body = sub(b"EDID", b"Skin\0");
    body.extend(sub(b"TX00", b"a\\skin.dds\0"));
    let texture = record(b"TXST", 0x800, &body);
    let mut values = 1.7f32.to_le_bytes().to_vec();
    values.extend(2u32.to_le_bytes());
    values.extend(0x900u32.to_le_bytes());
    let mut bytes = record(b"TES4", 0, &sub(b"HEDR", &values));
    bytes.extend(b"GRUP");
    bytes.extend((texture.len() as u32 + 24).to_le_bytes());
    bytes.extend(b"TXST");
    bytes.extend([0; 12]);
    bytes.extend(&texture);
    fs::write(dir.path().join("source.esp"), &bytes).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| blank(dir.path()).with_search(window, cx));
        gpui_component::Root::new(view, window, cx)
    });
    let view = view.read_with(cx, |root, _| {
        root.view().clone().downcast::<ProofOfConcept>().unwrap()
    });
    step(&view, cx, |view, _, cx| {
        view.toggle("source.esp");
        view.inspect_named("source.esp".into(), cx);
        view.toggle_ai_access(Some(base.path().as_os_str().to_owned()), cx);
    });
    let copy = |name: &str, into: &str, new_plugin| {
        let copy = SuggestedCopy {
            from: "source.esp".into(),
            records: vec![("800".into(), Some(name.into()))],
            into: into.into(),
            new_plugin,
            light: true,
            overrides: false,
        };
        let reason = "A red one".into();
        ask(base.path(), Request::SuggestCopy { reason, copy }).unwrap()
    };
    let path = SuggestedChange {
        plugin: "source.esp".into(),
        form_id: "800".into(),
        field: "TX00".into(),
        number: None,
        entry: None,
        part: None,
        action: Action::Set,
        value: Some("a\\other.dds".into()),
        record: None,
    };
    let taken = copy("Skin", "red.esp", true);
    assert!(matches!(&taken, Reply::Error(text) if text.contains("already exists")));
    let change = Request::SuggestChanges {
        reason: "Another file".into(),
        changes: vec![path],
    };
    assert!(matches!(ask(base.path(), change), Ok(Reply::Data(_))));
    for (name, into, new_plugin) in [
        ("SkinRed", "red.esp", true),
        ("SkinBlue", "source.esp", false),
        ("SkinGreen", "source.esp", false),
        // Only one of these can make the file.
        ("SkinGold", "gold.esp", true),
        ("SkinGray", "gold.esp", true),
    ] {
        let answer = copy(name, into, new_plugin);
        assert!(matches!(answer, Reply::Data(_)), "{answer:?}");
    }
    let waiting = |view: &ProofOfConcept| -> Vec<_> {
        view.view.suggestions.lock().waiting().cloned().collect()
    };
    step(&view, cx, |view, window, cx| {
        view.open_review(window, cx);
        assert_eq!(waiting(view).len(), 6);
    });
    step(&view, cx, |view, _, cx| {
        view.approve_suggestions(waiting(view), cx)
    });
    step(&view, cx, |view, window, _| {
        // The second one for a new file that exists by now is left, with the reason.
        let left = waiting(view);
        assert_eq!(left.len(), 1, "{:?}", view.inspection);
        assert!(left[0].problem.as_ref().unwrap().contains("already"));
        view.reject_suggestions(&[left[0].id]);
        let listed: Vec<_> = view.plugins.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(listed, ["source.esp", "gold.esp", "red.esp"]);
        assert_eq!(view.draft_workspace.history().len(), 5);
        view.close_review(window);
    });
    assert!(!dir.path().join("red.esp").exists());
    assert_eq!(fs::read(dir.path().join("source.esp")).unwrap(), bytes);
    for _ in 0..5 {
        step(&view, cx, |view, _, cx| view.history_step(false, cx));
    }
    step(&view, cx, |view, _, _| {
        assert_eq!(view.plugins.len(), 1);
        assert!(!view.has_unsaved_work());
    });

    // A copy that no longer fits stays, with the reason.
    copy("SkinRed", "red.esp", true);
    fs::write(dir.path().join("red.esp"), b"mine").unwrap();
    step(&view, cx, |view, _, cx| {
        view.approve_suggestions(waiting(view), cx)
    });
    step(&view, cx, |view, window, cx| {
        assert!(waiting(view)[0].problem.is_some());
        view.open_review(window, cx);
    });
    assert_eq!(fs::read(dir.path().join("red.esp")).unwrap(), b"mine");
}

#[test]
fn listed_changes_keep_korean_quotes_and_paths_readable() {
    let text = "철 투구 \"Iron\" textures\\baku\\a.dds";
    assert_eq!(crate::escaped_draft_text(text), text);
    assert_eq!(
        crate::escaped_draft_text("a\nb\tc\u{202E}d"),
        "a\\nb\\tc\\u{202e}d"
    );
}

/// A box added without being listed here keeps its hint in the old language.
#[test]
fn every_hint_is_set_again_with_the_language() {
    let made = include_str!("../main.rs")
        .matches(".placeholder(tr!(")
        .count();
    let source = include_str!("developer.rs");
    let list = &source[source.find("let boxes = [").unwrap()..];
    let list = &list[..list.find("];").unwrap()];
    assert_eq!(list.matches("&self.").count(), made);
}
