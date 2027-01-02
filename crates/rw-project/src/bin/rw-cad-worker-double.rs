//! A stand-in CAD worker for the supervisor's tests: the real wire, no kernel,
//! and faults on request. Built only with the `doubles` feature, which no
//! shipped build has.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

#[path = "double/quiet.rs"]
mod quiet;

use std::io::{self, Read, Write};
use std::process::{ExitCode, exit};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use quiet::quiet;
use rw_part::worker::double::{self, Act};
use rw_part::worker::frame::{FrameLimits, write_frame};
use rw_part::worker::{
    Answer, CadError, CadErrorCode, Call, Identity, KernelInfo, Output, Progress, Step, TestCall,
    serve,
};

/// Stdin, read by a thread of its own that ends the process when the pipe
/// closes. Without it a worker busy with a request would outlive its parent.
struct WatchedStdin {
    chunks: Receiver<Vec<u8>>,
    current: io::Cursor<Vec<u8>>,
}

impl WatchedStdin {
    fn new() -> Self {
        let (send, chunks) = channel();
        std::thread::spawn(move || {
            let mut stdin = io::stdin();
            let mut buf = vec![0; 1 << 16];
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) => exit(0),
                    Ok(n) if send.send(buf[..n].to_vec()).is_ok() => {}
                    _ => exit(1),
                }
            }
        });
        Self {
            chunks,
            current: io::Cursor::default(),
        }
    }
}

impl Read for WatchedStdin {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.current.read(buf)? {
                0 if !buf.is_empty() => match self.chunks.recv() {
                    Ok(next) => self.current = io::Cursor::new(next),
                    Err(_) => return Ok(0),
                },
                n => return Ok(n),
            }
        }
    }
}

fn tell(step: Step) {
    let limits = FrameLimits::default();
    let _ = write_frame(&mut io::stdout(), &Progress { step }, &[], &limits);
}

fn handle(call: Call, payload: Vec<u8>, held: &mut Vec<Vec<u8>>) -> Answer {
    let call = match call {
        Call::Test(call) => call,
        // Fixed values: there is no kernel here.
        Call::KernelInfo => {
            let info = KernelInfo {
                solidcraft: "0.0.1-double".into(),
                solidcore: "0.0.2-double".into(),
                cube_mm3: 1000.0,
            };
            return Ok((Output::KernelInfo(info), Vec::new()));
        }
        Call::BuildPart(request) => {
            let built = match double::build(&request) {
                Act::Answer(b) => b,
                Act::Slow(ms, b) => {
                    std::thread::sleep(Duration::from_millis(ms));
                    b
                }
                // Far past any deadline of a test.
                Act::Hang => {
                    tell(double::last_step(&request));
                    loop {
                        std::thread::sleep(Duration::from_secs(60));
                    }
                }
                Act::Crash => {
                    tell(double::last_step(&request));
                    exit(101)
                }
            };
            let files = double::payload(&built);
            return Ok((Output::PartBuilt(built), files));
        }
        // Questions about finished parts, which cannot misbehave.
        other => {
            let answer = double::answer_to(&other).unwrap_or_else(|| {
                Err(CadError::new(
                    CadErrorCode::BadRequest,
                    format!("the stand-in worker has no `{}`", other.name()),
                ))
            });
            return quiet(&other, answer);
        }
    };
    let sleep = |ms| std::thread::sleep(Duration::from_millis(ms));
    let done = |output| Ok((output, Vec::new()));
    match call {
        TestCall::Sleep { ms } => {
            sleep(ms);
            done(Output::Done)
        }
        TestCall::Allocate { mb, then_sleep_ms } => {
            // Written, not only reserved: untouched pages take no memory.
            held.push(vec![0xa5; (mb as usize) << 20]);
            sleep(then_sleep_ms);
            done(Output::Done)
        }
        TestCall::Panic => panic!("asked to panic"),
        TestCall::Exit { code } => exit(code),
        TestCall::Garbage => {
            let mut out = io::stdout();
            let _ = out.write_all(b"this is not a frame\n");
            let _ = out.flush();
            sleep(60_000);
            done(Output::Done)
        }
        TestCall::Env => done(Output::Env {
            names: std::env::vars_os()
                .map(|(name, _)| name.to_string_lossy().into_owned())
                .collect(),
        }),
        TestCall::Echo => Ok((Output::Done, payload)),
        TestCall::Steps { steps, ms } => {
            for step in steps {
                tell(step);
                sleep(ms);
            }
            done(Output::Done)
        }
    }
}

/// The pin the supervisor's tests expect.
#[allow(dead_code)] // `rw-cad-worker-stand-in` has its own `main`.
fn main() -> ExitCode {
    run("double")
}

pub fn run(pin: &str) -> ExitCode {
    let me = Identity {
        kernel_pin: pin.into(),
        pid: std::process::id(),
    };
    let mut held = Vec::new();
    let served = serve(
        &mut WatchedStdin::new(),
        &mut io::stdout(),
        &me,
        &FrameLimits::default(),
        |call, payload| handle(call, payload, &mut held),
    );
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rw-cad-worker-double: {e}");
            ExitCode::FAILURE
        }
    }
}
