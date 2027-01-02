//! `rw-cad-worker`: the program that runs the CAD kernel for a RocketWright
//! session, which starts it, limits it and replaces it (`rw_project::cad`).
//!
//! It speaks `rw_part::worker` on stdin and stdout, so nothing else may be
//! printed on stdout; stderr is kept by the parent for error reports. A panic
//! ends the process: the parent reports it and starts a clean worker.
#![deny(unsafe_op_in_unsafe_fn)]
// This program owns its process: threads, environment, pipes.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod clock;
mod parts;
mod sketch;
mod stdin;
mod step;

use std::process::ExitCode;

use rw_part::worker::frame::FrameLimits;
use rw_part::worker::{
    Answer, CadError, CadErrorCode, Call, Identity, KernelInfo, Output, PASSED_ENV, PROBE_CUBE_MM,
    serve,
};

/// The kernel recurses deeply and asks for 8 MiB at least; a stack overflow
/// ends the process. Only the pages used cost memory.
const STACK_BYTES: usize = 64 << 20;

/// What the standard library exits with after a panic on the main thread.
const PANICKED: u8 = 101;

fn main() -> ExitCode {
    clear_environment();
    let worker = std::thread::Builder::new()
        .name("cad".into())
        .stack_size(STACK_BYTES)
        .spawn(run);
    match worker.map(std::thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        // The panic has printed its message.
        Ok(Err(_)) => ExitCode::from(PANICKED),
        Err(e) => {
            eprintln!("rw-cad-worker: no thread to work on: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Drops every variable the kernel should not see. A session passes none of
/// them; this is for a worker started by hand.
fn clear_environment() {
    for (name, _) in std::env::vars_os() {
        if !PASSED_ENV.iter().any(|passed| name == *passed) {
            // SAFETY: called first in `main`, while this is the only thread.
            unsafe { std::env::remove_var(name) };
        }
    }
}

fn run() -> ExitCode {
    let me = Identity {
        kernel_pin: rw_cad::kernel_versions().pin(),
        pid: std::process::id(),
    };
    let mut parts = parts::Parts::default();
    let served = serve(
        &mut stdin::WatchedStdin::new(),
        &mut std::io::stdout(),
        &me,
        &FrameLimits::default(),
        |call, payload| handle(&mut parts, call, &payload),
    );
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rw-cad-worker: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Answers one request. `serve` answers `ping` and `shutdown` itself.
fn handle(parts: &mut parts::Parts, call: Call, payload: &[u8]) -> Answer {
    parts.receive(&call, payload)?;
    match call {
        Call::KernelInfo => Ok((Output::KernelInfo(kernel_info()), Vec::new())),
        Call::BuildPart(request) => parts.build(&request),
        Call::MeasurePart(request) => parts.measure(&request),
        Call::PickPart(request) => parts.pick(&request),
        Call::ExportPart(request) => parts.export(&request),
        Call::CheckPlate(request) => parts.plate(&request),
        Call::OutlineFace(request) => parts.outline(&request),
        Call::BuildShape(request) => parts::shape(&request),
        Call::CheckSolids(request) => parts.check(&request),
        Call::ExportSolids(request) => parts.export_solids(&request),
        Call::SolveSketch(request) => parts.sketch(*request),
        Call::ApplySketchTool(request) => parts.change_sketch(&request),
        Call::ReadBody(request) => parts.body(&request),
        other => Err(CadError::new(
            CadErrorCode::BadRequest,
            format!("this CAD worker has no `{}`", other.name()),
        )),
    }
}

/// A kernel that cannot build a cube is no kernel: the panic ends the worker,
/// and its message reaches the parent.
fn kernel_info() -> KernelInfo {
    let versions = rw_cad::kernel_versions();
    let cube_mm3 = rw_cad::cube_volume(PROBE_CUBE_MM)
        .unwrap_or_else(|e| panic!("the kernel cannot build a cube: {e}"));
    KernelInfo {
        solidcraft: versions.solidcraft.into(),
        solidcore: versions.solidcore.into(),
        cube_mm3,
    }
}
