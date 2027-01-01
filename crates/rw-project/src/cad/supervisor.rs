//! Which worker runs what, and when: one slot per role, each with a queue, a
//! worker started on first need, and a thread that ends it when it is idle.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rw_api::PartSketchSolved;
use rw_part::worker::{
    CadError, CadErrorCode, Call, DeadlineClass, Reply, ReplyBody, Request, SketchDrag,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::process::{Outgoing, Worker};
use super::{CadAnswer, CadConfig, CadLimits, CadRequest, CadRole, CadService, HeldSketch};

/// Runs up to three worker processes, one per [`CadRole`], from one program.
///
/// A request blocks its caller until the answer. Any fault (a death, a limit,
/// an unreadable answer) kills that role's worker and fails that request
/// alone; the next request starts a clean worker. Dropping the supervisor
/// kills the workers it still has, and a worker whose parent dies without
/// that sees its stdin close.
pub struct CadSupervisor {
    config: CadConfig,
    slots: [Arc<Slot>; 3],
    next_id: AtomicU64,
    /// The limits of a request: those of `config`, or what the project says.
    limits: Mutex<CadLimits>,
}

impl CadSupervisor {
    /// Starts nothing: a worker is looked for when it is first needed.
    pub fn new(config: CadConfig) -> Self {
        Self {
            limits: Mutex::new(config.limits),
            config,
            slots: Default::default(),
            next_id: AtomicU64::new(1),
        }
    }

    fn slot(&self, role: CadRole) -> &Arc<Slot> {
        &self.slots[role as usize]
    }

    fn start(&self, role: CadRole) -> Result<Running, CadError> {
        let path = self.config.find_worker()?;
        let running = Running {
            worker: Worker::start(&path, role, &self.config)?,
            serial: self.next_id.fetch_add(1, Ordering::Relaxed),
        };
        let slot = Arc::clone(self.slot(role));
        let (serial, idle) = (running.serial, self.config.limits.idle);
        std::thread::spawn(move || end_when_idle(&slot, serial, idle));
        Ok(running)
    }

    /// Sends `message` when its turn comes and reads the answer.
    fn ask<R: Answering>(&self, q: &Asking, message: Outgoing) -> Result<(R, Vec<u8>), CadError> {
        let limits = *self.limits.lock().unwrap_or_else(|e| e.into_inner());
        let mut turn = Slot::take_turn(self.slot(q.role), q.preview)?;
        // Between requests a worker can be killed from outside.
        let kept = turn.running.take().and_then(Running::if_alive);
        let mut running = match kept {
            Some(running) => running,
            None => self.start(q.role)?,
        };
        // Every early return below drops the worker, which kills it.
        let worker = &mut running.worker;
        let limit = limits.deadline(q.deadline);
        let (reply, payload) = worker.exchange(message, q.what, limit, limits.memory_bytes)?;
        let reply: R = serde_json::from_str(reply.get())
            .map_err(|e| bad_reply(q.what, &format!("it cannot be read: {e}")))?;
        if reply.id() != q.id {
            return Err(bad_reply(q.what, "it answers another request"));
        }
        if q.ends {
            running.worker.close();
        } else if !worker.is_over(limits.memory_bytes) {
            turn.running = Some(running);
        }
        Ok((reply, payload))
    }
}

/// What the supervisor has to know of a request.
struct Asking {
    id: u64,
    role: CadRole,
    deadline: DeadlineClass,
    preview: bool,
    what: &'static str,
    /// The worker exits after it.
    ends: bool,
}

/// The answer to a request, as it is read.
trait Answering: DeserializeOwned {
    fn id(&self) -> u64;
}

impl Answering for Reply {
    fn id(&self) -> u64 {
        self.id
    }
}

/// [`Reply`] to a frame of a drag, read at once as the API has it: many of them
/// come a second.
#[derive(Deserialize)]
struct FrameReply {
    id: u64,
    #[serde(default)]
    result: Option<PartSketchSolved>,
    #[serde(default)]
    error: Option<CadError>,
}

impl Answering for FrameReply {
    fn id(&self) -> u64 {
        self.id
    }
}

impl Default for CadSupervisor {
    fn default() -> Self {
        Self::new(CadConfig::default())
    }
}

impl Drop for CadSupervisor {
    fn drop(&mut self) {
        for slot in &self.slots {
            slot.lock().running = None;
            slot.changed.notify_all();
        }
    }
}

impl CadService for CadSupervisor {
    fn call(&self, request: CadRequest) -> Result<CadAnswer, CadError> {
        let asking = Asking {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            role: request.role,
            deadline: request.deadline,
            preview: request.preview,
            what: request.call.name(),
            ends: matches!(request.call, Call::Shutdown),
        };
        let message = Request {
            id: asking.id,
            deadline: request.deadline,
            call: request.call,
        };
        let message = Outgoing::new(&message, request.payload)?;
        let (reply, payload) = self.ask::<Reply>(&asking, message)?;
        match reply.body {
            ReplyBody::Result(output) => Ok(CadAnswer { output, payload }),
            ReplyBody::Error(e) => Err(e),
        }
    }

    fn drag(&self, held: &HeldSketch, drag: &SketchDrag) -> Result<PartSketchSolved, CadError> {
        let asking = Asking {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            role: CadRole::Sketch,
            deadline: DeadlineClass::Call,
            preview: true,
            what: "solve_sketch",
            ends: false,
        };
        let message = held.outgoing(asking.id, drag)?;
        match self.ask::<FrameReply>(&asking, message)?.0 {
            FrameReply {
                result: Some(solved),
                ..
            } => Ok(solved),
            FrameReply { error: Some(e), .. } => Err(e),
            _ => Err(bad_reply(
                asking.what,
                "it has neither a result nor an error",
            )),
        }
    }

    fn kernel_pin(&self) -> &str {
        &self.config.kernel_pin
    }

    fn limit(&self, time: Option<Duration>, memory_bytes: Option<u64>) {
        let set = self.config.limits;
        *self.limits.lock().unwrap_or_else(|e| e.into_inner()) = CadLimits {
            call: time.unwrap_or(set.call),
            memory_bytes: memory_bytes.unwrap_or(set.memory_bytes),
            ..set
        };
    }

    fn find_worker(&self) -> Result<PathBuf, CadError> {
        self.config.find_worker()
    }
}

fn bad_reply(what: &str, why: &str) -> CadError {
    CadError::new(
        CadErrorCode::BadReply,
        format!("the CAD worker's answer to `{what}` is wrong: {why}"),
    )
}

struct Running {
    worker: Worker,
    /// Tells this worker from the next one in its slot.
    serial: u64,
}

impl Running {
    fn if_alive(mut self) -> Option<Self> {
        (!self.worker.has_exited()).then_some(self)
    }
}

#[derive(Default)]
struct Slot {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    /// Someone holds the [`Turn`]; the worker, if any, is with them.
    busy: bool,
    running: Option<Running>,
    /// When the worker was last put back.
    idle_since: Option<Instant>,
    waiting: VecDeque<Waiting>,
    next_ticket: u64,
}

struct Waiting {
    ticket: u64,
    preview: bool,
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed.wait(state).unwrap_or_else(|e| e.into_inner())
    }

    /// Waits for the slot, first come first served.
    fn take_turn(slot: &Arc<Slot>, preview: bool) -> Result<Turn, CadError> {
        let mut state = slot.lock();
        let ticket = state.next_ticket;
        state.next_ticket += 1;
        if preview {
            state.waiting.retain(|w| !w.preview);
            slot.changed.notify_all();
        }
        state.waiting.push_back(Waiting { ticket, preview });
        loop {
            match state.waiting.iter().position(|w| w.ticket == ticket) {
                None => {
                    return Err(CadError::new(
                        CadErrorCode::Superseded,
                        "a newer preview took this one's place",
                    ));
                }
                Some(0) if !state.busy => {
                    state.waiting.pop_front();
                    return Ok(slot.occupy(&mut state));
                }
                Some(_) => state = slot.wait(state),
            }
        }
    }

    fn occupy(self: &Arc<Slot>, state: &mut State) -> Turn {
        state.busy = true;
        Turn {
            slot: Arc::clone(self),
            running: state.running.take(),
        }
    }
}

