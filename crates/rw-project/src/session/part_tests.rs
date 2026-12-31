//! Custom parts as source files: kept, checked, formatted, snapshotted and
//! undone like the rest of a project, with no CAD worker anywhere, and
//! without a word in the rocket's own model.

use rw_api::{FmtIn, HistoryRestoreIn};
use rw_model::source::PART_LOCK;
use rw_part::document::{QuantityKind, Value as PartValue};

use super::*;
use crate::testutil::{TempDir, fixture_project};

const SLED: &str = "parts/electronics_sled.part.toml";
const CARRIER: &str = "parts/carrier_tube.part.toml";
const SLED_TEXT: &str = include_str!("../../../rw-part/tests/data/electronics_sled.part.toml");
const CARRIER_TEXT: &str = include_str!("../../../rw-part/tests/data/carrier_tube.part.toml");

fn write(d: &TempDir, rel: &str, text: &str) {
    std::fs::write(d.path().join(rel), text).unwrap();
}

fn read(d: &TempDir, rel: &str) -> Option<String> {
    std::fs::read_to_string(d.path().join(rel)).ok()
}

/// The fixture rocket with both example parts, and the lock a session gave
/// it: nothing is built.
fn project(tag: &str) -> TempDir {
    let d = TempDir::new(tag);
    fixture_project(d.path());
    write(&d, SLED, SLED_TEXT);
    write(&d, CARRIER, CARRIER_TEXT);
    drop(open(&d));
    assert!(
        read(&d, PART_LOCK)
            .unwrap()
            .contains("[parts.carrier_tube]")
    );
    d
}

fn ctx() -> CallCtx {
    CallCtx {
        origin: Origin::Mcp,
        thread: None,
        turn: None,
        tool_call: None,
        label: None,
    }
}

fn open(d: &TempDir) -> Session {
    Session::open(d.path(), SessionOptions::writer()).unwrap()
}

fn validate(s: &mut Session, files: &[&str]) -> ValidateOut {
    let cmd = Command::ProjectValidate(ProjectValidateIn {
        files: files.iter().map(|f| (*f).to_string()).collect(),
    });
    match s.execute(&cmd, &ctx()).unwrap() {
        Response::ProjectValidate(out) => out,
        r => panic!("{r:?}"),
    }
}

fn fmt(s: &mut Session, check: bool) -> Vec<String> {
    let cmd = Command::Fmt(FmtIn {
        files: Vec::new(),
        check,
    });
    match s.execute(&cmd, &ctx()).unwrap() {
        Response::Fmt(out) => out.changed,
        r => panic!("{r:?}"),
    }
}

fn restore(s: &mut Session, version: &str) -> MutationOut {
    let cmd = Command::HistoryRestore(HistoryRestoreIn {
        version: version.into(),
        dry_run: false,
        confirm_delete: true,
    });
    match s.execute(&cmd, &ctx()).unwrap() {
        Response::HistoryRestore(out) => out,
        r => panic!("{r:?}"),
    }
}

/// Commits the sled with another length.
fn lengthen(s: &mut Session, length: &str) -> MutationOut {
    let mut part = s.store.part("electronics_sled").unwrap().clone();
    part.params.get_mut("sled_length").unwrap().value =
        PartValue::parse(length, QuantityKind::Length).unwrap();
    let (next, changes) = s
        .store
        .preview_part("electronics_sled", Some(&part))
        .unwrap();
    let writes = changes.into_iter().map(|c| (c.path, c.text)).collect();
    s.commit(
        next,
        writes,
        false,
        &ctx(),
        Some("part_edit"),
        "Longer sled".into(),
    )
    .unwrap()
}

