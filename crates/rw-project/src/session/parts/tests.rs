//! The life of a row: brought by an edit, left pending by everything the
//! session did not do, filled, undone, and never wrong in between. The kernel
//! is a stand-in in this process ([`Fake`]) that can be told to fail, and can
//! let the project change while it works.

mod assembly;
mod bodies;
mod bring;
mod commands;
mod drawing;
mod faces;
mod fonts;
mod kept;
mod looks;
mod mounts;
mod outlines;
mod outside;
mod pictures;
mod place;
mod placed;
mod real;
mod reference;
mod rocket;
mod shapes;
mod sketch;
mod solids;
mod told;
mod upgrade;

#[path = "../../bin/double/quiet.rs"]
mod quiet;

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use rw_api::{HistoryRestoreIn, ModelGetIn, ModelPatchIn};
use rw_model::PatchOp;
use rw_model::parts::HEADER;
use rw_part::document::{PartDoc, QuantityKind, Value as PartValue};
use rw_part::worker::double::{self, Act};
use rw_part::worker::{BuildPart, Call, Output, PartBuilt};
use serde_json::json;

use quiet::quiet;

use super::super::{SessionOptions, SyncOutcome};
use super::fill::Job;
use super::*;
use crate::cad::{CadAnswer, CadRequest};
use crate::journal::{Point, on_point};
use crate::layout;
use crate::library::{Library, manifest_lib};
use crate::testutil::{TempDir, fixture_project, wait_until};

type Hook = Box<dyn FnMut(&BuildPart) -> Option<CadErrorCode> + Send>;

/// Changes an answer and the mesh files that go with it.
type Rework = Box<dyn Fn(&BuildPart, &mut PartBuilt, &mut Vec<u8>) + Send>;

/// Changes the answer to any other question.
type Change = Box<dyn Fn(&Call, &mut Output) + Send>;

/// A kernel with no process: `double`'s numbers, times `scale`.
struct Fake {
    pin: String,
    scale: f64,
    asked: Mutex<Vec<BuildPart>>,
    /// Everything else it was asked.
    questions: Mutex<Vec<Call>>,
    /// Runs before any of these is answered.
    asking: Mutex<Option<Box<dyn FnMut() + Send>>>,
    changing: Mutex<Option<Change>>,
    /// What every one of them ends with.
    failing: Mutex<Option<CadErrorCode>>,
    /// Runs while the "kernel works"; a code it returns ends the build.
    hook: Mutex<Option<Hook>>,
    rework: Mutex<Option<Rework>>,
    gone: AtomicBool,
}

impl Fake {
    fn new() -> Arc<Fake> {
        Fake::of("pin-1", 1.0)
    }

    fn of(pin: &str, scale: f64) -> Arc<Fake> {
        Arc::new(Fake {
            pin: pin.into(),
            scale,
            asked: Mutex::default(),
            questions: Mutex::default(),
            asking: Mutex::default(),
            changing: Mutex::default(),
            failing: Mutex::default(),
            hook: Mutex::default(),
            rework: Mutex::default(),
            gone: AtomicBool::new(false),
        })
    }

    /// The parts asked for since the last call.
    fn asked(&self) -> Vec<String> {
        let mut asked = self.asked.lock().unwrap();
        asked.drain(..).map(|b| b.part.id).collect()
    }

    /// What was asked since the last call but builds.
    fn questions(&self) -> Vec<Call> {
        self.questions.lock().unwrap().drain(..).collect()
    }

    fn during(&self, f: impl FnMut(&BuildPart) -> Option<CadErrorCode> + Send + 'static) {
        *self.hook.lock().unwrap() = Some(Box::new(f));
    }

    /// Runs `f` in the first build from now on.
    fn once(&self, f: impl FnOnce() + Send + 'static) {
        let mut f = Some(f);
        self.during(move |_| {
            if let Some(f) = f.take() {
                f();
            }
            None
        });
    }

    fn unhook(&self) {
        *self.hook.lock().unwrap() = None;
    }
}

impl CadService for Fake {
    fn call(&self, request: CadRequest) -> Result<CadAnswer, CadError> {
        if self.gone.load(Ordering::SeqCst) {
            return Err(CadError::new(CadErrorCode::Unavailable, "no worker"));
        }
        // Every request has with it the files it names, whoever sends it.
        (request.call.split(&request.payload)).unwrap_or_else(|e| panic!("{e}"));
        let b = match request.call {
            Call::BuildPart(b) => b,
            other => {
                self.questions.lock().unwrap().push(other.clone());
                if let Some(f) = &mut *self.asking.lock().unwrap() {
                    f();
                }
                if let Some(code) = *self.failing.lock().unwrap() {
                    return Err(CadError::new(code, "as told"));
                }
                let answer = double::answer_to(&other);
                let answer = answer.unwrap_or_else(|| panic!("asked for {other:?}"));
                return quiet(&other, answer).map(|(mut output, payload)| {
                    if let Some(f) = &*self.changing.lock().unwrap() {
                        f(&other, &mut output);
                    }
                    CadAnswer { output, payload }
                });
            }
        };
        self.asked.lock().unwrap().push((*b).clone());
        // Out of its place while it runs: it may cause a build itself.
        let hook = self.hook.lock().unwrap().take();
        if let Some(mut hook) = hook {
            let fault = hook(&b);
            self.hook.lock().unwrap().get_or_insert(hook);
            if let Some(code) = fault {
                return Err(CadError::new(code, "as told"));
            }
        }
        match double::build(&b) {
            Act::Answer(mut built) | Act::Slow(_, mut built) => {
                let mut payload = double::payload(&built);
                built.summary.volume *= self.scale;
                // This one plays a kernel.
                built.warnings.retain(|w| w.message != PartBuilt::MADE_UP);
                if let Some(f) = &*self.rework.lock().unwrap() {
                    f(&b, &mut built, &mut payload);
                }
                Ok(CadAnswer {
                    output: Output::PartBuilt(built),
                    payload,
                })
            }
            Act::Hang => Err(CadError::new(CadErrorCode::Deadline, "120 s")),
            Act::Crash => Err(CadError::new(CadErrorCode::WorkerDied, "it ended")),
        }
    }

