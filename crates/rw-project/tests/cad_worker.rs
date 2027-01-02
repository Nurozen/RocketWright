//! The CAD worker supervisor (`rw_project::cad`) against a stand-in worker
//! (`src/bin/rw-cad-worker-double.rs`): every way a worker can fail ends in a
//! coded error, leaves no process behind, and does not affect the next call.
//!
//! Waits are generous and never the thing under test: the machines that run
//! this are often busy.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rw_api::{ApiErrorCode, CadDoctorIn, CallCtx, Command, Origin, Response};
use rw_part::worker::frame::{FrameLimits, read_frame, write_frame};
use rw_part::worker::{Call, Hello, HelloReply, Output, Request, Step, TestCall};
use rw_project::cad::{
    CadConfig, CadError, CadErrorCode, CadLimits, CadRequest, CadRole, CadService, CadSupervisor,
    PASSED_ENV, doctor,
};
use rw_project::session::{EditInfo, PartState, edit_part_shared, execute_shared};
use rw_project::testutil::{TempDir, fixture_project};
use rw_project::{Session, SessionOptions, SharedSession};

const WORKER: &str = env!("CARGO_BIN_EXE_rw-cad-worker-double");
const PIN: &str = "double";
/// Longer than any test waits: a request meant to be cut short.
const FOREVER_MS: u64 = 600_000;

fn config() -> CadConfig {
    CadConfig {
        worker: Some(WORKER.into()),
        kernel_pin: PIN.into(),
        limits: CadLimits {
            start: Duration::from_secs(120),
            ..CadLimits::default()
        },
    }
}

fn supervisor(limits: impl FnOnce(&mut CadLimits)) -> CadSupervisor {
    let mut config = config();
    limits(&mut config.limits);
    CadSupervisor::new(config)
}

fn test(role: CadRole, call: TestCall) -> CadRequest {
    CadRequest::new(role, Call::Test(call))
}

fn ping(cad: &dyn CadService, role: CadRole) -> u32 {
    match cad.call(CadRequest::new(role, Call::Ping)).unwrap().output {
        Output::Pong { pid } => pid,
        other => panic!("{other:?}"),
    }
}

