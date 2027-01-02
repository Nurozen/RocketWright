//! Custom parts: the session's side of the CAD kernel.
//!
//! The kernel is never linked into this binary. It runs in worker processes
//! that a [`CadSupervisor`] starts, limits and restarts, over the wire in
//! [`rw_part::worker`]. A session reaches it as a [`CadService`], injected
//! through `SessionOptions` like the checker, so tests can answer in its place.

pub(crate) mod cache;
mod doctor;
mod drag;
mod memory;
pub(crate) mod meshes;
mod process;
mod supervisor;

use std::path::{Path, PathBuf};
use std::time::Duration;

use rw_api::PartSketchSolved;
pub use rw_part::worker::{CadError, CadErrorCode, PASSED_ENV};
use rw_part::worker::{Call, Output, SketchDrag};

pub use doctor::{api_error, doctor};
pub use drag::HeldSketch;
pub use meshes::{MESH_CACHE, MESH_SUFFIX};
pub use supervisor::CadSupervisor;

/// Names a worker program to run instead of the one next to this executable.
pub const WORKER_ENV: &str = "RW_CAD_WORKER";

/// The worker's file name, next to the running executable.
pub const WORKER_NAME: &str = "rw-cad-worker";

/// What this build expects its worker to be made from, and keeps a built part
/// under: `<tag>@<commit>` of the kernel, then `+<patches>.<revision>` for our
/// patches to it and our own code around it (`cad/identity.rs`, read by the build
/// script).
pub const KERNEL_PIN: &str = env!("RW_CAD_PIN");

/// What a worker process is for. Each role has one process, so an agent's long
/// batch never blocks a person's dialog and a rebuild never blocks a drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CadRole {
    /// Sketch solves only.
    Sketch,
    /// A person's previews and commits.
    Build,
    /// Agent batches, solid checks and exports.
    Batch,
}

impl CadRole {
    pub const ALL: [CadRole; 3] = [CadRole::Sketch, CadRole::Build, CadRole::Batch];

    /// The worker's one argument, so a process listing tells them apart.
    pub const fn name(self) -> &'static str {
        match self {
            CadRole::Sketch => "sketch",
            CadRole::Build => "build",
            CadRole::Batch => "batch",
        }
    }
}

/// One request for a worker.
#[derive(Debug, Clone)]
pub struct CadRequest {
    pub role: CadRole,
    pub call: Call,
    pub payload: Vec<u8>,
    /// A preview: while it waits for its role's worker, a newer preview takes
    /// its place and this one ends in `cad_superseded`. A running request is
    /// never cut short, and one that is not a preview always gets its turn.
    pub preview: bool,
}

impl CadRequest {
    pub fn new(role: CadRole, call: Call) -> Self {
        Self {
            role,
            call,
            payload: Vec::new(),
            preview: false,
        }
    }

    pub fn with_payload(mut self, payload: Vec<u8>) -> Self {
        self.payload = payload;
        self
    }

    pub fn preview(mut self) -> Self {
        self.preview = true;
        self
    }
}

/// A worker's answer and its binary payload.
#[derive(Debug, Clone, PartialEq)]
pub struct CadAnswer {
    pub output: Output,
    pub payload: Vec<u8>,
}

/// Answers CAD requests. Blocks until the answer: call it without the session
/// lock.
pub trait CadService: Send + Sync {
    fn call(&self, request: CadRequest) -> Result<CadAnswer, CadError>;

    /// One frame of a drag of `held`, a preview of the sketches' worker. The
    /// answer is already as the API has it.
    fn drag(&self, held: &HeldSketch, drag: &SketchDrag) -> Result<PartSketchSolved, CadError> {
        solved_in_the_api(&drag::solved(self.call(held.frame(drag))?.output)?)
    }

    /// The kernel source its workers must be made from ([`KERNEL_PIN`]).
    fn kernel_pin(&self) -> &str {
        KERNEL_PIN
    }

    /// What the project gives one request, from the next one on (`[cad]` of the
    /// manifest); `None`: as this service was set up.
    fn limit(&self, _time: Option<Duration>, _memory_bytes: Option<u64>) {}

    /// The worker program it would start. Only [`doctor`] asks.
    fn find_worker(&self) -> Result<PathBuf, CadError> {
        Err(unavailable("this session has no CAD worker".to_string()))
    }
}

/// A solved sketch as the API has it: the same fields under the same names.
pub(crate) fn solved_in_the_api(
    solved: &rw_part::worker::SketchSolved,
) -> Result<PartSketchSolved, CadError> {
    (serde_json::to_value(solved).and_then(serde_json::from_value))
        .map_err(|e| CadError::new(CadErrorCode::BadReply, format!("a solved sketch: {e}")))
}