    fn kernel_pin(&self) -> &str {
        &self.pin
    }
}

// ---- a project ----------------------------------------------------------------

/// A part with one parameter and a plane; `more` adds features.
fn part(length: &str, offset: &str, more: &str) -> String {
    let text = format!(
        r#"format = 1
name = "Block"
next_id = 9
[params.length]
value = "{length}"
kind = "length"
[[features]]
id = "f1"
name = "Up"
kind = "plane"
base = {{ plane = "xy" }}
offset = "{offset}"
{more}"#
    );
    rw_part::document::format_text("parts/x.part.toml", &text).unwrap()
}

fn plain(length: &str) -> String {
    part(length, "= params.length", "")
}

/// One that reads the rocket.
fn reader(length: &str) -> String {
    part(length, "= rocket.params.span + params.length", "")
}

/// One that is cut with another part.
fn cut_with(length: &str, other: &str) -> String {
    let cut = format!(
        r#"[[features]]
id = "f2"
name = "Cut"
kind = "boolean"
operation = "subtract"
target = {{ body = "a" }}
tools = [{{ part = "{other}" }}]
"#
    );
    part(length, "= params.length", &cut)
}

fn file(id: &str) -> String {
    path_of(id)
}

fn write(d: &TempDir, rel: &str, text: &str) {
    std::fs::create_dir_all(d.path().join("parts")).unwrap();
    std::fs::write(d.path().join(rel), text).unwrap();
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

fn open_with(d: &TempDir, cad: &Arc<Fake>) -> Session {
    Session::open(d.path(), SessionOptions::writer().with_cad(cad.clone())).unwrap()
}

/// The fixture rocket with `parts`, everything built.
fn project(tag: &str, parts: &[(&str, String)]) -> (TempDir, Arc<Fake>, Session) {
    let d = TempDir::new(tag);
    fixture_project(d.path());
    for (id, text) in parts {
        write(&d, &file(id), text);
    }
    let cad = Fake::new();
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    for (id, _) in parts {
        assert_eq!(status(&s, id), PartStatus::Current, "{id}");
    }
    cad.asked();
    (d, cad, s)
}

fn shared(s: Session) -> SharedSession {
    Arc::new(Mutex::new(s))
}

fn status(s: &Session, id: &str) -> PartStatus {
    s.model.parts[id].status
}

fn volume(s: &Session, id: &str) -> f64 {
    s.model.parts[id].row.as_ref().unwrap().volume
}

/// The rocket's name, which no part reads.
fn name(s: &Session) -> String {
    s.model_value()["name"].as_str().unwrap().to_owned()
}

/// The sources on disk.
fn disk(d: &TempDir) -> BTreeMap<String, String> {
    layout::read_project(d.path()).unwrap().sources
}

/// Every step as its number, title and kind.
fn steps(s: &Session) -> Vec<(u32, String, bool)> {
    (s.steps().unwrap().into_iter())
        .map(|s| (s.seq, s.title, s.kind.as_deref() == Some(rw_api::STEP_FILL)))
        .collect()
}

fn last(s: &Session) -> String {
    format!("step:{}", s.steps().unwrap().last().unwrap().seq)
}

/// Sets the length of a part.
fn set_length<'a>(
    id: &'a str,
    length: &'a str,
) -> impl Fn(&Session) -> Result<PlannedEdit, ApiError> + 'a {
    move |s| {
        let mut doc: PartDoc = s.store().part(id).unwrap().clone();
        doc.params.get_mut("length").unwrap().value =
            PartValue::parse(length, QuantityKind::Length).unwrap();
        Ok(s.store().preview_part(id, Some(&doc)).unwrap())
    }
}

const EDIT: EditInfo<'_> = EditInfo {
    tool: "part_edit",
    title: "Edit",
    dry_run: false,
};

fn lengthen(s: &mut Session, id: &str, length: &str) -> Result<MutationOut, ApiError> {
    s.edit_part(&set_length(id, length), EDIT, &ctx())
}

fn set(path: &str, value: &str) -> Command {
    Command::ModelPatch(ModelPatchIn {
        ops: vec![PatchOp::Add {
            path: path.into(),
            value: json!(value),
        }],
        dry_run: false,
        solids: false,
        label: None,
    })
}

fn patched(r: Result<Response, ApiError>) -> Result<MutationOut, ApiError> {
    r.map(|r| match r {
        Response::ModelPatch(o) | Response::HistoryRestore(o) => o,
        other => panic!("{other:?}"),
    })
}

fn restore(s: &mut Session, version: &str) -> MutationOut {
    let cmd = Command::HistoryRestore(HistoryRestoreIn {
        version: version.into(),
        dry_run: false,
        confirm_delete: true,
    });
    patched(s.execute(&cmd, &ctx())).unwrap()
}

/// What an editor or `git checkout` does, seen by the next look at the disk.
fn hand_edit(d: &TempDir, s: &mut Session, id: &str, text: &str) {
    write(d, &file(id), text);
    let r = s.sync_from_disk(Origin::Watcher).unwrap();
    assert!(matches!(r, SyncOutcome::Applied(Some(_))), "{r:?}");
}

/// The lock on disk says what the session does, and its headers are those of
/// the documents on disk.
fn assert_true(d: &TempDir, s: &Session) {
    let files = disk(d);
    assert_eq!(files, *s.known);
    let mut store = TomlStore::load(files).unwrap();
    let lib = layout::read_project(d.path()).unwrap().lib;
    let lib = Library::load(&lib, manifest_lib(store.sources()));
    store.set_fonts(lib.fonts);
    assert_eq!(refreshed(&store, &|_| false), None, "a header is behind");
    assert_eq!(store.lock(), s.store.lock());
}

