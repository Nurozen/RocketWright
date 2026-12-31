//! A commit of several files is all or none: a crash at every boundary, and
//! text other programs write meanwhile.

use std::cell::Cell;
use std::io::Error as IoError;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;

use super::*;
use crate::journal::{CONFLICTS, JOURNAL, Point, on_point};
use crate::testutil::{TempDir, fixture_project};

const ROCKET: &str = "rocket.rw.toml";
const MANIFEST: &str = "rocketwright.toml";
const EXTRA: &str = "configs/extra.rw.toml";

/// Every boundary of the restore [`restore`] makes: two files written, one
/// removed.
const BOUNDARIES: [Point; 8] = [
    Point::Staged,
    Point::Journaled,
    Point::Placed(0),
    Point::Placed(1),
    Point::Removed,
    Point::Recorded,
    Point::Durable,
    Point::Cleared,
];

fn ctx() -> CallCtx {
    CallCtx {
        origin: Origin::Mcp,
        thread: Some("t1".into()),
        turn: None,
        tool_call: Some("tc1".into()),
        label: None,
    }
}

fn open(d: &TempDir) -> Session {
    Session::open(d.path(), SessionOptions::writer()).unwrap()
}

fn add(path: &str, value: Value) -> PatchOp {
    PatchOp::Add {
        path: path.into(),
        value,
    }
}

type Files = BTreeMap<String, String>;

/// The sources on disk.
fn disk(d: &TempDir) -> Files {
    layout::read_project(d.path()).unwrap().sources
}

/// The fixture with a second step that changes two files and adds a third.
/// Returns the files at each step.
fn project(tag: &str) -> (TempDir, Files, Files) {
    let d = TempDir::new(tag);
    fixture_project(d.path());
    let first = disk(&d);
    let mut s = open(&d);
    let ops = [
        add("/project/name", "Second".into()),
        add("/name", "Second".into()),
        add("/configs/extra", serde_json::json!({ "name": "Extra" })),
    ];
    let out = s
        .patch(&ops, false, &ctx(), "model_patch", "Second".into())
        .unwrap();
    assert_eq!(out.files.len(), 3, "{out:?}");
    assert_eq!(leftovers(&d), Vec::<String>::new());
    let second = disk(&d);
    assert!(second.contains_key(EXTRA) && !first.contains_key(EXTRA));
    (d, first, second)
}

/// Goes back to step 1: writes [`ROCKET`] then [`MANIFEST`], removes
/// [`EXTRA`].
fn restore(s: &mut Session) -> Result<MutationOut, ApiError> {
    s.history_restore("step:1", false, &ctx())
}

/// What a commit may leave behind: temp files, the journal, conflict copies.
fn leftovers(d: &TempDir) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let rel = layout::rel_path(root, &p).unwrap();
            if p.is_dir() {
                walk(root, &p, out);
            } else if fsutil::is_temp_name(&rel) || rel == JOURNAL || rel.starts_with(CONFLICTS) {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    walk(d.path(), d.path(), &mut out);
    out.sort();
    out
}

fn titles(s: &Session) -> Vec<String> {
    s.steps().unwrap().into_iter().map(|s| s.title).collect()
}

/// The files the history holds at `version`.
fn recorded(s: &Session, version: &str) -> Files {
    s.store_at(version).unwrap().1
}

/// Runs `f` and ends it at `point` as a crash does: no cleanup, and the
/// session (its lock with it) gone.
fn crash<T>(point: Point, f: impl FnOnce() -> T) {
    on_point(Some(Box::new(move |p| {
        if p == point {
            resume_unwind(Box::new("crash"));
        }
        Ok(())
    })));
    let r = catch_unwind(AssertUnwindSafe(f));
    on_point(None);
    assert!(r.is_err(), "{point:?} was never reached");
}

fn crash_restore(d: &TempDir, point: Point) {
    let mut s = open(d);
    crash(point, move || restore(&mut s));
}

/// Runs `f` once, at `point`.
fn at_point(point: Point, mut f: impl FnMut() -> std::io::Result<()> + 'static) {
    on_point(Some(Box::new(
        move |p| if p == point { f() } else { Ok(()) },
    )));
}

/// A step without what differs between two projects: ids and the time.
fn step_shape(mut s: rw_api::HistoryStep) -> rw_api::HistoryStep {
    s.id = String::new();
    s.prev = None;
    s.ts = String::new();
    s
}

