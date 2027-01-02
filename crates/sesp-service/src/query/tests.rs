use super::*;
use crate::{
    draft::{DraftSource, DraftWorkspace, read_editor_id},
    draft_export::{
        CopyItem, CopyTarget, check_for_session, prepare_records_copy, prepare_records_override,
    },
};
use std::fs;

fn sub(signature: &[u8; 4], value: &[u8]) -> Vec<u8> {
    let mut out = signature.to_vec();
    out.extend((value.len() as u16).to_le_bytes());
    out.extend(value);
    out
}

fn link_to(signature: &[u8; 4], raw: u32) -> Vec<u8> {
    sub(signature, &raw.to_le_bytes())
}

fn record(signature: &[u8; 4], flags: u32, id: u32, fields: &[Vec<u8>]) -> Vec<u8> {
    let payload = fields.concat();
    let mut out = signature.to_vec();
    out.extend((payload.len() as u32).to_le_bytes());
    out.extend(flags.to_le_bytes());
    out.extend(id.to_le_bytes());
    out.extend([0; 4]);
    out.extend(44u16.to_le_bytes());
    out.extend([0; 2]);
    out.extend(payload);
    out
}

fn plugin(flags: u32, masters: &[&str], groups: &[(&[u8; 4], Vec<Vec<u8>>)]) -> Vec<u8> {
    let count: usize = groups.iter().map(|group| group.1.len() + 1).sum();
    let mut values = 1.7f32.to_le_bytes().to_vec();
    values.extend((count as u32).to_le_bytes());
    values.extend(0x900u32.to_le_bytes());
    let mut header = vec![sub(b"HEDR", &values)];
    for master in masters {
        header.push(sub(b"MAST", format!("{master}\0").as_bytes()));
        header.push(sub(b"DATA", &[0; 8]));
    }
    let mut out = record(b"TES4", flags, 0, &header);
    for (signature, records) in groups {
        let body = records.concat();
        out.extend(b"GRUP");
        out.extend((body.len() as u32 + 24).to_le_bytes());
        out.extend(*signature);
        out.extend([0; 12]);
        out.extend(body);
    }
    out
}

fn named(id: &str) -> Vec<u8> {
    sub(b"EDID", format!("{id}\0").as_bytes())
}

pub(super) struct Open {
    _dir: tempfile::TempDir,
    pub(super) view: View,
    pub(super) work: DraftWorkspace,
    pub(super) reader: Reader,
    pub(super) go: AtomicBool,
}