/// Limits the parent enforces: macOS refuses process resource limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CadLimits {
    /// A whole request: a rebuild, an import, an export.
    pub call: Duration,
    /// One feature in it, from when the worker says that it starts on it.
    pub feature: Duration,
    /// From starting the process to its greeting.
    pub start: Duration,
    /// A worker's memory. Polled, so a fast allocation can pass it briefly.
    pub memory_bytes: u64,
    /// A worker with nothing to do for this long exits.
    pub idle: Duration,
}

impl Default for CadLimits {
    fn default() -> Self {
        Self {
            call: Duration::from_secs(120),
            feature: Duration::from_secs(30),
            start: Duration::from_secs(30),
            memory_bytes: 4 << 30,
            idle: Duration::from_secs(300),
        }
    }
}

impl CadLimits {
    /// These with what a project says. More time for a request is asked for
    /// because a feature is slow, so each of them gets as much more.
    fn with(self, time: Option<Duration>, memory_bytes: Option<u64>) -> Self {
        let call = time.unwrap_or(self.call);
        let more = call.as_secs_f64() / self.call.as_secs_f64();
        let feature = Duration::try_from_secs_f64(self.feature.as_secs_f64() * more.max(1.0));
        Self {
            call,
            feature: feature.unwrap_or(call),
            memory_bytes: memory_bytes.unwrap_or(self.memory_bytes),
            ..self
        }
    }
}

#[derive(Debug, Clone)]
pub struct CadConfig {
    /// The worker program. `None`: [`WORKER_ENV`], else [`WORKER_NAME`] next to
    /// the running executable.
    pub worker: Option<PathBuf>,
    pub kernel_pin: String,
    pub limits: CadLimits,
}

impl Default for CadConfig {
    fn default() -> Self {
        Self {
            worker: None,
            kernel_pin: KERNEL_PIN.to_string(),
            limits: CadLimits::default(),
        }
    }
}

impl CadConfig {
    /// The worker to start. Looked up at every start, so one built while the
    /// session is open is found.
    fn find_worker(&self) -> Result<PathBuf, CadError> {
        let env = std::env::var_os(WORKER_ENV)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        // The real file's folder: an installed `rw` may be a link.
        let exe = std::env::current_exe().and_then(|p| p.canonicalize()).ok();
        find_worker(self.worker.clone(), env, exe.as_deref())
    }
}

fn unavailable(message: String) -> CadError {
    CadError::new(CadErrorCode::Unavailable, message).with_hint(CadError::BUILD_HINT)
}

/// A named worker that is missing is an error, not a reason to run another.
fn find_worker(
    option: Option<PathBuf>,
    env: Option<PathBuf>,
    exe: Option<&Path>,
) -> Result<PathBuf, CadError> {
    if let Some(named) = option.or(env) {
        // The worker does not start in this process's directory.
        return named
            .canonicalize()
            .ok()
            .filter(|p| p.is_file())
            .ok_or_else(|| unavailable(format!("there is no CAD worker at {}", named.display())));
    }
    exe.and_then(Path::parent)
        .map(|dir| dir.join(format!("{WORKER_NAME}{}", std::env::consts::EXE_SUFFIX)))
        .filter(|p| p.is_file())
        .ok_or_else(|| {
            unavailable("custom parts need the CAD worker, which is not installed".to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn a_feature_gets_more_time_when_the_request_does() {
        let s = Duration::from_secs;
        let of = |time: Option<u64>| {
            let l = CadLimits::default().with(time.map(s), None);
            (l.call, l.feature)
        };
        assert_eq!(of(None), (s(120), s(30)));
        assert_eq!(of(Some(600)), (s(600), s(150)));
        // The request ends it as well.
        assert_eq!(of(Some(20)), (s(20), s(30)));
    }

    #[test]
    fn the_worker_is_the_named_one_then_the_variable_then_the_neighbour() {
        let dir = TempDir::new("cad-find");
        let file = |name: &str| {
            let p = dir.path().join(name);
            std::fs::write(&p, "").unwrap();
            p
        };
        let (named, env) = (file("named"), file("env"));
        let exe = file("rocketwright");
        let find = |option: Option<&PathBuf>, env: Option<&PathBuf>| {
            find_worker(option.cloned(), env.cloned(), Some(&exe))
        };
        let e = find(None, None).unwrap_err();
        assert_eq!(e.code, CadErrorCode::Unavailable);
        assert!(e.hint.unwrap().contains("cad-worker"));

        let beside = file(&format!("{WORKER_NAME}{}", std::env::consts::EXE_SUFFIX));
        assert_eq!(find(None, None).unwrap(), beside);
        assert_eq!(find(None, Some(&env)).unwrap(), env);
        assert_eq!(find(Some(&named), Some(&env)).unwrap(), named);

        let gone = dir.path().join("gone");
        for r in [find(Some(&gone), Some(&env)), find(None, Some(&gone))] {
            let e = r.unwrap_err();
            assert_eq!(e.code, CadErrorCode::Unavailable);
            assert!(e.message.contains("gone"), "{e}");
        }
    }
}