/// No such process, not even an unreaped one.
fn is_gone(pid: u32) -> bool {
    let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
    r != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < until, "still waiting: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// `request` fails with `code`, its worker is gone when the error arrives, and
/// the next call is answered by another process.
fn fails_cleanly(cad: &CadSupervisor, request: CadRequest, code: CadErrorCode) -> CadError {
    let role = request.role;
    let before = ping(cad, role);
    let e = cad.call(request).unwrap_err();
    assert_eq!(e.code, code, "{e}");
    assert!(is_gone(before), "{code}: worker {before} is still there");
    let after = ping(cad, role);
    assert_ne!(before, after);
    e
}

#[test]
fn a_worker_answers_and_is_kept() {
    let cad = supervisor(|_| {});
    let pid = ping(&cad, CadRole::Build);
    let bytes: Vec<u8> = (0..=255).cycle().take(3 << 20).collect();
    let echo = test(CadRole::Build, TestCall::Echo).with_payload(bytes.clone());
    assert_eq!(cad.call(echo).unwrap().payload, bytes);
    assert_eq!(ping(&cad, CadRole::Build), pid);
    drop(cad);
    assert!(is_gone(pid));
}

#[test]
fn a_refused_request_does_not_cost_the_worker() {
    let cad = supervisor(|_| {});
    let pid = ping(&cad, CadRole::Batch);
    let too_large = test(CadRole::Batch, TestCall::Echo).with_payload(vec![0; 257 << 20]);
    let e = cad.call(too_large).unwrap_err();
    assert_eq!(e.code, CadErrorCode::TooLarge);
    assert_eq!(ping(&cad, CadRole::Batch), pid);
}

#[test]
fn a_panic_is_reported_with_its_message() {
    let cad = supervisor(|_| {});
    let request = test(CadRole::Build, TestCall::Panic);
    let e = fails_cleanly(&cad, request, CadErrorCode::WorkerDied);
    assert!(e.message.contains("101"), "{e}");
    let detail = e.detail.unwrap();
    let stderr = detail["stderr"].as_str().unwrap();
    assert!(stderr.contains("asked to panic"), "{stderr}");
}

#[test]
fn an_exit_is_reported_with_its_code() {
    let cad = supervisor(|_| {});
    let request = test(CadRole::Build, TestCall::Exit { code: 7 });
    let e = fails_cleanly(&cad, request, CadErrorCode::WorkerDied);
    assert!(e.message.contains('7'), "{e}");
}

#[test]
fn a_hang_ends_at_the_limit_of_a_request() {
    let cad = supervisor(|l| l.call = Duration::from_millis(500));
    let request = test(CadRole::Sketch, TestCall::Sleep { ms: FOREVER_MS });
    let e = cad.call(request).unwrap_err();
    assert_eq!(e.code, CadErrorCode::Deadline);
}

fn feature(id: &str) -> Step {
    Step::Feature {
        part: "bracket".into(),
        id: id.into(),
    }
}

#[test]
fn a_slow_feature_ends_at_its_own_limit_and_is_named() {
    let cad = supervisor(|l| l.feature = Duration::from_millis(500));
    let steps = vec![feature("f2"), Step::Rest, feature("f3")];
    let hang = TestCall::Steps {
        steps: vec![feature("f7")],
        ms: FOREVER_MS,
    };
    let e = fails_cleanly(&cad, test(CadRole::Build, hang), CadErrorCode::Deadline);
    let said = "feature `f7` of `bracket` ran past its limit of 0.5 s and was stopped";
    assert_eq!(e.message, said);
    assert!(e.hint.as_deref().unwrap().contains("suppress"), "{e:?}");
    assert_eq!(e.detail.unwrap()["feature"], "f7");

    // Each has the time for itself, and what is no feature has that of the call.
    let cad = supervisor(|l| l.feature = Duration::from_secs(4));
    let slow = TestCall::Steps { steps, ms: 2500 };
    cad.call(test(CadRole::Build, slow)).unwrap();
    let rest = TestCall::Steps {
        steps: vec![feature("f2"), Step::Rest],
        ms: 0,
    };
    let cad = supervisor(|l| l.feature = Duration::from_millis(500));
    cad.call(test(CadRole::Build, rest)).unwrap();
    let idle = TestCall::Sleep { ms: 1500 };
    cad.call(test(CadRole::Build, idle)).unwrap();
}

#[test]
fn whatever_ends_a_request_names_what_it_was_at() {
    let cad = supervisor(|l| {
        l.call = Duration::from_millis(500);
        l.feature = Duration::from_secs(120);
    });
    let mesh = Step::Mesh {
        body: "f2.body1".into(),
    };
    for (step, what) in [
        (
            feature("f7"),
            "`test` ran past its limit of 0.5 s and was stopped; it was at feature `f7` of `bracket`",
        ),
        (
            mesh,
            "`test` ran past its limit of 0.5 s and was stopped; it was at the mesh of `f2.body1`",
        ),
    ] {
        let hang = TestCall::Steps {
            steps: vec![step],
            ms: FOREVER_MS,
        };
        let e = cad.call(test(CadRole::Build, hang)).unwrap_err();
        assert_eq!((e.code, e.message.as_str()), (CadErrorCode::Deadline, what));
    }
}

#[test]
fn a_limit_past_what_a_clock_counts_is_none() {
    let cad = supervisor(|l| l.call = Duration::MAX);
    ping(&cad, CadRole::Sketch);
}

#[test]
fn memory_over_the_limit_ends_the_call() {
    let cad = supervisor(|l| l.memory_bytes = 200 << 20);
    let request = test(
        CadRole::Build,
        TestCall::Allocate {
            mb: 400,
            then_sleep_ms: FOREVER_MS,
        },
    );
    fails_cleanly(&cad, request, CadErrorCode::Memory);
}

#[test]
fn a_worker_left_over_its_limit_is_not_kept() {
    let cad = supervisor(|l| l.memory_bytes = 200 << 20);
    let pid = ping(&cad, CadRole::Build);
    let request = test(
        CadRole::Build,
        TestCall::Allocate {
            mb: 400,
            then_sleep_ms: 0,
        },
    );
    // Answered or stopped, depending on when its memory was looked at.
    let _ = cad.call(request);
    assert!(is_gone(pid));
    assert_ne!(ping(&cad, CadRole::Build), pid);
}

#[test]
fn garbage_on_the_pipe_is_a_bad_reply() {
    let cad = supervisor(|_| {});
    let request = test(CadRole::Batch, TestCall::Garbage);
    fails_cleanly(&cad, request, CadErrorCode::BadReply);
}

#[test]
fn roles_are_separate_processes_and_one_killed_in_mid_call_fails_alone() {
    let cad = supervisor(|_| {});
    let pids = CadRole::ALL.map(|role| ping(&cad, role));
    assert!(pids[0] != pids[1] && pids[1] != pids[2] && pids[0] != pids[2]);
    let [sketch, build, batch] = pids;
    std::thread::scope(|s| {
        let long = s.spawn(|| cad.call(test(CadRole::Batch, TestCall::Sleep { ms: FOREVER_MS })));
        // A long batch holds up neither of the others.
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(ping(&cad, CadRole::Build), build);
        assert_eq!(ping(&cad, CadRole::Sketch), sketch);
        assert!(!long.is_finished());
        // A child of this process, started by this test.
        assert_eq!(
            unsafe { libc::kill(batch as libc::pid_t, libc::SIGKILL) },
            0
        );
        let e = long.join().unwrap().unwrap_err();
        assert_eq!(e.code, CadErrorCode::WorkerDied);
        assert!(e.message.contains("signal: 9"), "{e}");
    });
    assert!(is_gone(batch));
    assert_ne!(ping(&cad, CadRole::Batch), batch);
    assert_eq!(ping(&cad, CadRole::Build), build);
}

#[test]
fn a_worker_killed_while_idle_is_replaced_without_an_error() {
    let cad = supervisor(|_| {});
    let pid = ping(&cad, CadRole::Build);
    assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) }, 0);
    // Dead before the next call looks (it stays unreaped until then).
    std::thread::sleep(Duration::from_millis(500));
    assert_ne!(ping(&cad, CadRole::Build), pid);
    assert!(is_gone(pid));
}

