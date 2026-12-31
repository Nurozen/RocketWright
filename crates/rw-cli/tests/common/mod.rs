//! Shared helpers for the rw-cli integration tests: a raw newline-delimited
//! JSON-RPC peer, the `rocketwright mcp` sidecar process, temp projects.
#![allow(dead_code, clippy::disallowed_methods, clippy::disallowed_types)]

use std::collections::{BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use rw_api::{COMMANDS, schema_entry};
use serde_json::{Value, json};

pub const TIMEOUT: Duration = Duration::from_secs(20);
static SEQ: AtomicU32 = AtomicU32::new(0);

/// Runs `spawn` again while the kernel refuses the exec with ETXTBSY, for a
/// binary this process has just written. Any process a sibling test forks
/// while the write is open holds the write descriptor until its own exec, so
/// the file can read as busy briefly after the write has closed. Every other
/// outcome is returned as it is.
pub fn retry_text_busy<T>(mut spawn: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..30 {
        match spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(100));
            }
            other => return other,
        }
    }
    spawn()
}

/// Copies a directory tree.
pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let d = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &d);
        } else {
            std::fs::copy(e.path(), &d).unwrap();
        }
    }
}

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The project most part-export tests run on.
pub const KIT: &str = "fixtures/printable-kit";

/// Runs the binary in `project` on `args`, with a fixed clock and no test
/// hooks or motor cache.
pub fn rw(project: &Path, args: &[&str]) -> Output {
    assert_cmd::Command::cargo_bin("rocketwright")
        .unwrap()
        .env("RW_CLOCK", "2026-10-16T12:00:00Z")
        .env_remove("RW_TEST_HOOKS")
        .env("RW_MOTOR_CACHE", "")
        .arg("--project")
        .arg(project)
        .current_dir(project)
        .args(args)
        .output()
        .unwrap()
}

pub fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// The `--json` output of a call that must succeed.
pub fn stdout_json(o: &Output) -> Value {
    assert!(o.status.success(), "{}", stderr(o));
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {:?}", o.stdout))
}

/// The `error` object of a failed `--json` call.
pub fn json_error(o: &Output) -> Value {
    let v: Value = serde_json::from_slice(&o.stderr)
        .unwrap_or_else(|e| panic!("stderr is not JSON ({e}): {}", stderr(o)));
    v["error"].clone()
}

/// `rw export <args> --json` in `root`, which must succeed; its output.
pub fn export_json(root: &Path, args: &[&str]) -> Value {
    let mut all = vec!["export"];
    all.extend_from_slice(args);
    all.push("--json");
    let o = rw(root, &all);
    assert!(o.status.success(), "rw {}: {}", all.join(" "), stderr(&o));
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {:?}", o.stdout))
}

/// Every file under `dir` outside `.rw/`, relative, sorted.
pub fn files(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.file_name().is_some_and(|n| n == ".rw") {
                continue;
            }
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// sha256 as lower-case hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// True when `RW_BLESS=1`: goldens are rewritten instead of compared.
pub fn blessing() -> bool {
    std::env::var("RW_BLESS").ok().as_deref() == Some("1")
}

/// Compares `actual` with the text golden `dir/name`, or writes it with
/// `RW_BLESS=1`.
pub fn golden(dir: &Path, name: &str, actual: &str) {
    let p = dir.join(name);
    if blessing() {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(&p, actual).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&p)
        .unwrap_or_else(|_| panic!("missing golden {name}; run with RW_BLESS=1"));
    assert_eq!(actual, want, "golden {name} differs (RW_BLESS=1 to update)");
}

/// The committed list of part-export sha256 goldens, shared by the test
/// binaries that export parts: one line `<sha256>  <owner>:<key>` per file,
/// sorted. Each test owns the lines of its `owner` and compares only those;
/// `RW_BLESS=1` rewrites only those and keeps every other owner's lines.
pub fn export_goldens_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/export/sha256.txt")
}

