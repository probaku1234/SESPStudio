use super::super::tests::{Open, field, open, value};
use super::*;
use crate::draft::ListKind;
use crate::draft_export::{
    CopyTarget, SessionEdits, list_backups, prepare_master_cleanup, prepare_records_override,
    save_plugins,
};

const ARMOR: &str = "01000802";

fn at(plugin: &str, form_id: &str) -> RecordRef {
    RecordRef {
        plugin: plugin.into(),
        form_id: form_id.into(),
    }
}

fn set(form_id: &str, field: &str, part: Option<&str>, to: To) -> Change {
    Change {
        record: at("outfit.esp", form_id),
        field: field.into(),
        number: 1,
        entry: None,
        part: part.map(Into::into),
        to,
    }
}

fn text(value: &str) -> To {
    To::Value(value.into())
}

fn texture(entry: usize, part: &str, to: To) -> Change {
    Change {
        entry: Some(entry),
        ..set("01000801", "MO3S", Some(part), to)
    }
}

struct Suggesting {
    open: Open,
    checker: Checker,
}

fn start() -> Suggesting {
    Suggesting {
        open: open(),
        checker: Checker::default(),
    }
}

impl Suggesting {
    fn check(&self, changes: &[Change]) -> io::Result<Vec<Checked>> {
        self.checker.check(&self.open.view, changes, &self.open.go)
    }
    fn problem(&self, change: Change) -> String {
        self.check(&[change]).unwrap_err().to_string()
    }
    fn approve(&mut self, changes: &[Change], seen: &[Checked]) -> Vec<Result<(), Refused>> {
        let changes: Vec<_> = changes.iter().cloned().zip(seen.iter().cloned()).collect();
        let mut approved = self
            .checker
            .approve(&self.open.view, &changes, &self.open.go)
            .unwrap();
        let results = std::mem::take(&mut approved.results);
        self.open.work.apply_approved(approved).unwrap();
        self.open.view.edits = self.open.work.session_edits().unwrap();
        results
    }
}

#[test]
fn every_kind_of_value_is_checked_approved_and_undone() {
    let mut it = start();
    let changes = [
        set(ARMOR, "EDID", None, text("NightBody")),
        set(ARMOR, "DATA", Some("weight"), text("3.5")),
        set(ARMOR, "DATA", Some("Value"), text("70")),
        set("01000800", "TX00", None, text("outfit\\other.dds")),
        texture(1, "3d_name", text("Skin")),
        texture(1, "3d_index", text("4")),
        set(
            ARMOR,
            "KWDA",
            None,
            To::RemoveKeyword(at("base.esm", "00000900")),
        ),
    ];
    let seen = it.check(&changes).unwrap();
    let shown: Vec<_> = seen
        .iter()
        .map(|it| (it.field.as_str(), it.before.as_str(), it.after.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("Editor ID", "Body", "NightBody"),
            ("Value and weight · Weight", "0.1", "3.5"),
            ("Value and weight · Value", "25", "70"),
            ("Diffuse", "outfit\\body.dds", "outfit\\other.dds"),
            (
                "Female alternate texture · entry 1 · 3d name",
                "Body",
                "Skin"
            ),
            ("Female alternate texture · entry 1 · 3d index", "3", "4"),
            (
                "Keywords · remove",
                "ArmorLight · 00000900 in base.esm",
                "(removed)"
            ),
        ]
    );
    assert_eq!(seen[1].record, "Armor Body");
    assert!(seen[3].warning.as_deref().unwrap().contains("BSA"));
    assert_eq!(seen[0].warning, None);
    // Checking changed nothing.
    assert!(it.open.work.is_empty());

    assert!(it.approve(&changes, &seen).iter().all(Result::is_ok));
    let record = it.open.read("outfit.esp", ARMOR);
    assert_eq!(record["editor_id"], "NightBody");
    assert_eq!(value(&record, "DATA"), &json!({"Value": 70, "Weight": 3.5}));
    assert_eq!(field(&record, "DATA")["changed"], true);
    let addon = it.open.read("outfit.esp", "01000801");
    assert_eq!(value(&addon, "MO3S")[0]["3d_name"], "Skin");
    // Each change is a step of its own.
    assert_eq!(it.open.work.history().len(), changes.len());
    for _ in &changes {
        assert!(it.open.work.undo().unwrap());
    }
    assert!(it.open.work.is_empty());
}

