//! The relay front of every `rocketwright mcp` instance (D4).
//!
//! A line pump between stdio and an upstream MCP server: either the owner's
//! `.rw/sidecar.sock`, or (when this process owns the project) an in-process
//! `tokio::io::duplex` into an [`RwServer`]. Owner, client and promotion
//! therefore share one path. Lines pass through unchanged, except that the
//! client's `initialize` names the relay (`clientInfo.name` =
//! [`RELAY_CLIENT`], the real client in `clientInfo.title`) so the owner
//! treats the connection as `Origin::Mcp` and can tell who is attached.
//!
//! The pump records the client's `initialize` params, `notifications/
//! initialized`, the subscribed URIs and the in-flight request ids.
//!
//! Election ([`elect`]): race `ProjectLock::acquire`. Promote only after a
//! successful acquire: bind the socket first; on bind failure drop the lock
//! and go back to connect-retry, so no process holds the lock without a
//! listener. Otherwise connect to the owner's socket (`LockInfo.socket`),
//! retrying with bounded backoff. Simultaneous contenders resolve through
//! the same flock race: exactly one binds, the rest connect.
//!
//! Upstream EOF (the owner exited), recovery (B1b):
//! - an in-flight mutation (or any call the relay cannot classify) gets a
//!   retryable `unavailable` error with `outcome: "unknown"`: mutations
//!   commit before they reply, so it may have landed, and the caller
//!   reconciles through `history_list`. The relay never retries one;
//! - an in-flight read-only call (a `tools/call` whose catalogue entry is
//!   `read_only`, or a read-only MCP method) is retried once on the new
//!   upstream; lost again, it gets `unavailable` without an outcome;
//! - the relay re-runs the election eagerly (so notifications resume
//!   without waiting for a call), and replays `initialize`,
//!   `notifications/initialized` and every `resources/subscribe` on the new
//!   upstream, swallowing their responses;
//! - once the new upstream answers, it tells the client:
//!   `notifications/resources/updated` for every subscribed URI and
//!   `notifications/rw/upstream-changed`, so mirrors built from the old owner
//!   are refreshed.
//!
//! An upstream that closes before it says anything processed nothing (an
//! MCP server answers `initialize` before it reads any other request), so
//! everything in flight on it is resent and no retry is charged. This
//! happens on Linux: the kernel releases a dying owner's files newest first,
//! so its connections close before its listener and its flock, and a relay
//! can re-elect while the dead owner still holds the lock and connect into
//! its listener's backlog, which is then reset. Consecutive silent
//! upstreams back off like a failed connect and give up after
//! [`ELECT_TIMEOUT`].
//!
//! Drain: when this process owns the project and its stdio client goes
//! away, it keeps the socket and the [`Hub`] alive while relays are
//! attached or jobs run, and exits once both are gone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rmcp::ServiceExt;
use rw_api::Origin;
use rw_project::lock::{LockError, LockInfo};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::server::{AGENT_CLIENT, RELAY_CLIENT, client_name};
use super::{Hub, McpOptions, RwServer, meta, socket};

/// Prefix of the JSON-RPC ids of requests the relay itself sends upstream
/// (replayed handshakes and subscriptions); their responses are swallowed.
pub const RELAY_ID_PREFIX: &str = "rw-relay:";

/// Notification sent to the client after every reconnect or promotion.
pub const UPSTREAM_CHANGED: &str = "notifications/rw/upstream-changed";

/// MCP methods without side effects: retried once when lost (B1b).
const READ_ONLY_METHODS: &[&str] = &[
    "ping",
    "tools/list",
    "resources/list",
    "resources/templates/list",
    "resources/read",
    "resources/subscribe",
    "resources/unsubscribe",
    "prompts/list",
    "prompts/get",
    "completion/complete",
];

/// How long one election may take before giving up (`RW-E007`).
pub const ELECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Connect-retry backoff: first and largest delay.
const BACKOFF_MIN: Duration = Duration::from_millis(20);
const BACKOFF_MAX: Duration = Duration::from_millis(500);

/// How often a draining owner checks for relays and jobs.
const DRAIN_POLL: Duration = Duration::from_millis(50);

type Reader = Box<dyn AsyncRead + Unpin + Send>;
type Writer = Box<dyn AsyncWrite + Unpin + Send>;

/// Prints a role trace line when `RW_MCP_TRACE=1` (tests, diagnostics).
fn trace(msg: impl std::fmt::Display) {
    if std::env::var("RW_MCP_TRACE").as_deref() == Ok("1") {
        eprintln!("rocketwright mcp[{}]: {msg}", std::process::id());
    }
}

/// The project this process owns: its [`Hub`] and socket listener.
pub struct Owner {
    project: PathBuf,
    hub: Arc<Hub>,
    accept: Option<JoinHandle<()>>,
}

impl Owner {
    /// Sets up ownership with `lock` held: bind (unless `--no-socket`),
    /// then the hub, the session and the watcher. `Err(Ok(lock-dropped))`
    /// is a bind failure (retry), `Err(Err(e))` is fatal.
    fn start(
        project: &Path,
        opts: &McpOptions,
        lock: rw_project::ProjectLock,
    ) -> Result<Owner, Result<std::io::Error, anyhow::Error>> {
        // Bind first: a bind failure drops the lock before anything else
        // runs, so no process holds the lock without a listener (D4).
        let listener = if opts.socket {
            match socket::bind(project) {
                Ok(l) => Some(l),
                Err(e) => {
                    drop(lock);
                    return Err(Ok(e));
                }
            }
        } else {
            None
        };
        let hub = Arc::new(Hub::new(project.to_path_buf(), opts.app));
        // Changed resources → notifications/resources/updated on every connection.
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<String>>();
        hub.set_updates(tx);
        {
            let h = hub.clone();
            tokio::spawn(async move {
                while let Some(uris) = rx.recv().await {
                    h.notify_updated(&uris).await;
                }
            });
        }
        if rw_project::layout::is_project(project) {
            let sopts = rw_project::SessionOptions::writer()
                .with_lock(rw_project::LockMode::Held(lock))
                .with_copies(crate::userdata::copies());
            match rw_project::Session::open_shared(project, sopts) {
                Ok(s) => hub.attach_session(s, true),
                Err(e) => {
                    if listener.is_some() {
                        socket::remove(project);
                    }
                    return Err(Err(anyhow::anyhow!("opening the project: {}", e.message)));
                }
            }
        } else {
            hub.hold_lock(lock);
        }
        let accept = listener.map(|l| tokio::spawn(socket::accept_loop(l, hub.clone())));
        Ok(Owner {
            project: project.to_path_buf(),
            hub,
            accept,
        })
    }