#[test]
fn an_idle_worker_exits() {
    let cad = supervisor(|l| l.idle = Duration::from_millis(300));
    let pid = ping(&cad, CadRole::Build);
    wait_until("the idle worker to exit", || is_gone(pid));
    assert_ne!(ping(&cad, CadRole::Build), pid);
}

#[test]
fn a_shutdown_is_answered_and_the_next_call_starts_a_worker() {
    let cad = supervisor(|_| {});
    let pid = ping(&cad, CadRole::Build);
    let answer = cad.call(CadRequest::new(CadRole::Build, Call::Shutdown));
    assert_eq!(answer.unwrap().output, Output::Done);
    assert!(is_gone(pid));
    assert_ne!(ping(&cad, CadRole::Build), pid);
}

#[test]
fn a_worker_sees_only_the_listed_environment() {
    let cad = supervisor(|_| {});
    let answer = cad.call(test(CadRole::Build, TestCall::Env)).unwrap();
    let Output::Env { names } = answer.output else {
        panic!("{answer:?}");
    };
    for name in names {
        assert!(PASSED_ENV.contains(&name.as_str()), "{name}");
    }
}

// ---- starting ------------------------------------------------------------------

fn start_error(config: CadConfig) -> CadError {
    CadSupervisor::new(config)
        .call(CadRequest::new(CadRole::Build, Call::Ping))
        .unwrap_err()
}