/// The restore is all there: files, the one step, nothing left behind.
fn assert_new(d: &TempDir, first: &Files, why: &str) {
    let s = open(d);
    assert_eq!(&disk(d), first, "{why}");
    let want = ["Initial snapshot", "Second", "Restore step:1"];
    assert_eq!(titles(&s), want, "{why}");
    assert_eq!(&recorded(&s, "HEAD"), first, "{why}");
    assert_eq!(leftovers(d), Vec::<String>::new(), "{why}");
}

#[test]
fn a_crash_at_any_boundary_leaves_the_old_state_or_the_new() {
    let (twin, ..) = project("jr-twin");
    let mut s = open(&twin);
    restore(&mut s).unwrap();
    let whole = step_shape(s.steps().unwrap().pop().unwrap());
    assert_eq!(whole.files.len(), 3);
    assert_eq!(leftovers(&twin), Vec::<String>::new());

    for point in BOUNDARIES {
        let why = format!("{point:?}");
        let (d, first, second) = project("jr-crash");
        crash_restore(&d, point);
        if point == Point::Staged {
            assert!(!leftovers(&d).is_empty(), "the crash left staged files");
            let s = open(&d);
            assert_eq!(disk(&d), second, "{why}");
            assert_eq!(titles(&s), ["Initial snapshot", "Second"], "{why}");
            assert_eq!(leftovers(&d), Vec::<String>::new(), "{why}");
            continue;
        }
        assert_new(&d, &first, &why);
        // Opening once more adds nothing.
        assert_new(&d, &first, &why);
        let mut s = open(&d);
        assert_eq!(s.take_conflicts(), [], "{why}");
        let step = s.steps().unwrap().pop().unwrap();
        assert_eq!(step_shape(step), whole, "{why}");
    }
}

#[test]
fn a_crash_while_finishing_is_finished_by_the_next_open() {
    for point in BOUNDARIES.into_iter().skip(1) {
        if point == Point::Journaled {
            continue; // Only a commit writes a journal.
        }
        let (d, first, _) = project("jr-again");
        crash_restore(&d, Point::Placed(0));
        crash(point, || open(&d));
        assert_new(&d, &first, &format!("{point:?}"));
    }
}

/// The step carries what the commit was told, the kind included, through the
/// crash; its time is the commit's, not the recovery's.
#[test]
fn a_recovered_step_is_the_one_the_commit_would_have_recorded() {
    let (d, ..) = project("jr-kind");
    let mut s = open(&d);
    let text = s.known[ROCKET].replace("nominal", "marked");
    let mut next = s.store.clone();
    next.insert(ROCKET, &text).unwrap();
    let writes = vec![(ROCKET.to_string(), Some(text.clone()))];
    let options = CommitOptions {
        journal: true,
        kind: Some("fill".into()),
        ..CommitOptions::default()
    };
    crash(Point::Journaled, move || {
        s.commit_with(next, writes, &ctx(), Some("a_tool"), "One".into(), options)
    });
    let journal: Value =
        serde_json::from_slice(&std::fs::read(d.path().join(JOURNAL)).unwrap()).unwrap();
    let s = open(&d);
    let step = s.steps().unwrap().pop().unwrap();
    assert_eq!(disk(&d)[ROCKET], text);
    assert_eq!(step.kind.as_deref(), Some("fill"));
    assert_eq!(step.title, "One");
    assert_eq!(step.origin, Origin::Mcp);
    assert_eq!(step.thread.as_deref(), Some("t1"));
    assert_eq!(step.tool_call.as_deref(), Some("tc1"));
    assert_eq!(step.tool.as_deref(), Some("a_tool"));
    assert_eq!(step.model_hash, s.model().model_hash);
    assert_eq!(step.metrics, s.checker.metrics(s.report()));
    assert_eq!(Value::from(step.ts), journal["step"]["time"][1]);
}

/// One file and no mark: no journal, and a step that says nothing of a kind.
#[test]
fn a_commit_of_one_file_keeps_its_own_path() {
    let (d, ..) = project("jr-one");
    let mut s = open(&d);
    let reached = Rc::new(Cell::new(false));
    let seen = reached.clone();
    on_point(Some(Box::new(move |_| {
        seen.set(true);
        Ok(())
    })));
    let ops = [add("/params/span/value", "60 mm".into())];
    let before = disk(&d);
    let out = s.patch(&ops, false, &ctx(), "model_patch", "Span".into());
    on_point(None);
    assert_eq!(out.unwrap().files.len(), 1);
    assert!(!reached.get(), "one file went through the journal");
    let mut want = before;
    let text = want[ROCKET].replacen("50 mm", "60 mm", 1);
    want.insert(ROCKET.into(), text);
    assert_eq!(disk(&d), want);
    let log = std::fs::read_to_string(d.path().join(crate::history::STEPS_JSONL)).unwrap();
    let last = log.lines().last().unwrap();
    assert!(!last.contains("\"kind\""), "{last}");
}