/// Holds `actual` (key to sha256) against `owner`'s lines of
/// [`export_goldens_path`]. On a mismatch the message lists every line
/// that differs, is missing or is extra.
pub fn export_goldens(owner: &str, actual: &std::collections::BTreeMap<String, String>) {
    let path = export_goldens_path();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let prefix = format!("{owner}:");
    let mut kept: Vec<String> = Vec::new();
    let mut want = std::collections::BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (sha, key) = line
            .split_once("  ")
            .unwrap_or_else(|| panic!("bad golden line `{line}` in {}", path.display()));
        match key.strip_prefix(&prefix) {
            Some(k) => {
                want.insert(k.to_string(), sha.to_string());
            }
            None => kept.push(line.to_string()),
        }
    }
    if blessing() {
        kept.extend(actual.iter().map(|(k, sha)| format!("{sha}  {prefix}{k}")));
        kept.sort_by(|a, b| a[66..].cmp(&b[66..]));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, kept.join("\n") + "\n").unwrap();
        return;
    }
    let mut wrong = Vec::new();
    for (k, sha) in actual {
        match want.get(k) {
            Some(w) if w == sha => {}
            Some(w) => wrong.push(format!("changed {owner}:{k}: committed {w}, got {sha}")),
            None => wrong.push(format!("new {owner}:{k}: {sha}")),
        }
    }
    for k in want.keys().filter(|k| !actual.contains_key(*k)) {
        wrong.push(format!("gone {owner}:{k}"));
    }
    assert!(
        wrong.is_empty(),
        "part-export bytes differ from {} (RW_BLESS=1 rewrites this owner's lines after a reviewed change):\n{}",
        path.display(),
        wrong.join("\n")
    );
}

/// A short temp project dir (Unix socket paths are limited to ~104 bytes).
/// `RW_USER_DATA_DIR` of a test's processes: never the developer's own, and
/// gone with the project.
pub fn user_data(project: &Path) -> PathBuf {
    project.join(".rw/user-data")
}