#[test]
fn links_are_written_as_the_plugin_needs_them_and_flags_are_named() {
    let mut it = start();
    let keyword = |to| set(ARMOR, "KWDA", None, to);
    // A keyword whose record does not exist can still be removed.
    let changes = [
        keyword(To::RemoveKeyword(at("base.esm", "00000999"))),
        set(ARMOR, "RNAM", None, To::Record(at("base.esm", "00000019"))),
    ];
    let error = it.check(&changes).unwrap_err().to_string();
    assert!(
        error.contains("change 2") && error.contains("unchanged"),
        "{error}"
    );
    assert!(!error.contains("change 1"), "{error}");
    let seen = it.check(&changes[..1]).unwrap();
    assert_eq!(seen[0].before, "00000999 in base.esm (no such record)");
    assert!(it.approve(&changes[..1], &seen)[0].is_ok());
    let back = keyword(To::AddKeyword(at("base.esm", "00000900")));
    assert!(it.problem(back).contains("already"));

    let flags = it
        .check(&[set("01000800", "DNAM", None, text("3"))])
        .unwrap();
    assert!(flags[0].before.ends_with("(1)"), "{flags:?}");
    assert!(flags[0].after.ends_with("(3)"), "{flags:?}");
    let same = texture(1, "texture_set", To::Record(at("outfit.esp", "01000800")));
    assert!(it.problem(same).contains("unchanged"));
}

#[test]
fn wrong_changes_are_refused_with_what_to_do() {
    let it = start();
    let base = |form_id| at("base.esm", form_id);
    for (change, problem) in [
        (set(ARMOR, "DATA", None, text("1")), "Value, Weight"),
        (set(ARMOR, "DATA", Some("Value"), text("-1")), "range"),
        (
            set(ARMOR, "DATA", Some("Value"), To::Record(base("19"))),
            "takes `value`",
        ),
        (set(ARMOR, "ZZZZ", None, text("1")), "cannot be changed"),
        (set(ARMOR, "MOD2", None, text("a.nif")), "not in the stored"),
        (set(ARMOR, "NAME IT", None, text("1")), "four letters"),
        (set("01000999", "EDID", None, text("A")), "no record"),
        (set("01000800", "TX00", None, text("a.png")), ".dds"),
        (set(ARMOR, "FULL", None, text("a\nb")), "255 bytes"),
        (
            set(ARMOR, "EDID", None, text(&"x".repeat(2000))),
            "too long",
        ),
        (set(ARMOR, "RNAM", None, text("19")), "use `record`"),
        (
            set(ARMOR, "RNAM", None, To::Record(base("00000900"))),
            "wrong record type",
        ),
        (
            set(ARMOR, "MODL", None, To::Record(at("patch.esp", "02000900"))),
            "no record",
        ),
        (set(ARMOR, "KWDA", None, text("1")), "one at a time"),
        (
            set(ARMOR, "KWDA", None, To::RemoveKeyword(base("00000019"))),
            "does not have this keyword",
        ),
        (
            set(ARMOR, "KWDA", None, To::RemoveKeyword(base("00000123"))),
            "does not have this keyword",
        ),
        (texture(0, "3d_name", text("A")), "from 1"),
        (texture(2, "3d_name", text("A")), "invalid"),
        (texture(1, "name", text("A")), "3d_name, texture_set"),
    ] {
        let error = it.problem(change.clone());
        assert!(error.contains(problem), "{change:?}: {error}");
        assert!(error.contains("change 1"), "{error}");
    }
    let mut second = set(ARMOR, "DATA", Some("Value"), text("1"));
    second.number = 2;
    assert!(it.problem(second).contains("not in the stored"));
    let mut hidden = set("00000800", "EDID", None, text("A"));
    hidden.record.plugin = "hidden.esp".into();
    assert!(it.problem(hidden).contains("not loaded"));
    assert!(it.check(&[]).is_err());
    it.open.go.store(true, std::sync::atomic::Ordering::Relaxed);
    let stopped = it.check(&[set(ARMOR, "EDID", None, text("A"))]);
    assert_eq!(stopped.unwrap_err().kind(), io::ErrorKind::Interrupted);
}