#[test]
fn a_project_with_parts_opens_and_is_valid_without_a_worker() {
    let bare = TempDir::new("part-bare");
    fixture_project(bare.path());
    let without = open(&bare);
    let d = project("part-open");
    let mut s = open(&d);
    assert!(s.external.is_empty(), "{:?}", s.external);
    assert_eq!(s.files().files[SLED], SLED_TEXT);
    let ids: Vec<&str> = s.store.parts().map(|(id, _)| id).collect();
    assert_eq!(ids, ["carrier_tube", "electronics_sled"]);

    // The rocket does not know of them; the model says they are not built.
    assert_eq!(s.model().model_hash, without.model().model_hash);
    let mut rocket = s.model().clone();
    let parts = std::mem::take(&mut rocket.parts);
    assert_eq!(&rocket, without.model());
    assert_eq!(parts.len(), 2);
    assert!(parts.values().all(|p| {
        p.status == rw_model::PartStatus::Pending && p.row.is_none() && p.key.is_some()
    }));
    assert_eq!(s.store.sources(), without.store.sources());
    let inputs = &s.report().inputs;
    assert!(!inputs.contains_key(SLED) && !inputs.contains_key(CARRIER));
    assert!(inputs.contains_key(PART_LOCK));

    let out = validate(&mut s, &[]);
    assert!(out.ok, "{:?}", out.diagnostics);
    assert!(
        [SLED, CARRIER, PART_LOCK]
            .iter()
            .all(|f| out.files.contains(&(*f).to_string()))
    );
    // Both are written the canonical way; the lock is not ours to reorder.
    assert_eq!(
        fmt(&mut s, true)
            .iter()
            .filter(|f| f.starts_with("parts/") && !f.ends_with(".rw.toml"))
            .count(),
        0
    );
}

#[test]
fn a_part_that_builds_badly_opens_and_is_told_about() {
    let d = project("part-check");
    write(
        &d,
        SLED,
        &SLED_TEXT.replace("= params.wall_height", "= params.wall_hight"),
    );
    let mut s = open(&d);
    // It reads well, so it is held and can be edited.
    assert!(s.external.is_empty());
    let out = validate(&mut s, &[SLED]);
    assert!(!out.ok);
    let [d] = &out.diagnostics[..] else {
        panic!("{:?}", out.diagnostics)
    };
    assert_eq!(
        (d.code.as_str(), d.file.as_deref()),
        ("RW-E041", Some(SLED))
    );
    assert!(
        d.line.is_some_and(|l| l > 1) && d.hint.as_deref().unwrap().contains("params.wall_height")
    );
}

#[test]
fn a_part_or_lock_that_does_not_parse_is_named_with_its_place() {
    let d = project("part-broken");
    write(
        &d,
        SLED,
        &SLED_TEXT.replace("kind = \"fillet\"", "kind = \"filet\""),
    );
    write(&d, PART_LOCK, "format = \n");
    let mut s = open(&d);
    let codes = |ds: &[Diagnostic]| -> Vec<(String, String)> {
        let mut v: Vec<_> = (ds.iter())
            .filter(|d| d.line.is_some())
            .map(|d| (d.file.clone().unwrap(), d.code.clone()))
            .collect();
        v.dedup();
        v
    };
    let want = [
        (SLED.to_string(), "RW-E070".to_string()),
        (PART_LOCK.to_string(), "RW-E001".to_string()),
    ];
    let out = validate(&mut s, &[SLED, PART_LOCK]);
    let mut found = codes(&out.diagnostics);
    found.sort();
    let mut want = want.to_vec();
    want.sort();
    assert_eq!(found, want, "{:?}", out.diagnostics);
    assert_eq!(s.external.len(), 2);
    // Never judged as a rocket document.
    assert!(out.diagnostics.iter().all(|d| d.code != "RW-E005"));
}

#[test]
fn an_edit_is_one_step_and_comes_back_and_forth() {
    let d = project("part-undo");
    let mut s = open(&d);
    let hash = s.model().model_hash.clone();
    let first = s.steps().unwrap().len();
    let before = format!("step:{}", s.steps().unwrap()[first - 1].seq);

    let out = lengthen(&mut s, "170 mm");
    assert_eq!(
        out.files
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        [SLED, PART_LOCK]
    );
    assert_eq!(out.model_hash, hash, "the rocket is as it was");
    // Nobody could be asked to build it.
    assert!(out.warnings[0].contains("`electronics_sled`"));
    let after = out.step.clone().unwrap();
    assert_eq!(s.steps().unwrap().len(), first + 1);
    let longer = read(&d, SLED).unwrap();
    assert_eq!(longer, SLED_TEXT.replace("\"150 mm\"", "\"170 mm\""));

    restore(&mut s, &before);
    assert_eq!(read(&d, SLED).unwrap(), SLED_TEXT);
    assert_eq!(
        s.store.part("electronics_sled").unwrap().params["sled_length"]
            .value
            .to_string(),
        "150 mm"
    );
    restore(&mut s, &after);
    assert_eq!(read(&d, SLED).unwrap(), longer);
    assert_eq!(s.store.text(SLED).unwrap(), longer);

    // The same document again changes nothing.
    let part = s.store.part("electronics_sled").unwrap().clone();
    assert_eq!(
        s.store
            .preview_part("electronics_sled", Some(&part))
            .unwrap()
            .1,
        []
    );

    // Reopened, the project is as it was left.
    drop(s);
    assert_eq!(open(&d).store.text(SLED).unwrap(), longer);
}