pub struct TempProject(pub PathBuf);
impl TempProject {
    pub fn new() -> Self {
        let p = PathBuf::from(format!(
            "/tmp/rwmcp-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    /// A temp copy of a repo fixture project (`fixtures/case1`).
    pub fn fixture(rel: &str) -> Self {
        let t = Self::new();
        copy_dir(&repo_root().join(rel), &t.0);
        t
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn socket(&self) -> PathBuf {
        self.0.join(".rw/sidecar.sock")
    }
}
impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A JSON-RPC peer over any line transport.
pub struct Rpc {
    pub tx: Box<dyn Write + Send>,
    rx: Receiver<Value>,
    pub pending: VecDeque<Value>,
    next_id: u64,
}

impl Rpc {
    pub fn new(tx: Box<dyn Write + Send>, read: Box<dyn std::io::Read + Send>) -> Self {
        let (stx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(read).lines() {
                let Ok(line) = line else { break };
                if line.trim().is_empty() {
                    continue;
                }
                let v: Value = serde_json::from_str(&line)
                    .unwrap_or_else(|e| panic!("non-JSON line from sidecar: {line}: {e}"));
                if stx.send(v).is_err() {
                    break;
                }
            }
        });
        Self {
            tx,
            rx,
            pending: VecDeque::new(),
            next_id: 1,
        }
    }

    pub fn send(&mut self, v: &Value) {
        let mut s = serde_json::to_string(v).unwrap();
        s.push('\n');
        self.tx.write_all(s.as_bytes()).unwrap();
        self.tx.flush().unwrap();
    }

    pub fn notify(&mut self, method: &str) {
        self.send(&json!({"jsonrpc": "2.0", "method": method}));
    }

    pub fn recv(&mut self, deadline: Instant) -> Option<Value> {
        let left = deadline.saturating_duration_since(Instant::now());
        match self.rx.recv_timeout(left) {
            Ok(v) => Some(v),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    /// Sends a request; returns the whole response (`result` or `error`).
    pub fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let v = self
                .recv(deadline)
                .unwrap_or_else(|| panic!("no response to {method}"));
            if v.get("id") == Some(&json!(id)) && v.get("method").is_none() {
                return v;
            }
            self.pending.push_back(v);
        }
    }

    /// Calls a tool; returns the whole `tools/call` result.
    pub fn tool(&mut self, name: &str, args: Value) -> Value {
        self.result("tools/call", json!({"name": name, "arguments": args}))
    }

    /// Calls a tool that must succeed; returns its structured content.
    pub fn ok(&mut self, name: &str, args: Value) -> Value {
        let r = self.tool(name, args);
        assert!(
            r.get("isError").is_none_or(|v| v == false),
            "{name} failed: {r}"
        );
        r["structuredContent"].clone()
    }

    pub fn result(&mut self, method: &str, params: Value) -> Value {
        let v = self.call(method, params);
        assert!(v.get("error").is_none(), "{method} failed: {v}");
        v["result"].clone()
    }

    pub fn initialize(&mut self, version: &str) -> Value {
        self.initialize_as(version, "mcp_contract")
    }

    /// `initialize` as a client named `client`.
    pub fn initialize_as(&mut self, version: &str, client: &str) -> Value {
        let r = self.result(
            "initialize",
            json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": client, "version": "0"}}),
        );
        self.notify("notifications/initialized");
        r
    }

    /// Notifications received so far plus any arriving within `wait`.
    pub fn notifications(&mut self, method: &str, wait: Duration) -> Vec<Value> {
        let deadline = Instant::now() + wait;
        while let Some(v) = self.recv(deadline) {
            self.pending.push_back(v);
        }
        let (hit, rest): (Vec<Value>, Vec<Value>) = self
            .pending
            .drain(..)
            .partition(|v| v.get("method") == Some(&json!(method)));
        self.pending = rest.into();
        hit
    }

    /// Waits until `n` `resources/updated` notifications arrived; returns their URIs.
    pub fn updated(&mut self, n: usize) -> BTreeSet<String> {
        let deadline = Instant::now() + TIMEOUT;
        let mut uris = BTreeSet::new();
        let mut seen = 0;
        while seen < n {
            for v in self.notifications("notifications/resources/updated", Duration::ZERO) {
                uris.insert(v["params"]["uri"].as_str().unwrap().to_string());
                seen += 1;
            }
            if seen >= n {
                break;
            }
            let v = self
                .recv(deadline)
                .unwrap_or_else(|| panic!("only {seen}/{n} resources/updated arrived"));
            self.pending.push_back(v);
        }
        uris
    }
}

pub struct Sidecar {
    pub child: Child,
    pub rpc: Rpc,
}

impl Sidecar {
    pub fn start(project: &Path) -> Self {
        Self::start_env(project, &[])
    }

    /// Starts with extra environment variables (test hooks).
    pub fn start_env(project: &Path, env: &[(&str, &str)]) -> Self {
        // Read at run time, as `Command::cargo_bin` does, so a relocated test
        // binary runs the relocated `rocketwright` (`make check-step-shared`).
        let mut child = Command::new(assert_cmd::cargo::cargo_bin("rocketwright"))
            .args(["mcp", "--project"])
            .arg(project)
            .env("RW_USER_DATA_DIR", user_data(project))
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn rocketwright mcp");
        let stdin: ChildStdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        Self {
            child,
            rpc: Rpc::new(Box::new(stdin), Box::new(stdout)),
        }
    }

    /// Started with env, handshake done.
    pub fn started_env(project: &Path, env: &[(&str, &str)]) -> Self {
        let mut s = Self::start_env(project, env);
        s.rpc.initialize("2025-11-25");
        s
    }

    pub fn started(project: &Path) -> Self {
        let mut s = Self::start(project);
        s.rpc.initialize("2025-11-25");
        s
    }

    /// Closes stdin and waits for a clean exit.
    pub fn stop(mut self) -> std::process::ExitStatus {
        self.rpc.tx = Box::new(std::io::sink());
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(st) = self.child.try_wait().unwrap() {
                return st;
            }
            assert!(
                Instant::now() < deadline,
                "sidecar did not exit after stdin closed"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn socket_rpc(project: &TempProject) -> Rpc {
    let s = UnixStream::connect(project.socket()).expect("connect .rw/sidecar.sock");
    let r = s.try_clone().unwrap();
    Rpc::new(Box::new(s), Box::new(r))
}

pub fn fixture_payload(rel: &str) -> Value {
    let p = repo_root().join("fixtures/contracts").join(rel);
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    v["payload"].clone()
}

pub fn validate(schema_name: &str, v: &Value) -> Vec<String> {
    let s = schema_entry(schema_name).unwrap().schema();
    let val = jsonschema::validator_for(s.as_value()).unwrap();
    val.iter_errors(v).map(|e| e.to_string()).collect()
}

pub fn mcp_tools() -> Vec<&'static rw_api::CommandDef> {
    COMMANDS.iter().filter(|d| d.mcp).collect()
}