// ---- edits --------------------------------------------------------------------

#[test]
fn an_edit_and_its_row_are_one_step() {
    let (d, cad, mut s) = project("pl-edit", &[("a", plain("10 mm"))]);
    let before = steps(&s).len();
    let out = lengthen(&mut s, "a", "20 mm").unwrap();
    let files: Vec<&str> = out.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, [file("a").as_str(), PART_LOCK]);
    assert_eq!(out.warnings, [""; 0]);
    assert_eq!(steps(&s).len(), before + 1);
    assert_eq!(status(&s, "a"), PartStatus::Current);
    // 1 + 20 (the parameter) + 20 (the plane), in mm^3.
    assert_eq!(volume(&s, "a"), 41e-9);
    assert_eq!(cad.asked(), ["a"]);
    assert_true(&d, &s);
    // One row: nothing refers to the shorter one any more.
    assert_eq!(s.store.lock().parts["a"].rows.len(), 1);
    assert!(disk(&d)[PART_LOCK].starts_with(HEADER));

    // The rocket's own identity does not depend on it.
    let runs = s.model.model_hash.clone();
    lengthen(&mut s, "a", "30 mm").unwrap();
    assert_eq!(s.model.model_hash, runs);

    // A dry run says the same and writes nothing.
    let was = (disk(&d), steps(&s));
    let dry = EditInfo {
        dry_run: true,
        ..EDIT
    };
    let out = s.edit_part(&set_length("a", "40 mm"), dry, &ctx()).unwrap();
    assert_eq!(out.files.len(), 2);
    assert_eq!((disk(&d), steps(&s)), was);
}

/// A part and a copy of its file have one key, and both get their row.
#[test]
fn a_part_and_its_copy_are_both_filled() {
    let (d, _, mut s) = project("pl-copy", &[("a", plain("10 mm"))]);
    let text = disk(&d)[&file("a")].clone();
    hand_edit(&d, &mut s, "b", &text);
    hand_edit(&d, &mut s, "c", &text);
    s.fill_parts().unwrap();
    for id in ["b", "c"] {
        assert_eq!(status(&s, id), PartStatus::Current, "{id}");
    }
}

/// A build adds the records it needs to the document, and the part is then
/// known by the state that leaves: no second build.
#[test]
fn records_come_with_the_edit_and_are_built_once() {
    let (d, cad, s) = project("pl-record", &[("a", plain("10 mm"))]);
    let doc = s.store.part("a").unwrap();
    assert_eq!(doc.features[0].record.as_ref().unwrap()["made"], "f1");
    assert!(disk(&d)[&file("a")].contains("made"));
    assert!(s.part_built("a").is_some_and(|b| b.features[0].id == "f1"));
    // Another session, and a lock without rows: the cache has it.
    drop(s);
    std::fs::remove_file(d.path().join(PART_LOCK)).unwrap();
    let mut s = open_with(&d, &cad);
    assert_eq!(status(&s, "a"), PartStatus::Pending);
    s.fill_parts().unwrap();
    assert_eq!(status(&s, "a"), PartStatus::Current);
    assert_eq!(cad.asked(), [""; 0]);
}

/// A build that does not end well has written nothing: no file, no step.
#[test]
fn a_fault_writes_nothing() {
    let (d, cad, mut s) = project("pl-fault", &[("a", plain("10 mm"))]);
    let was = (disk(&d), steps(&s), s.model.clone());
    for (code, api) in [
        (CadErrorCode::WorkerDied, ApiErrorCode::CadFailed),
        (CadErrorCode::Deadline, ApiErrorCode::CadFailed),
        (CadErrorCode::Memory, ApiErrorCode::CadFailed),
        (CadErrorCode::Unavailable, ApiErrorCode::CadUnavailable),
        (CadErrorCode::PinMismatch, ApiErrorCode::CadUnavailable),
    ] {
        cad.during(move |_| Some(code));
        let e = lengthen(&mut s, "a", "20 mm").unwrap_err();
        assert_eq!(e.code, api, "{e:?}");
        assert!(e.message.contains("part `a`"), "{e:?}");
        assert_eq!((disk(&d), steps(&s), s.model.clone()), was, "{code}");
    }
    // The same edit goes through once the kernel works.
    cad.unhook();
    lengthen(&mut s, "a", "20 mm").unwrap();
    assert_eq!(status(&s, "a"), PartStatus::Current);
}

#[test]
fn a_rocket_edit_brings_the_rows_of_the_parts_it_feeds() {
    let parts = [("a", reader("10 mm")), ("b", plain("10 mm"))];
    let (d, cad, mut s) = project("pl-rocket", &parts);
    let out = patched(s.execute(&set("/params/span/value", "60 mm"), &ctx())).unwrap();
    assert_eq!(out.warnings, [""; 0]);
    assert_eq!(cad.asked(), ["a"]);
    assert_eq!(volume(&s, "a"), 81e-9);
    assert_true(&d, &s);
    let files: Vec<&str> = out.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, ["rocket.rw.toml", PART_LOCK]);

    // With no worker the rocket can still be edited, and says what waits.
    cad.gone.store(true, Ordering::SeqCst);
    let out = patched(s.execute(&set("/params/span/value", "70 mm"), &ctx())).unwrap();
    assert!(out.step.is_some());
    assert!(out.warnings[0].contains("`a`"), "{:?}", out.warnings);
    assert_eq!(status(&s, "a"), PartStatus::Pending);
    assert_eq!(status(&s, "b"), PartStatus::Current);
    assert_true(&d, &s);
    // Said once, not with every edit after it.
    let out = patched(s.execute(&set("/name", "Other"), &ctx())).unwrap();
    assert_eq!(out.warnings, [""; 0]);

    // A part that breaks the kernel is the edit's fault.
    cad.gone.store(false, Ordering::SeqCst);
    cad.during(|_| Some(CadErrorCode::WorkerDied));
    let was = (disk(&d), steps(&s));
    let e = patched(s.execute(&set("/params/span/value", "75 mm"), &ctx())).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::CadFailed);
    assert_eq!((disk(&d), steps(&s)), was);
}