    /// A fresh in-process connection to this owner's [`RwServer`].
    fn connect(&self) -> (Reader, Writer) {
        let (client, server) = tokio::io::duplex(1 << 16);
        let srv = RwServer::new(self.hub.clone(), Origin::Mcp);
        let conn = srv.conn();
        let hub = self.hub.clone();
        tokio::spawn(async move {
            let (r, w) = tokio::io::split(server);
            if let Ok(service) = srv.serve((r, w)).await {
                if let Some(info) = service.peer().peer_info() {
                    hub.client_attached(conn, client_name(&info.client_info));
                }
                let _ = service.waiting().await;
                hub.client_detached(conn);
            }
            hub.drop_conn(conn);
        });
        let (r, w) = tokio::io::split(client);
        (Box::new(r), Box::new(w))
    }

    /// Keeps serving while relays are attached or jobs run, then shuts the
    /// socket down. The lock goes with the process (or the dropped hub).
    async fn drain(self) {
        let mut said = false;
        while self.hub.relay_count() > 0 || self.hub.jobs_active() {
            if !said {
                trace(format_args!(
                    "draining ({} relays, jobs active: {})",
                    self.hub.relay_count(),
                    self.hub.jobs_active()
                ));
                said = true;
            }
            tokio::time::sleep(DRAIN_POLL).await;
        }
        trace("drained");
        self.shutdown();
    }

    /// Stops accepting and removes the socket file while the lock is still
    /// held, so a successor's socket is never removed.
    fn shutdown(self) {
        if let Some(task) = self.accept {
            task.abort();
            socket::remove(&self.project);
        }
        self.hub.stop_watching();
    }
}

/// What the election made of this process.
enum Role {
    Owner(Owner),
    Relay(PathBuf),
}

fn locked_by(info: Option<&LockInfo>, why: &str) -> anyhow::Error {
    match info {
        Some(i) => anyhow::anyhow!("RW-E007 locked-by {}: {why}", i.pid),
        None => anyhow::anyhow!("RW-E007 locked-by another process: {why}"),
    }
}

/// Connects to the owner's socket.
async fn connect_socket(path: &Path) -> std::io::Result<(Reader, Writer)> {
    let s = tokio::net::UnixStream::connect(path).await?;
    let (r, w) = s.into_split();
    Ok((Box::new(r), Box::new(w)))
}

/// Becomes the owner or a relay of `project` (module docs).
///
/// `agent_client` is true when the client this front serves is a Lecturn
/// agent's tool process; a promotion publishes that at once, so the project
/// never reads as held by the agent's own relay while the app just closed it.
async fn elect(
    project: &Path,
    opts: &McpOptions,
    agent_client: bool,
) -> anyhow::Result<(Role, Reader, Writer)> {
    let start = Instant::now();
    let mut delay = BACKOFF_MIN;
    let record = opts.socket.then(|| socket::socket_path(project));
    let mut last: Option<LockInfo> = None;
    let mut bind_failed = false;
    loop {
        let why = match rw_project::ProjectLock::acquire(project, record.as_deref()) {
            Ok(lock) => {
                if agent_client {
                    let _ = rw_project::lock::publish_agent_only(project, true);
                }
                match Owner::start(project, opts, lock) {
                    Ok(owner) => {
                        trace("owner");
                        let (r, w) = owner.connect();
                        return Ok((Role::Owner(owner), r, w));
                    }
                    Err(Ok(e)) => {
                        if !bind_failed {
                            eprintln!(
                                "rocketwright mcp: cannot bind {}: {e}; released the lock, retrying",
                                socket::socket_path(project).display()
                            );
                            bind_failed = true;
                        }
                        format!(
                            "cannot bind {}: {e}",
                            socket::socket_path(project).display()
                        )
                    }
                    Err(Err(e)) => return Err(e),
                }
            }
            Err(LockError::Locked(info)) => {
                let Some(sock) = info.socket.clone() else {
                    return Err(locked_by(
                        Some(&info),
                        "the owner serves no socket (started with --no-socket), so this instance cannot relay to it",
                    ));
                };
                match connect_socket(&sock).await {
                    Ok((r, w)) => {
                        trace(format_args!(
                            "relay to pid {} at {}",
                            info.pid,
                            sock.display()
                        ));
                        return Ok((Role::Relay(sock), r, w));
                    }
                    Err(e) => {
                        let why =
                            format!("the owner's socket {} is unreachable: {e}", sock.display());
                        last = Some(info);
                        why
                    }
                }
            }
            // The record is being written: try the default socket.
            Err(LockError::LockedUnknown) => {
                let sock = socket::socket_path(project);
                match connect_socket(&sock).await {
                    Ok((r, w)) => {
                        trace(format_args!("relay at {}", sock.display()));
                        return Ok((Role::Relay(sock), r, w));
                    }
                    Err(e) => format!("the owner's socket {} is unreachable: {e}", sock.display()),
                }
            }
            Err(LockError::Io(e)) => anyhow::bail!(".rw/lock: {e}"),
        };
        if start.elapsed() >= ELECT_TIMEOUT {
            return Err(locked_by(last.as_ref(), &why));
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(BACKOFF_MAX);
    }
}

/// A client request awaiting its response.
#[derive(Debug, Clone)]
struct Inflight {
    id: Value,
    method: String,
    /// The line as sent upstream (resent on a retry).
    line: String,
    /// What the request is called in errors: the tool name or the method.
    what: String,
    /// Safe to resend: no side effects (B1b).
    read_only: bool,
    /// Already resent once.
    retried: bool,
    /// Lost with an upstream and waiting to be resent on the next one.
    resend: bool,
    /// Arrival order (resends keep the client's order).
    order: u64,
}

/// The relay's view of the client session (what a new upstream needs).
#[derive(Debug, Default)]
pub struct State {
    /// The client's `initialize` params (with the relay's `clientInfo.name`).
    init: Option<Value>,
    initialized: bool,
    subs: BTreeSet<String>,
    /// Client requests awaiting a response, by id key.
    inflight: BTreeMap<String, Inflight>,
    seq: u64,
    arrivals: u64,
    /// The current upstream has sent a line (so it answered `initialize`).
    answered: bool,
    /// The current upstream's name for errors, from its `initialize` answer.
    owner: Option<String>,
    /// The current upstream's `tools/list`, once it has answered the
    /// relay's own request for it: the tools it lists, or `None` when it
    /// answered with an error or listed none, so it vouches for no field.
    tools: Option<Option<Vec<Value>>>,
    /// The id of the relay's `tools/list` request waiting for its answer.
    tools_asked: Option<String>,
    /// `tools/call` lines waiting for the upstream's tool list, in order.
    held: Vec<Held>,
}

/// A client `tools/call` the relay holds until it knows the owner's tools.
#[derive(Debug, Clone)]
struct Held {
    line: String,
    /// Already resent once (a read lost with an earlier upstream).
    retried: bool,
}

/// What one relayed line makes the relay send.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Sends {
    /// Lines for the upstream (the owner).
    pub up: Vec<String>,
    /// Lines for the client.
    pub client: Vec<String>,
}

