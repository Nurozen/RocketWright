//! The worker program as a session drives it: started, greeted, asked, ended.
//! How a session copes with one that misbehaves is tested without a kernel, in
//! `crates/rw-project/tests/cad_worker.rs`.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::io::Read;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use rw_part::worker::frame::{FrameLimits, read_frame, write_frame};
use rw_part::worker::{
    CadErrorCode, Call, DeadlineClass, Hello, HelloReply, Output, PROBE_CUBE_MM, Reply, ReplyBody,
    Request,
};

struct Worker {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: ChildStdout,
}

impl Worker {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rw-cad-worker"))
            .arg("batch")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            stdin: child.stdin.take(),
            stdout: child.stdout.take().unwrap(),
            child,
        }
    }

    fn greet(&mut self, pin: String) -> HelloReply {
        let limits = FrameLimits::default();
        write_frame(self.stdin.as_mut().unwrap(), &Hello::new(pin), &[], &limits).unwrap();
        read_frame(&mut self.stdout, &limits).unwrap().unwrap().0
    }

    fn ask(&mut self, id: u64, call: Call) -> Output {
        let limits = FrameLimits::default();
        let request = Request {
            id,
            deadline: DeadlineClass::Call,
            call,
        };
        write_frame(self.stdin.as_mut().unwrap(), &request, &[], &limits).unwrap();
        let (reply, _) = read_frame::<Reply>(&mut self.stdout, &limits)
            .unwrap()
            .unwrap();
        assert_eq!(reply.id, id);
        match reply.body {
            ReplyBody::Result(output) => output,
            ReplyBody::Error(e) => panic!("{e}"),
        }
    }

    /// Waits for a clean exit with nothing more on stdout.
    fn ends(mut self) {
        let mut rest = Vec::new();
        self.stdout.read_to_end(&mut rest).unwrap();
        assert!(rest.is_empty(), "{rest:?}");
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `<tag>@<commit>` from the PIN file, as `rw-project`'s build script reads it.
fn pin() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../third_party/solidcraft/PIN"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let value = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .unwrap()
            .trim()
    };
    format!("{}@{}", value("tag="), value("commit="))
}

#[test]
fn a_session_can_use_the_kernel() {
    let mut worker = Worker::start();
    let greeting = worker.greet(pin());
    assert_eq!(greeting, HelloReply::Hello(Hello::new(pin())));
    let pid = worker.child.id();
    assert_eq!(worker.ask(1, Call::Ping), Output::Pong { pid });
    let Output::KernelInfo(info) = worker.ask(2, Call::KernelInfo) else {
        panic!("not a kernel_info answer");
    };
    assert_eq!(
        pin().split_once('@').unwrap().0,
        format!("v{}", info.solidcraft)
    );
    assert!(!info.solidcore.is_empty());
    let exact = PROBE_CUBE_MM.powi(3);
    assert!((info.cube_mm3 - exact).abs() <= 1e-6 * exact, "{info:?}");
    assert_eq!(worker.ask(3, Call::Shutdown), Output::Done);
    worker.ends();
}

#[test]
fn another_pin_is_refused() {
    let mut worker = Worker::start();
    match worker.greet("v0.0.0@another".into()) {
        HelloReply::Refused(e) => assert_eq!(e.code, CadErrorCode::PinMismatch),
        other => panic!("{other:?}"),
    }
    worker.ends();
}

#[test]
fn it_ends_when_its_pipe_closes() {
    let mut worker = Worker::start();
    worker.greet(pin());
    worker.stdin = None;
    worker.ends();
}