#[test]
fn a_part_made_with_another_is_built_after_it_and_a_circle_is_refused() {
    let parts = [("a", cut_with("10 mm", "b")), ("b", plain("5 mm"))];
    let (d, cad, mut s) = project("pl-order", &parts);
    let before = volume(&s, "a");
    lengthen(&mut s, "b", "7 mm").unwrap();
    assert_eq!(cad.asked(), ["b", "a"], "one edit, both rows");
    assert_ne!(volume(&s, "a"), before);
    assert_eq!(status(&s, "b"), PartStatus::Current);
    assert_true(&d, &s);
    // The request holds the other part as it is now.
    lengthen(&mut s, "a", "12 mm").unwrap();
    let asked = cad.asked.lock().unwrap().pop().unwrap();
    assert_eq!(asked.uses[0].id, "b");
    assert_eq!(asked.uses[0].values["/params/length/value"], 7.0);

    let was = (disk(&d), steps(&s));
    let circle = |s: &Session| {
        let doc = rw_part::document::parse(&file("b"), &cut_with("7 mm", "a")).unwrap();
        Ok(s.store().preview_part("b", Some(&doc)).unwrap())
    };
    let e = s.edit_part(&circle, EDIT, &ctx()).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert_eq!(e.diagnostics[0].code, "RW-E078");
    assert!(e.message.contains("a uses b uses a"), "{e:?}");
    assert_eq!((disk(&d), steps(&s)), was);

    // By hand it can be made: both are then without numbers, and both come
    // back when it is taken apart.
    hand_edit(&d, &mut s, "b", &cut_with("7 mm", "a"));
    assert_eq!(status(&s, "a"), PartStatus::Cyclic);
    assert_eq!(s.part_states()["b"], PartState::Cyclic);
    s.fill_parts().unwrap();
    hand_edit(&d, &mut s, "b", &plain("7 mm"));
    s.fill_parts().unwrap();
    assert_eq!(status(&s, "a"), PartStatus::Current);
}

// ---- what the session did not do ------------------------------------------------

/// A document edited by hand reads as pending at once, and until its build
/// lands; with no worker it stays so.
#[test]
fn a_hand_edit_is_pending_until_its_build_lands() {
    let (d, cad, mut s) = project("pl-hand", &[("a", plain("10 mm")), ("b", plain("3 mm"))]);
    let before = steps(&s).len();
    hand_edit(&d, &mut s, "a", &plain("20 mm"));
    assert_eq!(cad.asked(), [""; 0], "looking at the disk builds nothing");
    assert_eq!(status(&s, "a"), PartStatus::Pending);
    assert_eq!(s.model.parts["a"].row, None, "no older number");
    assert_eq!(status(&s, "b"), PartStatus::Current);
    assert_eq!(steps(&s).len(), before + 1, "the lock is in the same step");
    assert_true(&d, &s);
    // Looking again finds nothing.
    let r = s.sync_from_disk(Origin::Watcher).unwrap();
    assert_eq!(r, SyncOutcome::Unchanged);

    cad.gone.store(true, Ordering::SeqCst);
    s.fill_parts().unwrap();
    assert_eq!(s.part_states()["a"], PartState::Pending);
    assert_eq!(steps(&s).len(), before + 1);

    cad.gone.store(false, Ordering::SeqCst);
    s.fill_parts().unwrap();
    assert_eq!(cad.asked(), ["a"]);
    assert_eq!(volume(&s, "a"), 41e-9);
    let all = steps(&s);
    assert_eq!(all.len(), before + 2);
    assert!(all.last().unwrap().2, "{all:?}");
    assert_true(&d, &s);
    s.fill_parts().unwrap();
    assert_eq!(steps(&s), all, "nothing left to do");
}

/// A build that hangs is not started again on its own, and says so.
#[test]
fn a_part_that_cannot_be_built_is_tried_once() {
    let (d, cad, mut s) = project("pl-once", &[("a", plain("10 mm")), ("b", plain("3 mm"))]);
    hand_edit(&d, &mut s, "a", &plain("20 mm"));
    hand_edit(&d, &mut s, "b", &plain("4 mm"));
    cad.during(|b| (b.part.id == "a").then_some(CadErrorCode::Deadline));
    s.fill_parts().unwrap();
    s.fill_parts().unwrap();
    assert_eq!(cad.asked(), ["a", "b"]);
    assert_eq!(status(&s, "b"), PartStatus::Current);
    let states = s.part_states();
    assert!(matches!(&states["a"], PartState::Failed(m) if m.contains("cad_deadline")));
    // Another state is another try.
    cad.unhook();
    hand_edit(&d, &mut s, "a", &plain("21 mm"));
    s.fill_parts().unwrap();
    assert_eq!(status(&s, "a"), PartStatus::Current);
}