/// The right to use a slot. Dropping it puts the worker back, or leaves the
/// slot empty when the worker was taken out of it, and lets the next one in.
struct Turn {
    slot: Arc<Slot>,
    running: Option<Running>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut state = self.slot.lock();
        state.running = self.running.take();
        state.idle_since = Some(Instant::now());
        state.busy = false;
        self.slot.changed.notify_all();
    }
}

/// Ends worker `serial` once nothing has used it for `idle`. Returns when that
/// worker is gone, whoever ended it.
fn end_when_idle(slot: &Arc<Slot>, serial: u64, idle: Duration) {
    let mut state = slot.lock();
    loop {
        if state.busy || !state.waiting.is_empty() {
            state = slot.wait(state);
            continue;
        }
        if state.running.as_ref().is_none_or(|r| r.serial != serial) {
            return;
        }
        let unused = state.idle_since.map_or(idle, |t| t.elapsed());
        match idle.checked_sub(unused) {
            Some(left) if !left.is_zero() => {
                state = slot
                    .changed
                    .wait_timeout(state, left)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
            _ => break,
        }
    }
    // Held while the worker ends, so its role never has two processes.
    let mut turn = slot.occupy(&mut state);
    drop(state);
    if let Some(r) = turn.running.take() {
        r.worker.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_preview_replaces_a_waiting_one_and_nothing_else() {
        let slot = Arc::new(Slot::default());
        let (served, order) = std::sync::mpsc::channel();
        let queue = |name: &'static str, preview: bool| {
            let (waiting, served) = (Arc::clone(&slot), served.clone());
            let before = slot.lock().next_ticket;
            let thread = std::thread::spawn(move || {
                let turn = Slot::take_turn(&waiting, preview);
                let _ = served.send(name);
                turn.map(drop)
            });
            // Queued before the next one asks.
            while slot.lock().next_ticket == before {
                std::thread::yield_now();
            }
            thread
        };
        let running = Slot::take_turn(&slot, true).unwrap();
        let old = queue("old preview", true);
        let commit = queue("commit", false);
        let new = queue("new preview", true);
        let e = old.join().unwrap().unwrap_err();
        assert_eq!(e.code, CadErrorCode::Superseded);
        assert_eq!(slot.lock().waiting.len(), 2);
        drop(running);
        commit.join().unwrap().unwrap();
        new.join().unwrap().unwrap();
        let order: Vec<_> = order.try_iter().collect();
        assert_eq!(order, ["old preview", "commit", "new preview"]);
    }
}