/// Changed by hand between the crash and the reopen: the hand's text stays
/// the working file, a copy of it is kept, and the history has the committed
/// text, then the hand's.
#[test]
fn a_file_changed_by_hand_after_a_crash_is_kept_and_recorded_after_the_step() {
    for point in BOUNDARIES.into_iter().skip(1) {
        let why = format!("{point:?}");
        let (d, first, second) = project("jr-hand");
        crash_restore(&d, point);
        let hand = second[ROCKET].replace("nominal", "by hand");
        std::fs::write(d.path().join(ROCKET), &hand).unwrap();

        let mut s = open(&d);
        let want = [
            "Initial snapshot",
            "Second",
            "Restore step:1",
            "External edit",
        ];
        assert_eq!(titles(&s), want, "{why}");
        assert_eq!(recorded(&s, "step:3"), first, "{why}");
        let mut edited = first.clone();
        edited.insert(ROCKET.into(), hand.clone());
        assert_eq!(recorded(&s, "step:4"), edited, "{why}");
        assert_eq!(disk(&d), edited, "{why}");
        // Once the step was recorded, the edit is an ordinary one after it.
        let after = matches!(point, Point::Recorded | Point::Durable | Point::Cleared);
        let conflicts = s.take_conflicts();
        assert_eq!(conflicts.len(), usize::from(!after), "{why}");
        for c in &conflicts {
            assert_eq!(c.path, ROCKET);
            let copy = c.copy.as_deref().unwrap();
            assert!(copy.starts_with(CONFLICTS) && copy.ends_with(ROCKET));
            assert_eq!(std::fs::read_to_string(d.path().join(copy)).unwrap(), hand);
        }
        assert_eq!(leftovers(&d).len(), conflicts.len(), "{why}");
    }
}

/// Saved by another program after the journal is written, before the file is
/// replaced (or removed).
#[test]
fn a_file_saved_from_outside_during_the_commit_is_kept_and_reported() {
    for path in [ROCKET, EXTRA] {
        let (d, first, second) = project("jr-outside");
        let mut s = open(&d);
        let outside = format!("# saved by an editor\n{}", second[path]);
        let (file, text) = (d.path().join(path), outside.clone());
        at_point(Point::Journaled, move || std::fs::write(&file, &text));
        let out = restore(&mut s);
        on_point(None);

        assert_eq!(out.unwrap().step.as_deref(), Some("step:3"), "{path}");
        let conflicts = s.take_conflicts();
        assert_eq!(conflicts.len(), 1, "{path}");
        assert_eq!(conflicts[0].path, path);
        let copy = conflicts[0].copy.clone().unwrap();
        assert_eq!(
            std::fs::read_to_string(d.path().join(&copy)).unwrap(),
            outside
        );
        assert_eq!(leftovers(&d), [copy]);
        assert_eq!(recorded(&s, "step:3"), first, "{path}");

        // The next command takes the outside text in, after the step.
        let get = Command::DesignCheck(DesignCheckIn::default());
        s.execute(&get, &ctx()).unwrap();
        let step = s.steps().unwrap().pop().unwrap();
        assert_eq!((step.seq, step.origin), (4, Origin::Watcher), "{path}");
        let mut edited = first;
        edited.insert(path.into(), outside);
        assert_eq!(recorded(&s, "HEAD"), edited, "{path}");
        assert_eq!(disk(&d), edited, "{path}");
    }
}

/// An edit the session has not looked at yet is outside text too.
#[test]
fn an_edit_the_session_has_not_seen_is_not_overwritten() {
    let (d, first, second) = project("jr-unseen");
    let mut s = open(&d);
    let hand = second[MANIFEST].replace("project name", "by hand");
    assert_ne!(hand, second[MANIFEST]);
    std::fs::write(d.path().join(MANIFEST), &hand).unwrap();
    restore(&mut s).unwrap();
    assert_eq!(s.take_conflicts().len(), 1);
    assert_eq!(disk(&d)[MANIFEST], hand);
    assert_eq!(recorded(&s, "HEAD"), first);
}