#[test]
fn a_worker_of_another_build_is_refused() {
    let e = start_error(CadConfig {
        kernel_pin: "another".into(),
        ..config()
    });
    assert_eq!(e.code, CadErrorCode::PinMismatch);
    assert!(e.message.contains("another") && e.message.contains(PIN));
    assert!(e.hint.unwrap().contains("cad-worker"));
}

#[test]
fn a_program_that_is_not_a_worker_is_a_coded_error() {
    let with = |path: PathBuf| CadConfig {
        worker: Some(path),
        ..config()
    };
    // Exits at once; is not a program; echoes the greeting back.
    let e = start_error(with("/usr/bin/true".into()));
    assert_eq!(e.code, CadErrorCode::WorkerDied, "{e}");
    let dir = TempDir::new("cad-start");
    let text = dir.path().join("text");
    std::fs::write(&text, "").unwrap();
    let e = start_error(with(text));
    assert_eq!(e.code, CadErrorCode::Unavailable, "{e}");
    // Written by another process: Linux refuses to run a file while any
    // process, such as a child another test is starting, has it open to write.
    let script = dir.path().join("echo");
    let write = "printf '#!/bin/sh\nexec /bin/cat\n' > \"$1\" && chmod +x \"$1\"";
    let written = Process::new("/bin/sh")
        .args(["-c", write, "sh"])
        .arg(&script)
        .status();
    assert!(written.unwrap().success());
    let e = start_error(with(script));
    assert_eq!(e.code, CadErrorCode::BadReply, "{e}");
}

#[test]
fn a_session_without_a_worker_opens_and_says_what_is_missing() {
    let dir = TempDir::new("cad-session");
    fixture_project(dir.path());
    let missing = dir.path().join("no-worker");
    let options = SessionOptions::read_only().with_cad_worker(&missing);
    let session = Session::open(dir.path(), options).unwrap();
    for role in CadRole::ALL {
        let e = session
            .cad()
            .call(CadRequest::new(role, Call::Ping))
            .unwrap_err();
        assert_eq!(e.code.as_str(), "cad_unavailable");
        assert!(e.hint.unwrap().contains("make cad-worker"));
    }
    let options = SessionOptions::read_only().with_cad(Arc::new(CadSupervisor::new(config())));
    let session = Session::open(dir.path(), options).unwrap();
    ping(session.cad().as_ref(), CadRole::Build);
}

// ---- the doctor ------------------------------------------------------------------

// ---- parts built by a worker process --------------------------------------------

