use super::*;
use crate::draft_export::write_copy;
use std::fs;

fn field(signature: &[u8; 4], value: &[u8]) -> Vec<u8> {
    let mut bytes = signature.to_vec();
    bytes.extend((value.len() as u16).to_le_bytes());
    bytes.extend(value);
    bytes
}
fn record(signature: &[u8; 4], id: u32, flags: u32, fields: &[u8]) -> Vec<u8> {
    let payload = if flags & 0x0004_0000 != 0 {
        use std::io::Write;
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
        encoder.write_all(fields).unwrap();
        let mut bytes = (fields.len() as u32).to_le_bytes().to_vec();
        bytes.extend(encoder.finish().unwrap());
        bytes
    } else {
        fields.to_vec()
    };
    let mut bytes = vec![0; 24];
    bytes[..4].copy_from_slice(signature);
    bytes[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes[8..12].copy_from_slice(&flags.to_le_bytes());
    bytes[12..16].copy_from_slice(&id.to_le_bytes());
    bytes.extend(payload);
    bytes
}
fn group(label: &[u8; 4], records: &[u8]) -> Vec<u8> {
    let mut bytes = b"GRUP".to_vec();
    bytes.extend((records.len() as u32 + 24).to_le_bytes());
    bytes.extend(label);
    bytes.extend([0; 12]);
    bytes.extend(records);
    bytes
}
fn plugin(masters: &[&str], extra: &[u8], body: &[u8]) -> Vec<u8> {
    let mut header = field(b"HEDR", &[0; 12]);
    for master in masters {
        header.extend(field(b"MAST", format!("{master}\0").as_bytes()));
        header.extend(field(b"DATA", &[0; 8]));
    }
    header.extend(extra);
    let mut bytes = record(b"TES4", 0, 0, &header);
    bytes.extend(body);
    bytes
}
fn id(raw: u32) -> [u8; 4] {
    raw.to_le_bytes()
}

/// Masters: unused, base (race and keyword), extra (needs dep), dep, stray.
const MASTERS: [&str; 5] = [
    "Unused.esm",
    "Base.esm",
    "Dep.esm",
    "Extra.esm",
    "Stray.esp",
];

fn outfit(flags: u32, armors: u32) -> Vec<u8> {
    let mut armo = Vec::new();
    for n in 0..armors {
        let fields = [
            field(b"EDID", b"Armor\0"),
            field(b"FULL", "갑옷\0".as_bytes()),
            field(b"MO2T", &[7; 24]),
            field(b"RNAM", &id(0x0100_0019)),
            field(b"KSIZ", &1_u32.to_le_bytes()),
            field(b"KWDA", &id(0x0300_0800)),
            field(b"MODL", &id(0x0500_0900)),
        ]
        .concat();
        armo.extend(record(b"ARMO", 0x0500_0A00 + n, flags, &fields));
    }
    let arma = [field(b"EDID", b"Addon\0"), field(b"RNAM", &id(0x0100_0019))].concat();
    let mut body = group(b"ARMO", &armo);
    body.extend(group(b"ARMA", &record(b"ARMA", 0x0500_0900, 0, &arma)));
    body
}

fn data(body: &[u8], extra: &[u8]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in ["Base.esm", "Dep.esm"] {
        fs::write(dir.path().join(name), plugin(&[], &[], &[])).unwrap();
    }
    fs::write(dir.path().join("Extra.esm"), plugin(&["Dep.esm"], &[], &[])).unwrap();
    // Unused.esm and Stray.esp are absent: a missing unused master can still be removed.
    fs::write(dir.path().join("Out.esp"), plugin(&MASTERS, extra, body)).unwrap();
    dir
}

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn reports_use_and_dependencies_and_writes_a_verified_copy() {
    for flags in [0, 0x0004_0000] {
        let dir = data(&outfit(flags, 130), &field(b"INTV", &[1, 0, 0, 0]));
        let analysis = analyze_masters(dir.path(), "Out.esp", &never()).unwrap();
        assert_eq!(analysis.blockers, Vec::<String>::new());
        assert_eq!(analysis.removable(), ["Unused.esm", "Stray.esp"]);
        assert_eq!(analysis.masters[1].references, 131);
        assert_eq!(analysis.masters[2].required_by, ["Extra.esm"]);
        assert_eq!(analysis.masters[3].references, 130);

        let original = fs::read(dir.path().join("Out.esp")).unwrap();
        let plan = prepare_master_cleanup(dir.path(), "Out.esp", 4, &never()).unwrap();
        assert_eq!(plan.removed_masters(), ["Unused.esm", "Stray.esp"]);
        assert_eq!(plan.shifted_self_slot(), Some((5, 3)));
        assert_eq!(
            plan.reference_slot_map(),
            [
                ("Base.esm".to_owned(), 1, 0),
                ("Dep.esm".to_owned(), 2, 1),
                ("Extra.esm".to_owned(), 3, 2)
            ]
        );
        assert_eq!(plan.count(), 131);

        let out = tempfile::tempdir().unwrap();
        let target = out.path().join("Out.esp");
        write_copy(dir.path(), &plan, 4, &target, &never()).unwrap();
        assert_eq!(fs::read(dir.path().join("Out.esp")).unwrap(), original);
        // The cleaned file is itself fully covered and has nothing left to remove.
        let cleaned = tempfile::tempdir().unwrap();
        for name in ["Base.esm", "Dep.esm", "Extra.esm"] {
            fs::copy(dir.path().join(name), cleaned.path().join(name)).unwrap();
        }
        fs::copy(&target, cleaned.path().join("Out.esp")).unwrap();
        let after = analyze_masters(cleaned.path(), "Out.esp", &never()).unwrap();
        assert!(after.blockers.is_empty());
        assert!(after.removable().is_empty());
        assert_eq!(after.masters.len(), 3);
        assert_eq!(after.masters[0].references, 131);
        assert!(prepare_master_cleanup(cleaned.path(), "Out.esp", 0, &never()).is_err());
    }
}

#[test]
fn an_overridden_record_keeps_its_master() {
    let fields = field(b"EDID", b"Override\0");
    let body = group(b"ARMO", &record(b"ARMO", 0x0000_0800, 0, &fields));
    let dir = data(&body, &[]);
    fs::write(dir.path().join("Unused.esm"), plugin(&[], &[], &[])).unwrap();
    let analysis = analyze_masters(dir.path(), "Out.esp", &never()).unwrap();
    assert_eq!(analysis.masters[0].overrides, 1);
    assert_eq!(analysis.removable().len(), 4);
}

#[test]
fn anything_unverified_blocks_every_removal() {
    let cases: [(Vec<u8>, Vec<u8>, &str); 6] = [
        (
            group(
                b"ARMO",
                &record(b"ARMO", 0x0500_0800, 0, &field(b"VMAD", &[0; 6])),
            ),
            vec![],
            "VMAD",
        ),
        (
            group(b"WEAP", &record(b"WEAP", 0x0500_0800, 0, &[])),
            vec![],
            "WEAP group",
        ),
        (vec![], field(b"ONAM", &id(1)), "ONAM"),
        (
            group(b"ARMO", &record(b"ARMO", 0x0600_0800, 0, &[])),
            vec![],
            "invalid FormID",
        ),
        (
            group(
                b"ARMO",
                &record(b"ARMO", 0x0500_0800, 0, &field(b"RNAM", &id(0x0900_0001))),
            ),
            vec![],
            "invalid reference",
        ),
        (
            group(
                b"ARMO",
                &record(b"ARMO", 0x0500_0800, 0, &field(b"RNAM", &id(0x0000_0001))),
            ),
            vec![],
            "cannot read Unused.esm",
        ),
    ];
    for (body, extra, expected) in cases {
        let dir = data(&body, &extra);
        let analysis = analyze_masters(dir.path(), "Out.esp", &never()).unwrap();
        assert!(
            analysis.blockers.iter().any(|line| line.contains(expected)),
            "{expected}: {:?}",
            analysis.blockers
        );
        assert!(analysis.removable().is_empty());
        assert!(prepare_master_cleanup(dir.path(), "Out.esp", 0, &never()).is_err());
    }
}

#[test]
fn long_blocker_lists_are_bounded_and_changes_are_refused() {
    let records: Vec<u8> = (0..30)
        .flat_map(|n| record(b"ARMO", 0x0500_0800 + n, 0, &field(b"DEST", &[0; 8])))
        .collect();
    let dir = data(&group(b"ARMO", &records), &[]);
    let analysis = analyze_masters(dir.path(), "Out.esp", &never()).unwrap();
    assert_eq!(analysis.blockers.len(), 21);
    assert_eq!(analysis.blockers[20], "and 10 more");

    assert!(analyze_masters(dir.path(), "Out.esp", &AtomicBool::new(true)).is_err());
    assert!(analyze_masters(dir.path(), "../Out.esp", &never()).is_err());

    let dir = data(&outfit(0, 1), &[]);
    let plan = prepare_master_cleanup(dir.path(), "Out.esp", 1, &never()).unwrap();
    let out = tempfile::tempdir().unwrap();
    let target = out.path().join("Out.esp");
    // A kept master that changes after the preview invalidates the plan.
    fs::write(dir.path().join("Base.esm"), plugin(&["Dep.esm"], &[], &[])).unwrap();
    assert!(write_copy(dir.path(), &plan, 1, &target, &never()).is_err());
    assert!(!target.exists());
}