/// A restore of several files still repairs one the session knows is broken.
#[test]
fn a_restore_of_several_files_repairs_a_broken_one() {
    let (d, first, _) = project("jr-repair");
    let mut s = open(&d);
    std::fs::write(d.path().join(ROCKET), "name = \"half").unwrap();
    let seen = s.sync_from_disk(Origin::Watcher).unwrap();
    assert!(matches!(seen, SyncOutcome::ParseError(_)), "{seen:?}");
    restore(&mut s).unwrap();
    assert_eq!(s.take_conflicts(), []);
    assert_eq!(disk(&d), first);
    assert!(s.external.is_empty());
}

#[test]
fn a_folder_in_the_place_of_a_file_is_left_alone() {
    let (d, first, _) = project("jr-folder");
    let mut s = open(&d);
    let file = d.path().join(ROCKET);
    at_point(Point::Journaled, move || {
        std::fs::remove_file(&file)?;
        std::fs::create_dir(&file)
    });
    let out = restore(&mut s);
    on_point(None);
    out.unwrap();
    let conflicts = s.take_conflicts();
    assert_eq!(
        conflicts,
        [ConflictCopy {
            path: ROCKET.into(),
            copy: None
        }]
    );
    assert!(d.path().join(ROCKET).is_dir());
    assert_eq!(recorded(&s, "HEAD"), first);
}

/// A journal nobody can finish is a commit that did not happen.
#[test]
fn a_journal_that_cannot_be_finished_changes_nothing() {
    let break_journal = |d: &TempDir| std::fs::write(d.path().join(JOURNAL), "{\"version\":");
    let break_staged = |d: &TempDir| {
        let staged = leftovers(d).into_iter().find(|p| p.contains(ROCKET));
        std::fs::write(d.path().join(staged.unwrap()), "half")
    };
    let lose_staged = |d: &TempDir| {
        let staged = leftovers(d).into_iter().find(|p| p.contains(MANIFEST));
        std::fs::remove_file(d.path().join(staged.unwrap()))
    };
    type Damage<'a> = &'a dyn Fn(&TempDir) -> std::io::Result<()>;
    let cases: [(&str, Damage); 3] = [
        ("journal", &break_journal),
        ("staged text", &break_staged),
        ("staged file", &lose_staged),
    ];
    for (why, damage) in cases {
        let (d, _, second) = project("jr-damage");
        crash_restore(&d, Point::Journaled);
        damage(&d).unwrap();
        let mut s = open(&d);
        assert_eq!(disk(&d), second, "{why}");
        assert_eq!(titles(&s), ["Initial snapshot", "Second"], "{why}");
        assert_eq!(leftovers(&d), Vec::<String>::new(), "{why}");
        assert_eq!(s.take_conflicts(), [], "{why}");
    }
}

/// A project from elsewhere cannot use its journal to write, or remove,
/// outside itself when it is opened.
#[cfg(unix)]
#[test]
fn a_journal_that_leads_out_of_the_project_is_refused() {
    let outer = TempDir::new("jr-escape-out");
    std::fs::write(outer.path().join("victim.rw.toml"), "precious").unwrap();
    let link = |j: &mut Value| j["remove"][0]["path"] = "link/victim.rw.toml".into();
    let up = |j: &mut Value| {
        j["remove"][0]["path"] = format!(
            "../{}/victim.rw.toml",
            outer.path().file_name().unwrap().to_string_lossy()
        )
        .into();
    };
    let staged = |j: &mut Value| j["write"][0]["staged"] = MANIFEST.into();
    let cases: [&dyn Fn(&mut Value); 3] = [&link, &up, &staged];
    for (i, change) in cases.into_iter().enumerate() {
        let (d, _, second) = project("jr-escape");
        std::os::unix::fs::symlink(outer.path(), d.path().join("link")).unwrap();
        crash_restore(&d, Point::Journaled);
        let file = d.path().join(JOURNAL);
        let mut j: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        change(&mut j);
        j["remove"][0]["held"] = journal::content_hash(b"precious").into();
        std::fs::write(&file, j.to_string()).unwrap();
        let s = open(&d);
        assert_eq!(disk(&d), second, "case {i}");
        assert_eq!(titles(&s), ["Initial snapshot", "Second"], "case {i}");
        assert_eq!(leftovers(&d), Vec::<String>::new(), "case {i}");
        let victim = outer.path().join("victim.rw.toml");
        assert_eq!(std::fs::read_to_string(victim).unwrap(), "precious");
    }
}