/// A part whose description tells the stand-in what to do.
fn block(length: &str, asks: &str) -> String {
    format!(
        r#"format = 1
name = "Block"
description = "{asks}"
next_id = 9

[params.length]
value = "{length}"
kind = "length"

[[features]]
id = "f1"
name = "Up"
kind = "plane"
base = {{ plane = "xy" }}
offset = "= params.length"
"#
    )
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

/// The fixture rocket, served by `cad`.
fn session(dir: &TempDir, cad: Arc<CadSupervisor>) -> SharedSession {
    fixture_project(dir.path());
    let options = SessionOptions::writer().with_cad(cad);
    Session::open_shared(dir.path(), options).unwrap()
}

/// Puts `text` in the place of the part `block`, as one edit.
fn put(session: &SharedSession, text: &str) -> Result<rw_api::MutationOut, rw_api::ApiError> {
    let plan = |s: &Session| {
        let doc = rw_part::document::parse("parts/block.part.toml", text).unwrap();
        Ok(s.store().preview_part("block", Some(&doc)).unwrap())
    };
    let info = EditInfo {
        tool: "part_edit",
        title: "Edit",
        dry_run: false,
    };
    edit_part_shared(session, &plan, info, &ctx())
}

fn state(
    session: &SharedSession,
) -> (usize, PartState, std::collections::BTreeMap<String, String>) {
    let s = session.lock().unwrap();
    let files = rw_project::layout::read_project(s.root()).unwrap().sources;
    assert_eq!(files, s.files().files);
    let state = s.part_states()["block"].clone();
    (s.steps().unwrap().len(), state, files)
}

#[test]
fn a_part_built_by_a_worker_is_committed_with_its_numbers() {
    let dir = TempDir::new("cad-part");
    let s = session(&dir, Arc::new(supervisor(|_| {})));
    let out = put(&s, &block("20 mm", "")).unwrap();
    assert_eq!(out.files.len(), 2, "{out:?}");
    assert_eq!(state(&s).1, PartState::Current);
    let row = s.lock().unwrap().model().parts["block"]
        .row
        .clone()
        .unwrap();
    assert_eq!((row.volume, row.pin.as_str()), (41e-9, PIN));
}

/// Whatever ends a build, no file and no step has changed.
#[test]
fn a_worker_that_crashes_or_hangs_in_a_build_leaves_the_project_as_it_was() {
    let dir = TempDir::new("cad-part-fault");
    // Only the hang has to run into it.
    let cad = Arc::new(supervisor(|l| l.call = Duration::from_secs(20)));
    let s = session(&dir, cad);
    put(&s, &block("20 mm", "")).unwrap();
    let was = state(&s);
    for (asks, reason) in [
        ("double: crash", "cad_worker_died"),
        ("double: hang", "cad_deadline"),
    ] {
        let e = put(&s, &block("30 mm", asks)).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::CadFailed);
        assert!(e.message.contains(reason), "{e:?}");
        assert!(e.message.contains("feature `f"), "{e:?}");
        assert_eq!(state(&s), was, "{asks}");
    }
    put(&s, &block("30 mm", "")).unwrap();
    assert_eq!(state(&s).1, PartState::Current);
}

#[test]
fn a_worker_killed_in_the_middle_of_a_build_changes_nothing_and_blocks_nobody() {
    let dir = TempDir::new("cad-part-kill");
    let cad = Arc::new(supervisor(|_| {}));
    let s = session(&dir, cad.clone());
    put(&s, &block("20 mm", "")).unwrap();
    let was = state(&s);
    let worker = ping(cad.as_ref(), CadRole::Batch);

    let editor = s.clone();
    let edit = std::thread::spawn(move || {
        put(
            &editor,
            &block("30 mm", &format!("double: slow {FOREVER_MS}")),
        )
    });
    // The session is free while the part is built, however long that takes.
    let get = Command::ModelGet(rw_api::ModelGetIn::default());
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        assert!(!edit.is_finished());
        execute_shared(&s, &get, &ctx()).unwrap();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(state(&s), was);
    assert_eq!(
        unsafe { libc::kill(worker as libc::pid_t, libc::SIGKILL) },
        0
    );
    let e = edit.join().unwrap().unwrap_err();
    assert_eq!(e.code, ApiErrorCode::CadFailed);
    assert!(e.message.contains("cad_worker_died"), "{e:?}");
    assert_eq!(state(&s), was);
}

#[test]
fn the_doctor_reports_each_step_of_a_working_worker() {
    let out = doctor(&supervisor(|_| {}));
    assert!(out.ok, "{out:?}");
    assert_eq!(out.expected_pin, PIN);
    assert!(Path::new(&out.worker.unwrap()).is_file());
    assert_eq!(out.handshake.unwrap().kernel_pin, PIN);
    assert_eq!(out.kernel.unwrap().solidcraft, "0.0.1-double");
    let cube = out.cube.unwrap();
    assert_eq!((cube.volume_mm3, cube.expected_mm3), (1000.0, 1000.0));
    assert!(out.error.is_none() && out.worker_stderr.is_none());
}