#[test]
fn a_link_needs_a_plugin_that_is_already_a_master() {
    let it = start();
    let mut change = set("00000019", "EDID", None, text("A"));
    change.record.plugin = "outfit.esp".into();
    change.record.form_id = "01000801".into();
    change.field = "RNAM".into();
    // The race of base.esm is fine for outfit.esp, an armor of patch.esp is not.
    change.to = To::Record(at("base.esm", "00000019"));
    let seen = it.check(std::slice::from_ref(&change)).unwrap();
    assert_eq!(seen[0].after, "DefaultRace · 00000019 in base.esm");
    assert!(seen[0].before.contains("05000019"), "{seen:?}");
}

#[test]
fn a_value_that_changed_after_the_suggestion_is_not_overwritten() {
    let mut it = start();
    let changes = [
        set(ARMOR, "EDID", None, text("NightBody")),
        set(ARMOR, "DATA", Some("Weight"), text("2")),
    ];
    let seen = it.check(&changes).unwrap();
    it.open.rename("outfit.esp", ARMOR, "Mine");
    let results = it.approve(&changes, &seen);
    assert!(results[1].is_ok());
    let refused = results[0].as_ref().unwrap_err();
    assert!(refused.problem.contains("Look at it again"));
    let Some(What::Value(_, now)) = refused.now.clone() else {
        panic!("{refused:?}");
    };
    assert_eq!(
        (now.before.as_str(), now.after.as_str()),
        ("Mine", "NightBody")
    );
    let record = it.open.read("outfit.esp", ARMOR);
    assert_eq!(record["editor_id"], "Mine");
    // After looking again, it can be approved.
    assert!(it.approve(&changes[..1], &[now])[0].is_ok());
    assert_eq!(it.open.read("outfit.esp", ARMOR)["editor_id"], "NightBody");

    // An approval that was prepared before another change is not used.
    let late = [set(ARMOR, "DATA", Some("Value"), text("5"))];
    let seen = it.check(&late).unwrap();
    let pair = [(late[0].clone(), seen[0].clone())];
    let ready = it.checker.approve(&it.open.view, &pair, &it.open.go);
    it.open.work.undo().unwrap();
    let steps = it.open.work.history().len();
    assert!(it.open.work.apply_approved(ready.unwrap()).is_err());
    assert_eq!(it.open.work.history().len(), steps);
}

