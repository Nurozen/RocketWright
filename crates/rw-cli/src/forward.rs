//! CLI routing and the single-writer rule (M1.26c, D4).
//!
//! - `.rw/lock` held by a live owner → the CLI forwards its `Command` over
//!   `.rw/sidecar.sock` (MCP JSON-RPC, `_meta["rw/origin"] = "cli"`), so the
//!   owner's session writes and records the step.
//! - No live owner → an in-process `Session` (writer for mutating commands,
//!   which takes the lock for the call; read-only otherwise).
//! - Lock held but the socket unreachable → `RW-E007`, exit 2, nothing
//!   written. There is no lock fallback: the CLI never writes past an owner.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rw_api::{ApiError, ApiErrorCode, CallCtx, Origin, command_def};
use rw_project::lock::{self, LockState};
use rw_project::{Session, SessionOptions};
use serde_json::{Map, Value, json};

use crate::mcp::{PROTOCOL_VERSION, dispatch, meta, socket};

/// How long a forwarded call may take. A part export with a merged fin can
/// or many children runs under the owner's session for minutes on a slow
/// machine (R3.5, deviation 15), so the wait is five minutes.
pub const FORWARD_TIMEOUT: Duration = Duration::from_secs(300);

/// Where a CLI command runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// The live owner's socket.
    Forward(PathBuf),
    /// In-process; `writer` takes the lock for the call.
    InProcess { writer: bool },
}

fn err(code: ApiErrorCode, message: impl Into<String>, hint: Option<&str>) -> ApiError {
    ApiError {
        outcome: None,
        code,
        message: message.into(),
        hint: hint.map(String::from),
        diagnostics: Vec::new(),
    }
}

/// True when a command may write project files or history.
pub fn writes(name: &str) -> bool {
    command_def(name).is_some_and(|d| !d.hints.read_only)
}

/// The command whose write hint picks the session mode for a call:
/// `history_compare` with `visual` writes its render to `renders/`, as
/// `render` does; `export_file` with `dry_run` writes nothing, so it runs as
/// a read does and an in-process call takes no lock and records no snapshot
/// step.
pub fn mode_name<'a>(name: &'a str, args: &Value) -> &'a str {
    let flag = |key: &str| args.get(key).and_then(Value::as_bool) == Some(true);
    if name == "history_compare" && flag("visual") {
        "render"
    } else if name == "export_file" && flag("dry_run") {
        "model_get"
    } else {
        name
    }
}

/// Decides where `name` runs for `project`.
pub fn route(project: &Path, name: &str) -> Result<Route, ApiError> {
    let state =
        lock::probe(project).map_err(|e| err(ApiErrorCode::Io, format!(".rw/lock: {e}"), None))?;
    match state {
        LockState::Free { .. } => Ok(Route::InProcess {
            writer: writes(name),
        }),
        LockState::Held(info) => {
            let sock = info
                .socket
                .clone()
                .unwrap_or_else(|| socket::socket_path(project));
            if UnixStream::connect(&sock).is_ok() {
                return Ok(Route::Forward(sock));
            }
            let mut e = err(
                ApiErrorCode::Locked,
                format!(
                    "locked-by {}: the project's owner is running but {} is unreachable; nothing was written",
                    info.pid,
                    sock.display()
                ),
                Some(
                    "the RocketWright app (or `rocketwright mcp`) owns this project; retry once it is ready, or close it to edit from the CLI",
                ),
            );
            let mut d = rw_model::Diagnostic::new(
                rw_model::diag::E_LOCKED,
                None,
                format!("locked-by {}", info.pid),
            );
            d.file = Some(lock::LOCK_REL.into());
            e.diagnostics.push(d);
            Err(e)
        }
    }
}

/// A minimal line-delimited JSON-RPC MCP client over the sidecar socket.
pub struct Client {
    w: UnixStream,
    r: BufReader<UnixStream>,
    next: u64,
    /// The owner's name and version from its `initialize` answer.
    owner: String,
    /// The owner's `tools/list`, fetched once on the first call
    /// ([`Client::check_owner_knows`]).
    tools: Option<Vec<Value>>,
}