/// While a file does not parse, outside edits are not recorded on open, so
/// the history lags the session: the recovered step still holds them.
#[test]
fn a_recovered_step_holds_edits_the_history_did_not_have() {
    for point in [Point::Journaled, Point::Removed] {
        let (d, _, second) = project("jr-lag");
        let sim = "sims/baseline.rw.toml";
        let edited = format!("# edited while closed\n{}", second[sim]);
        std::fs::write(d.path().join(sim), &edited).unwrap();
        std::fs::write(d.path().join("configs/bad.rw.toml"), "name = ").unwrap();
        let mut s = open(&d);
        assert_eq!(s.steps().unwrap().len(), 2, "nothing recorded on open");
        let ops = [
            add("/project/name", "Third".into()),
            add("/name", "Third".into()),
        ];
        crash(point, move || {
            s.patch(&ops, false, &ctx(), "model_patch", "Third".into())
        });
        let s = open(&d);
        assert_eq!(titles(&s), ["Initial snapshot", "Second", "Third"]);
        let head = recorded(&s, "HEAD");
        assert_eq!(head[sim], edited);
        assert!(head[ROCKET].contains("Third") && head[MANIFEST].contains("Third"));
        assert!(!head.contains_key("configs/bad.rw.toml"));
    }
}

/// A disk error before the commit point: nothing changed, nothing left.
#[test]
fn an_error_while_staging_leaves_everything_as_it_was() {
    let (d, _, second) = project("jr-err-before");
    let mut s = open(&d);
    let hash = s.model().model_hash.clone();
    let mut next = s.store.clone();
    let mut writes = Vec::new();
    for (p, text) in [
        ("new/a.rw.toml", "[params.a]\nvalue = \"1 mm\"\n"),
        ("new/b.rw.toml", "[params.b]\nvalue = \"1 mm\"\n"),
    ] {
        next.insert(p, text).unwrap();
        writes.push((p.to_string(), Some(text.to_string())));
    }
    at_point(Point::Staged, || Err(IoError::other("disk full")));
    let e = s.commit(next, writes, false, &ctx(), None, "New".into());
    on_point(None);
    let e = e.unwrap_err();
    assert_eq!((e.code, e.outcome), (ApiErrorCode::Io, None), "{e:?}");
    assert_eq!(disk(&d), second);
    assert!(!d.path().join("new").exists(), "the folder it made is gone");
    assert_eq!(leftovers(&d), Vec::<String>::new());
    assert_eq!(s.model().model_hash, hash);
    assert_eq!(s.steps().unwrap().len(), 2);
    restore(&mut s).unwrap();
    assert_eq!(titles(&s).last().unwrap(), "Restore step:1");
}

/// A disk error after the commit point, in a session that goes on: the next
/// command finishes the commit before it does anything else.
#[test]
fn an_error_after_the_commit_point_is_finished_by_the_next_command() {
    for point in BOUNDARIES.into_iter().skip(1) {
        let why = format!("{point:?}");
        let (d, first, _) = project("jr-err-after");
        let mut s = open(&d);
        at_point(point, || Err(IoError::other("disk full")));
        let e = restore(&mut s).unwrap_err();
        assert_eq!(e.outcome, Some(ErrorOutcome::Unknown), "{why}: {e:?}");

        // Still failing: a change is refused, not written over the journal.
        let ops = [add("/params/span/value", "60 mm".into())];
        let patch = |s: &mut Session| s.patch(&ops, false, &ctx(), "model_patch", "Span".into());
        let recovers = matches!(point, Point::Journaled | Point::Recorded | Point::Durable);
        if !recovers && point != Point::Cleared {
            assert_eq!(patch(&mut s).unwrap_err().code, ApiErrorCode::Io, "{why}");
        }
        on_point(None);

        // A direct change made from the old state is refused once.
        let e = patch(&mut s).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::Conflict, "{why}: {e:?}");
        assert_eq!(disk(&d), first, "{why}");
        assert_eq!(s.known, first, "{why}");
        assert_eq!(titles(&s).last().unwrap(), "Restore step:1", "{why}");
        patch(&mut s).unwrap();
        assert_eq!(titles(&s).len(), 4, "{why}");
        assert_eq!(leftovers(&d), Vec::<String>::new(), "{why}");
    }
}

/// The same through `execute`, which looks at the disk first.
#[test]
fn a_command_after_a_failed_commit_sees_it_finished() {
    let (d, first, _) = project("jr-err-exec");
    let mut s = open(&d);
    at_point(Point::Journaled, || Err(IoError::other("disk full")));
    restore(&mut s).unwrap_err();
    on_point(None);
    let out = s.execute(&Command::HistoryList(HistoryListIn::default()), &ctx());
    let Response::HistoryList(h) = out.unwrap() else {
        panic!()
    };
    assert_eq!(h.steps.len(), 3);
    assert_eq!(s.known, first);
    assert_eq!(leftovers(&d), Vec::<String>::new());
}