#[test]
fn the_inbox_keeps_what_waits_and_tells_what_happened() {
    let mut it = start();
    let root = it.open.view.root.clone();
    let mut inbox = Inbox::default();
    let weight = |value: &str| set(ARMOR, "DATA", Some("Weight"), text(value));
    let checked = |it: &Suggesting, changes: Vec<Change>| -> Vec<_> {
        let seen = it.check(&changes).unwrap();
        let pairs = changes.into_iter().zip(seen);
        pairs
            .map(|(change, seen)| What::Value(change, seen))
            .collect()
    };
    let first = checked(&it, vec![weight("2"), set(ARMOR, "EDID", None, text("A"))]);
    assert!(inbox.add(&root, "why", first.clone()).is_err());
    inbox.open(&root);
    assert!(inbox.add(&root, "  ", first.clone()).is_err());
    assert!(inbox.add(&root, &"x".repeat(501), first.clone()).is_err());
    let twice = vec![first[0].clone(), first[0].clone()];
    assert!(inbox.add(&root, "why", twice).is_err());
    assert_eq!(inbox.add(&root, " why ", first).unwrap(), [1, 2]);
    // The same value again: only the newer one waits, however the part is written.
    let mut again = weight("3");
    again.part = Some("WEIGHT".into());
    let version = inbox.version();
    let again = checked(&it, vec![again]);
    assert_eq!(inbox.add(&root, "lighter", again).unwrap(), [3]);
    assert!(inbox.version() > version);
    let waiting: Vec<_> = inbox.waiting().map(|it| (it.id, it.batch)).collect();
    assert_eq!(waiting, [(2, 1), (3, 2)]);
    assert_eq!(inbox.waiting().next().unwrap().reason, "why");

    inbox.reject(2);
    inbox.reject(1);
    let one = inbox.waiting().next().unwrap().clone();
    it.open.rename("outfit.esp", ARMOR, "Mine");
    let What::Value(change, seen) = one.what else {
        panic!("a value was suggested");
    };
    let results = it.approve(&[change], &[seen]);
    inbox.settle(3, &results[0]);
    let list = inbox.list();
    let states = list["suggestions"].as_array().unwrap().iter();
    let states: Vec<_> = states.map(|it| it["state"].clone()).collect();
    assert_eq!(states, ["replaced", "rejected", "approved"]);

    let next = checked(&it, vec![weight("9")]);
    inbox.add(&root, "why", next).unwrap();
    let gone = Refused {
        problem: "gone".into(),
        now: None,
    };
    inbox.settle(4, &Err(gone));
    assert_eq!(inbox.list()["suggestions"][3]["problem"], "gone");
    assert_eq!(inbox.waiting().count(), 1);
    inbox.open(&PathBuf::from("elsewhere"));
    assert_eq!(inbox.waiting().count(), 0);
}

#[test]
fn the_inbox_is_limited() {
    let it = start();
    let root = it.open.view.root.clone();
    let change = set(ARMOR, "EDID", None, text("A"));
    let shown = it.check(std::slice::from_ref(&change)).unwrap().remove(0);
    let many = |from: usize, count: usize| -> Vec<_> {
        let one = |at: usize| Checked {
            place: at.to_string(),
            ..shown.clone()
        };
        (from..from + count)
            .map(|at| What::Value(change.clone(), one(at)))
            .collect()
    };
    let mut inbox = Inbox::default();
    inbox.open(&root);
    inbox.add(&root, "why", many(0, MAX_WAITING)).unwrap();
    assert!(inbox.add(&root, "why", many(1000, 1)).is_err());
    // Replacing needs no more room.
    for _ in 0..5 {
        inbox.add(&root, "why", many(0, MAX_WAITING)).unwrap();
    }
    assert_eq!(inbox.waiting().count(), MAX_WAITING);
    let kept = inbox.list()["suggestions"].as_array().unwrap().len();
    assert_eq!(kept, MAX_KEPT);
}

#[test]
fn reading_says_what_can_be_changed() {
    let it = start();
    let record = it.open.read("outfit.esp", ARMOR);
    assert_eq!(field(&record, "EDID")["can_change"], true);
    assert_eq!(
        field(&record, "DATA")["can_change"],
        json!({"Value": "25", "Weight": "0.1"})
    );
    let race = &field(&record, "RNAM")["can_change"];
    assert!(race.as_str().unwrap().contains("`record`"));
    // Its Korean name is UTF-8, so it can be typed.
    assert_eq!(field(&record, "FULL")["can_change"], true);
    assert!(field(&record, "ZZZZ").get("can_change").is_none());
    let addon = it.open.read("outfit.esp", "01000801");
    assert_eq!(field(&addon, "MO3S")["can_change"][2], "3d_index");
}

