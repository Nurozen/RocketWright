//! One worker process: starting it, talking to it within limits, ending it.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use rw_part::worker::frame::{FrameError, FrameLimits, encode_header, encode_text, read_frame};
use rw_part::worker::{CadError, CadErrorCode, Hello, HelloReply, Progress, Step};
use serde::Serialize;
use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::{CadConfig, CadLimits, CadRole, PASSED_ENV, memory, unavailable};

/// How often a running request's memory is looked at.
const POLL: Duration = Duration::from_millis(50);
/// What stands in for a limit no clock can count to.
const FOREVER: Duration = Duration::from_secs(365 * 24 * 3600);
/// How long an ending worker gets before it is killed.
const GRACE: Duration = Duration::from_secs(2);
/// How much of the end of the worker's stderr an error carries.
const STDERR_TAIL: usize = 4096;

/// A framed message ready for the pipe: header bytes, then payload.
pub struct Outgoing {
    pub(super) header: Vec<u8>,
    payload: Arc<Vec<u8>>,
}

impl Outgoing {
    pub fn new(message: &impl Serialize, payload: Vec<u8>) -> Result<Self, CadError> {
        let header = encode_header(message, payload.len(), &FrameLimits::default())
            .map_err(|e| too_large(&e))?;
        let payload = Arc::new(payload);
        Ok(Self { header, payload })
    }

    /// A message that is JSON already, in pieces.
    pub fn of_text(pieces: &[&str], payload: Arc<Vec<u8>>) -> Result<Self, CadError> {
        let header = encode_text(pieces, payload.len(), &FrameLimits::default())
            .map_err(|e| too_large(&e))?;
        Ok(Self { header, payload })
    }
}

fn too_large(e: &FrameError) -> CadError {
    CadError::new(CadErrorCode::TooLarge, format!("the request: {e}"))
}

enum Incoming {
    /// What the worker starts on.
    Step(Step),
    Answer(Result<Option<Answered>, FrameError>),
}

/// The text of an answer, and its payload. Whoever asked reads the text.
type Answered = (Box<RawValue>, Vec<u8>);

/// Reads up to the answer, and hands on what is said before it. Returns whether
/// there can be another one.
fn listen(stdout: &mut impl Read, incoming: &Sender<Incoming>) -> bool {
    loop {
        let frame = read_frame::<Box<RawValue>>(stdout, &FrameLimits::default());
        let said = match &frame {
            Ok(Some((text, _))) => Progress::of(text.get()),
            _ => None,
        };
        let message = match said {
            None => Incoming::Answer(frame),
            Some(Ok(p)) => Incoming::Step(p.step),
            Some(Err(e)) => Incoming::Answer(Err(FrameError::Malformed(e.to_string()))),
        };
        let more = matches!(message, Incoming::Step(_));
        let over = !more && !matches!(message, Incoming::Answer(Ok(Some(_))));
        if incoming.send(message).is_err() || over {
            return false;
        }
        if !more {
            return true;
        }
    }
}

/// What the worker is at, for the message when it does not come to an end.
struct At<'a> {
    /// The request.
    call: &'a str,
    step: Step,
    since: Instant,
}

impl At<'_> {
    /// The step by name.
    fn named(&self) -> Option<String> {
        match &self.step {
            Step::Feature { part, id } => Some(format!("feature `{id}` of `{part}`")),
            Step::Mesh { body } => Some(format!("the mesh of `{body}`")),
            Step::Rest => None,
        }
    }

    /// The end of a sentence about the request.
    fn told(&self) -> String {
        self.named()
            .map_or_else(String::new, |n| format!("; it was at {n}"))
    }

    /// What to do about the feature it was at.
    fn advice(&self, code: CadErrorCode) -> Option<String> {
        let Step::Feature { id, .. } = &self.step else {
            return None;
        };
        Some(match code {
            CadErrorCode::WorkerDied => format!(
                "try it once more; if the worker ends again, suppress `{id}` or give it other values"
            ),
            _ => format!(
                "ask less of `{id}`: fewer copies in a pattern, fewer edges in a fillet, a shorter thread or spring; or suppress it"
            ),
        })
    }
}