/// Who asks for a build gets another try, and so does everybody once the limits
/// it ran past are others. Nobody tries on their own.
#[test]
fn a_build_that_failed_is_tried_again_when_asked_for() {
    for how in [CadErrorCode::WorkerDied, CadErrorCode::Deadline] {
        let (d, cad, mut s) = project("pl-again", &[("a", plain("10 mm"))]);
        let fails = || cad.during(move |_| Some(how));
        fails();
        hand_edit(&d, &mut s, "a", &plain("20 mm"));
        s.fill_parts().unwrap();
        s.fill_parts().unwrap();
        assert_eq!(cad.asked(), ["a"]);
        let build = Command::PartBuild(rw_api::PartBuildIn {});
        // It fails again: once for each time it is asked for.
        s.execute(&build, &ctx()).unwrap();
        assert_eq!(cad.asked(), ["a"]);
        cad.unhook();
        s.fill_parts().unwrap();
        assert_eq!(cad.asked(), [""; 0]);
        assert!(matches!(&s.part_states()["a"], PartState::Failed(_)));
        s.execute(&build, &ctx()).unwrap();
        assert_eq!(status(&s, "a"), PartStatus::Current);

        fails();
        hand_edit(&d, &mut s, "a", &plain("30 mm"));
        s.fill_parts().unwrap();
        cad.unhook();
        cad.asked();
        let path = d.path().join("rocketwright.toml");
        let text = std::fs::read_to_string(&path).unwrap() + "\n[cad]\ntimeout = \"5 min\"\n";
        std::fs::write(path, text).unwrap();
        s.sync_from_disk(Origin::Watcher).unwrap();
        s.fill_parts().unwrap();
        let again = how == CadErrorCode::Deadline;
        assert_eq!(!cad.asked().is_empty(), again, "{how}");
        assert_eq!(status(&s, "a") == PartStatus::Current, again);
    }
}

/// Without the right to write, a session still never shows a stale number.
#[test]
fn a_session_that_only_reads_brings_the_headers_in_line_for_itself() {
    let (d, cad, s) = project("pl-read", &[("a", plain("10 mm"))]);
    drop(s);
    write(&d, &file("a"), &plain("20 mm"));
    let was = disk(&d);
    let mut s = Session::open(d.path(), SessionOptions::read_only().with_cad(cad.clone())).unwrap();
    assert_eq!(status(&s, "a"), PartStatus::Pending);
    let shown = &s.files().files[PART_LOCK];
    assert_ne!(shown, &was[PART_LOCK], "what it serves is in line too");
    assert_eq!(s.report.inputs[PART_LOCK], super::super::blake3_hex(shown));
    for _ in 0..2 {
        let r = s.sync_from_disk(Origin::Watcher).unwrap();
        assert_eq!(r, SyncOutcome::Unchanged);
    }
    s.fill_parts().unwrap();
    write(&d, &file("a"), &plain("30 mm"));
    assert_eq!(
        s.sync_from_disk(Origin::Watcher).unwrap(),
        SyncOutcome::Applied(None)
    );
    assert_eq!(status(&s, "a"), PartStatus::Pending);
    assert_eq!(disk(&d)[PART_LOCK], was[PART_LOCK]);
    // Back as it was, the lock on disk is right again.
    write(&d, &file("a"), &s_text(&was, "a"));
    s.sync_from_disk(Origin::Watcher).unwrap();
}

fn s_text(files: &BTreeMap<String, String>, id: &str) -> String {
    files[&file(id)].clone()
}

/// A document that does not parse keeps its header and row, and nothing is
/// written over it.
#[test]
fn a_broken_document_is_left_alone() {
    let (d, cad, mut s) = project("pl-broken", &[("a", plain("10 mm")), ("b", plain("3 mm"))]);
    hand_edit(&d, &mut s, "b", &plain("4 mm"));
    write(&d, &file("a"), "format = 1\nname = ");
    s.sync_from_disk(Origin::Watcher).unwrap();
    s.fill_parts().unwrap();
    assert_eq!(cad.asked(), [""; 0]);
    assert_eq!(disk(&d)[&file("a")], "format = 1\nname = ");
    // Opened like this, `a` is known by what the lock says of it.
    drop(s);
    let mut s = open_with(&d, &cad);
    assert_eq!(status(&s, "a"), PartStatus::Current);
    assert_eq!(status(&s, "b"), PartStatus::Pending);
    // An edit elsewhere goes through and leaves it.
    let out = lengthen(&mut s, "b", "5 mm").unwrap();
    assert!(out.files.iter().all(|f| f.path != file("a")));
    assert_eq!(disk(&d)[&file("a")], "format = 1\nname = ");
    assert_eq!(volume(&s, "a"), 21e-9);
}

/// Opened on a document that does not parse, the session cannot write what it
/// finds changed in another. It does as soon as the broken one is good again,
/// or gone.
#[test]
fn a_lock_that_could_not_be_written_is_written_later() {
    for gone in [false, true] {
        let (d, cad, s) = project("pl-later", &[("a", plain("10 mm")), ("b", plain("3 mm"))]);
        let good = disk(&d)[&file("a")].clone();
        drop(s);
        write(&d, &file("a"), "format = ");
        write(&d, &file("b"), &plain("4 mm"));
        let was = disk(&d)[PART_LOCK].clone();
        let mut s = open_with(&d, &cad);
        assert_eq!(status(&s, "b"), PartStatus::Pending);
        assert_eq!(disk(&d)[PART_LOCK], was);

        if gone {
            std::fs::remove_file(d.path().join(file("a"))).unwrap();
        } else {
            write(&d, &file("a"), &good);
        }
        let r = s.sync_from_disk(Origin::Watcher).unwrap();
        assert!(matches!(r, SyncOutcome::Applied(Some(_))), "{r:?}");
        assert_eq!(s.model.parts.contains_key("a"), !gone);
        assert_eq!(status(&s, "b"), PartStatus::Pending);
        assert_true(&d, &s);
        let r = s.sync_from_disk(Origin::Watcher).unwrap();
        assert_eq!(r, SyncOutcome::Unchanged);
        s.fill_parts().unwrap();
        assert_eq!(status(&s, "b"), PartStatus::Current);
        assert_true(&d, &s);
    }
}

/// A pull that brings a document and its rows changes nothing further.
#[test]
fn a_lock_that_comes_with_its_documents_is_taken_as_it_is() {
    let (d, cad, mut s) = project("pl-pull", &[("a", plain("10 mm"))]);
    let old = disk(&d);
    lengthen(&mut s, "a", "20 mm").unwrap();
    let new = disk(&d);
    drop(s);
    for files in [&old, &new] {
        for (p, t) in files {
            write(&d, p, t);
        }
        let s = open_with(&d, &cad);
        assert_eq!(status(&s, "a"), PartStatus::Current);
        assert_eq!(&disk(&d), files);
    }
    assert_eq!(cad.asked(), ["a"]);
}