/// A copy of the fixture whose `outfit.esp` is a file of the game.
fn with_game_file() -> Suggesting {
    let mut it = start();
    let root = it.open.view.root.clone();
    std::fs::rename(root.join("outfit.esp"), root.join("Update.esm")).unwrap();
    std::fs::remove_file(root.join("patch.esp")).unwrap();
    it.open.view.plugins = vec!["base.esm".into(), "Update.esm".into()];
    it
}

#[test]
fn game_files_are_never_changed_or_written() {
    let it = with_game_file();
    let root = it.open.view.root.clone();
    let before = std::fs::read(root.join("Update.esm")).unwrap();
    let mut change = set(ARMOR, "EDID", None, text("A"));
    change.record.plugin = "update.esm".into();
    assert!(it.problem(change).contains("belongs to the game"));
    let record = it.open.read("Update.esm", ARMOR);
    assert!(record["game_file"].is_string());
    assert!(field(&record, "EDID").get("can_change").is_none());

    let refused = |result: io::Result<()>| {
        let error = result.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
    };
    let go = &it.open.go;
    let work = &it.open.work;
    let source = it.open.source("Update.esm", ARMOR);
    let name = crate::draft::read_editor_id(&root, &source, go).unwrap();
    refused(work.propose(name, "A".into()).map(drop));
    let (catalog, at_armor) = it
        .open
        .reader
        .record(&it.open.view, "Update.esm", ARMOR, go)
        .unwrap();
    let details = catalog.details(at_armor).unwrap();
    let row = |field: &[u8; 4]| {
        let mut rows = details.subrecords.iter();
        rows.position(|it| it.signature == *field).unwrap()
    };
    let number = numeric_snapshot(source.clone(), row(b"DATA"), &details).unwrap();
    refused(work.propose_numeric(number, "Value", "1").map(drop));
    let words = list_snapshot(source.clone(), &details).unwrap();
    refused(
        work.propose_list(words, ListChange::Remove(0x900))
            .map(drop),
    );
    let none = SessionEdits::default();
    let copy = |target| {
        let texture = it.open.source("Update.esm", "01000800");
        prepare_records_override(&root, &[texture], &target, &none, go).map(drop)
    };
    refused(copy(CopyTarget::Existing("Update.esm".into())));
    refused(copy(CopyTarget::New {
        name: "Dawnguard.esm".into(),
        light: false,
    }));
    refused(prepare_master_cleanup(&root, "Update.esm", 0, go).map(drop));
    let base = tempfile::tempdir().unwrap();
    let saved = save_plugins(&root, &["Update.esm".into()], &none, Some(base.path()), go);
    refused(saved.into_iter().next().unwrap().1.map(drop));
    assert!(list_backups(base.path(), "Update.esm").unwrap().is_empty());
    assert_eq!(std::fs::read(root.join("Update.esm")).unwrap(), before);

    // Copying from it into another plugin stays possible.
    copy(CopyTarget::New {
        name: "mine.esp".into(),
        light: true,
    })
    .unwrap();
}

fn copy(form_ids: &[(&str, Option<&str>)], into: &str, new_plugin: Option<bool>) -> Copy {
    let records = form_ids.iter().map(|(form_id, name)| CopiedAs {
        form_id: (*form_id).into(),
        new_editor_id: name.map(Into::into),
    });
    Copy {
        from: "outfit.esp".into(),
        records: records.collect(),
        into: into.into(),
        new_plugin,
        overrides: form_ids.iter().all(|(_, name)| name.is_none()),
    }
}