/// True for a `tools/call` with arguments: the calls an owner from another
/// build could misread, so the relay checks them against its tool list.
fn needs_owner_check(method: &str, v: &Value) -> bool {
    method == "tools/call"
        && v.pointer("/params/arguments")
            .and_then(Value::as_object)
            .is_some_and(|a| !a.is_empty())
}

fn id_key(id: &Value) -> String {
    id.to_string()
}

/// True for an id the relay's own requests use ([`RELAY_ID_PREFIX`]).
fn is_relay_id(id: &Value) -> bool {
    id.as_str().is_some_and(|s| s.starts_with(RELAY_ID_PREFIX))
}

/// Whether a held `tools/call` may reach the owner, by the owner's own
/// `tools/list` (`None` when it listed none, or failed to):
/// - a tool the owner lists: its listed schema decides. A field it does
///   not list is the caller's mistake when this build's schema refuses
///   the call too (a misspelled `dryRun`), and otherwise a field the owner
///   would ignore ([`crate::forward::owner_knows`]). A field the owner
///   lists and this build does not is a newer owner's, and passes.
/// - a tool the owner does not list: this build's own schema checks it; a
///   tool neither knows is the owner's to answer.
/// - no list: the owner vouches for no field, and a call with arguments is
///   refused.
fn owner_check(
    owner: &str,
    tools: Option<&[Value]>,
    name: &str,
    args: &Value,
) -> Result<(), rw_api::ApiError> {
    let local = || match super::dispatch::command(name, args.clone()) {
        Err(e) if e.code != rw_api::ApiErrorCode::NotFound => Err(e),
        _ => Ok(()),
    };
    let Some(tools) = tools else {
        return Err(crate::forward::no_tool_list(owner, name));
    };
    let listed = tools
        .iter()
        .any(|t| t.get("name").and_then(Value::as_str) == Some(name));
    if !listed {
        return local();
    }
    crate::forward::owner_knows(owner, tools, name, args).or_else(|refused| {
        local()?;
        Err(refused)
    })
}