// ---- undo -----------------------------------------------------------------------

#[test]
fn undo_goes_back_across_a_fill() {
    let (d, cad, mut s) = project("pl-undo", &[("a", plain("10 mm"))]);
    let before = last(&s);
    hand_edit(&d, &mut s, "a", &plain("20 mm"));
    s.fill_parts().unwrap();
    let filled = last(&s);
    cad.asked();
    restore(&mut s, &before);
    assert_eq!(volume(&s, "a"), 21e-9);
    restore(&mut s, &filled);
    assert_eq!(volume(&s, "a"), 41e-9);
    assert_eq!(cad.asked(), [""; 0]);
    assert_true(&d, &s);
}

/// A by hand, an unrelated B, then A's fill: undoing B keeps A with its row,
/// though the state it goes back to had none; redoing brings B back.
#[test]
fn undoing_an_edit_made_before_a_fill_keeps_the_row() {
    let (d, cad, mut s) = project("pl-between", &[("a", plain("10 mm"))]);
    hand_edit(&d, &mut s, "a", &plain("20 mm"));
    let a = last(&s);
    patched(s.execute(&set("/name", "B"), &ctx())).unwrap();
    s.fill_parts().unwrap();
    let all = last(&s);
    cad.asked();

    let out = restore(&mut s, &a);
    assert_eq!(out.warnings, [""; 0]);
    assert_eq!(volume(&s, "a"), 41e-9);
    assert_eq!(name(&s), "Store");
    assert_true(&d, &s);
    restore(&mut s, &all);
    assert_eq!((volume(&s, "a"), name(&s).as_str()), (41e-9, "B"));
    assert_eq!(cad.asked(), [""; 0]);

    // Read back, that step is as it was: pending.
    let get = |s: &mut Session, version: &str| {
        let cmd = Command::ModelGet(ModelGetIn {
            version: Some(version.into()),
            ..ModelGetIn::default()
        });
        match s.execute(&cmd, &ctx()).unwrap() {
            Response::ModelGet(o) => o.model.unwrap().parts["a"].clone(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(get(&mut s, &a).status, PartStatus::Pending);
    assert_eq!(get(&mut s, &all).row.unwrap().volume, 41e-9);
}

#[test]
fn a_past_step_reads_back_with_its_own_rows() {
    let (_d, cad, mut s) = project("pl-past", &[("a", plain("10 mm"))]);
    let first = last(&s);
    lengthen(&mut s, "a", "20 mm").unwrap();
    cad.asked();
    let (m, _) = s.evaluated_at(&first, None).unwrap();
    assert_eq!(m.parts["a"].row.as_ref().unwrap().volume, 21e-9);
    assert_eq!(volume(&s, "a"), 41e-9);
    assert_eq!(cad.asked(), [""; 0]);
}

/// Going back to a state never fails for want of a kernel.
#[test]
fn a_restore_is_possible_without_a_kernel() {
    let (d, cad, mut s) = project("pl-restore", &[("a", plain("10 mm"))]);
    hand_edit(&d, &mut s, "a", &plain("20 mm"));
    let pending = last(&s);
    lengthen(&mut s, "a", "30 mm").unwrap();
    for how in [CadErrorCode::Unavailable, CadErrorCode::WorkerDied] {
        cad.during(move |_| Some(how));
        let out = restore(&mut s, &pending);
        assert!(out.step.is_some());
        assert!(out.warnings[0].contains("`a`"), "{how}");
        assert_eq!(status(&s, "a"), PartStatus::Pending);
        cad.unhook();
        lengthen(&mut s, "a", "30 mm").unwrap();
    }
    // With one, it brings the row.
    let out = restore(&mut s, &pending);
    assert_eq!(out.warnings, [""; 0]);
    assert_eq!(volume(&s, "a"), 41e-9);
}

// ---- a crash ---------------------------------------------------------------------

/// Whatever the point a fill dies at, the next session finds the project as
/// before it or as after it, and no edit nobody made.
#[test]
fn a_crash_in_a_fill_leaves_no_stray_step() {
    for point in [
        Point::Staged,
        Point::Journaled,
        Point::Placed(0),
        Point::Placed(1),
        Point::Recorded,
        Point::Cleared,
    ] {
        let (d, cad, mut s) = project("pl-crash", &[("a", plain("10 mm"))]);
        hand_edit(&d, &mut s, "a", &plain("20 mm"));
        let before = steps(&s);
        on_point(Some(Box::new(move |p| {
            if p == point {
                resume_unwind(Box::new("crash"));
            }
            Ok(())
        })));
        let r = catch_unwind(AssertUnwindSafe(move || s.fill_parts()));
        on_point(None);
        assert!(r.is_err(), "{point:?} was never reached");

        let mut s = open_with(&d, &cad);
        let after = steps(&s);
        if point == Point::Staged {
            assert_eq!(after, before, "{point:?}");
            s.fill_parts().unwrap();
        }
        let after = steps(&s);
        assert_eq!(after.len(), before.len() + 1, "{point:?}: {after:?}");
        assert!(after.last().unwrap().2, "{point:?}: {after:?}");
        assert_eq!(volume(&s, "a"), 41e-9);
        assert_eq!(s.take_conflicts(), []);
        assert_true(&d, &s);
    }
}

// ---- another kernel ----------------------------------------------------------------

#[test]
fn opening_after_a_pin_change_keeps_what_the_new_kernel_agrees_with() {
    let (d, _, s) = project("pl-pin", &[("a", plain("10 mm"))]);
    let was = (disk(&d), steps(&s));
    drop(s);
    let same = Fake::of("pin-2", 1.0 + 1e-9);
    let mut s = open_with(&d, &same);
    assert_eq!(status(&s, "a"), PartStatus::Current);
    s.fill_parts().unwrap();
    s.fill_parts().unwrap();
    assert_eq!(same.asked(), ["a"], "looked at once");
    assert_eq!(s.part_states()["a"], PartState::Current);
    assert_eq!((disk(&d), steps(&s)), was);
    drop(s);

    let other = Fake::of("pin-3", 1.01);
    let mut s = open_with(&d, &other);
    let e = s.accept_rebuilt("a", &ctx()).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::NotFound);
    s.fill_parts().unwrap();
    match &s.part_states()["a"] {
        PartState::Differs(r) => assert_eq!(r.row.as_ref().unwrap().volume, 21.21e-9),
        other => panic!("{other:?}"),
    }
    assert_eq!((disk(&d), steps(&s)), was, "reported, not written");
    assert_eq!(volume(&s, "a"), 21e-9);
    let out = s.accept_rebuilt("a", &ctx()).unwrap();
    assert!(out.step.is_some());
    assert_eq!(volume(&s, "a"), 21.21e-9);
    assert_eq!(s.part_states()["a"], PartState::Current);
    assert!(!steps(&s).last().unwrap().2, "somebody did this");
    assert_eq!(other.asked(), ["a"]);
    assert_true(&d, &s);
}

// ---- while the kernel works ----------------------------------------------------------

fn go(s: &SharedSession) -> std::sync::MutexGuard<'_, Session> {
    s.try_lock()
        .expect("the session is locked while a part is built")
}

#[test]
fn two_edits_to_different_parts_made_during_one_build_both_survive() {
    let parts = [("a", plain("10 mm")), ("b", plain("3 mm"))];
    let (d, cad, s) = project("pl-two", &parts);
    let s = shared(s);
    let other = s.clone();
    cad.once(move || {
        edit_part_shared(&other, &set_length("b", "4 mm"), EDIT, &ctx()).unwrap();
    });
    edit_part_shared(&s, &set_length("a", "20 mm"), EDIT, &ctx()).unwrap();
    cad.unhook();
    assert_eq!(cad.asked(), ["a", "b"], "each built once");
    let s = go(&s);
    assert_eq!((volume(&s, "a"), volume(&s, "b")), (41e-9, 9e-9));
    assert_true(&d, &s);
    let last: Vec<_> = steps(&s).into_iter().rev().take(2).map(|s| s.1).collect();
    assert_eq!(last, ["Edit", "Edit"]);
}

#[test]
fn a_rocket_edit_made_during_a_build_survives() {
    let (d, cad, s) = project("pl-field", &[("a", reader("10 mm"))]);
    let s = shared(s);
    let other = s.clone();
    cad.once(move || {
        execute_shared(&other, &set("/name", "Meanwhile"), &ctx()).unwrap();
    });
    // The two write one file.
    execute_shared(&s, &set("/params/span/value", "60 mm"), &ctx()).unwrap();
    cad.unhook();
    assert_eq!(cad.asked(), ["a"], "the build is used again");
    let s = go(&s);
    assert_eq!(name(&s), "Meanwhile");
    assert_eq!(volume(&s, "a"), 81e-9);
    assert_true(&d, &s);
}

/// What an edit relied on is checked again on the project it is made to.
#[test]
fn a_replay_checks_the_preconditions_again() {
    let (d, cad, s) = project("pl-again", &[("a", plain("10 mm"))]);
    let s = shared(s);
    let add = |s: &Session| {
        if s.store().part("new").is_some() {
            return Err(err(ApiErrorCode::Conflict, "`new` is taken"));
        }
        let doc = rw_part::document::parse(&file("new"), &plain("1 mm")).unwrap();
        Ok(s.store().preview_part("new", Some(&doc)).unwrap())
    };
    let other = s.clone();
    cad.once(move || {
        edit_part_shared(&other, &add, EDIT, &ctx()).unwrap();
    });
    let e = edit_part_shared(&s, &add, EDIT, &ctx()).unwrap_err();
    cad.unhook();
    assert_eq!(e.code, ApiErrorCode::Conflict);
    assert_true(&d, &go(&s));
}

#[test]
fn a_project_that_keeps_moving_is_busy() {
    let (d, cad, s) = project("pl-busy", &[("a", reader("10 mm"))]);
    let s = shared(s);
    let other = s.clone();
    let mut n = 50;
    cad.during(move |_| {
        // Written as text, so that this edit asks for no build itself.
        n += 1;
        let mut s = go(&other);
        let text = s.known["rocket.rw.toml"].replacen(
            &format!("value = \"{} mm\"", n - 1),
            &format!("value = \"{n} mm\""),
            1,
        );
        std::fs::write(s.root.join("rocket.rw.toml"), text).unwrap();
        s.sync_from_disk(Origin::Watcher).unwrap();
        None
    });
    let e = edit_part_shared(&s, &set_length("a", "20 mm"), EDIT, &ctx()).unwrap_err();
    cad.unhook();
    assert_eq!(e.code, ApiErrorCode::Busy);
    assert_eq!(cad.asked().len(), 4, "once, and for each of three replays");
    let s = go(&s);
    let doc = s.store.part("a").unwrap();
    assert_eq!(doc.params["length"].value.to_string(), "10 mm");
    assert!(steps(&s).iter().all(|s| s.1 != "Edit"));
    assert_true(&d, &s);
}

/// The lock is free while a part is built, and a hand edit is answered for at
/// once.
#[test]
fn reads_are_answered_while_a_part_is_built() {
    let (d, cad, mut s) = project("pl-reads", &[("a", plain("10 mm"))]);
    let read = |s: &mut Session| {
        let cmd = Command::ModelGet(ModelGetIn::default());
        match s.execute(&cmd, &ctx()).unwrap() {
            Response::ModelGet(o) => o.model.unwrap().parts["a"].clone(),
            other => panic!("{other:?}"),
        }
    };
    // Right after a hand edit, before any watcher.
    write(&d, &file("a"), &plain("20 mm"));
    assert_eq!(read(&mut s).status, PartStatus::Pending);
    assert_eq!(cad.asked(), [""; 0]);

    let s = shared(s);
    let other = s.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    cad.once(move || {
        let mut s = go(&other);
        tx.send((read(&mut s), s.part_states()["a"].clone()))
            .unwrap();
    });
    fill_parts_shared(&s).unwrap();
    cad.unhook();
    let (part, state) = rx.recv().unwrap();
    assert_eq!(part.status, PartStatus::Pending);
    assert_eq!(state, PartState::Building);
    assert_eq!(volume(&go(&s), "a"), 41e-9);
}

/// A result for a part that has changed meanwhile is not written.
#[test]
fn a_fill_that_comes_too_late_is_dropped() {
    let (d, cad, mut s) = project("pl-late", &[("a", plain("10 mm"))]);
    hand_edit(&d, &mut s, "a", &plain("20 mm"));
    let s = shared(s);
    let root = d.path().to_path_buf();
    cad.once(move || {
        std::fs::write(root.join(path_of("a")), plain("30 mm")).unwrap();
    });
    fill_parts_shared(&s).unwrap();
    cad.unhook();
    assert_eq!(cad.asked(), ["a", "a"]);
    let s = go(&s);
    assert_eq!(volume(&s, "a"), 61e-9);
    let fills = steps(&s).iter().filter(|s| s.2).count();
    assert_eq!(fills, 2, "the first one of the project, and this one");
    assert_true(&d, &s);
}

/// The thread beside the watcher: it fills what is there when it starts, and
/// what comes later, and ends with the session.
#[test]
fn the_filler_builds_what_the_watcher_brings() {
    let d = TempDir::new("pl-filler");
    fixture_project(d.path());
    write(&d, &file("a"), &plain("10 mm"));
    let cad = Fake::new();
    let s = shared(open_with(&d, &cad));
    let filler = PartFiller::start(&s).unwrap();
    let is = |v: f64| {
        let s = lock(&s);
        s.model.parts["a"]
            .row
            .as_ref()
            .is_some_and(|r| r.volume == v)
    };
    assert!(wait_until(60_000, || is(21e-9)));
    write(&d, &file("a"), &plain("20 mm"));
    lock(&s).sync_from_disk(Origin::Watcher).unwrap();
    assert!(wait_until(60_000, || is(41e-9)));
    drop(s);
    filler._thread.join().unwrap();
    assert!(!Path::new(&d.path().join(crate::journal::JOURNAL)).exists());
}

fn drawn(part: &str) -> Command {
    Command::PartGet(rw_api::PartGetIn {
        part: part.into(),
        meshes: true,
        ..Default::default()
    })
}

/// Three parts that are built, as a clone has them: their rows, and nothing the
/// program keeps for itself.
fn a_clone(tag: &str) -> (TempDir, Arc<Fake>, Session) {
    let parts = [("a", "10 mm"), ("b", "20 mm"), ("c", "30 mm")];
    let (d, _, s) = project(tag, &parts.map(|(id, length)| (id, plain(length))));
    drop(s);
    std::fs::remove_dir_all(d.path().join(".rw")).unwrap();
    let cad = Fake::new();
    let s = open_with(&d, &cad);
    (d, cad, s)
}

#[test]
fn the_filler_makes_what_a_clone_is_drawn_from_once_and_from_the_last_part_on() {
    let (d, cad, mut s) = a_clone("pl-clone");
    let next = |s: &mut Session| match s.next_drawing() {
        Some(Job::Draw(d)) => Some((d.request.part.id.clone(), d.request.key.clone())),
        _ => None,
    };
    let (last, key) = next(&mut s).unwrap();
    assert_eq!(last, "c");
    // One that somebody else has with a worker is theirs.
    s.parts.drawn.clear();
    let cache = s.parts.cache.clone();
    let making = cache.making(&key);
    assert_eq!(next(&mut s).unwrap().0, "b");
    drop(making);
    s.parts.drawn.clear();

    let s = shared(s);
    let filler = PartFiller::start(&s).unwrap();
    let there = |id: &str| {
        let s = lock(&s);
        let row = s.model.parts[id].row.as_ref();
        let key = row.map(|r| parts::build_key(&r.key, "pin-1"));
        let built = key.and_then(|k| s.parts.cache.get(&k));
        built.is_some_and(|b| s.parts.cache.meshes.has_all(&b.meshes))
    };
    assert!(wait_until(60_000, || there("a")));
    assert_eq!(cad.asked(), ["c", "b", "a"]);

    // Files that go later are made for whoever asks for them.
    std::fs::remove_dir_all(d.path().join(crate::cad::MESH_CACHE)).unwrap();
    write(&d, &file("a"), &plain("11 mm"));
    lock(&s).sync_from_disk(Origin::Watcher).unwrap();
    assert!(wait_until(60_000, || there("a")));
    drop(s);
    filler._thread.join().unwrap();
    assert_eq!(cad.asked(), ["a"]);
}

#[test]
fn two_who_want_the_same_meshes_have_them_made_once() {
    let (_d, cad, s) = a_clone("pl-once");
    let s = shared(s);
    let (other, second) = (s.clone(), Arc::new(Mutex::new(None)));
    let begun = second.clone();
    cad.once(move || {
        let asks = std::thread::spawn(move || execute_shared(&other, &drawn("a"), &ctx()));
        *begun.lock().unwrap() = Some(asks);
        std::thread::sleep(std::time::Duration::from_millis(50));
    });
    execute_shared(&s, &drawn("a"), &ctx()).unwrap();
    let second = second.lock().unwrap().take().unwrap();
    second.join().unwrap().unwrap();
    assert_eq!(cad.asked(), ["a"]);
}