impl Suggesting {
    fn check_copy(&self, copy: &Copy) -> io::Result<CheckedCopy> {
        self.checker
            .check_copy(&self.open.view, copy, &self.open.go)
    }
    fn approve_copy(
        &mut self,
        copy: &Copy,
        seen: &CheckedCopy,
    ) -> Result<CheckedCopy, Box<Refused>> {
        let view = &self.open.view;
        let approved = self
            .checker
            .approve_copy(view, copy, seen, &self.open.go)
            .unwrap()?;
        let note = approved.shown.summary();
        let root = view.root.clone();
        let work = &mut self.open.work;
        work.apply_plan(&root, &approved.plan, note).unwrap();
        self.open.view.edits = work.session_edits().unwrap();
        let into = approved.shown.into.clone();
        if !self.open.view.plugins.contains(&into) {
            self.open.view.plugins.push(into);
        }
        Ok(approved.shown)
    }
}

const TEXTURE: &str = "01000800";

#[test]
fn a_copy_into_a_new_plugin_is_checked_approved_edited_and_undone() {
    let mut it = start();
    it.open.rename("outfit.esp", TEXTURE, "Renamed");
    let red = copy(&[(TEXTURE, Some("SkinRed"))], "red.esp", Some(true));
    let seen = it.check_copy(&red).unwrap();
    assert!(seen.new_plugin && seen.light && !seen.as_overrides);
    assert_eq!(seen.into, "red.esp");
    // Unsaved edits are part of the copy.
    assert_eq!(seen.records[0].editor_id, "Renamed");
    assert_eq!(seen.records[0].r#type, "Texture set");
    assert_eq!(it.open.work.history().len(), 1);

    let made = it.approve_copy(&red, &seen).unwrap();
    assert_eq!(
        made.summary(),
        "Copied from outfit.esp into red.esp: SkinRed"
    );
    let new_id = made.records[0].new_form_id.clone();
    assert_eq!(it.open.read("red.esp", &new_id)["editor_id"], "SkinRed");
    assert!(!it.open.view.root.join("red.esp").exists());
    // The new record can be changed next.
    let mut path = set(&new_id, "TX00", None, text("outfit\\red.dds"));
    path.record.plugin = "red.esp".into();
    let changes = [path];
    let shown = it.check(&changes).unwrap();
    assert!(it.approve(&changes, &shown)[0].is_ok());

    // The same new plugin cannot be made twice, but it can get more records.
    let again = copy(&[(TEXTURE, Some("SkinBlue"))], "red.esp", Some(true));
    let error = it.check_copy(&again).unwrap_err().to_string();
    assert!(error.contains("already in the plugin list"), "{error}");
    let more = copy(&[(TEXTURE, Some("SkinBlue"))], "red.esp", None);
    let seen = it.check_copy(&more).unwrap();
    assert!(!seen.new_plugin);
    it.approve_copy(&more, &seen).unwrap();
    for _ in 0..3 {
        assert!(it.open.work.undo().unwrap());
    }
    assert!(crate::session_state(&it.open.view.root, "red.esp").is_none());
}

#[test]
fn copies_that_wait_together_can_both_be_approved() {
    let mut it = start();
    let one = |name: &str| copy(&[(TEXTURE, Some(name))], "outfit.esp", None);
    let (first, second) = (one("SkinA"), one("SkinB"));
    let seen = it.check_copy(&first).unwrap();
    let later = it.check_copy(&second).unwrap();
    assert_eq!(seen.records[0].new_form_id, later.records[0].new_form_id);
    let made = it.approve_copy(&first, &seen).unwrap();
    assert_eq!(made.summary(), "Copied inside outfit.esp: SkinA");
    let made = it.approve_copy(&second, &later).unwrap();
    assert_ne!(made.records[0].new_form_id, later.records[0].new_form_id);
    // The name is taken now.
    let refused = it.approve_copy(&first, &seen).unwrap_err();
    assert!(refused.problem.contains("already exists"), "{refused:?}");
    assert!(refused.now.is_none());
}

#[test]
fn an_override_that_adds_a_master_does_not_mislead_waiting_changes() {
    let mut it = start();
    let root = it.open.view.root.clone();
    // `hidden.esp` has no masters, so the copy adds some and moves its own FormIDs.
    it.open.view.plugins.push("hidden.esp".into());
    let over = copy(&[(TEXTURE, None)], "hidden.esp", None);
    let seen = it.check_copy(&over).unwrap();
    assert!(seen.as_overrides);
    assert!(
        seen.added_masters.contains(&"outfit.esp".to_owned()),
        "{seen:?}"
    );
    assert!(seen.notes.iter().any(|note| note.contains("start with")));
    let made = it.approve_copy(&over, &seen).unwrap();
    assert_eq!(
        made.summary(),
        "Copied as override from outfit.esp into hidden.esp: Skin"
    );
    let twice = it.check_copy(&over).unwrap_err();
    assert!(!twice.to_string().is_empty());

    // The same FormID with the same values, but in another record.
    let changes = [set(TEXTURE, "TX00", None, text("outfit\\red.dds"))];
    let mut seen = it.check(&changes).unwrap();
    seen[0].record = "Texture set Other".into();
    let results = it.approve(&changes, &seen);
    assert!(results[0].as_ref().unwrap_err().now.is_some());
    assert!(root.join("hidden.esp").exists());
}

#[test]
fn wrong_copies_are_refused_with_what_to_do() {
    let mut it = start();
    let named = |id: &'static str| (id, Some("NewName"));
    let mut mixed = copy(&[named(TEXTURE)], "new.esp", Some(false));
    mixed.overrides = true;
    let mut hidden = copy(&[named(TEXTURE)], "new.esp", Some(false));
    hidden.from = "hidden.esp".into();
    for (copy, problem) in [
        (mixed, "keeps its EditorID"),
        (hidden, "not loaded"),
        (copy(&[named(TEXTURE)], "other.esp", None), "not loaded"),
        (copy(&[named(TEXTURE)], "base.esm", None), ".esp"),
        (copy(&[named(TEXTURE)], "new.esm", Some(true)), ".esp"),
        (copy(&[named(TEXTURE)], "../new.esp", Some(true)), "valid"),
        (copy(&[named(TEXTURE)], "hidden.esp", Some(true)), "exists"),
        (
            copy(&[named("01000803")], "new.esp", Some(true)),
            "only armor",
        ),
        (
            copy(&[named("01000999")], "new.esp", Some(true)),
            "no record",
        ),
        (
            copy(&[named(TEXTURE), named(TEXTURE)], "new.esp", Some(true)),
            "listed twice",
        ),
        (
            copy(&[named(TEXTURE), (ARMOR, None)], "new.esp", Some(true)),
            "needs a `new_editor_id`",
        ),
        (
            copy(&[(TEXTURE, Some("Skin"))], "new.esp", Some(true)),
            "already exists",
        ),
        (
            copy(&[(TEXTURE, None)], "outfit.esp", None),
            "another plugin",
        ),
        (copy(&[], "new.esp", Some(true)), "1–128"),
    ] {
        let error = it.check_copy(&copy).unwrap_err().to_string();
        assert!(error.contains(problem), "{copy:?}: {error}");
    }
    // What the user saw and what would happen differ.
    let good = copy(&[named(TEXTURE)], "new.esp", Some(true));
    let mut seen = it.check_copy(&good).unwrap();
    seen.records[0].editor_id = "Else".into();
    let refused = it.approve_copy(&good, &seen).unwrap_err();
    assert!(matches!(refused.now, Some(What::Copy(..))));
    it.open.go.store(true, std::sync::atomic::Ordering::Relaxed);
    let stopped = it
        .checker
        .approve_copy(&it.open.view, &good, &seen, &it.open.go);
    assert_eq!(stopped.unwrap_err().kind(), io::ErrorKind::Interrupted);
}

#[test]
fn linked_records_are_copied_together_or_named() {
    // Without the damaged race of the fixture's addon, which blocks copying it.
    let it = start();
    let both = copy(
        &[(ARMOR, Some("NightBody")), (TEXTURE, Some("NightSkin"))],
        "outfit.esp",
        None,
    );
    let seen = it.check_copy(&both).unwrap();
    assert_eq!(seen.records.len(), 2);
    // The armor has a field that nobody knows, which is said.
    assert!(
        seen.notes.iter().any(|note| note.contains("ZZZZ")),
        "{seen:?}"
    );

    let root = it.open.view.root.clone();
    let mut inbox = Inbox::default();
    inbox.open(&root);
    let what = || What::Copy(both.clone(), seen.clone());
    assert!(inbox.add(&root, "why", vec![what(), what()]).is_err());
    assert_eq!(inbox.add(&root, "why", vec![what()]).unwrap(), [1]);
    assert_eq!(inbox.add(&root, "why", vec![what()]).unwrap(), [2]);
    let mut variant = seen.clone();
    variant.records[0].new_editor_id = "NightBodyRed".into();
    let variant = vec![What::Copy(both.clone(), variant)];
    assert_eq!(inbox.add(&root, "why", variant).unwrap(), [3]);
    assert_eq!(inbox.waiting().count(), 2);
    let mut made = seen.clone();
    made.records[0].new_form_id = "01000ABC".into();
    inbox.copied(2, made);
    let list = inbox.list();
    assert_eq!(list["suggestions"][0]["state"], "replaced");
    assert_eq!(list["suggestions"][1]["state"], "approved");
    let copy = &list["suggestions"][1]["copy"];
    assert_eq!(copy["records"][0]["new_form_id"], "01000ABC");
}

#[test]
fn an_armor_addon_is_swapped_as_part_of_the_armors_list() {
    let mut it = start();
    let spare = To::Record(at("base.esm", "00000950"));
    let changes = [set(ARMOR, "MODL", None, spare.clone())];
    let record = it.open.read("outfit.esp", ARMOR);
    assert!(
        field(&record, "MODL")["can_change"]
            .as_str()
            .unwrap()
            .contains("`record`")
    );
    let seen = it.check(&changes).unwrap();
    assert!(seen[0].before.contains("BodyAddon"), "{seen:?}");
    assert!(seen[0].after.contains("SpareAddon"), "{seen:?}");
    assert!(it.approve(&changes, &seen)[0].is_ok());
    let record = it.open.read("outfit.esp", ARMOR);
    assert_eq!(value(&record, "MODL")["editor_id"], "SpareAddon");
    // Suggested again, it is what the list already holds.
    assert!(it.problem(changes[0].clone()).contains("unchanged"));
    it.open.work.undo().unwrap();
    it.open.view.edits = it.open.work.session_edits().unwrap();
    assert_eq!(
        value(&it.open.read("outfit.esp", ARMOR), "MODL")["editor_id"],
        "BodyAddon"
    );

    // With the entry removed by the user, there is nothing left to swap.
    let root = it.open.view.root.clone();
    let summary = crate::inspect_plugin(&root, "outfit.esp", &it.open.go).unwrap();
    let kind = summary.types.iter().find(|one| one.signature == *b"ARMO");
    let location = kind.unwrap().records[0].clone();
    let (details, plugin) =
        crate::inspect_record_with_context(&root, "outfit.esp", *b"ARMO", &location).unwrap();
    let source = crate::draft::DraftSource {
        plugin,
        signature: *b"ARMO",
        location,
    };
    let list = crate::draft::run_snapshot(source, ListKind::Armature, &details).unwrap();
    let revision = it.open.work.revision();
    let remove = crate::draft::RunChange::Remove(0);
    let removed =
        crate::draft::preview_run(&root, revision, &list, None, remove, &it.open.go).unwrap();
    it.open.work.set_run(removed).unwrap();
    it.open.view.edits = it.open.work.session_edits().unwrap();
    assert!(
        it.problem(changes[0].clone())
            .contains("no longer in the list")
    );
}