/// `outfit.esp` has an armor with its addon and textures, a keyword and race from
/// `base.esm`, and an outfit that uses the armor. `patch.esp` overrides the armor.
pub(super) fn open() -> Open {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Data");
    fs::create_dir_all(root.join("textures").join("outfit")).unwrap();
    fs::write(root.join("textures").join("outfit").join("body.dds"), b"").unwrap();
    let base = plugin(
        0x81,
        &[],
        &[
            (
                b"KYWD",
                vec![record(b"KYWD", 0, 0x900, &[named("ArmorLight")])],
            ),
            (
                b"RACE",
                vec![record(
                    b"RACE",
                    0,
                    0x19,
                    &[named("DefaultRace"), link_to(b"FULL", 7)],
                )],
            ),
            (
                b"ARMA",
                vec![record(b"ARMA", 0, 0x950, &[named("SpareAddon")])],
            ),
        ],
    );
    fs::write(root.join("base.esm"), base).unwrap();
    let mut textures = 1u32.to_le_bytes().to_vec();
    textures.extend(4u32.to_le_bytes());
    textures.extend(b"Body");
    textures.extend(0x0100_0800u32.to_le_bytes());
    textures.extend(3i32.to_le_bytes());
    let mut keywords = 0x900u32.to_le_bytes().to_vec();
    keywords.extend(0x999u32.to_le_bytes());
    let mut data = 25i32.to_le_bytes().to_vec();
    data.extend(0.1f32.to_le_bytes());
    let armor = |extra: &[Vec<u8>]| {
        let mut fields = vec![
            named("Body"),
            sub(b"FULL", "밤의 갑옷\0".as_bytes()),
            link_to(b"RNAM", 0x19),
            link_to(b"KSIZ", 2),
            sub(b"KWDA", &keywords),
            link_to(b"MODL", 0x0100_0801),
            sub(b"DATA", &data),
        ];
        fields.extend_from_slice(extra);
        record(b"ARMO", 0, 0x0100_0802, &fields)
    };
    let outfit = plugin(
        0x200,
        &["base.esm"],
        &[
            (
                b"TXST",
                vec![record(
                    b"TXST",
                    0,
                    0x0100_0800,
                    &[
                        named("Skin"),
                        sub(b"TX00", b"outfit\\body.dds\0"),
                        sub(b"TX01", b"outfit\\body_n.dds\0"),
                        sub(b"DNAM", &[1, 0]),
                    ],
                )],
            ),
            (b"ARMO", vec![armor(&[sub(b"ZZZZ", &[1, 0xAB])])]),
            (
                b"ARMA",
                vec![record(
                    b"ARMA",
                    0x20,
                    0x0100_0801,
                    &[
                        named("BodyAddon"),
                        link_to(b"RNAM", 0x0500_0019),
                        sub(b"MOD3", b"outfit\\body.nif\0"),
                        sub(b"MO3S", &textures),
                    ],
                )],
            ),
            (
                b"OTFT",
                vec![record(
                    b"OTFT",
                    0,
                    0x0100_0803,
                    &[named("Night"), link_to(b"INAM", 0x0100_0802)],
                )],
            ),
            (
                b"REFR",
                vec![record(b"REFR", 0, 0x0100_0804, &[named("BodyPlaced")])],
            ),
        ],
    );
    fs::write(root.join("outfit.esp"), outfit).unwrap();
    let patch = plugin(
        0,
        &["base.esm", "outfit.esp"],
        &[(b"ARMO", vec![armor(&[])])],
    );
    fs::write(root.join("patch.esp"), patch).unwrap();
    fs::write(root.join("hidden.esp"), plugin(0, &[], &[])).unwrap();
    let plugins = ["base.esm", "outfit.esp", "patch.esp"];
    Open {
        view: View {
            root,
            plugins: plugins.map(String::from).to_vec(),
            edits: SessionEdits::default(),
        },
        _dir: dir,
        work: DraftWorkspace::default(),
        reader: Reader::default(),
        go: AtomicBool::new(false),
    }
}

impl Open {
    fn search(&self, text: &str, change: impl Fn(&mut RecordQuery)) -> io::Result<FoundRecords> {
        let mut query = RecordQuery {
            text: text.into(),
            limit: 50,
            ..RecordQuery::default()
        };
        change(&mut query);
        self.reader.search(&self.view, &query, &self.go)
    }
    fn found(&self, text: &str, change: impl Fn(&mut RecordQuery)) -> Vec<String> {
        let found = self.search(text, change).unwrap();
        assert_eq!(found.total, found.records.len() + found.offset);
        let records = found.records.iter();
        records
            .map(|it| format!("{} {}", it.plugin, it.form_id))
            .collect()
    }
    pub(super) fn read(&self, plugin: &str, form_id: &str) -> Value {
        let record = self
            .reader
            .read_record(&self.view, plugin, form_id, &self.go);
        record.unwrap()
    }
    pub(super) fn source(&self, plugin: &str, form_id: &str) -> DraftSource {
        let (catalog, at) = self
            .reader
            .record(&self.view, plugin, form_id, &self.go)
            .unwrap();
        DraftSource {
            plugin: catalog.plugin.clone(),
            signature: catalog.index.types[at.0].signature,
            location: catalog.location(at).clone(),
        }
    }
    pub(super) fn rename(&mut self, plugin: &str, form_id: &str, name: &str) {
        let source = self.source(plugin, form_id);
        let snapshot = read_editor_id(&self.view.root, &source, &self.go).unwrap();
        let proposal = self.work.propose(snapshot.clone(), name.into()).unwrap();
        self.work.apply(&proposal, &snapshot).unwrap();
        self.view.edits = self.work.session_edits().unwrap();
    }
}