impl Client {
    fn connect(sock: &Path) -> Result<Client, ApiError> {
        let s = UnixStream::connect(sock)
            .map_err(|e| err(ApiErrorCode::Io, format!("{}: {e}", sock.display()), None))?;
        s.set_read_timeout(Some(FORWARD_TIMEOUT)).ok();
        let r = BufReader::new(
            s.try_clone()
                .map_err(|e| err(ApiErrorCode::Io, e.to_string(), None))?,
        );
        Ok(Client {
            w: s,
            r,
            next: 1,
            owner: "the project's owner".into(),
            tools: None,
        })
    }

    fn send(&mut self, v: &Value) -> Result<(), ApiError> {
        let mut line = serde_json::to_string(v).unwrap_or_default();
        line.push('\n');
        self.w
            .write_all(line.as_bytes())
            .map_err(|e| err(ApiErrorCode::Io, format!("sidecar socket: {e}"), None))
    }

    /// Sends a request and waits for its response (notifications skipped).
    fn request(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        let id = self.next;
        self.next += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let mut line = String::new();
        loop {
            line.clear();
            let n = self
                .r
                .read_line(&mut line)
                .map_err(|e| err(ApiErrorCode::Io, format!("sidecar socket: {e}"), None))?;
            if n == 0 {
                return Err(err(ApiErrorCode::Io, "the sidecar closed the socket", None));
            }
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if v.get("id") != Some(&json!(id)) {
                continue;
            }
            if let Some(e) = v.get("error") {
                let data = e.get("data").cloned().unwrap_or(Value::Null);
                if let Ok(api) = serde_json::from_value::<ApiError>(data) {
                    return Err(api);
                }
                let msg = e.get("message").and_then(Value::as_str).unwrap_or("error");
                return Err(err(
                    ApiErrorCode::Internal,
                    format!("{method}: {msg}"),
                    None,
                ));
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

fn cli_meta(ctx: &CallCtx) -> Value {
    let mut m = Map::new();
    m.insert(meta::ORIGIN.into(), json!("cli"));
    if let Some(t) = &ctx.thread {
        m.insert(meta::THREAD.into(), json!(t));
    }
    if let Some(t) = &ctx.tool_call {
        m.insert(meta::TOOL_CALL.into(), json!(t));
    }
    if let Some(l) = &ctx.label {
        m.insert(meta::LABEL.into(), json!(l));
    }
    Value::Object(m)
}

impl Client {
    /// Connects and completes the MCP handshake.
    fn open(sock: &Path) -> Result<Client, ApiError> {
        let mut c = Client::connect(sock)?;
        let init = c.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION.to_string(),
                "capabilities": {},
                "clientInfo": {"name": "rocketwright-cli", "version": env!("CARGO_PKG_VERSION")},
            }),
        )?;
        c.owner = owner_name(&init);
        c.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(c)
    }

    /// Refuses a call the owner would misread ([`owner_knows`]); the owner's
    /// `tools/list` is fetched once, on the first call.
    fn check_owner_knows(&mut self, name: &str, args: &Value) -> Result<(), ApiError> {
        if args.as_object().is_none_or(Map::is_empty) {
            return Ok(());
        }
        if self.tools.is_none() {
            let list = self.request("tools/list", json!({}))?;
            self.tools = Some(listed_tools(&list));
        }
        match self.tools.as_deref() {
            Some(tools) if !tools.is_empty() => owner_knows(&self.owner, tools, name, args),
            _ => Err(no_tool_list(&self.owner, name)),
        }
    }

    /// Calls a tool; returns its structured content or its `ApiError`.
    fn call_tool(&mut self, name: &str, args: Value, ctx: &CallCtx) -> Result<Value, ApiError> {
        self.check_owner_knows(name, &args)?;
        let r = self.request(
            "tools/call",
            json!({"name": name, "arguments": args, "_meta": cli_meta(ctx)}),
        )?;
        if r.get("isError").and_then(Value::as_bool) == Some(true) {
            let e = r
                .pointer(&format!("/_meta/{}", meta::ERROR.replace('/', "~1")))
                .cloned()
                .and_then(|v| serde_json::from_value::<ApiError>(v).ok())
                .unwrap_or_else(|| err(ApiErrorCode::Internal, r.to_string(), None));
            return Err(e);
        }
        Ok(r.get("structuredContent").cloned().unwrap_or(Value::Null))
    }
}

/// The tools a `tools/list` result lists.
pub(crate) fn listed_tools(result: &Value) -> Vec<Value> {
    result
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// The owner's name for an error, from its `initialize` result:
/// `the project's owner (RocketWright 0.9.0)`.
pub(crate) fn owner_name(initialize: &Value) -> String {
    match initialize
        .pointer("/serverInfo/version")
        .and_then(Value::as_str)
    {
        Some(v) => format!("the project's owner (RocketWright {v})"),
        None => "the project's owner".into(),
    }
}

/// Refuses a call whose arguments name a field the owner's own schema for
/// the tool does not have. An owner from an older build ignores a
/// field it does not know, so a newer front's `dry_run` or part options
/// would be dropped and the call would do something else (a dry run would
/// write). `tools` is the owner's `tools/list`; a tool it does not list (a
/// CLI-only command) is left to the owner to answer. The one check for
/// every front that passes calls to an owner: the CLI's forwarding and the
/// MCP relay.
pub(crate) fn owner_knows(
    owner: &str,
    tools: &[Value],
    name: &str,
    args: &Value,
) -> Result<(), ApiError> {
    let Some(given) = args.as_object().filter(|a| !a.is_empty()) else {
        return Ok(());
    };
    let Some(tool) = tools
        .iter()
        .find(|t| t.get("name").and_then(Value::as_str) == Some(name))
    else {
        return Ok(());
    };
    let known = tool
        .pointer("/inputSchema/properties")
        .and_then(Value::as_object);
    let unknown: Vec<&str> = given
        .keys()
        .filter(|k| !known.is_some_and(|p| p.contains_key(k.as_str())))
        .map(String::as_str)
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let list: Vec<String> = unknown.iter().map(|k| format!("`{k}`")).collect();
    Err(err(
        ApiErrorCode::Conflict,
        format!(
            "{owner} does not know {} of `{name}`, so it would ignore {}; nothing was sent",
            list.join(", "),
            if unknown.len() == 1 { "it" } else { "them" }
        ),
        Some(
            "restart the RocketWright app (or `rocketwright mcp`) that owns this project so it runs this version, or close it to run this from the CLI",
        ),
    ))
}

/// The refusal of a call with arguments when the owner listed no tools,
/// or could not list them: it vouches for no field, so a field it would
/// ignore cannot be ruled out ([`owner_knows`]).
pub(crate) fn no_tool_list(owner: &str, name: &str) -> ApiError {
    err(
        ApiErrorCode::Conflict,
        format!(
            "{owner} did not list its tools, so the fields of `{name}` cannot be checked against it; nothing was sent"
        ),
        Some(
            "restart the RocketWright app (or `rocketwright mcp`) that owns this project, or close it to run this from the CLI",
        ),
    )
}

/// Runs a tool on the live owner over its socket, as `origin = cli`.
pub fn forward(sock: &Path, name: &str, args: Value, ctx: &CallCtx) -> Result<Value, ApiError> {
    Client::open(sock)?.call_tool(name, args, ctx)
}

/// A CLI connection to a project for one or more calls: the live owner's
/// socket, or an in-process session (D4). Multi-call commands (`rw sim`
/// waiting on its job) keep one connection so the job stays reachable.
pub enum Conn {
    Forward(Box<Client>),
    InProcess(Box<Session>),
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Conn::Forward(_) => f.write_str("Conn::Forward"),
            Conn::InProcess(_) => f.write_str("Conn::InProcess"),
        }
    }
}