/// `(what, read_only)` for a client request: tools by their catalogue
/// hints (unknown tools count as mutations), other methods by
/// [`READ_ONLY_METHODS`].
fn classify(method: &str, v: &Value) -> (String, bool) {
    if method == "tools/call" {
        let name = v
            .pointer("/params/name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let ro = name == super::series::NAME
            || name == super::picture::NAME
            || rw_api::command_def(name).is_some_and(|d| d.hints.read_only);
        (name.to_owned(), ro)
    } else {
        (method.to_owned(), READ_ONLY_METHODS.contains(&method))
    }
}

/// The JSON-RPC response for a request lost with the upstream.
fn lost_response(req: &Inflight, mutating: bool) -> String {
    let err = rw_api::ApiError::unavailable(&req.what, mutating);
    error_response(req, &err)
}

/// The JSON-RPC response that answers `req` with `err`: a tool error
/// result for a `tools/call`, like the owner's own, else a JSON-RPC error.
fn error_response(req: &Inflight, err: &rw_api::ApiError) -> String {
    let data = serde_json::to_value(err).unwrap_or(Value::Null);
    if req.method == "tools/call" {
        // A tool error result, like the owner's own (`rw/error` in `_meta`),
        // echoing the request's Lecturn keys.
        let mut m = serde_json::Map::new();
        if let Ok(v) = serde_json::from_str::<Value>(&req.line)
            && let Some(rm) = v.pointer("/params/_meta").and_then(Value::as_object)
        {
            for k in meta::ECHOED {
                if let Some(x) = rm.get(*k) {
                    m.insert((*k).to_owned(), x.clone());
                }
            }
        }
        m.insert(meta::ERROR.into(), data.clone());
        // The row summary, as the owner would have said it (CPW1R4B).
        m.insert(
            super::presentation::SUMMARY.into(),
            Value::String(super::presentation::summary(
                &req.what,
                &Value::Null,
                Err(err),
            )),
        );
        json!({"jsonrpc": "2.0", "id": req.id, "result": {
            "content": [{"type": "text", "text": data.to_string()}],
            "isError": true,
            "_meta": m,
        }})
        .to_string()
    } else {
        json!({"jsonrpc": "2.0", "id": req.id, "error": {"code": -32603, "message": err.message, "data": data}})
            .to_string()
    }
}

impl State {
    /// Records a client line; returns what to send upstream (the line,
    /// unless it is held for the owner check) and any answer the relay
    /// gives the client itself.
    pub fn from_client(&mut self, line: String) -> Sends {
        let pass = |line: String| Sends {
            up: vec![line],
            client: Vec::new(),
        };
        let Ok(mut v) = serde_json::from_str::<Value>(&line) else {
            return pass(line);
        };
        let Some(method) = v.get("method").and_then(Value::as_str).map(str::to_owned) else {
            return pass(line);
        };
        let id = v.get("id").cloned();
        if let Some(reserved) = id.as_ref().filter(|id| is_relay_id(id)) {
            // The relay's own requests carry these ids, and their answers
            // are the relay's: a client request with one would be
            // answered by, or swallow, the relay's own.
            let message = format!(
                "request ids starting with `{RELAY_ID_PREFIX}` are reserved for the relay; use another id"
            );
            return Sends {
                up: Vec::new(),
                client: vec![
                    json!({"jsonrpc": "2.0", "id": reserved, "error": {"code": -32600, "message": message}})
                        .to_string(),
                ],
            };
        }
        let mut changed = false;
        match method.as_str() {
            "initialize" => {
                if let Some(p) = v.get_mut("params").and_then(Value::as_object_mut) {
                    let info = p
                        .entry("clientInfo")
                        .or_insert_with(|| json!({"version": "0"}));
                    if let Some(o) = info.as_object_mut() {
                        let real = o
                            .get("name")
                            .and_then(Value::as_str)
                            .filter(|n| *n != RELAY_CLIENT)
                            .map(str::to_owned);
                        o.insert("name".into(), json!(RELAY_CLIENT));
                        if let Some(real) = real {
                            o.insert("title".into(), json!(real));
                        }
                    }
                    changed = true;
                }
                self.init = v.get("params").cloned();
            }
            "notifications/initialized" => self.initialized = true,
            "resources/subscribe" | "resources/unsubscribe" => {
                if let Some(uri) = v.pointer("/params/uri").and_then(Value::as_str) {
                    if method == "resources/subscribe" {
                        self.subs.insert(uri.to_owned());
                    } else {
                        self.subs.remove(uri);
                    }
                }
            }
            _ => {}
        }
        let line = if changed {
            serde_json::to_string(&v).unwrap_or(line)
        } else {
            line
        };
        let mut sends = Sends::default();
        if method == "tools/call"
            && id.is_some()
            && (!self.held.is_empty() || needs_owner_check(&method, &v))
        {
            // Checked against the owner's tools; held, in order, until
            // the owner has listed them.
            self.held.push(Held {
                line,
                retried: false,
            });
            self.release(&mut sends);
            return sends;
        }
        self.send_up(line, &v, false, &mut sends);
        sends
    }

    /// Sends a client line upstream, recording it as in flight when it is a
    /// request.
    fn send_up(&mut self, line: String, v: &Value, retried: bool, sends: &mut Sends) {
        if let (Some(id), Some(method)) = (v.get("id"), v.get("method").and_then(Value::as_str)) {
            let (what, read_only) = classify(method, v);
            self.arrivals += 1;
            self.inflight.insert(
                id_key(id),
                Inflight {
                    id: id.clone(),
                    method: method.to_owned(),
                    line: line.clone(),
                    what,
                    read_only,
                    retried,
                    resend: false,
                    order: self.arrivals,
                },
            );
        }
        sends.up.push(line);
    }

    /// Lets the held `tools/call` lines go once the owner's tools are known:
    /// each passes, or is answered with the owner check's refusal and never
    /// reaches the owner (the CLI's own check, `forward::owner_knows`).
    /// Until then, asks the owner for its tools, once.
    fn release(&mut self, sends: &mut Sends) {
        // Borrowed and put back: the list is most of a megabyte, and a drag comes
        // through here sixty times a second.
        let Some(tools) = self.tools.take() else {
            if self.tools_asked.is_none() && !self.held.is_empty() {
                let id = self.next_id();
                self.tools_asked = Some(id_key(&id));
                sends.up.push(
                    json!({"jsonrpc": "2.0", "id": id, "method": "tools/list", "params": {}})
                        .to_string(),
                );
            }
            return;
        };
        let owner = self
            .owner
            .clone()
            .unwrap_or_else(|| crate::forward::owner_name(&Value::Null));
        for held in std::mem::take(&mut self.held) {
            let Ok(v) = serde_json::from_str::<Value>(&held.line) else {
                sends.up.push(held.line);
                continue;
            };
            let name = v
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let args = v
                .pointer("/params/arguments")
                .cloned()
                .unwrap_or(Value::Null);
            let checked = owner_check(&owner, tools.as_deref(), name, &args);
            match checked {
                Ok(()) => self.send_up(held.line, &v, held.retried, sends),
                Err(e) => {
                    let (what, read_only) = classify("tools/call", &v);
                    let req = Inflight {
                        id: v.get("id").cloned().unwrap_or(Value::Null),
                        method: "tools/call".into(),
                        line: held.line,
                        what,
                        read_only,
                        retried: held.retried,
                        resend: false,
                        order: 0,
                    };
                    sends.client.push(error_response(&req, &e));
                }
            }
        }
        self.tools = Some(tools);
    }

    /// Records an upstream line; returns it for the client unless it
    /// answers the relay, and the held calls the owner's tool list lets go.
    pub fn from_upstream(&mut self, line: String) -> Sends {
        self.answered = true;
        let mut sends = Sends::default();
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            sends.client.push(line);
            return sends;
        };
        if v.get("method").is_none()
            && let Some(id) = v.get("id")
        {
            if let Some(result) = v.get("result")
                && result.get("serverInfo").is_some()
            {
                self.owner = Some(crate::forward::owner_name(result));
            }
            if self.tools_asked.as_deref() == Some(id_key(id).as_str()) {
                self.tools_asked = None;
                // An owner that answers with an error, or lists nothing,
                // vouches for no field ([`owner_check`]).
                self.tools = Some(
                    v.get("result")
                        .map(crate::forward::listed_tools)
                        .filter(|tools| !tools.is_empty()),
                );
                self.release(&mut sends);
                return sends;
            }
            if is_relay_id(id) {
                return sends;
            }
            self.inflight.remove(&id_key(id));
        }
        sends.client.push(line);
        sends
    }

    /// True when the client this relay serves is a Lecturn agent's tool process.
    fn agent_client(&self) -> bool {
        self.init
            .as_ref()
            .and_then(|p| p.pointer("/clientInfo/title"))
            .and_then(Value::as_str)
            == Some(AGENT_CLIENT)
    }

    /// True once the current upstream has sent anything.
    pub fn answered(&self) -> bool {
        self.answered
    }

    /// The upstream is gone: error responses for the in-flight requests
    /// that cannot be resent (mutations, and reads already retried once).
    /// Reads not yet retried are kept and resent by [`State::replay`]; an
    /// in-flight `initialize` is replayed with its own id. An upstream that
    /// never answered processed nothing: every request is kept for resending
    /// and none is charged a retry.
    pub fn fail_inflight(&mut self) -> Vec<String> {
        let mut lost = Vec::new();
        for (k, mut req) in std::mem::take(&mut self.inflight) {
            if req.method == "initialize" {
                self.inflight.insert(k, req);
            } else if !self.answered {
                req.resend = true;
                self.inflight.insert(k, req);
            } else if req.read_only && !req.retried {
                req.retried = true;
                req.resend = true;
                self.inflight.insert(k, req);
            } else {
                lost.push(req);
            }
        }
        lost.sort_by_key(|r| r.order);
        lost.iter()
            .map(|r| lost_response(r, !r.read_only))
            .collect()
    }

    fn next_id(&mut self) -> Value {
        self.seq += 1;
        json!(format!("{RELAY_ID_PREFIX}{}", self.seq))
    }

    /// Lines that bring a new upstream to the client's session state: the
    /// handshake, the subscriptions, then the requests being resent.
    ///
    /// The new upstream may be another build: its tools are asked for
    /// again, and a resent `tools/call` with arguments is held for the
    /// owner check like a new one.
    pub fn replay(&mut self) -> Vec<String> {
        self.answered = false;
        self.owner = None;
        self.tools = None;
        self.tools_asked = None;
        let mut out = self.handshake();
        let mut resend: Vec<&mut Inflight> =
            self.inflight.values_mut().filter(|r| r.resend).collect();
        resend.sort_by_key(|r| r.order);
        let mut held = Vec::new();
        let mut moved = Vec::new();
        for req in resend {
            req.resend = false;
            let checked = serde_json::from_str::<Value>(&req.line)
                .is_ok_and(|v| needs_owner_check(&req.method, &v));
            if checked || !held.is_empty() && req.method == "tools/call" {
                held.push(Held {
                    line: req.line.clone(),
                    retried: req.retried,
                });
                moved.push(id_key(&req.id));
            } else {
                out.push(req.line.clone());
            }
        }
        for k in moved {
            self.inflight.remove(&k);
        }
        held.append(&mut self.held);
        self.held = held;
        let mut sends = Sends::default();
        self.release(&mut sends);
        out.append(&mut sends.up);
        out
    }

    /// Notifications for the client after a new upstream took over: every
    /// subscribed URI may have changed, then `rw/upstream-changed`.
    pub fn resync_notes(&self, role: &str) -> Vec<String> {
        let mut out: Vec<String> = self
            .subs
            .iter()
            .map(|uri| {
                json!({"jsonrpc": "2.0", "method": "notifications/resources/updated", "params": {"uri": uri}})
                    .to_string()
            })
            .collect();
        out.push(
            json!({"jsonrpc": "2.0", "method": UPSTREAM_CHANGED, "params": {"role": role}})
                .to_string(),
        );
        out
    }

    fn handshake(&mut self) -> Vec<String> {
        let mut out: Vec<Value> = Vec::new();
        let Some(params) = self.init.clone() else {
            return Vec::new();
        };
        // An `initialize` still waiting keeps the client's own id.
        let pending = self
            .inflight
            .values()
            .find(|r| r.method == "initialize")
            .map(|r| r.id.clone());
        let id = pending.unwrap_or_else(|| self.next_id());
        out.push(json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": params}));
        if self.initialized {
            out.push(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        }
        for uri in self.subs.clone() {
            let id = self.next_id();
            out.push(json!({"jsonrpc": "2.0", "id": id, "method": "resources/subscribe", "params": {"uri": uri}}));
        }
        out.into_iter().map(|v| v.to_string()).collect()
    }
}

/// Reads upstream lines into `tx`, tagged with the upstream's generation;
/// `None` marks EOF.
fn spawn_reader(r: Reader, generation: u64, tx: mpsc::UnboundedSender<(u64, Option<String>)>) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(r).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if tx.send((generation, Some(line))).is_err() {
                return;
            }
        }
        let _ = tx.send((generation, None));
    });
}