/// The value of the first field with this signature.
pub(super) fn value<'a>(record: &'a Value, signature: &str) -> &'a Value {
    &field(record, signature)["value"]
}
pub(super) fn field<'a>(record: &'a Value, signature: &str) -> &'a Value {
    let mut fields = record["fields"].as_array().unwrap().iter();
    fields
        .find(|field| field["field"] == signature)
        .unwrap_or_else(|| panic!("{signature} in {record}"))
}

#[test]
fn names_in_string_files_are_read_searched_and_shown() {
    let open = open();
    let text = "북방인\0".as_bytes();
    let table = [
        &1u32.to_le_bytes()[..],
        &(text.len() as u32).to_le_bytes(),
        &7u32.to_le_bytes(),
        &0u32.to_le_bytes(),
        text,
    ]
    .concat();
    fs::create_dir(open.view.root.join("Strings")).unwrap();
    fs::write(open.view.root.join("Strings/base_english.strings"), table).unwrap();
    let found = open.search("북방", |_| {}).unwrap();
    assert_eq!(found.records[0].name.as_deref(), Some("북방인"));
    assert!(!found.notes.iter().any(|note| note.contains("string files")));
    assert_eq!(value(&open.read("base.esm", "19"), "FULL"), "북방인");
}

#[test]
fn searches_names_ids_and_types_in_loaded_plugins() {
    let open = open();
    let any = |_: &mut RecordQuery| {};
    // The whole EditorID comes before names that only start with the text.
    assert_eq!(
        open.found("body", any),
        [
            "outfit.esp 01000802",
            "patch.esp 01000802",
            "outfit.esp 01000801"
        ]
    );
    assert_eq!(open.found("밤의", any).len(), 2);
    let first = open.search("body", |it| it.limit = 1).unwrap();
    assert_eq!((first.total, first.records.len()), (3, 1));
    assert_eq!(first.records[0].name.as_deref(), Some("밤의 갑옷"));
    assert_eq!(first.records[0].overrides, None);
    assert!(first.notes.iter().any(|note| note.contains("base.esm")));
    assert!(
        first
            .notes
            .iter()
            .any(|note| note.contains("Placed objects"))
    );
    let second = open.search("body", |it| it.offset = 1).unwrap();
    assert_eq!(second.records[0].overrides.as_deref(), Some("outfit.esp"));
    // Placed objects are only read when they are asked for.
    let placed = |it: &mut RecordQuery| it.record_type = Some("refr".into());
    assert_eq!(open.found("body", placed), ["outfit.esp 01000804"]);

    // A short FormID is an object in any plugin, a long one is exact.
    assert_eq!(open.found("0x802", any).len(), 2);
    assert_eq!(open.found("01000804", any), ["outfit.esp 01000804"]);
    let patch = |it: &mut RecordQuery| it.plugin = Some("PATCH.esp".into());
    assert_eq!(open.found("body", patch), ["patch.esp 01000802"]);
    let armor = |it: &mut RecordQuery| it.record_type = Some("armo".into());
    assert_eq!(open.found("", armor).len(), 2);
    assert!(open.found("nothing here", any).is_empty());

    let wrong = |text: &str, change: fn(&mut RecordQuery)| {
        let error = open.search(text, change).unwrap_err();
        error.to_string()
    };
    assert!(wrong("", |_| {}).contains("give a text"));
    assert!(wrong(&"x".repeat(200), |_| {}).contains("too long"));
    assert!(wrong("a", |it| it.record_type = Some("ARMOR".into())).contains("four letters"));
    // Only what is loaded can be read.
    let hidden = wrong("a", |it| it.plugin = Some("hidden.esp".into()));
    assert!(hidden.contains("not loaded") && hidden.contains("patch.esp"));
    assert!(wrong("a", |it| it.plugin = Some("../base.esm".into())).contains("not loaded"));
    open.go.store(true, std::sync::atomic::Ordering::Relaxed);
    let stopped = Reader::default().search(
        &open.view,
        &RecordQuery {
            text: "body".into(),
            ..RecordQuery::default()
        },
        &open.go,
    );
    assert_eq!(stopped.unwrap_err().kind(), io::ErrorKind::Interrupted);
}