#[test]
fn a_part_is_added_and_removed_as_a_file() {
    let d = project("part-add");
    let mut s = open(&d);
    let part = s.store.part("carrier_tube").unwrap().clone();
    let (next, changes) = s.store.preview_part("second_tube", Some(&part)).unwrap();
    let writes =
        |c: Vec<crate::store::FileChange>| c.into_iter().map(|c| (c.path, c.text)).collect();
    s.commit(next, writes(changes), false, &ctx(), None, "Add".into())
        .unwrap();
    assert_eq!(
        read(&d, "parts/second_tube.part.toml").unwrap(),
        CARRIER_TEXT
    );
    let (next, changes) = s.store.preview_part("second_tube", None).unwrap();
    s.commit(next, writes(changes), false, &ctx(), None, "Remove".into())
        .unwrap();
    assert_eq!(read(&d, "parts/second_tube.part.toml"), None);
    // An id no file can have writes nothing.
    assert_eq!(
        s.store.preview_part("Second", Some(&part)).unwrap_err()[0].code,
        "RW-E076"
    );
}

#[test]
fn edits_of_the_rocket_leave_parts_alone() {
    let d = project("part-rocket");
    let mut s = open(&d);
    let op = PatchOp::Add {
        path: "/name".into(),
        value: Value::from("Renamed"),
    };
    let out = s
        .patch(&[op], false, &ctx(), "model_patch", "Rename".into())
        .unwrap();
    assert!(out.files.iter().all(|f| !f.path.contains("part")));
    assert_eq!(s.store.text(SLED).unwrap(), SLED_TEXT);
    // A rocket put in the place of this one keeps its parts too.
    let (next, changes) = s.store.preview_target(SourceSet::default()).unwrap();
    assert!(
        changes
            .iter()
            .all(|c| ![SLED, CARRIER, PART_LOCK].contains(&c.path.as_str()))
    );
    assert_eq!(next.paths().collect::<Vec<_>>(), [CARRIER, SLED, PART_LOCK]);
}

#[test]
fn formatting_rewrites_a_part_and_not_the_lock() {
    let d = project("part-fmt");
    let untidy = SLED_TEXT.replace("value = \"150 mm\"", "value   = \"150mm\"");
    write(&d, SLED, &untidy);
    let lock = read(&d, PART_LOCK).unwrap();
    let mut s = open(&d);
    assert_eq!(
        fmt(&mut s, true)
            .iter()
            .filter(|p| p.as_str() == SLED)
            .count(),
        1
    );
    assert_eq!(read(&d, SLED).unwrap(), untidy, "a check writes nothing");
    let changed = fmt(&mut s, false);
    assert!(changed.contains(&SLED.to_string()) && !changed.contains(&PART_LOCK.to_string()));
    assert_eq!(read(&d, SLED).unwrap(), SLED_TEXT);
    assert_eq!(read(&d, PART_LOCK).unwrap(), lock, "the same part");
}

#[test]
fn an_outside_edit_of_a_part_is_a_step() {
    let d = project("part-watch");
    let mut s = open(&d);
    let steps = s.steps().unwrap().len();
    write(&d, SLED, &SLED_TEXT.replace("\"150 mm\"", "\"160 mm\""));
    s.sync_from_disk(Origin::Watcher).unwrap();
    assert_eq!(s.steps().unwrap().len(), steps + 1);
    let length = &s.store.part("electronics_sled").unwrap().params["sled_length"].value;
    assert_eq!(length.to_string(), "160 mm");
}