#[test]
fn the_doctor_names_the_step_that_fails() {
    let run = |config| doctor(&CadSupervisor::new(config));
    // No worker.
    let out = run(CadConfig {
        worker: Some("/no/such/worker".into()),
        ..config()
    });
    assert!(!out.ok && out.worker.is_none());
    let e = out.error.unwrap();
    assert_eq!(e.code, ApiErrorCode::CadUnavailable);
    assert!(e.hint.unwrap().contains("make cad-worker"));
    // One from another build: found, then refused.
    let out = run(CadConfig {
        kernel_pin: "another".into(),
        ..config()
    });
    assert!(out.worker.is_some() && out.handshake.is_none());
    let e = out.error.unwrap();
    assert_eq!(e.code, ApiErrorCode::CadUnavailable);
    assert!(e.message.starts_with("cad_pin_mismatch: "), "{e:?}");
}

#[test]
fn a_session_answers_the_doctor_command() {
    let dir = TempDir::new("cad-doctor");
    fixture_project(dir.path());
    let options = SessionOptions::read_only().with_cad(Arc::new(CadSupervisor::new(config())));
    let mut session = Session::open(dir.path(), options).unwrap();
    let ctx = CallCtx {
        origin: Origin::Cli,
        thread: None,
        turn: None,
        tool_call: None,
        label: None,
    };
    let r = session.execute(&Command::CadDoctor(CadDoctorIn {}), &ctx);
    match r.unwrap() {
        Response::CadDoctor(out) => assert!(out.ok, "{out:?}"),
        other => panic!("{other:?}"),
    }
}

// ---- the parent goes away --------------------------------------------------------

#[test]
fn a_closed_pipe_ends_a_busy_worker() {
    let mut child = Process::new(WORKER)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let limits = FrameLimits::default();
    write_frame(&mut stdin, &Hello::new(PIN), &[], &limits).unwrap();
    let hello = read_frame::<HelloReply>(&mut stdout, &limits).unwrap();
    assert!(matches!(hello, Some((HelloReply::Hello(_), _))));
    let sleep = Request {
        id: 1,
        call: Call::Test(TestCall::Sleep { ms: FOREVER_MS }),
    };
    write_frame(&mut stdin, &sleep, &[], &limits).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(child.try_wait().unwrap().is_none());
    drop(stdin);
    let mut ended = false;
    wait_until("the worker to see its pipe close", || {
        ended = child.try_wait().unwrap().is_some();
        ended
    });
}

const PARENT_HELPER: &str = "RW_CAD_PARENT_HELPER";

/// Child-process body for the next test: a parent with three workers, one of
/// them busy, that is then killed.
#[test]
#[ignore = "helper: run by workers_do_not_outlive_a_killed_parent"]
fn parent_helper() {
    if std::env::var_os(PARENT_HELPER).is_none() {
        return;
    }
    let cad = supervisor(|_| {});
    let pids = CadRole::ALL.map(|role| ping(&cad, role));
    println!("\npids {} {} {}", pids[0], pids[1], pids[2]);
    std::io::stdout().flush().unwrap();
    let _ = cad.call(test(CadRole::Batch, TestCall::Sleep { ms: FOREVER_MS }));
}

#[test]
fn workers_do_not_outlive_a_killed_parent() {
    let exe: &Path = &std::env::current_exe().unwrap();
    let mut parent = Process::new(exe)
        .args(["--ignored", "--exact", "parent_helper", "--nocapture"])
        .env(PARENT_HELPER, "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(parent.stdout.take().unwrap()).lines();
    let pids: Vec<u32> = lines
        .map_while(Result::ok)
        .find_map(|l| {
            let pids = l.strip_prefix("pids ")?;
            Some(pids.split(' ').map(|p| p.parse().unwrap()).collect())
        })
        .expect("the helper prints its workers");
    assert_eq!(pids.len(), 3);
    parent.kill().unwrap();
    parent.wait().unwrap();
    for pid in pids {
        wait_until("the orphaned worker to exit", || is_gone(pid));
    }
}