/// A running worker. Dropping it kills the process and reaps it, so no path
/// out of the supervisor leaves a child behind.
pub struct Worker {
    child: Child,
    /// To the thread that owns the pipes. Dropping it closes the worker's stdin.
    pipe: Option<Sender<Outgoing>>,
    replies: Receiver<Incoming>,
    stderr: Receiver<String>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Worker {
    /// Starts the program at `path` and shakes hands with it.
    pub fn start(path: &Path, role: CadRole, config: &CadConfig) -> Result<Worker, CadError> {
        let mut cmd = Command::new(path);
        cmd.arg(role.name())
            .env_clear()
            // Never the user's project: a worker is told every path it needs.
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in PASSED_ENV {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        let mut child = cmd.spawn().map_err(|e| {
            unavailable(format!(
                "the CAD worker at {} does not start: {e}",
                path.display()
            ))
        })?;
        let mut stdin = child.stdin.take().expect("piped");
        let mut stdout = child.stdout.take().expect("piped");
        let stderr = child.stderr.take().expect("piped");
        let (pipe, outgoing) = mpsc::channel::<Outgoing>();
        let (incoming, replies) = mpsc::channel();
        // Pipes block, and a stuck worker may neither read nor write. They get
        // a thread of their own, so the caller can watch the clock and kill the
        // worker, which ends whatever the thread was blocked on.
        std::thread::spawn(move || {
            for message in outgoing {
                let sent = stdin
                    .write_all(&message.header)
                    .and_then(|()| stdin.write_all(&message.payload))
                    .and_then(|()| stdin.flush());
                let more = match sent {
                    Ok(()) => listen(&mut stdout, &incoming),
                    Err(e) => {
                        let _ = incoming.send(Incoming::Answer(Err(e.into())));
                        false
                    }
                };
                if !more {
                    break;
                }
            }
        });
        let mut worker = Worker {
            child,
            pipe: Some(pipe),
            replies,
            stderr: tail(stderr),
        };

        let ours = Hello::new(config.kernel_pin.clone());
        let limits = CadLimits {
            call: config.limits.start,
            ..config.limits
        };
        let greeting = Outgoing::new(&ours, Vec::new())?;
        let (reply, _) = worker.exchange(greeting, "start", &limits)?;
        match serde_json::from_str(reply.get()) {
            Ok(HelloReply::Hello(theirs)) => ours.check(&theirs)?,
            Ok(HelloReply::Refused(e)) => return Err(e),
            Err(e) => {
                return Err(CadError::new(
                    CadErrorCode::BadReply,
                    format!("{} does not answer as a CAD worker: {e}", path.display()),
                )
                .with_hint(CadError::BUILD_HINT));
            }
        }
        Ok(worker)
    }

    /// Sends one message and waits for the answer. After an error the worker
    /// has been killed or is in an unknown state: drop it. `what` names the
    /// request in the message.
    pub fn exchange(
        &mut self,
        message: Outgoing,
        what: &str,
        limits: &CadLimits,
    ) -> Result<Answered, CadError> {
        let start = Instant::now();
        // A limit beyond what the clock counts is as good as none.
        let until = |since: Instant, limit| since.checked_add(limit).unwrap_or(since + FOREVER);
        let deadline = until(start, limits.call);
        let mut at = At {
            call: what,
            step: Step::Rest,
            since: start,
        };
        if self.pipe.as_ref().is_none_or(|p| p.send(message).is_err()) {
            return Err(self.died(&at));
        }
        loop {
            let of_step = match at.step {
                Step::Feature { .. } => Some(until(at.since, limits.feature)),
                _ => None,
            };
            let next = of_step.map_or(deadline, |d| d.min(deadline));
            let left = next.saturating_duration_since(Instant::now());
            match self.replies.recv_timeout(left.min(POLL)) {
                Ok(Incoming::Step(step)) => {
                    at.step = step;
                    at.since = Instant::now();
                    continue;
                }
                Ok(Incoming::Answer(Ok(Some(frame)))) => return Ok(frame),
                Ok(Incoming::Answer(Err(
                    e @ (FrameError::Oversize { .. } | FrameError::Malformed(_)),
                ))) => {
                    let what = format!("the CAD worker's answer to `{what}` cannot be read: {e}");
                    return Err(self.fault(CadErrorCode::BadReply, what, &at));
                }
                // The pipe ended, between frames or inside one.
                Ok(Incoming::Answer(
                    Ok(None) | Err(FrameError::Io(_) | FrameError::Truncated { .. }),
                ))
                | Err(RecvTimeoutError::Disconnected) => return Err(self.died(&at)),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            let past = |who: &str, limit: Duration| {
                let limit = limit.as_secs_f64();
                format!("{who} ran past its limit of {limit} s and was stopped")
            };
            if now >= deadline {
                let what = past(&format!("`{what}`"), limits.call) + &at.told();
                return Err(self.fault(CadErrorCode::Deadline, what, &at));
            }
            if of_step.is_some_and(|d| now >= d) {
                let what = past(&at.named().unwrap_or_default(), limits.feature);
                return Err(self.fault(CadErrorCode::Deadline, what, &at));
            }
            if self.is_over(limits.memory_bytes) {
                let what = format!(
                    "`{what}` used more than its {} MB of memory and was stopped{}",
                    limits.memory_bytes >> 20,
                    at.told()
                );
                return Err(self.fault(CadErrorCode::Memory, what, &at));
            }
        }
    }

    pub fn is_over(&self, memory_limit: u64) -> bool {
        memory::held_by(self.child.id()).is_some_and(|held| held > memory_limit)
    }

    pub fn has_exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Asks the worker to end by closing its stdin, then makes sure of it.
    pub fn close(mut self) {
        self.pipe = None;
        self.wait_for_exit();
    }

    fn wait_for_exit(&mut self) -> Option<ExitStatus> {
        let until = Instant::now() + GRACE;
        loop {
            match self.child.try_wait() {
                Ok(None) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                status => return status.ok().flatten(),
            }
        }
    }

    fn died(&mut self, at: &At<'_>) -> CadError {
        // Its pipe closes just before the process ends; wait for how it ended.
        let how = match self.wait_for_exit() {
            Some(status) => status.to_string(),
            None => "closed its output".to_string(),
        };
        let (call, told) = (at.call, at.told());
        let what = format!("the CAD worker stopped during `{call}` ({how}){told}");
        let mut e = self.fault(CadErrorCode::WorkerDied, what, at);
        if let Some(Value::Object(detail)) = e.detail.as_deref_mut() {
            detail.insert("exit".into(), how.into());
        }
        e
    }

    /// Kills the worker; an error carrying the end of its stderr.
    fn fault(&mut self, code: CadErrorCode, message: String, at: &At<'_>) -> CadError {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // The text arrives when stderr closes. A process the worker started
        // could hold it open, so this does not wait for long.
        let stderr = self.stderr.recv_timeout(GRACE).unwrap_or_default();
        let mut detail = json!({ "stderr": stderr.trim_end() });
        if let Step::Feature { part, id } = &at.step {
            detail["part"] = part.as_str().into();
            detail["feature"] = id.as_str().into();
        }
        let e = CadError::new(code, message).with_detail(detail);
        match at.advice(code) {
            Some(what) => e.with_hint(what),
            None => e,
        }
    }
}

/// Drains `stderr` (a full pipe would block the worker) and sends its last
/// bytes when it closes.
fn tail(mut stderr: impl Read + Send + 'static) -> Receiver<String> {
    let (done, end) = mpsc::channel();
    std::thread::spawn(move || {
        let mut last = Vec::new();
        let mut buf = [0; STDERR_TAIL];
        while let Ok(n @ 1..) = stderr.read(&mut buf) {
            last.extend_from_slice(&buf[..n]);
            last.drain(..last.len().saturating_sub(STDERR_TAIL));
        }
        let _ = done.send(String::from_utf8_lossy(&last).into_owned());
    });
    end
}