#[test]
fn a_plugin_that_cannot_be_read_does_not_hide_the_others() {
    let mut open = open();
    fs::write(open.view.root.join("broken.esp"), b"TES4").unwrap();
    open.view.plugins.push("broken.esp".into());
    let found = open.search("night", |_| {}).unwrap();
    assert_eq!(found.records.len(), 1);
    assert!(found.notes[0].contains("broken.esp could not be read"));
}

#[test]
fn reads_fields_links_and_files() {
    let open = open();
    let armor = open.read("OUTFIT.esp", "01000802");
    assert_eq!(
        (&armor["type"], &armor["type_name"]),
        (&json!("ARMO"), &json!("Armor"))
    );
    assert_eq!(value(&armor, "FULL"), "밤의 갑옷");
    assert_eq!(field(&armor, "RNAM")["label"], "Race");
    let race = value(&armor, "RNAM");
    assert_eq!(race["plugin"], "base.esm");
    assert_eq!(race["form_id"], "00000019");
    assert_eq!(race["editor_id"], "DefaultRace");
    assert!(race["name"].as_str().unwrap().contains("00000007"));
    let keywords = value(&armor, "KWDA").as_array().unwrap();
    assert_eq!(keywords[0]["editor_id"], "ArmorLight");
    assert_eq!(keywords[1]["problem"], "no such record");
    // Written like people write it, not with the noise of a 32-bit number.
    let data = value(&armor, "DATA").as_object().unwrap();
    assert!(data.values().any(|it| *it == json!(25)), "{data:?}");
    assert!(data.values().any(|it| *it == json!(0.1)), "{data:?}");
    let unknown = value(&armor, "ZZZZ");
    assert_eq!(
        unknown,
        &json!({"not_decoded_bytes": 2, "starts_with": "01 AB"})
    );
    assert_eq!(
        armor["also_in"],
        json!([{"plugin": "patch.esp", "form_id": "01000802"}])
    );
    let changed = armor["fields"].as_array().unwrap().iter();
    assert_eq!(changed.filter(|it| it.get("changed").is_some()).count(), 0);

    // A link can be asked for as it is given, also without the plugin's own slot.
    let addon = value(&armor, "MODL");
    let addon = open.read(
        addon["plugin"].as_str().unwrap(),
        addon["form_id"].as_str().unwrap(),
    );
    assert_eq!(addon, open.read("outfit.esp", "801"));
    assert_eq!(addon["flags"], json!(["Deleted"]));
    assert!(
        value(&addon, "RNAM")["problem"]
            .as_str()
            .unwrap()
            .contains("master")
    );
    assert!(
        field(&addon, "MOD3")["file"]
            .as_str()
            .unwrap()
            .contains("BSA")
    );
    let entry = &value(&addon, "MO3S")[0];
    assert_eq!(
        (&entry["3d_name"], &entry["3d_index"]),
        (&json!("Body"), &json!(3))
    );
    assert_eq!(entry["texture_set"]["editor_id"], "Skin");
    let skin = open.read("outfit.esp", "01000800");
    assert_eq!(field(&skin, "TX00")["file"], "found");
    assert!(
        field(&skin, "TX01")["file"]
            .as_str()
            .unwrap()
            .contains("not found")
    );
    let race = open.read("base.esm", "19");
    assert_eq!(value(&race, "FULL"), &json!({"string_file_id": "00000007"}));
    let night = open.read("outfit.esp", "01000803");
    assert_eq!(value(&night, "INAM")["links"][0]["editor_id"], "Body");

    let error = open
        .reader
        .read_record(&open.view, "outfit.esp", "123456", &open.go);
    assert!(error.unwrap_err().to_string().contains("start with 01"));
    for wrong in ["", "body", "123456789"] {
        assert!(
            open.reader
                .read_record(&open.view, "outfit.esp", wrong, &open.go)
                .is_err()
        );
    }
}