async fn write_line<W: AsyncWrite + Unpin + ?Sized>(w: &mut W, line: &str) -> std::io::Result<()> {
    w.write_all(line.as_bytes()).await?;
    w.write_all(b"\n").await?;
    w.flush().await
}

/// Sends the client the notes for a new upstream; false when the client
/// is gone.
async fn send_resync<W: AsyncWrite + Unpin>(out: &mut W, state: &State, role_name: &str) -> bool {
    trace(format_args!("resynced as {role_name}"));
    for line in state.resync_notes(role_name) {
        if write_line(out, &line).await.is_err() {
            return false;
        }
    }
    true
}

/// Runs the relay front on stdio until the client disconnects.
pub async fn run(project: PathBuf, opts: McpOptions) -> anyhow::Result<()> {
    run_on(project, opts, tokio::io::stdin(), tokio::io::stdout()).await
}

/// [`run`] on any client transport.
pub async fn run_on<R, W>(
    project: PathBuf,
    opts: McpOptions,
    input: R,
    mut out: W,
) -> anyhow::Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    let (mut role, r, mut up) = elect(&project, &opts, false).await?;
    let (ctx, mut client) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        let mut lines = BufReader::new(input).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if ctx.send(line).is_err() {
                return;
            }
        }
    });
    let (utx, mut upstream) = mpsc::unbounded_channel::<(u64, Option<String>)>();
    let mut generation = 0u64;
    spawn_reader(r, generation, utx.clone());
    let mut state = State::default();
    // The resync notes owed to the client once the new upstream answers.
    let mut resync: Option<&'static str> = None;
    // Consecutive upstreams that closed without answering (module docs).
    let mut silent_since: Option<Instant> = None;
    let mut delay = BACKOFF_MIN;

    loop {
        tokio::select! {
            line = client.recv() => {
                let Some(line) = line else { break };
                if line.trim().is_empty() {
                    continue;
                }
                let sends = state.from_client(line);
                // A write to a dead upstream is noticed by its reader (EOF);
                // the request is in flight and gets its error then.
                for line in &sends.up {
                    let _ = write_line(&mut up, line).await;
                }
                let mut gone = false;
                for line in &sends.client {
                    gone |= write_line(&mut out, line).await.is_err();
                }
                if gone {
                    break;
                }
            }
            msg = upstream.recv() => {
                let Some((g, line)) = msg else { break };
                if g != generation {
                    continue;
                }
                match line {
                    Some(line) => {
                        let sends = state.from_upstream(line);
                        for line in &sends.up {
                            let _ = write_line(&mut up, line).await;
                        }
                        let mut gone = false;
                        for line in &sends.client {
                            gone |= write_line(&mut out, line).await.is_err();
                        }
                        if gone {
                            break;
                        }
                        silent_since = None;
                        delay = BACKOFF_MIN;
                        if let Some(role_name) = resync.take()
                            && !send_resync(&mut out, &state, role_name).await
                        {
                            break;
                        }
                    }
                    None => {
                        let silent = !state.answered();
                        trace(if silent {
                            "upstream closed without answering"
                        } else {
                            "upstream closed"
                        });
                        for e in state.fail_inflight() {
                            let _ = write_line(&mut out, &e).await;
                        }
                        if silent {
                            let since = *silent_since.get_or_insert_with(Instant::now);
                            if since.elapsed() >= ELECT_TIMEOUT {
                                return Err(locked_by(
                                    None,
                                    "the owner's socket closes every connection without answering",
                                ));
                            }
                            tokio::time::sleep(delay).await;
                            delay = (delay * 2).min(BACKOFF_MAX);
                        }
                        let (r, w) = match &role {
                            Role::Owner(o) => o.connect(),
                            Role::Relay(_) => {
                                let (new_role, r, w) =
                                    elect(&project, &opts, state.agent_client()).await?;
                                role = new_role;
                                (r, w)
                            }
                        };
                        up = w;
                        generation += 1;
                        spawn_reader(r, generation, utx.clone());
                        let replay = state.replay();
                        for line in &replay {
                            let _ = write_line(&mut up, line).await;
                        }
                        let role_name = match &role {
                            Role::Owner(_) => "owner",
                            Role::Relay(_) => "relay",
                        };
                        // Tell the client once the new upstream has answered
                        // the replayed handshake; a dying owner's backlog
                        // never does. Nothing replayed: nothing to wait for.
                        resync = Some(role_name);
                        if replay.is_empty()
                            && let Some(role_name) = resync.take()
                            && !send_resync(&mut out, &state, role_name).await
                        {
                            break;
                        }
                    }
                }
            }
        }
    }

    // The client went away: detach from the upstream, then drain if owner.
    let _ = up.shutdown().await;
    drop(up);
    match role {
        Role::Owner(o) => o.drain().await,
        Role::Relay(sock) => trace(format_args!("detached from {}", sock.display())),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    /// The one line a client line sends upstream.
    fn up(s: Sends) -> String {
        assert!(s.client.is_empty(), "{s:?}");
        assert_eq!(s.up.len(), 1, "{s:?}");
        s.up.into_iter().next().unwrap()
    }

    /// The line an upstream line gives the client, if any.
    fn back(s: Sends) -> Option<String> {
        assert!(s.up.is_empty(), "{s:?}");
        assert!(s.client.len() <= 1, "{s:?}");
        s.client.into_iter().next()
    }

    #[test]
    fn initialize_names_the_relay_and_is_recorded() {
        let mut st = State::default();
        let out = up(st.from_client(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"lecturn","version":"1"}}}"#.into(),
        ));
        assert_eq!(v(&out)["params"]["clientInfo"]["name"], RELAY_CLIENT);
        assert_eq!(v(&out)["params"]["clientInfo"]["title"], "lecturn");
        assert_eq!(v(&out)["params"]["clientInfo"]["version"], "1");
        assert!(st.agent_client());
        assert_eq!(v(&out)["id"], 1);
        st.from_client(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.into());
        let line = r#"{"jsonrpc":"2.0","id":1,"result":{}}"#.to_string();
        assert_eq!(back(st.from_upstream(line.clone())), Some(line));
        assert!(st.inflight.is_empty());
        assert!(st.initialized);
    }

    #[test]
    fn other_lines_pass_through_byte_for_byte() {
        let mut st = State::default();
        let line = r#"{"jsonrpc":"2.0","id":"a","method":"tools/call","params":{"name":"x","_meta":{"lecturn/approval":{"approved":true}}}}"#;
        assert_eq!(up(st.from_client(line.into())), line);
        assert_eq!(up(st.from_client("not json".into())), "not json");
        let note = r#"{"jsonrpc":"2.0","method":"notifications/resources/updated","params":{"uri":"rw://project/model"}}"#;
        assert_eq!(back(st.from_upstream(note.into())).as_deref(), Some(note));
    }

    #[test]
    fn upstream_loss_fails_inflight_and_replays_the_session() {
        let mut st = State::default();
        st.from_client(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"clientInfo":{"name":"c","version":"0"}}}"#.into());
        st.from_upstream(r#"{"jsonrpc":"2.0","id":0,"result":{}}"#.into());
        st.from_client(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.into());
        st.from_client(r#"{"jsonrpc":"2.0","id":1,"method":"resources/subscribe","params":{"uri":"rw://project/model"}}"#.into());
        st.from_client(r#"{"jsonrpc":"2.0","id":2,"method":"resources/subscribe","params":{"uri":"rw://project/check"}}"#.into());
        st.from_client(r#"{"jsonrpc":"2.0","id":3,"method":"resources/unsubscribe","params":{"uri":"rw://project/check"}}"#.into());
        st.from_client(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"model_patch","_meta":{"lecturn/context":{"threadId":"t"}}}}"#
                .into(),
        );
        st.from_client(r#"{"jsonrpc":"2.0","id":5,"method":"weird/method"}"#.into());
        for id in 1..=3 {
            st.from_upstream(format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{}}}}"#));
        }
        let errs: Vec<Value> = st.fail_inflight().iter().map(|l| v(l)).collect();
        assert_eq!(errs.len(), 2);
        // A lost mutation: a tool error result, outcome unknown.
        let e = &errs[0];
        assert_eq!(e["id"], 4);
        assert_eq!(e["result"]["isError"], true);
        let err = &e["result"]["_meta"]["rw/error"];
        assert_eq!(err["code"], "unavailable");
        assert_eq!(err["outcome"], "unknown");
        assert!(err["message"].as_str().unwrap().contains("model_patch"));
        assert_eq!(e["result"]["_meta"]["lecturn/context"]["threadId"], "t");
        assert_eq!(e["result"]["_meta"]["lecturn/summary"], "Outcome unknown");
        // An unclassifiable method counts as a mutation.
        assert_eq!(errs[1]["id"], 5);
        assert_eq!(errs[1]["error"]["data"]["code"], "unavailable");
        assert_eq!(errs[1]["error"]["data"]["outcome"], "unknown");
        let replay: Vec<Value> = st.replay().iter().map(|l| v(l)).collect();
        assert_eq!(replay.len(), 3);
        assert_eq!(replay[0]["method"], "initialize");
        assert_eq!(replay[0]["params"]["clientInfo"]["name"], RELAY_CLIENT);
        assert_eq!(replay[1]["method"], "notifications/initialized");
        assert_eq!(replay[2]["params"]["uri"], "rw://project/model");
        // The relay's own responses never reach the client.
        for r in [&replay[0], &replay[2]] {
            let line = json!({"jsonrpc": "2.0", "id": r["id"], "result": {}}).to_string();
            assert_eq!(back(st.from_upstream(line)), None);
        }
    }

    #[test]
    fn lost_reads_are_retried_once() {
        let mut st = State::default();
        st.from_client(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"clientInfo":{"name":"c","version":"0"}}}"#.into());
        st.from_upstream(r#"{"jsonrpc":"2.0","id":0,"result":{}}"#.into());
        st.from_client(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.into());
        let read = up(st.from_client(
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"model_get","arguments":{}}}"#
                .into(),
        ));
        let res = up(st.from_client(
            r#"{"jsonrpc":"2.0","id":10,"method":"resources/read","params":{"uri":"rw://project/model"}}"#
                .into(),
        ));
        assert!(st.fail_inflight().is_empty(), "reads are not failed");
        let replay = st.replay();
        assert_eq!(replay.len(), 4, "{replay:?}");
        assert_eq!(replay[2], read, "resent after the handshake");
        assert_eq!(replay[3], res);
        assert_eq!(st.replay().len(), 2, "resent once per loss");
        // The new upstream answers the handshake, then goes away too.
        let hello = r#"{"jsonrpc":"2.0","id":"rw-relay:2","result":{}}"#;
        assert_eq!(back(st.from_upstream(hello.into())), None);
        // Lost again: unavailable, no outcome (nothing could have changed).
        let errs: Vec<Value> = st.fail_inflight().iter().map(|l| v(l)).collect();
        assert_eq!(errs.len(), 2);
        let e = &errs[0]["result"]["_meta"]["rw/error"];
        assert_eq!(e["code"], "unavailable");
        assert!(e.get("outcome").is_none());
        assert_eq!(errs[1]["id"], 10);
        assert!(errs[1]["error"]["data"].get("outcome").is_none());
    }

    #[test]
    fn a_silent_upstream_is_charged_nothing() {
        let mut st = State::default();
        st.from_client(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"clientInfo":{"name":"c","version":"0"}}}"#.into());
        st.from_upstream(r#"{"jsonrpc":"2.0","id":0,"result":{}}"#.into());
        st.from_client(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.into());
        let read = up(st.from_client(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"model_get","arguments":{}}}"#
                .into(),
        ));
        assert!(st.fail_inflight().is_empty());
        assert_eq!(st.replay().last(), Some(&read));
        // A dying owner's backlog: the connection closes without a word, so
        // it processed nothing. The read is resent again, uncharged, and so
        // is a mutation the client sent meanwhile.
        let patch = up(st.from_client(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"model_patch","arguments":{}}}"#
                .into(),
        ));
        assert!(!st.answered());
        assert!(st.fail_inflight().is_empty(), "nothing is lost");
        let replay = st.replay();
        assert_eq!(replay[replay.len() - 2..], [read, patch]);
        // The next upstream answers, then dies: the read has had its retry
        // and the mutation may have run.
        let hello = r#"{"jsonrpc":"2.0","id":"rw-relay:2","result":{}}"#;
        assert_eq!(back(st.from_upstream(hello.into())), None);
        assert!(st.answered());
        let errs: Vec<Value> = st.fail_inflight().iter().map(|l| v(l)).collect();
        assert_eq!(errs.len(), 2);
        assert!(
            errs[0]["result"]["_meta"]["rw/error"]
                .get("outcome")
                .is_none()
        );
        assert_eq!(errs[1]["result"]["_meta"]["rw/error"]["outcome"], "unknown");
    }

    #[test]
    fn resync_notes_name_every_subscription_then_upstream_changed() {
        let mut st = State::default();
        st.from_client(r#"{"jsonrpc":"2.0","id":1,"method":"resources/subscribe","params":{"uri":"rw://project/model"}}"#.into());
        st.from_client(r#"{"jsonrpc":"2.0","id":2,"method":"resources/subscribe","params":{"uri":"rw://jobs/j1"}}"#.into());
        let notes: Vec<Value> = st.resync_notes("owner").iter().map(|l| v(l)).collect();
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[0]["method"], "notifications/resources/updated");
        assert_eq!(notes[0]["params"]["uri"], "rw://jobs/j1");
        assert_eq!(notes[1]["params"]["uri"], "rw://project/model");
        assert_eq!(notes[2]["method"], UPSTREAM_CHANGED);
        assert_eq!(notes[2]["params"]["role"], "owner");
    }

    #[test]
    fn a_pending_initialize_is_replayed_with_its_own_id() {
        let mut st = State::default();
        st.from_client(r#"{"jsonrpc":"2.0","id":7,"method":"initialize","params":{"clientInfo":{"name":"c","version":"0"}}}"#.into());
        assert!(st.fail_inflight().is_empty());
        let replay = st.replay();
        assert_eq!(replay.len(), 1);
        assert_eq!(v(&replay[0])["id"], 7);
    }

    /// An owner's answers: `initialize` naming its version, and a
    /// `tools/list` whose `export_file` knows `known`.
    fn owner_lists(st: &mut State, list_id: &Value, known: &[&str]) -> Sends {
        let props: serde_json::Map<String, Value> = known
            .iter()
            .map(|k| ((*k).to_string(), json!({})))
            .collect();
        st.from_upstream(
            json!({"jsonrpc": "2.0", "id": list_id, "result": {"tools": [
                {"name": "export_file", "inputSchema": {"type": "object", "properties": props}},
            ]}})
            .to_string(),
        )
    }

    fn hello(st: &mut State) {
        up(st.from_client(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"clientInfo":{"name":"c","version":"0"}}}"#.into()));
        back(st.from_upstream(
            r#"{"jsonrpc":"2.0","id":0,"result":{"serverInfo":{"name":"rocketwright","version":"0.9.0"}}}"#.into(),
        ));
        up(st.from_client(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.into()));
    }

    const DRY: &str = r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"export_file","arguments":{"format":"stl","path":"fins.stl","components":["fins"],"dry_run":true},"_meta":{"lecturn/context":{"threadId":"t"}}}}"#;

    /// An owner from an older build is never sent a call with a
    /// field it would ignore (a dry run would write); the relay answers it
    /// with the CLI's own refusal.
    #[test]
    fn an_owner_that_does_not_know_a_field_is_never_sent_the_call() {
        let mut st = State::default();
        hello(&mut st);
        let first = st.from_client(DRY.into());
        assert!(first.client.is_empty());
        assert_eq!(first.up.len(), 1, "only the relay's own tools/list");
        let ask = v(&first.up[0]);
        assert_eq!(ask["method"], "tools/list");
        // A second call waits behind the first, in order.
        let glb = r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"export_file","arguments":{"format":"glb","path":"r.glb"}}}"#;
        assert_eq!(st.from_client(glb.into()), Sends::default());
        let sends = owner_lists(
            &mut st,
            &ask["id"],
            &["format", "path", "config", "run", "allow_outside"],
        );
        assert_eq!(sends.up, [glb.to_string()], "the call the owner knows goes");
        assert_eq!(sends.client.len(), 1);
        let e = v(&sends.client[0]);
        assert_eq!(e["id"], 5);
        assert_eq!(e["result"]["isError"], true);
        let err = &e["result"]["_meta"]["rw/error"];
        assert_eq!(err["code"], "conflict");
        let msg = err["message"].as_str().unwrap();
        assert!(
            msg.contains("`dry_run`") && msg.contains("`components`"),
            "{msg}"
        );
        assert!(msg.contains("0.9.0"), "{msg}");
        assert!(msg.contains("nothing was sent"), "{msg}");
        assert_eq!(e["result"]["_meta"]["lecturn/context"]["threadId"], "t");
        assert!(!st.inflight.contains_key("5"), "never in flight");
        assert!(st.inflight.contains_key("6"));
        // The list is asked once: the next call is checked at once.
        let again = st.from_client(DRY.replace("\"id\":5", "\"id\":7"));
        assert!(again.up.is_empty());
        assert_eq!(v(&again.client[0])["id"], 7);
        // A call with no arguments needs no check.
        let get = r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"model_get","arguments":{}}}"#;
        assert_eq!(up(st.from_client(get.into())), get);
    }

    #[test]
    fn an_owner_that_knows_every_field_gets_the_call_unchanged() {
        let mut st = State::default();
        hello(&mut st);
        let first = st.from_client(DRY.into());
        let ask = v(&first.up[0]);
        let all = [
            "format",
            "path",
            "config",
            "run",
            "allow_outside",
            "components",
            "dry_run",
        ];
        let sends = owner_lists(&mut st, &ask["id"], &all);
        assert_eq!(sends.up, [DRY.to_string()], "byte for byte");
        assert!(sends.client.is_empty());
        // A tool neither this build nor the owner lists is the owner's to
        // answer.
        let other = r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"future_tool","arguments":{"id":"fins"}}}"#;
        assert_eq!(up(st.from_client(other.into())), other);
        // A misspelled field is the caller's mistake, refused as this
        // build's schema refuses it (as the CLI does before it forwards).
        let typo = r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"export_file","arguments":{"format":"stl","components":["fins"],"path":"fins.stl","dryRun":true}}}"#;
        let sends = st.from_client(typo.into());
        assert!(sends.up.is_empty());
        let e = &v(&sends.client[0])["result"]["_meta"]["rw/error"];
        assert_eq!(e["code"], "invalid_input");
        assert!(e["message"].as_str().unwrap().contains("dryRun"), "{e}");
    }

    /// A new upstream may be another build: its tools are asked for again,
    /// and a held or resent call is checked against them.
    #[test]
    fn a_new_upstream_is_checked_again() {
        let mut st = State::default();
        hello(&mut st);
        let first = st.from_client(DRY.into());
        let ask = v(&first.up[0]);
        let all = [
            "format",
            "path",
            "config",
            "run",
            "allow_outside",
            "components",
            "dry_run",
        ];
        owner_lists(&mut st, &ask["id"], &all);
        // The export in flight is lost with the owner (outcome unknown); a
        // call still held, waiting for a tool list, is held again for the
        // new owner and never resent unchecked.
        let held = DRY.replace("\"id\":5", "\"id\":11");
        st.tools = None;
        st.from_client(held.clone());
        assert_eq!(st.fail_inflight().len(), 1, "the export in flight is lost");
        let replay = st.replay();
        let last = v(replay.last().unwrap());
        assert_eq!(last["method"], "tools/list", "{replay:?}");
        assert!(!replay.contains(&held), "held, not resent");
        let sends = owner_lists(&mut st, &last["id"], &["format", "path"]);
        assert!(sends.up.is_empty());
        assert_eq!(v(&sends.client[0])["id"], 11);
    }

    /// A client request may not take an id the relay's own requests use:
    /// its answer would be taken for the relay's (a ping's empty result
    /// for the owner's tool list), or swallowed.
    #[test]
    fn a_client_id_never_equals_the_relays_own() {
        let mut st = State::default();
        hello(&mut st);
        let ping = r#"{"jsonrpc":"2.0","id":"rw-relay:1","method":"ping"}"#;
        let sends = st.from_client(ping.into());
        assert!(sends.up.is_empty(), "never sent up");
        let e = v(&sends.client[0]);
        assert_eq!(e["id"], "rw-relay:1");
        assert_eq!(e["error"]["code"], -32600);
        // The export that follows is checked against the real list.
        let first = st.from_client(DRY.into());
        let ask = v(&first.up[0]);
        assert_eq!(ask["method"], "tools/list");
        let sends = owner_lists(&mut st, &ask["id"], &["format", "path"]);
        assert!(sends.up.is_empty());
        assert_eq!(v(&sends.client[0])["result"]["isError"], true);
        // A numeric id that reads the same is the client's own.
        let num = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert_eq!(up(st.from_client(num.into())), num);
    }

    /// An owner that answers its tool list with an error, or lists nothing,
    /// vouches for no field: a call with arguments is refused, one without
    /// passes.
    #[test]
    fn an_owner_with_no_tool_list_is_sent_no_call_with_arguments() {
        for answer in [
            json!({"error": {"code": -32601, "message": "no such method"}}),
            json!({"result": {"tools": []}}),
            json!({"result": {}}),
        ] {
            let mut st = State::default();
            hello(&mut st);
            let first = st.from_client(DRY.into());
            let ask = v(&first.up[0]);
            let mut reply = answer.clone();
            reply["jsonrpc"] = json!("2.0");
            reply["id"] = ask["id"].clone();
            let sends = st.from_upstream(reply.to_string());
            assert!(sends.up.is_empty(), "{answer}");
            let e = &v(&sends.client[0])["result"]["_meta"]["rw/error"];
            assert_eq!(e["code"], "conflict", "{answer}");
            assert!(
                e["message"]
                    .as_str()
                    .unwrap()
                    .contains("did not list its tools"),
                "{e}"
            );
            let get = r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"model_get","arguments":{}}}"#;
            assert_eq!(up(st.from_client(get.into())), get, "{answer}");
        }
    }

    /// A field a newer owner lists, and this build does not know, is the
    /// owner's to read: the call passes unchanged.
    #[test]
    fn a_field_a_newer_owner_lists_passes() {
        let mut st = State::default();
        hello(&mut st);
        let newer = r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"export_file","arguments":{"format":"stl","components":["nose"],"dry_run":true,"new_opt":true}}}"#;
        let first = st.from_client(newer.into());
        let ask = v(&first.up[0]);
        let sends = owner_lists(
            &mut st,
            &ask["id"],
            &["format", "path", "components", "dry_run", "new_opt"],
        );
        assert_eq!(sends.up, [newer.to_string()]);
        assert!(sends.client.is_empty());
        // A field neither lists is still the caller's mistake.
        let typo = newer
            .replace("\"id\":5", "\"id\":6")
            .replace("new_opt", "newOpt");
        let sends = st.from_client(typo);
        let e = &v(&sends.client[0])["result"]["_meta"]["rw/error"];
        assert_eq!(e["code"], "invalid_input", "{e}");
    }
}