impl Conn {
    /// Opens a connection fit for running `name` (a writer when it writes).
    pub fn open(project: &Path, name: &str) -> Result<Conn, ApiError> {
        Conn::open_with(project, name, None)
    }

    /// [`Conn::open`]; `snapshot` titles the snapshot step an in-process
    /// writer records on open (ignored when forwarding: the owner already
    /// recorded it).
    pub fn open_with(project: &Path, name: &str, snapshot: Option<&str>) -> Result<Conn, ApiError> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            match route(project, name)? {
                Route::Forward(sock) => return Ok(Conn::Forward(Box::new(Client::open(&sock)?))),
                Route::InProcess { writer } => {
                    let opts = if writer {
                        SessionOptions::writer().with_snapshot_title(snapshot.map(String::from))
                    } else {
                        SessionOptions::read_only()
                    }
                    .with_copies(crate::userdata::copies());
                    match Session::open(project, opts) {
                        Ok(s) => return Ok(Conn::InProcess(Box::new(s))),
                        // An owner started between the probe and the open: route again.
                        Err(e) if e.code == ApiErrorCode::Locked && attempt < 3 => {
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        Err(e) => return Err(e),
                    }
                }
            }
        }
    }

    /// Validates and runs one command.
    pub fn call(&mut self, name: &str, args: Value, ctx: &CallCtx) -> Result<Value, ApiError> {
        let cmd = dispatch::command(name, args.clone())?;
        match self {
            Conn::Forward(c) => c.call_tool(name, args, ctx),
            Conn::InProcess(s) => {
                let out = dispatch::execute_session(s, &cmd, ctx)?;
                if !rw_project::session::builds_parts(&cmd)
                    || dispatch::is_dry_run(&args)
                    || !s.has_unfiled_builds()
                {
                    return Ok(out);
                }
                // A read had a part built. No filler runs in this process, so
                // the row would be lost to the project: the same read by a
                // writer keeps it, and gives the revision the part then has.
                let opts = SessionOptions::writer().with_copies(crate::userdata::copies());
                match Session::open(s.root(), opts) {
                    Ok(w) => **s = w,
                    // An owner that started meanwhile fills it by itself.
                    Err(e) if e.code == ApiErrorCode::Locked => return Ok(out),
                    Err(e) => {
                        eprintln!("rocketwright: a built part is not kept: {}", e.message);
                        return Ok(out);
                    }
                }
                Ok(dispatch::execute_session(s, &cmd, ctx).unwrap_or(out))
            }
        }
    }

    /// Waits for a job to reach a terminal state (or `timeout`); returns
    /// its last `job_status`.
    pub fn wait_job(
        &mut self,
        job_id: &str,
        timeout: Duration,
        ctx: &CallCtx,
    ) -> Result<rw_api::JobInfo, ApiError> {
        let parse = |v: Value| {
            serde_json::from_value::<rw_api::JobInfo>(v)
                .map_err(|e| err(ApiErrorCode::Internal, e.to_string(), None))
        };
        match self {
            Conn::InProcess(s) => s
                .jobs()
                .wait(job_id, timeout)
                .ok_or_else(|| err(ApiErrorCode::NotFound, format!("no job `{job_id}`"), None)),
            Conn::Forward(_) => {
                let end = std::time::Instant::now() + timeout;
                loop {
                    let info = parse(self.call("job_status", json!({"job_id": job_id}), ctx)?)?;
                    let done = matches!(
                        info.state,
                        rw_api::JobState::Complete
                            | rw_api::JobState::Failed
                            | rw_api::JobState::Cancelled
                    );
                    if done || std::time::Instant::now() >= end {
                        return Ok(info);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
}

/// The CLI call context (`origin = cli`).
pub fn cli_ctx(label: Option<String>) -> CallCtx {
    CallCtx {
        origin: Origin::Cli,
        thread: None,
        turn: None,
        tool_call: None,
        label,
    }
}

/// Runs one CLI command on `project`: forwarded, or in-process (D4).
pub fn run(
    project: &Path,
    name: &str,
    args: Value,
    label: Option<String>,
) -> Result<Value, ApiError> {
    run_with(project, name, args, label, None)
}

/// [`run`] with the snapshot title of [`Conn::open_with`].
pub fn run_with(
    project: &Path,
    name: &str,
    args: Value,
    label: Option<String>,
    snapshot: Option<&str>,
) -> Result<Value, ApiError> {
    // Validate before routing: a bad call never reaches the owner.
    dispatch::command(name, args.clone())?;
    let ctx = cli_ctx(label);
    Conn::open_with(project, mode_name(name, &args), snapshot)?.call(name, args, &ctx)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// An owner from an older build: it lists `export_file` with the fields
    /// it knows, records every `tools/call` it gets, and answers each with
    /// an empty success.
    fn old_owner(
        known: &[&str],
    ) -> (
        PathBuf,
        Arc<Mutex<Vec<Value>>>,
        rw_project::testutil::TempDir,
    ) {
        let properties: Map<String, Value> = known
            .iter()
            .map(|k| ((*k).to_string(), json!({})))
            .collect();
        owner_listing(json!({"tools": [
            {"name": "export_file", "inputSchema": {"type": "object", "properties": properties}},
        ]}))
    }

    /// An owner whose `tools/list` answers `listing`.
    fn owner_listing(
        listing: Value,
    ) -> (
        PathBuf,
        Arc<Mutex<Vec<Value>>>,
        rw_project::testutil::TempDir,
    ) {
        let dir = rw_project::testutil::TempDir::new("fwd-old-owner");
        let sock = dir.path().join("s.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&calls);
        std::thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let mut w = stream.try_clone().unwrap();
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { return };
                let v: Value = serde_json::from_str(&line).unwrap();
                let result = match v["method"].as_str() {
                    Some("initialize") => {
                        json!({"protocolVersion": "2025-11-25", "capabilities": {},
                               "serverInfo": {"name": "rocketwright", "version": "0.9.0"}})
                    }
                    Some("tools/list") => listing.clone(),
                    Some("tools/call") => {
                        seen.lock().unwrap().push(v["params"].clone());
                        json!({"content": [], "structuredContent": {}, "isError": false})
                    }
                    _ => continue,
                };
                let out = json!({"jsonrpc": "2.0", "id": v["id"], "result": result});
                writeln!(w, "{out}").unwrap();
            }
        });
        (sock, calls, dir)
    }

    /// A1: a newer CLI never sends an older owner a field it would ignore.
    /// The old `export_file` had no `dry_run` and no part options: it would
    /// write the whole rocket over the file the dry run only named.
    #[test]
    fn an_owner_that_does_not_know_a_field_is_never_sent_the_call() {
        let (sock, calls, _dir) = old_owner(&["format", "path", "config", "run", "allow_outside"]);
        let ctx = cli_ctx(None);
        let dry =
            json!({"format": "stl", "path": "fins.stl", "components": ["fins"], "dry_run": true});
        let e = forward(&sock, "export_file", dry, &ctx).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
        assert!(
            e.message.contains("`dry_run`") && e.message.contains("`components`"),
            "{e:?}"
        );
        assert!(e.message.contains("0.9.0"), "{e:?}");
        assert!(
            calls.lock().unwrap().is_empty(),
            "nothing reached the owner"
        );
    }

    #[test]
    fn an_owner_that_knows_every_field_gets_the_call() {
        let (sock, calls, _dir) = old_owner(&["format", "path", "config", "run", "allow_outside"]);
        let ctx = cli_ctx(None);
        let mut c = Client::open(&sock).unwrap();
        c.call_tool(
            "export_file",
            json!({"format": "glb", "path": "out/r.glb"}),
            &ctx,
        )
        .unwrap();
        // A tool the owner does not list is the owner's to answer.
        c.call_tool("component_move", json!({"id": "fins"}), &ctx)
            .unwrap();
        assert_eq!(calls.lock().unwrap().len(), 2);
    }

    /// An owner that lists no tools vouches for no field: a call with
    /// arguments is never sent; one without is.
    #[test]
    fn an_owner_that_lists_no_tools_is_sent_no_call_with_arguments() {
        for listing in [json!({"tools": []}), json!({})] {
            let (sock, calls, _dir) = owner_listing(listing.clone());
            let ctx = cli_ctx(None);
            let mut c = Client::open(&sock).unwrap();
            let dry = json!({"format": "stl", "components": ["fins"], "dry_run": true});
            let e = c.call_tool("export_file", dry, &ctx).unwrap_err();
            assert_eq!(e.code, ApiErrorCode::Conflict, "{listing}: {e:?}");
            assert!(e.message.contains("did not list its tools"), "{e:?}");
            c.call_tool("model_get", json!({}), &ctx).unwrap();
            assert_eq!(calls.lock().unwrap().len(), 1, "{listing}");
        }
    }

    #[test]
    fn a_dry_run_export_runs_as_a_read() {
        // A real export may write a file, so it takes the writer's lock.
        let real = json!({"format": "stl", "path": "out/fins.stl", "components": ["fins"]});
        assert_eq!(mode_name("export_file", &real), "export_file");
        assert!(writes(mode_name("export_file", &real)));
        let off = json!({"format": "stl", "path": "out/fins.stl", "dry_run": false});
        assert!(writes(mode_name("export_file", &off)));
        // A dry run writes nothing: no lock, no snapshot step.
        let dry = json!({"format": "stl", "components": ["fins"], "dry_run": true});
        assert!(!writes(mode_name("export_file", &dry)));
        // The flag means this only on `export_file`.
        let patch = json!({"ops": [], "dry_run": true});
        assert_eq!(mode_name("model_patch", &patch), "model_patch");
        assert_eq!(
            mode_name("history_compare", &json!({"visual": true})),
            "render"
        );
    }
}