#[test]
fn describes_a_plugin() {
    let open = open();
    let about = open
        .reader
        .plugin_contents(&open.view, "outfit.esp", &open.go)
        .unwrap();
    assert_eq!(about["masters"], json!(["base.esm"]));
    assert_eq!(
        (&about["light_flag"], &about["master_flag"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(about["own_form_ids_start_with"], "01");
    let types = about["record_types"].as_array().unwrap();
    assert_eq!(types.len(), 5);
    assert!(types.contains(&json!({"type": "ARMO", "type_name": "Armor", "records": 1})));
}

#[test]
fn unsaved_edits_are_read_and_marked() {
    let mut open = open();
    let file = fs::read(open.view.root.join("outfit.esp")).unwrap();
    assert_eq!(open.found("body", |_| {}).len(), 3);
    open.rename("outfit.esp", "01000802", "MuchLongerName");
    // Found by the new name only, and the records behind it are still read right.
    let armor = |it: &mut RecordQuery| it.record_type = Some("ARMO".into());
    assert_eq!(open.found("muchlonger", armor), ["outfit.esp 01000802"]);
    assert_eq!(open.found("body", armor), ["patch.esp 01000802"]);
    let record = open.read("outfit.esp", "01000802");
    let name = field(&record, "EDID");
    assert_eq!(
        (&name["value"], &name["changed"]),
        (&json!("MuchLongerName"), &json!(true))
    );
    assert_eq!(name["saved_value"], "Body");
    assert!(field(&record, "DATA").get("changed").is_none());
    assert_eq!(open.read("outfit.esp", "01000803")["editor_id"], "Night");
    let outfit = open.read("outfit.esp", "01000803");
    assert_eq!(
        value(&outfit, "INAM")["links"][0]["editor_id"],
        "MuchLongerName"
    );
    assert_eq!(fs::read(open.view.root.join("outfit.esp")).unwrap(), file);
    // Undone, everything is as in the file again.
    assert!(open.work.undo().unwrap());
    open.view.edits = open.work.session_edits().unwrap();
    assert_eq!(open.read("outfit.esp", "01000802")["editor_id"], "Body");
}

#[test]
fn copied_records_and_new_plugins_are_read_from_the_session() {
    let mut open = open();
    let root = open.view.root.clone();
    let edits = open.work.session_edits().unwrap();
    let item = CopyItem {
        source: open.source("outfit.esp", "01000802"),
        new_editor_id: "Body_Copy".into(),
    };
    let (plan, _) =
        prepare_records_copy(&root, &[item], &CopyTarget::Same, &edits, &open.go).unwrap();
    check_for_session(&root, &plan, &open.go).unwrap();
    open.work.apply_plan(&root, &plan, "copied".into()).unwrap();
    open.view.edits = open.work.session_edits().unwrap();
    let found = open.found("body_copy", |_| {});
    assert_eq!(found.len(), 1, "{found:?}");
    let copy = open.read("outfit.esp", found[0].rsplit(' ').next().unwrap());
    assert_eq!(copy["not_in_the_file_yet"], true);
    let original = open.read("outfit.esp", "01000802");
    assert!(original.get("not_in_the_file_yet").is_none());
    let mut fields = original["fields"].as_array().unwrap().iter();
    assert!(fields.all(|field| field.get("changed").is_none()));
    // Both armors use the addon now, in the session as well as in the patch.
    let users = open
        .reader
        .find_references(&open.view, "outfit.esp", "01000801", &open.go)
        .unwrap();
    assert_eq!(users["used_by"].as_array().unwrap().len(), 3, "{users}");
    assert_eq!(users["used_by"][0]["through"], json!(["Armature"]));

    let target = CopyTarget::New {
        name: "new.esp".into(),
        light: true,
    };
    let source = open.source("patch.esp", "01000802");
    let edits = open.work.session_edits().unwrap();
    let (plan, _) = prepare_records_override(&root, &[source], &target, &edits, &open.go).unwrap();
    check_for_session(&root, &plan, &open.go).unwrap();
    open.work.apply_plan(&root, &plan, "copied".into()).unwrap();
    open.view.edits = open.work.session_edits().unwrap();
    open.view.plugins.push("new.esp".into());
    let armor = |it: &mut RecordQuery| it.plugin = Some("new.esp".into());
    assert_eq!(open.found("body", armor).len(), 1);
    let new = open.search("body", armor).unwrap();
    let record = open.read("new.esp", &new.records[0].form_id);
    assert_eq!(record["not_in_the_file_yet"], true);
    assert_eq!(record["also_in"].as_array().unwrap().len(), 2);
    assert!(!root.join("new.esp").exists());
}

#[test]
fn a_file_that_was_replaced_is_read_again() {
    let mut open = open();
    assert_eq!(open.found("night", |_| {}).len(), 1);
    fs::write(
        open.view.root.join("outfit.esp"),
        plugin(0, &["base.esm"], &[]),
    )
    .unwrap();
    assert!(open.found("night", |_| {}).is_empty());
    // Unloaded plugins are forgotten.
    open.view.plugins = vec!["base.esm".into()];
    open.found("armorlight", |_| {});
    assert_eq!(lock(&open.reader.catalogs).len(), 1);
}

#[test]
fn long_texts_are_cut() {
    let long = text("가".repeat(MAX_TEXT + 1).as_bytes());
    assert!(long.as_str().unwrap().ends_with("가… (cut)"));
    assert_eq!(text(b"a\0b"), "a");
}

#[test]
fn types_that_are_only_shown_have_named_fields_and_links_but_no_edits() {
    let mut open = open();
    let mut data = 0x0100_0802u32.to_le_bytes().to_vec();
    data.extend(2u32.to_le_bytes());
    let ammo = record(
        b"AMMO",
        0,
        0x0100_0900,
        &[
            named("Arrow"),
            sub(b"OBND", &[0; 12]),
            sub(b"YNAM", &data[..4]),
        ],
    );
    let extra = plugin(0, &["base.esm"], &[(b"AMMO", vec![ammo])]);
    fs::write(open.view.root.join("extra.esp"), extra).unwrap();
    open.view.plugins.push("extra.esp".into());

    let shown = open.read("extra.esp", "01000900");
    assert_eq!(shown["type_name"], "Ammunition");
    assert_eq!(field(&shown, "OBND")["label"], "Object bounds");
    assert_eq!(value(&shown, "OBND")["X1"], 0);
    assert_eq!(value(&shown, "OBND")["partly_decoded"], true);
    assert_eq!(field(&shown, "YNAM")["label"], "Sound - Pick Up");
    let source = open.source("extra.esp", "01000900");
    for index in [1, 2] {
        let read = crate::draft::read_numeric(&open.view.root, &source, index, &open.go);
        assert!(read.is_err(), "{read:?}");
    }
}

#[test]
fn links_are_named_from_their_own_plugin_and_its_masters() {
    let dir = tempfile::tempdir().unwrap();
    let long = "a".repeat(200);
    let master = plugin(
        0x1,
        &[],
        &[(b"KYWD", vec![record(b"KYWD", 0, 0x900, &[named(&long)])])],
    );
    fs::write(dir.path().join("base.esm"), master).unwrap();
    let apple = record(
        b"MISC",
        0,
        0x0200_0801,
        &[named("Apple"), sub(b"FULL", b"Red apple\0")],
    );
    let source = plugin(0, &["base.esm", "gone.esm"], &[(b"MISC", vec![apple])]);
    fs::write(dir.path().join("mod.esp"), source).unwrap();
    let plugin = Plugin {
        name: "mod.esp".into(),
        masters: vec!["base.esm".into(), "gone.esm".into()],
        localized: false,
    };
    // In a master, its own, in a plugin that is not there, and nowhere.
    let raws = [0x900, 0x0200_0801, 0x0100_0800, 0x0200_0999, 0];
    let reader = Reader::default();
    let go = AtomicBool::new(false);
    let mut found = reader.link_labels(dir.path(), &plugin, &raws, &go).unwrap();
    found.sort_by_key(|(raw, _)| *raw);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].0, 0x900);
    assert_eq!(found[0].1.signature, *b"KYWD");
    let cut = found[0].1.editor_id.as_deref().unwrap();
    assert_eq!(cut.chars().count(), 129);
    assert_eq!(
        found[1],
        (
            0x0200_0801,
            LinkLabel {
                signature: *b"MISC",
                editor_id: Some("Apple".into()),
                name: Some("Red apple".into()),
            }
        )
    );
    let stop = AtomicBool::new(true);
    let stopped = Reader::default().link_labels(dir.path(), &plugin, &raws, &stop);
    assert_eq!(stopped.unwrap_err().kind(), io::ErrorKind::Interrupted);
}

#[test]
fn conditions_are_told_with_their_function_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let condition = |flags: u8, comparison: u32, function: u16, values: [u32; 4]| {
        let mut bytes = vec![flags, 0, 0, 0];
        bytes.extend(comparison.to_le_bytes());
        bytes.extend(function.to_le_bytes());
        bytes.extend([0, 0]);
        bytes.extend(values.into_iter().flat_map(u32::to_le_bytes));
        sub(b"CTDA", &bytes)
    };
    let fields = [
        named("Potion"),
        link_to(b"EFID", 0x800),
        condition(0x01, 1f32.to_bits(), 72, [0x801, 0, 0, 0]),
        condition(0x10, 0, 70, [1, 0, 2, 0x14]),
        condition(0x04, 0x801, 59, [0x801, 10, 0, 0]),
        condition(0x02, 0, 1, [3, 0, 0, 0]),
        condition(0, 0, 0xFFFF, [7, 0, 0, 0]),
        condition(0, 0, 576, [0, 0, 0, 0]),
    ];
    let source = plugin(
        0,
        &[],
        &[(b"ALCH", vec![record(b"ALCH", 0, 0x801, &fields)])],
    );
    fs::write(dir.path().join("mod.esp"), source).unwrap();
    let view = View {
        root: dir.path().to_owned(),
        plugins: vec!["mod.esp".into()],
        edits: SessionEdits::default(),
    };
    let go = AtomicBool::new(false);
    let found = Reader::default()
        .read_record(&view, "mod.esp", "00000801", &go)
        .unwrap();
    let fields = found["fields"].as_array().unwrap();
    let conditions: Vec<_> = fields
        .iter()
        .filter(|field| field["field"] == "CTDA")
        .map(|field| &field["value"])
        .collect();
    assert_eq!(conditions.len(), 6, "{found}");
    assert_eq!(conditions[0]["function"], "GetIsID");
    assert_eq!(conditions[0]["joined_to_next_by"], "OR");
    assert_eq!(conditions[0]["comparison"], 1.0);
    assert_eq!(conditions[0]["parameters"][0]["editor_id"], "Potion");
    assert_eq!(conditions[1]["parameters"][0], "Female");
    assert_eq!(conditions[1]["run_on"], "Reference");
    assert_eq!(conditions[1]["swap_subject_and_target"], true);
    assert!(conditions[1]["reference"].is_object(), "{found}");
    assert_eq!(conditions[2]["comparison"]["editor_id"], "Potion");
    assert_eq!(conditions[2]["parameters"][1], 10);
    assert_eq!(conditions[3]["parameters"][0], 3);
    assert_eq!(conditions[4]["function_number"], 0xFFFF);
    assert_eq!(conditions[4]["parameters"][0], "00000007");
}

#[test]
fn a_string_file_with_too_much_text_is_named_in_the_search_notes() {
    let open = open();
    // 1,025 IDs share one text of 32 KiB.
    let mut table = 1025u32.to_le_bytes().to_vec();
    table.extend(32_769u32.to_le_bytes());
    for id in 1..=1025u32 {
        table.extend(id.to_le_bytes());
        table.extend(0u32.to_le_bytes());
    }
    table.extend(vec![b'a'; 32 * 1024 + 1]);
    fs::create_dir(open.view.root.join("Strings")).unwrap();
    fs::write(open.view.root.join("Strings/base_english.strings"), table).unwrap();
    let found = open.search("북방", |_| {}).unwrap();
    let note = found
        .notes
        .iter()
        .find(|note| note.contains("too much text"));
    assert!(
        note.unwrap().contains("base_english.strings"),
        "{:?}",
        found.notes
    );
    assert!(
        !found
            .notes
            .iter()
            .any(|note| note.contains("are in string files"))
    );
}
