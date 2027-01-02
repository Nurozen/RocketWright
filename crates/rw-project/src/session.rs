//! `Session`: the only writer of project files (invariant I1) and the single
//! executor of `rw_api::Command`s (I2). M1.26a.
//!
//! Mutation pipeline (every mutating command, every front end):
//!
//! 1. **ops → apply**: `TomlStore::preview` (decor-preserving, pure);
//! 2. **eval**: library materials merged in ([`crate::library`]), custom parts
//!    from the part lock; parts the change leaves without a row are built
//!    first, outside the session's lock ([`parts`]);
//! 3. **check**: the session's [`Checker`] (`rw_check::check_static` by default);
//! 4. **dry run** returns here: the delta, nothing written (I6);
//! 5. **atomic write**: temp file + rename for one file; several files go
//!    through the journal, all or none ([`crate::journal`]);
//! 6. **own-write set**: the hash of every file just written, so the watcher
//!    skips its own echo;
//! 7. **history**: a step when the snapshot tree changed (D3);
//! 8. **events**: listeners hear which resources changed;
//! 9. **`MutationOut { step, model_hash, delta }`**.
//!
//! External edits (the watcher, or edits made while no owner ran) go through
//! [`Session::sync_from_disk`]: a file that does not parse keeps the last
//! good model and reports `RW-E001` until it is fixed.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, Command, CompareOut, ComponentAddIn, ComponentMoveIn,
    ComponentRemoveIn, DesignCheckIn, ErrorOutcome, FileChange, FileStatus, HistoryListIn,
    HistoryListOut, HistoryShowOut, ModelDiff, ModelGetIn, ModelGetOut, MutationOut, Origin,
    ProjectFiles, ProjectRenameIn, ProjectValidateIn, Response, ValidateOut,
};
use rw_check::{CheckDelta, CheckReport};
use rw_model::diag::{self, Diagnostic};
use rw_model::source::{PART_LOCK, SourceKind, parse_source_with_warnings, source_kind};
use rw_model::{EvalOptions, EvaluatedModel, ModelValue, PatchError, PatchOp, SourceSet};
use serde_json::Value;

use self::edition::Edition;
use self::parts::{AskedOpenings, End, comparable};
use self::runs_cmd::check_options;
use crate::cad::{CadConfig, CadService, CadSupervisor};
use crate::check::{Checker, StaticChecker, sort_diagnostics};
use crate::copies::Copies;
pub use crate::history::compare::model_diff;
use crate::history::compare::{breakdown_rows, component_marks, escape, report_rows, summary_rows};
use crate::history::{History, HistoryError, Snapshot, StepMeta};
use crate::jobs::JobQueue;
use crate::journal::{self, ConflictCopy, JournalError};
use crate::layout::{self, sha256_hex};
use crate::library::{Library, manifest_lib};
use crate::lock::{LockError, ProjectLock};
use crate::runs::RunStore;
use crate::store::TomlStore;
use crate::{clock, fsutil, text};

/// Resources a recorded mutation changes (`rw://project/*`).
pub const URI_MODEL: &str = "rw://project/model";
pub const URI_CHECK: &str = "rw://project/check";
pub const URI_FILES: &str = "rw://project/files";
pub const URI_HISTORY: &str = "rw://project/history";
/// The parts that are being written to.
pub const URI_WRITING: &str = "rw://project/writing";
pub const MUTATION_URIS: [&str; 4] = [URI_MODEL, URI_CHECK, URI_FILES, URI_HISTORY];
/// `run_list` as a resource.
pub const URI_RUNS: &str = "rw://runs/index";

/// `rw://jobs/<id>`.
pub fn job_uri(id: &str) -> String {
    format!("rw://jobs/{id}")
}

/// A session shared between the MCP handlers and the watcher thread.
pub type SharedSession = Arc<Mutex<Session>>;

/// What changed, for subscribers (`notifications/resources/updated`).
#[derive(Debug, Clone, PartialEq)]
pub struct SessionEvent {
    pub uris: Vec<&'static str>,
    pub origin: Origin,
    pub step: Option<rw_api::HistoryStep>,
}

type Listener = Arc<dyn Fn(&SessionEvent) + Send + Sync>;

/// How the session takes `.rw/lock`.
#[derive(Debug, Default)]
pub enum LockMode {
    /// No lock: read-only (CLI reads, tests).
    #[default]
    None,
    /// Acquire `.rw/lock` (recording the socket path, if any).
    Acquire(Option<PathBuf>),
    /// Use a lock the caller already holds (the sidecar).
    Held(ProjectLock),
}

pub struct SessionOptions {
    pub lock: LockMode,
    /// Allow writes (project files and history).
    pub writable: bool,
    pub checker: Arc<dyn Checker>,
    /// Answers custom-part requests (default: worker processes of the program
    /// found next to this executable, started when first needed).
    pub cad: Arc<dyn CadService>,
    /// The queue simulations run on (shared with the caller to wait on jobs).
    pub jobs: JobQueue,
    /// Title of the snapshot step recorded on open (default:
    /// `Project opened` for a project without history, else `External edit`).
    pub snapshot_title: Option<String>,
    /// Origin of that snapshot step (default: `watcher`, an edit made while
    /// no owner ran; `rw init` / `project_create` pass their caller's).
    pub snapshot_origin: Origin,
    /// The folder of the copies made before an agent's turns, for all
    /// projects. Default: none, and none are made.
    pub copies: Option<PathBuf>,
}

impl SessionOptions {
    /// The single writer: takes `.rw/lock`, writes files and history.
    pub fn writer() -> Self {
        Self {
            lock: LockMode::Acquire(None),
            writable: true,
            checker: Arc::new(StaticChecker),
            cad: Arc::new(CadSupervisor::default()),
            jobs: JobQueue::default(),
            snapshot_title: None,
            snapshot_origin: Origin::Watcher,
            copies: None,
        }
    }

    /// Reads only; takes no lock and writes nothing (not even history).
    pub fn read_only() -> Self {
        Self {
            lock: LockMode::None,
            writable: false,
            checker: Arc::new(StaticChecker),
            cad: Arc::new(CadSupervisor::default()),
            jobs: JobQueue::default(),
            snapshot_title: None,
            snapshot_origin: Origin::Watcher,
            copies: None,
        }
    }

    pub fn with_lock(mut self, lock: LockMode) -> Self {
        self.lock = lock;
        self
    }

    pub fn with_checker(mut self, checker: Arc<dyn Checker>) -> Self {
        self.checker = checker;
        self
    }

    pub fn with_cad(mut self, cad: Arc<dyn CadService>) -> Self {
        self.cad = cad;
        self
    }

    /// Runs the CAD worker program at `path` instead of looking for one.
    pub fn with_cad_worker(self, path: impl Into<PathBuf>) -> Self {
        self.with_cad(Arc::new(CadSupervisor::new(CadConfig {
            worker: Some(path.into()),
            ..CadConfig::default()
        })))
    }

    /// Keeps copies from before an agent's turns under `folder`
    /// ([`crate::copies`]).
    pub fn with_copies(mut self, folder: Option<PathBuf>) -> Self {
        self.copies = folder;
        self
    }

    pub fn with_jobs(mut self, jobs: JobQueue) -> Self {
        self.jobs = jobs;
        self
    }

    /// Titles the snapshot step recorded on open (blank: the default title).
    pub fn with_snapshot_title(mut self, title: Option<String>) -> Self {
        self.snapshot_title = title
            .map(|t| t.lines().next().unwrap_or("").trim().to_string())
            .filter(|t| !t.is_empty());
        self
    }

    /// The origin recorded on the snapshot step taken on open.
    pub fn with_snapshot_origin(mut self, origin: Origin) -> Self {
        self.snapshot_origin = origin;
        self
    }
}

/// What [`Session::sync_from_disk`] did.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncOutcome {
    /// Disk matches the session (own writes, replays, touch).
    Unchanged,
    /// External changes applied; a step when the tree changed.
    Applied(Option<Box<rw_api::HistoryStep>>),
    /// A changed file does not parse: the last good model is kept.
    ParseError(Vec<Diagnostic>),
}

pub struct Session {
    root: PathBuf,
    checker: Arc<dyn Checker>,
    cad: Arc<dyn CadService>,
    _lock: Option<ProjectLock>,
    writable: bool,
    store: TomlStore,
    /// Last good text of every source file as it is on disk.
    known: Edition<BTreeMap<String, String>>,
    /// Files on disk that do not parse (kept out of the store), by path.
    external: BTreeMap<String, Vec<Diagnostic>>,
    /// Those of `external` that did not parse when the project was opened, as the
    /// head step has them: they go into every step until they are mended.
    last_good: BTreeMap<String, String>,
    /// Files that changed on disk and are not read while one of `external`
    /// keeps the last good model: what the session has of them is old.
    held_back: BTreeSet<String>,
    library: Edition<Library>,
    lib_hashes: BTreeMap<String, String>,
    model: EvaluatedModel,
    report: CheckReport,
    /// blake3 of each file this session last wrote (`None`: deleted).
    own_writes: BTreeMap<String, Option<String>>,
    history: Option<History>,
    listeners: Vec<Listener>,
    runs: RunStore,
    jobs: JobQueue,
    /// Liquid engine designs by engine content (M4.6).
    liquid: crate::liquid::DesignCache,
    /// The bytes of the last part export, for a write of the plan a dry run
    /// just built.
    export_cache: crate::export_parts::ExportCache,
    /// What the last look at the files on disk saw ([`Session::catch_up`]).
    disk_stamp: Option<catch_up::DiskStamp>,
    /// Copies of outside text commits met, not yet taken
    /// ([`Session::take_conflicts`]).
    conflicts: Vec<ConflictCopy>,
    /// A commit failed after its journal was written: it is finished before
    /// anything else is written or read from disk.
    unfinished: bool,
    parts: parts::Parts,
    coedit: coedit::Coedit,
    /// The part lock on disk (`None` inside: there is none) while the session
    /// holds another, whose headers it brought in line and could not write.
    lock_on_disk: Option<Option<String>>,
}

/// How [`Session::commit_with`] writes.
#[derive(Debug, Clone, Default)]
pub(crate) struct CommitOptions {
    pub dry_run: bool,
    /// Wait for what a dry run would do to the solids, and say it.
    pub solids: bool,
    /// Go through the journal even for one file (several always do).
    pub journal: bool,
    /// Record a step even when no file changes.
    pub same: bool,
    /// The step's kind ([`rw_api::HistoryStep::kind`]).
    pub kind: Option<String>,
    pub parts: parts::PartRules,
    /// What a `part_edit` has to say of its step, beside what the documents
    /// tell.
    pub edited: Option<rw_api::PartStepRecord>,
    /// [`rw_api::HistoryStep::copied_after`].
    pub copied_after: Option<u32>,
}

/// What a step says of itself.
struct StepWords<'a> {
    tool: Option<&'a str>,
    title: String,
    /// [`CommitOptions::same`].
    same: bool,
    kind: Option<String>,
    parts: Vec<rw_api::PartStepRecord>,
    /// [`CommitOptions::copied_after`].
    copied_after: Option<u32>,
}

impl StepWords<'_> {
    /// An edit no tool made.
    fn by_hand(title: String, parts: Vec<rw_api::PartStepRecord>) -> Self {
        Self {
            tool: None,
            title,
            same: false,
            kind: None,
            parts,
            copied_after: None,
        }
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("root", &self.root)
            .field("writable", &self.writable)
            .field("model_hash", &self.model.model_hash)
            .finish_non_exhaustive()
    }
}

// ---- errors -------------------------------------------------------------------

fn err(code: ApiErrorCode, message: impl Into<String>) -> ApiError {
    ApiError {
        outcome: None,
        code,
        message: message.into(),
        hint: None,
        diagnostics: Vec::new(),
    }
}

fn with_hint(mut e: ApiError, hint: impl Into<String>) -> ApiError {
    e.hint = Some(hint.into());
    e
}

fn io_err(what: &str, e: std::io::Error) -> ApiError {
    err(ApiErrorCode::Io, format!("{what}: {e}"))
}

fn history_err(e: HistoryError) -> ApiError {
    match e {
        HistoryError::UnknownVersion(v) => with_hint(
            err(ApiErrorCode::NotFound, format!("unknown version `{v}`")),
            "versions are live, HEAD, step:<n>, rev:<NN>, commit:<sha>; see history_list",
        ),
        HistoryError::Io(e) => io_err("history", e),
        HistoryError::Invalid(m) => err(ApiErrorCode::InvalidInput, m),
        e @ HistoryError::Git(_) => err(ApiErrorCode::Internal, e.to_string()),
    }
}

/// `RW-E007 locked-by <pid>` as an API error.
pub fn locked_error(e: &LockError) -> ApiError {
    match e {
        LockError::Io(io) => io_err(".rw/lock", std::io::Error::new(io.kind(), io.to_string())),
        _ => {
            let pid = e.pid();
            let msg = match pid {
                Some(p) => format!("locked-by {p}: another process owns this project"),
                None => "locked-by another process".to_string(),
            };
            let mut d = Diagnostic::new(diag::E_LOCKED, None, msg.clone());
            d.file = Some(crate::lock::LOCK_REL.into());
            let mut a = with_hint(
                err(ApiErrorCode::Locked, msg),
                "mutating rw commands forward to the live sidecar over .rw/sidecar.sock; close the other owner or use it",
            );
            a.diagnostics.push(d);
            a
        }
    }
}

/// A conflict as the log and the answer of a command say it.
fn in_words(c: &ConflictCopy) -> String {
    let kept = c.copy.as_deref().map_or_else(
        || "a folder is in its place".to_string(),
        |copy| format!("a copy is in `{copy}`"),
    );
    format!(
        "{} was changed by another program during a commit and is left as that program wrote it ({kept}); the committed text is in the history",
        c.path
    )
}

fn journal_err(e: JournalError) -> ApiError {
    match e {
        JournalError::File(path, e) => io_err(&path, e),
        JournalError::History(e) => history_err(e),
    }
}

fn patch_error(e: PatchError) -> ApiError {
    with_hint(
        err(
            ApiErrorCode::InvalidInput,
            format!("op {} at `{}`: {}", e.op, e.path, e.message),
        ),
        "paths address the id-keyed model (`/c/<id>/<field>`); read it with model_get or rw://schema/tools/model_patch.input",
    )
}

/// Of the file `s` is the text of.
fn blake3_hex(s: &str) -> String {
    blake3::hash(&text::bytes(s)).to_hex().to_string()
}

// ---- session ------------------------------------------------------------------

impl Session {
    /// Opens the project at `root` (the directory holding `rocketwright.toml`).
    pub fn open(root: &Path, opts: SessionOptions) -> Result<Session, ApiError> {
        let root = root
            .canonicalize()
            .map_err(|e| io_err(&format!("project {}", root.display()), e))?;
        if !layout::is_project(&root) {
            return Err(with_hint(
                err(
                    ApiErrorCode::NotFound,
                    format!("{} has no {}", root.display(), layout::MANIFEST),
                ),
                "create a project with `rw init` (project_create)",
            ));
        }
        let lock = match opts.lock {
            LockMode::None => None,
            LockMode::Held(l) => Some(l),
            LockMode::Acquire(sock) => {
                Some(ProjectLock::acquire(&root, sock.as_deref()).map_err(|e| locked_error(&e))?)
            }
        };
        let history = if opts.writable {
            Some(History::open(&root).map_err(history_err)?)
        } else if root
            .join(crate::history::HISTORY_GIT)
            .join("HEAD")
            .is_file()
        {
            History::open(&root).ok()
        } else {
            None
        };
        // A commit a crash cut short is finished before the project is read:
        // half of it would look like an external edit.
        let conflicts = match &history {
            Some(h) if opts.writable => {
                journal::recover(&root, h, &clock::now().1)
                    .map_err(|e| {
                        let mut e = journal_err(e);
                        e.message = format!("finishing an interrupted change: {}", e.message);
                        e
                    })?
                    .conflicts
            }
            _ => Vec::new(),
        };
        // Looked at before the read, so a change in between is seen later.
        let disk_stamp = catch_up::DiskStamp::take(&root);
        let disk = layout::read_project(&root).map_err(|e| io_err("reading the project", e))?;
        let mut store = TomlStore::new();
        let mut known = BTreeMap::new();
        let mut external = BTreeMap::new();
        for (path, text) in &disk.sources {
            match store.insert(path.clone(), text) {
                Ok(()) => {
                    known.insert(path.clone(), text.clone());
                }
                Err(ds) => {
                    external.insert(path.clone(), annotate(path, ds));
                }
            }
        }
        let mut last_good = BTreeMap::new();
        if let (false, Some(h)) = (external.is_empty(), &history) {
            last_good = h.head_snapshot().map_err(history_err)?;
            last_good.retain(|p, _| external.contains_key(p));
        }
        let library = Library::load(&disk.lib, manifest_lib(store.sources()));
        let lib_hashes = lib_hash_map(&disk.lib);
        let checker = opts.checker;
        let jobs = opts.jobs;
        let snapshot_title = opts.snapshot_title;
        let snapshot_origin = opts.snapshot_origin;
        let runs = RunStore::new(&root);
        let parts = parts::Parts::new(&root);
        let coedit = coedit::Coedit::new(opts.copies.map(|c| Copies::new(&c, &root)));
        let placeholder = rw_model::eval(&SourceSet::default(), &EvalOptions::default());
        let report = checker.check(&placeholder, &[], &BTreeMap::new(), &|_| None);
        let mut s = Session {
            root,
            checker,
            cad: opts.cad,
            _lock: lock,
            writable: opts.writable,
            store,
            known: Edition::new(known),
            external,
            last_good,
            held_back: BTreeSet::new(),
            library: Edition::new(library),
            lib_hashes,
            model: placeholder,
            report,
            own_writes: BTreeMap::new(),
            history,
            listeners: Vec::new(),
            runs,
            jobs,
            liquid: crate::liquid::DesignCache::default(),
            export_cache: crate::export_parts::ExportCache::default(),
            disk_stamp,
            conflicts: Vec::new(),
            unfinished: false,
            parts,
            coedit,
            lock_on_disk: None,
        };
        s.note_conflicts(conflicts);
        // Edits made while no owner was running become one step (D3 dedupes
        // a tree that is already the head).
        if s.writable && s.external.is_empty() {
            let first = s
                .history
                .as_ref()
                .is_some_and(|h| h.head().ok().flatten().is_none());
            let title = match snapshot_title {
                Some(t) => t,
                None if first => "Project opened".to_string(),
                None => "External edit".to_string(),
            };
            let ctx = CallCtx {
                origin: snapshot_origin,
                thread: None,
                turn: None,
                tool_call: None,
                label: None,
            };
            s.take_in(Some((&ctx, title)), None)?;
        } else {
            s.take_in(None, None)?;
        }
        s.recall_comparisons();
        Ok(s)
    }

    /// Opens and wraps for sharing with a watcher.
    pub fn open_shared(root: &Path, opts: SessionOptions) -> Result<SharedSession, ApiError> {
        Ok(Arc::new(Mutex::new(Session::open(root, opts)?)))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The last good evaluated model.
    pub fn model(&self) -> &EvaluatedModel {
        &self.model
    }

    /// The current check report (includes pending parse errors).
    pub fn report(&self) -> &CheckReport {
        &self.report
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    /// Custom-part requests. They block for as long as the kernel works: clone
    /// this and call it after releasing a shared session's lock.
    pub fn cad(&self) -> &Arc<dyn CadService> {
        &self.cad
    }

    pub fn is_writable(&self) -> bool {
        self.writable
    }

    /// The outside text that commits (and the opening of the project, when it
    /// finished an interrupted one) met in the files they were writing, since
    /// the last call. Each file still holds that text; the next look at the
    /// disk records it as an external edit.
    pub fn take_conflicts(&mut self) -> Vec<ConflictCopy> {
        std::mem::take(&mut self.conflicts)
    }

    fn note_conflicts(&mut self, conflicts: Vec<ConflictCopy>) {
        for c in &conflicts {
            eprintln!("rocketwright: {}", in_words(c));
        }
        if !conflicts.is_empty() {
            // The next command looks at the disk, whatever the times say.
            self.disk_stamp = None;
        }
        self.conflicts.extend(conflicts);
    }

    /// Forgets the own-write set (tests: prove the tree-hash dedupe alone).
    #[cfg(test)]
    pub(crate) fn clear_own_writes(&mut self) {
        self.own_writes.clear();
    }

    /// Registers a change listener (called with the session lock held: keep
    /// it short and do not call back into the session).
    pub fn on_event(&mut self, f: impl Fn(&SessionEvent) + Send + Sync + 'static) {
        self.listeners.push(Arc::new(f));
    }

    fn emit(&self, ev: SessionEvent) {
        for l in &self.listeners {
            l(&ev);
        }
    }

    /// `rw://project/files`: last good source texts. Not the STEP files of
    /// other programs: they can be large, and nobody reads one as text.
    pub fn files(&self) -> ProjectFiles {
        let files = (self.known.iter()).filter(|(p, _)| source_kind(p) != Some(SourceKind::Body));
        ProjectFiles {
            model_hash: self.model.model_hash.clone(),
            files: files.map(|(p, t)| (p.clone(), t.clone())).collect(),
        }
    }

    /// History steps (empty when the project has none).
    pub fn steps(&self) -> Result<Vec<rw_api::HistoryStep>, ApiError> {
        match &self.history {
            Some(h) => h.steps().map_err(history_err),
            None => Ok(Vec::new()),
        }
    }

    // ---- evaluation ---------------------------------------------------------------

    fn evaluate(&self, store: &TomlStore, opts: &EvalOptions) -> EvaluatedModel {
        let sources = self.library.eval_sources(store.sources());
        let mut m = rw_model::eval_with_parts(&sources, store.lock(), opts);
        if !self.library.diagnostics.is_empty() {
            m.diagnostics
                .extend(self.library.diagnostics.iter().cloned());
            m.model_hash = rw_model::model_hash(&m);
        }
        crate::liquid::add_rule_diagnostics(&mut m, &self.liquid);
        m
    }

    /// Motor refs → curves for `model`: generated liquid-engine curves
    /// (`engine:<id>`, placed in their mounts) first, then the library.
    pub(crate) fn motor_resolver<'a>(
        &'a self,
        model: &EvaluatedModel,
    ) -> impl Fn(&str) -> Option<rw_motor::ThrustCurve> + 'a {
        let curves = crate::liquid::engine_curves(model, &self.liquid);
        move |r: &str| curves.get(r).cloned().or_else(|| self.library.motor(r))
    }

    /// The design cache (engine_design, engine_simulate).
    pub(crate) fn liquid(&self) -> &crate::liquid::DesignCache {
        &self.liquid
    }

    /// The hash of every file a report is made from. Part documents are not, nor
    /// what else a part is made from: a report reads what was built from them,
    /// which the part lock names.
    fn inputs(&self, known: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let mut out: BTreeMap<String, String> = known
            .iter()
            .filter(|(p, _)| !matches!(source_kind(p), Some(SourceKind::Part | SourceKind::Body)))
            .map(|(p, t)| (p.clone(), blake3_hex(t)))
            .collect();
        for f in &self.library.files {
            out.insert(f.path.clone(), f.sha256.clone());
        }
        out
    }

    fn external_diags(&self) -> Vec<Diagnostic> {
        let mut v: Vec<Diagnostic> = self.external.values().flatten().cloned().collect();
        sort_diagnostics(&mut v);
        v
    }

    fn check(&self, model: &EvaluatedModel, known: &BTreeMap<String, String>) -> CheckReport {
        let solids = self.solids(model, known, &AskedOpenings::default());
        self.check_with(model, known, solids)
    }

    /// [`Session::check`] of a rocket that is not the one in the files.
    fn check_what_if(&self, what: &parts::WhatIf) -> CheckReport {
        let solids = self.solids_of(what, &AskedOpenings::default());
        let mut report = self.check_with(&what.model, &self.known, solids);
        self.say_what_was_not_built(what, &mut report);
        report
    }

    fn check_with(
        &self,
        model: &EvaluatedModel,
        known: &BTreeMap<String, String>,
        solids: Option<parts::Looked>,
    ) -> CheckReport {
        let resolve = self.motor_resolver(model);
        let mut extra = self.external_diags();
        extra.append(&mut self.wrong_cad_settings(known));
        let solids = solids.map(|mut l| {
            extra.append(&mut l.diagnostics);
            l.report
        });
        let mut report = (self.checker).check(model, &extra, &self.inputs(known), &resolve);
        report.solids = solids;
        report
    }

    /// What changed between two reports ([`comparable`]).
    fn delta(&self, before: &CheckReport, after: &CheckReport, step: Option<String>) -> CheckDelta {
        match comparable(before, after) {
            Some((b, a)) => self.checker.delta(&b, &a, step),
            None => self.checker.delta(before, after, step),
        }
    }

    // ---- execute ------------------------------------------------------------------

    /// One go at a command ([`Session::execute`]).
    fn execute_once(&mut self, cmd: &Command, ctx: &CallCtx) -> Result<Response, ApiError> {
        self.catch_up();
        self.limit_worker();
        Ok(match cmd {
            Command::ModelGet(i) => Response::ModelGet(self.model_get(i)?),
            Command::ModelPatch(i) => {
                let title = i
                    .label
                    .clone()
                    .or_else(|| ctx.label.clone())
                    .unwrap_or_else(|| ops_title(&i.ops));
                let options = CommitOptions {
                    dry_run: i.dry_run,
                    solids: i.solids,
                    ..CommitOptions::default()
                };
                Response::ModelPatch(self.patch_with(&i.ops, options, ctx, "model_patch", title)?)
            }
            Command::ProjectRename(i) => Response::ProjectRename(self.project_rename(i, ctx)?),
            Command::ComponentAdd(i) => Response::ComponentAdd(self.component_add(i, ctx)?),
            Command::ComponentRemove(i) => {
                Response::ComponentRemove(self.component_remove(i, ctx)?)
            }
            Command::ComponentMove(i) => Response::ComponentMove(self.component_move(i, ctx)?),
            Command::DesignCheck(i) => Response::DesignCheck(self.design_check(i)?),
            Command::ProjectValidate(i) => Response::ProjectValidate(self.validate(i)?),
            Command::ModelDiff(i) => Response::ModelDiff(self.model_diff(&i.a, &i.b)?),
            Command::HistoryList(i) => Response::HistoryList(self.history_list_short(i)?),
            Command::HistoryShow(i) => Response::HistoryShow(self.history_show(&i.version)?),
            Command::HistoryCompare(i) => {
                Response::HistoryCompare(self.history_compare(&i.a, &i.b, i.breakdown)?)
            }
            Command::HistoryTag(i) => Response::HistoryTag(self.history_tag(
                &i.name,
                i.version.as_deref(),
                i.number,
                ctx,
            )?),
            Command::HistoryRestore(i) => {
                self.permit(cmd, ctx)?;
                Response::HistoryRestore(self.history_restore(&i.version, i.dry_run, ctx)?)
            }
            Command::LibrarySearch(i) => {
                Response::LibrarySearch(self.library.search_with_presets(i))
            }
            Command::LibraryShow(i) => {
                let item = if i.id.starts_with("preset:") {
                    crate::presets::show(&i.id)
                } else {
                    self.library.show(&i.id)
                };
                Response::LibraryShow(item.ok_or_else(|| {
                    with_hint(
                        err(
                            ApiErrorCode::NotFound,
                            format!("no library item `{}`", i.id),
                        ),
                        "list items with library_search",
                    )
                })?)
            }
            Command::Simulate(i) => Response::Simulate(self.simulate(i, ctx)?),
            Command::JobStatus(i) => Response::JobStatus(self.job(&i.job_id)?),
            Command::JobCancel(i) => Response::JobCancel(self.job_cancel(&i.job_id)?),
            Command::RunList(i) => Response::RunList(self.run_list(i.sim.as_deref())?),
            Command::RunDiff(i) => Response::RunDiff(self.run_diff(i)?),
            Command::MotorSearch(i) => Response::MotorSearch(self.motor_search(i)?),
            Command::MotorShow(i) => Response::MotorShow(self.motor_show(&i.id)?),
            Command::SchemaGet(i) => Response::SchemaGet(schema_get(i.name.as_deref())?),
            Command::PartList(_) => Response::PartList(self.part_list()),
            Command::PartGet(i) => Response::PartGet(self.part_shown(i)?),
            Command::PartNames(i) => Response::PartNames(self.part_names(i)?),
            Command::PartEdit(i) => Response::PartEdit(self.part_edit(i, ctx)?),
            Command::PartPlace(i) => Response::PartPlace(self.part_place(i, ctx)?),
            Command::PartMeasure(i) => Response::PartMeasure(self.part_measure(i)?),
            Command::PartImportBody(i) => Response::PartImportBody(self.part_import_body(i, ctx)?),
            Command::PartSketch(i) => Response::PartSketch(self.part_sketch(i)?),
            Command::ComponentFaces(i) => Response::ComponentFaces(self.component_faces(i)?),
            Command::ComponentOutlines(i) => {
                Response::ComponentOutlines(self.component_outlines(i)?)
            }
            Command::PartHelp(i) => Response::PartHelp(parts::part_help(i)?),
            Command::PartBuild(_) => {
                self.require_writable()?;
                self.build_again()?;
                Response::PartBuild(self.part_list())
            }
            Command::PartDraft(i) => Response::PartDraft(self.part_draft(i)),
            Command::SnapshotList(_) => Response::SnapshotList(self.snapshot_list()),
            Command::SnapshotRestore(i) => {
                self.permit(cmd, ctx)?;
                Response::SnapshotRestore(self.snapshot_restore(i, ctx)?)
            }
            Command::CadDoctor(_) => Response::CadDoctor(crate::cad::doctor(self.cad.as_ref())),
            Command::Fmt(i) => Response::Fmt(self.fmt(i, ctx)?),
            Command::EngineDesign(i) => Response::EngineDesign(self.engine_design(&i.engine)?),
            Command::EngineSimulate(i) => Response::EngineSimulate(self.engine_simulate(i)?),
            Command::ImportFile(i) => Response::ImportFile(self.import_file(i, ctx)?),
            Command::RunDelete(i) => Response::RunDelete(self.run_delete(i, ctx)?),
            Command::CfdImport(i) => Response::CfdImport(self.cfd_import(i, ctx)?),
            Command::ExportFile(i) => Response::ExportFile(self.export_file(i)?),
            Command::ProjectCreate(_) => {
                return Err(with_hint(
                    err(
                        ApiErrorCode::Conflict,
                        format!("{} already holds a project", self.root.display()),
                    ),
                    "edit it with model_patch, or create the project in an empty directory",
                ));
            }
            other => return Err(ApiError::not_implemented(other.name())),
        })
    }

    /// Executes and returns the output JSON (`tools/<name>.output`).
    pub fn execute_json(&mut self, cmd: &Command, ctx: &CallCtx) -> Result<Value, ApiError> {
        output_json(&self.execute(cmd, ctx)?)
    }

    /// Reads a `rw://project/*` resource.
    pub fn read_resource(&self, uri: &str) -> Result<Value, ApiError> {
        let to = |v: Result<Value, serde_json::Error>| {
            v.map_err(|e| err(ApiErrorCode::Internal, e.to_string()))
        };
        match uri {
            URI_MODEL => to(serde_json::to_value(&self.model)),
            URI_CHECK => to(serde_json::to_value(&self.report)),
            URI_FILES => to(serde_json::to_value(self.files())),
            URI_HISTORY => to(serde_json::to_value(
                self.history_list(&HistoryListIn::default())?,
            )),
            URI_WRITING => to(serde_json::to_value(self.writing())),
            URI_RUNS => to(serde_json::to_value(self.run_list(None)?)),
            _ => {
                if let Some(id) = uri
                    .strip_prefix("rw://runs/")
                    .and_then(|r| r.strip_suffix("/summary"))
                {
                    return to(serde_json::to_value(self.run_summary(id)?));
                }
                if let Some(id) = uri.strip_prefix("rw://jobs/") {
                    return to(serde_json::to_value(self.job(id)?));
                }
                Err(ApiError::not_implemented(uri))
            }
        }
    }

    // ---- reads --------------------------------------------------------------------

    fn store_at(&self, version: &str) -> Result<(TomlStore, BTreeMap<String, String>), ApiError> {
        let (Some(id), Some(h)) = (self.commit_at(version)?, &self.history) else {
            return Ok((self.store.clone(), self.known.clone()));
        };
        let snap = h.snapshot(id).map_err(history_err)?;
        let store =
            TomlStore::load(snap.iter().map(|(p, t)| (p.clone(), t.as_str()))).map_err(|ds| {
                let mut e = err(
                    ApiErrorCode::Internal,
                    format!("version `{}` does not parse", version.trim()),
                );
                e.diagnostics = ds;
                e
            })?;
        Ok((store, snap))
    }

    /// The commit of a version; `None`: the live files.
    fn commit_at(&self, version: &str) -> Result<Option<gix::ObjectId>, ApiError> {
        let v = version.trim();
        if v.starts_with("run:") || v.starts_with("rw:run/") {
            return self.commit_at(&self.version_of_run(v)?);
        }
        if v.is_empty() || v.eq_ignore_ascii_case("live") {
            return Ok(None);
        }
        let h = self.history.as_ref().ok_or_else(|| {
            err(
                ApiErrorCode::NotFound,
                format!("unknown version `{v}`: the project has no history yet"),
            )
        })?;
        h.resolve(v).map(Some).map_err(history_err)
    }

    /// The files that were there at a version and are not in it
    /// ([`StepMeta::unread`]).
    fn unread_at(&self, version: &str) -> Result<Vec<String>, ApiError> {
        match (self.commit_at(version)?, &self.history) {
            (Some(id), Some(h)) => h.unread(id).map_err(history_err),
            _ => Ok(Vec::new()),
        }
    }

    fn model_get(&self, i: &ModelGetIn) -> Result<ModelGetOut, ApiError> {
        let opts = EvalOptions {
            config: i.config.clone(),
            variant: i.variant.clone(),
            set: BTreeMap::new(),
        };
        let live = i
            .version
            .as_deref()
            .is_none_or(|v| v.eq_ignore_ascii_case("live"));
        let model = if live && opts == EvalOptions::default() {
            self.model.clone()
        } else {
            let (store, _) = self.store_at(i.version.as_deref().unwrap_or("live"))?;
            self.evaluate(&store, &opts)
        };
        let path = i.path.clone().unwrap_or_default();
        if path.is_empty() || path == "/" {
            return Ok(ModelGetOut {
                model_hash: model.model_hash.clone(),
                path: String::new(),
                model: Some(model),
                value: None,
            });
        }
        let v =
            serde_json::to_value(&model).map_err(|e| err(ApiErrorCode::Internal, e.to_string()))?;
        let value = v.pointer(&path).cloned().ok_or_else(|| {
            with_hint(
                err(
                    ApiErrorCode::NotFound,
                    format!("no `{path}` in the evaluated model"),
                ),
                "paths are JSON pointers into the evaluated model, e.g. /components/0",
            )
        })?;
        Ok(ModelGetOut {
            model_hash: model.model_hash,
            path,
            model: None,
            value: Some(value),
        })
    }

    fn design_check(&mut self, i: &DesignCheckIn) -> Result<CheckReport, ApiError> {
        let openings = self.asked_openings(i.part.as_deref(), &i.openings)?;
        let asked = !i.openings.is_empty();
        let what = self.what_if(&check_options(i))?;
        let look = |s: &Session| match &what {
            Some(w) => s.solids_of(w, &openings),
            None => s.solids(&s.model, &s.known, &openings),
        };
        self.wait_for_solids(look)?;
        let mut report = self.design_check_sim(i, what.as_ref())?;
        if asked && let Some(looked) = look(self) {
            if let ([first, ..], Some(part)) = (&looked.unknown[..], &i.part) {
                return Err(with_hint(
                    err(
                        ApiErrorCode::InvalidInput,
                        format!("`{part}` has no round hole `{first}`"),
                    ),
                    "give the id of a hole feature, or the name of a round face (part_names \
                     lists them)",
                ));
            }
            report.solids = Some(looked.report);
        }
        match &i.part {
            Some(part) => self.check_of_part(report, part, &i.set),
            None => Ok(report),
        }
    }

    fn validate(&self, i: &ProjectValidateIn) -> Result<ValidateOut, ApiError> {
        let disk =
            layout::read_project(&self.root).map_err(|e| io_err("reading the project", e))?;
        let wanted: BTreeSet<&str> = i.files.iter().map(String::as_str).collect();
        let mut files = Vec::new();
        let mut diagnostics = Vec::new();
        for (path, text) in &disk.sources {
            if !wanted.is_empty() && !wanted.contains(path.as_str()) {
                continue;
            }
            files.push(path.clone());
            let found = match source_kind(path) {
                Some(SourceKind::Part) => rw_part::document::validate(path, text),
                Some(SourceKind::PartLock) => rw_model::source::parse_lock(path, text)
                    .err()
                    .unwrap_or_default(),
                Some(SourceKind::Body) => rw_part::bodies::named(path).err().unwrap_or_default(),
                Some(SourceKind::Rocket(..)) | None => {
                    match parse_source_with_warnings(path, text) {
                        Ok((doc, mut found)) => {
                            found.extend(parts::wrong_settings(path, &doc));
                            found.extend(rw_model::patch::wrong_ids(path, &doc));
                            found
                        }
                        Err(ds) => ds,
                    }
                }
            };
            diagnostics.extend(annotate(path, found));
        }
        for w in &wanted {
            if !disk.sources.contains_key(*w) {
                let mut d = Diagnostic::new(
                    diag::E_DOC_KIND,
                    None,
                    format!("`{w}` is not a source file in this project"),
                );
                d.file = Some((*w).to_string());
                diagnostics.push(d);
            }
        }
        if wanted.is_empty() {
            diagnostics.extend(self.library.diagnostics.iter().cloned());
        }
        sort_diagnostics(&mut diagnostics);
        let ok = diagnostics
            .iter()
            .all(|d| d.severity != rw_model::Severity::Error);
        Ok(ValidateOut {
            ok,
            files,
            diagnostics,
        })
    }

    // ---- mutations ----------------------------------------------------------------

    fn require_writable(&self) -> Result<&History, ApiError> {
        match (&self.history, self.writable) {
            (Some(h), true) => Ok(h),
            _ => Err(with_hint(
                err(ApiErrorCode::Locked, "this session is read-only"),
                "writes go through the project's owner (the sidecar, or an rw command when none runs)",
            )),
        }
    }

    /// Applies RFC 6902 ops through the full pipeline.
    pub fn patch(
        &mut self,
        ops: &[PatchOp],
        dry_run: bool,
        ctx: &CallCtx,
        tool: &str,
        title: String,
    ) -> Result<MutationOut, ApiError> {
        let options = CommitOptions {
            dry_run,
            ..CommitOptions::default()
        };
        self.patch_with(ops, options, ctx, tool, title)
    }

    pub(crate) fn patch_with(
        &mut self,
        ops: &[PatchOp],
        options: CommitOptions,
        ctx: &CallCtx,
        tool: &str,
        title: String,
    ) -> Result<MutationOut, ApiError> {
        if ops.is_empty() {
            return Err(err(ApiErrorCode::InvalidInput, "no ops"));
        }
        let (next, changes) = self.store.preview(ops).map_err(patch_error)?;
        let writes: Vec<(String, Option<String>)> =
            changes.into_iter().map(|c| (c.path, c.text)).collect();
        self.commit_with(next, writes, ctx, Some(tool), title, options)
    }

    /// One step writes the name to the manifest and the model; the folder
    /// and every id stay as they are.
    fn project_rename(
        &mut self,
        i: &ProjectRenameIn,
        ctx: &CallCtx,
    ) -> Result<MutationOut, ApiError> {
        let name = crate::create::checked_project_name(&i.name)?;
        let ops: Vec<PatchOp> = ["/project/name", "/name"]
            .into_iter()
            .map(|path| PatchOp::Add {
                path: path.into(),
                value: Value::from(name),
            })
            .collect();
        let title = format!("Rename project to {name}");
        self.patch(&ops, i.dry_run, ctx, "project_rename", title)
    }

    fn component_add(
        &mut self,
        i: &ComponentAddIn,
        ctx: &CallCtx,
    ) -> Result<MutationOut, ApiError> {
        if self
            .model_value()
            .pointer(&format!("/c/{}", i.id))
            .is_some()
        {
            return Err(with_hint(
                err(
                    ApiErrorCode::Conflict,
                    format!("component `{}` already exists", i.id),
                ),
                "pick a new id, or edit it with model_patch",
            ));
        }
        let value = serde_json::to_value(&i.component)
            .map_err(|e| err(ApiErrorCode::InvalidInput, e.to_string()))?;
        let ops = [PatchOp::Add {
            path: format!("/c/{}", i.id),
            value,
        }];
        let title = ctx.label.clone().unwrap_or_else(|| format!("Add {}", i.id));
        self.patch(&ops, i.dry_run, ctx, "component_add", title)
    }

    fn model_value(&self) -> Value {
        ModelValue::from_sources(self.store.sources()).0
    }

    /// Components attached (directly or not) to `id`, deepest first.
    fn dependents(&self, id: &str) -> Vec<String> {
        let mv = self.model_value();
        let parents: BTreeMap<String, String> = mv
            .get("c")
            .and_then(Value::as_object)
            .map(|c| {
                c.iter()
                    .filter_map(|(k, v)| {
                        let to = v.pointer("/attach/to")?.as_str()?;
                        Some((k.clone(), to.split('.').next()?.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut out = Vec::new();
        let mut frontier = vec![id.to_string()];
        while let Some(p) = frontier.pop() {
            for (k, parent) in &parents {
                if *parent == p && k != id && !out.contains(k) {
                    out.push(k.clone());
                    frontier.push(k.clone());
                }
            }
        }
        out.reverse();
        out
    }

    /// Ops removing the motor assignments and deployments of `ids` from every
    /// configuration. Only entries that exist: removing a missing key fails.
    fn config_entry_removals(&self, ids: &[&str]) -> Vec<PatchOp> {
        let mv = self.model_value();
        let Some(configs) = mv.get("configs").and_then(Value::as_object) else {
            return Vec::new();
        };
        let mut ops = Vec::new();
        for (config, doc) in configs {
            for table in ["motors", "deploy"] {
                for id in ids {
                    if doc.get(table).and_then(|t| t.get(*id)).is_some() {
                        ops.push(PatchOp::Remove {
                            path: format!("/configs/{}/{table}/{id}", escape(config)),
                        });
                    }
                }
            }
        }
        ops
    }

    fn component_remove(
        &mut self,
        i: &ComponentRemoveIn,
        ctx: &CallCtx,
    ) -> Result<MutationOut, ApiError> {
        let mut roots: Vec<&str> = Vec::new();
        for id in std::iter::once(&i.id).chain(&i.also) {
            if !roots.contains(&id.as_str()) {
                roots.push(id);
            }
        }
        let mv = self.model_value();
        if let Some(id) = roots
            .iter()
            .find(|id| mv.pointer(&format!("/c/{id}")).is_none())
        {
            return Err(err(ApiErrorCode::NotFound, format!("no component `{id}`")));
        }
        // Each root's dependents come before it (deepest first), so children
        // always go before their parents; a root already removed with
        // another root is skipped, not an error.
        let mut removed: Vec<String> = Vec::new();
        for root in &roots {
            for id in self
                .dependents(root)
                .into_iter()
                .chain(std::iter::once((*root).to_string()))
            {
                if !removed.contains(&id) {
                    removed.push(id);
                }
            }
        }
        let attached: Vec<&str> = removed
            .iter()
            .map(String::as_str)
            .filter(|id| !roots.contains(id))
            .collect();
        if !attached.is_empty() && !i.recursive {
            let whose = match roots.as_slice() {
                [id] => format!("`{id}` has"),
                _ => format!("`{}` have", roots.join("`, `")),
            };
            return Err(with_hint(
                err(
                    ApiErrorCode::Conflict,
                    format!("{whose} attached components: {}", attached.join(", ")),
                ),
                "pass recursive: true to remove them too, or re-attach them first",
            ));
        }
        let removed: Vec<&str> = removed.iter().map(String::as_str).collect();
        let mut ops = self.config_entry_removals(&removed);
        ops.extend(removed.iter().map(|id| PatchOp::Remove {
            path: format!("/c/{id}"),
        }));
        let title = ctx.label.clone().unwrap_or_else(|| match roots.as_slice() {
            [id] => format!("Remove {id}"),
            _ => format!("Remove {} components", roots.len()),
        });
        self.patch(&ops, i.dry_run, ctx, "component_remove", title)
    }

    fn component_move(
        &mut self,
        i: &ComponentMoveIn,
        ctx: &CallCtx,
    ) -> Result<MutationOut, ApiError> {
        if self
            .model_value()
            .pointer(&format!("/c/{}", i.id))
            .is_none()
        {
            return Err(err(
                ApiErrorCode::NotFound,
                format!("no component `{}`", i.id),
            ));
        }
        let value = serde_json::to_value(&i.attach)
            .map_err(|e| err(ApiErrorCode::InvalidInput, e.to_string()))?;
        let ops = [PatchOp::Add {
            path: format!("/c/{}/attach", i.id),
            value,
        }];
        let title = ctx
            .label
            .clone()
            .unwrap_or_else(|| format!("Move {}", i.id));
        self.patch(&ops, i.dry_run, ctx, "component_move", title)
    }

    /// What has to be written for the sources to be `snap`, which `next` was
    /// read from. It is compared with the disk, not the last good text: a
    /// corrupted file the session still knows as good is repaired by a restore.
    fn writes_to(
        &self,
        snap: &BTreeMap<String, String>,
        next: &mut TomlStore,
    ) -> Vec<(String, Option<String>)> {
        let mut writes = Vec::new();
        for (p, t) in snap {
            let on_disk = std::fs::read(self.root.join(p)).ok();
            let now = on_disk.as_deref().map(text::decode);
            if now.as_ref() == Some(t) {
                continue;
            }
            // A step or a copy from before they held every byte: it has this
            // very file, as far as it could say it.
            if let (Some(b), Some(now)) = (&on_disk, &now)
                && t.contains(char::REPLACEMENT_CHARACTER)
                && String::from_utf8_lossy(b) == *t
                && self.known.get(p) == Some(now)
                && next.insert(p.clone(), now).is_ok()
            {
                continue;
            }
            writes.push((p.clone(), Some(t.clone())));
        }
        for p in self.known.keys() {
            if !snap.contains_key(p) {
                writes.push((p.clone(), None));
            }
        }
        writes
    }

    /// Whether a restore of `version` moves the history, also where it changes no
    /// file: between two steps there may be only what the engine works out again
    /// (the headers and the rows of the part lock). Undo goes back over the steps
    /// one by one and finds where it is from them, so it would stay at such a
    /// step for ever if going over it left no step. Not when the history stands
    /// at that version already, or came back to it with the last edit.
    fn goes_back(&self, version: &str, title: &str) -> Result<bool, ApiError> {
        let Some(to) = self.commit_at(version)? else {
            return Ok(false);
        };
        let (to, steps) = (to.to_string(), self.steps()?);
        let fills = |s: &&rw_api::HistoryStep| s.kind.as_deref() == Some(rw_api::STEP_FILL);
        let Some(last) = steps.iter().rev().find(|s| !fills(s)) else {
            return Ok(false);
        };
        let again = last.tool.as_deref() == Some("history_restore") && last.title == title;
        Ok(!again && last.id != to && steps.last().is_some_and(|s| s.id != to))
    }

    fn history_restore(
        &mut self,
        version: &str,
        dry_run: bool,
        ctx: &CallCtx,
    ) -> Result<MutationOut, ApiError> {
        let (mut next, mut snap) = self.store_at(version)?;
        // A file the step could not have is left as it is.
        for p in self.unread_at(version)? {
            if let (false, Some(t)) = (snap.contains_key(&p), self.known.get(&p))
                && next.insert(p.clone(), t).is_ok()
            {
                snap.insert(p, t.clone());
            }
        }
        if let Some(bad) = snap.keys().find(|p| !layout::is_safe_rel(p)) {
            return Err(err(
                ApiErrorCode::InvalidInput,
                format!(
                    "version `{version}` holds `{bad}`, a path outside the project; nothing restored"
                ),
            ));
        }
        let writes = self.writes_to(&snap, &mut next);
        let title = ctx
            .label
            .clone()
            .unwrap_or_else(|| format!("Restore {version}"));
        let options = CommitOptions {
            dry_run,
            // So that a save somebody makes meanwhile is met.
            journal: true,
            same: self.goes_back(version, &title)?,
            parts: parts::PartRules::Restore,
            ..CommitOptions::default()
        };
        self.commit_with(next, writes, ctx, Some("history_restore"), title, options)
    }

    /// Steps 2-9 of the pipeline for a computed next state.
    fn commit(
        &mut self,
        next: TomlStore,
        writes: Vec<(String, Option<String>)>,
        dry_run: bool,
        ctx: &CallCtx,
        tool: Option<&str>,
        title: String,
    ) -> Result<MutationOut, ApiError> {
        let options = CommitOptions {
            dry_run,
            ..CommitOptions::default()
        };
        self.commit_with(next, writes, ctx, tool, title, options)
    }

    /// [`Session::commit`], and how to write it. Several files, or one the
    /// caller marks, are written all or none ([`crate::journal`]); a file
    /// another program changed meanwhile is reported by
    /// [`Session::take_conflicts`]. Custom parts come along with their rows
    /// ([`parts`]).
    pub(crate) fn commit_with(
        &mut self,
        mut next: TomlStore,
        mut writes: Vec<(String, Option<String>)>,
        ctx: &CallCtx,
        tool: Option<&str>,
        title: String,
        options: CommitOptions,
    ) -> Result<MutationOut, ApiError> {
        let CommitOptions {
            dry_run,
            solids,
            journal,
            same,
            kind,
            parts: rules,
            edited,
            copied_after,
        } = options;
        let mut model = self.evaluate(&next, &EvalOptions::default());
        let mut warnings =
            self.settle_parts(&mut next, &mut writes, &mut model, &rules, dry_run)?;
        // A restore is how a broken file is mended.
        let restores = rules == parts::PartRules::Restore;
        if !restores {
            self.refuse_unread(&writes)?;
        }
        let journal = journal || writes.iter().any(|(p, _)| parts::is_part_file(p));
        let files: Vec<FileChange> = writes
            .iter()
            .map(|(p, t)| FileChange {
                path: p.clone(),
                status: match (t, self.known.contains_key(p)) {
                    (None, _) => FileStatus::D,
                    (Some(_), true) => FileStatus::M,
                    (Some(_), false) => FileStatus::A,
                },
            })
            .collect();
        let mut next_known = self.known.clone();
        for (p, t) in &writes {
            match t {
                Some(t) => next_known.insert(p.clone(), t.clone()),
                None => next_known.remove(p),
            };
        }
        let solids = solids && dry_run;
        let waits = solids || Self::waits_for_solids(ctx.origin, tool);
        if rules == parts::PartRules::Edit && waits {
            self.wait_for_solids(|s| s.solids(&model, &next_known, &AskedOpenings::default()))?;
        }
        if dry_run || (writes.is_empty() && !same) {
            let report = self.check(&model, &next_known);
            let delta = self.delta(&self.report, &report, None);
            return Ok(MutationOut {
                step: None,
                model_hash: model.model_hash.clone(),
                dry_run,
                files: if dry_run { files } else { Vec::new() },
                delta,
                warnings,
                solids: report.solids.filter(|_| solids).map(Box::new),
                diagnostics: solids.then_some(report.diagnostics),
            });
        }
        self.require_writable()?;
        if let Some((bad, _)) = writes.iter().find(|(p, _)| !layout::is_safe_rel(p)) {
            return Err(err(
                ApiErrorCode::InvalidInput,
                format!("`{bad}` is outside the project; nothing written"),
            ));
        }
        if self.unfinished {
            // `next` was made from the state before the commit that is only
            // now finished.
            self.sync(Origin::Watcher, None)?;
            return Err(with_hint(
                err(
                    ApiErrorCode::Conflict,
                    "an interrupted change was finished first; nothing of this one is written",
                ),
                "look at history_list and the model, then try again",
            ));
        }
        if writes.is_empty() {
            warnings.push(
                "no file is changed: what that version has otherwise, the engine works out again"
                    .to_owned(),
            );
        }
        warnings.extend(self.copy_before_turn(ctx));
        warnings.extend(self.keep_unrecorded(&writes, restores)?);
        let met = self.conflicts.len();
        let done = StepWords {
            tool,
            title,
            same,
            kind,
            parts: parts::steps(
                Some(End {
                    store: &self.store,
                    model: &self.model,
                }),
                End {
                    store: &next,
                    model: &model,
                },
                &self.library,
                edited,
            ),
            copied_after,
        };
        let (before, step) = if journal || writes.len() > 1 {
            let (report, step) =
                self.write_journaled(&writes, &next_known, &model, |s, report| {
                    s.step_meta(&model, report, ctx, done)
                })?;
            self.store = next;
            self.known.replace(next_known);
            self.model = model;
            (std::mem::replace(&mut self.report, report), step)
        } else {
            for (p, t) in &writes {
                let abs = self.root.join(p);
                match t {
                    Some(t) => {
                        fsutil::write_atomic(&abs, &text::bytes(t)).map_err(|e| io_err(p, e))?;
                        self.own_writes.insert(p.clone(), Some(blake3_hex(t)));
                    }
                    None => {
                        fsutil::remove_if_exists(&abs).map_err(|e| io_err(p, e))?;
                        self.own_writes.insert(p.clone(), None);
                    }
                }
                // A file we wrote is good again.
                self.external.remove(p);
            }
            self.store = next;
            self.known.replace(next_known);
            self.model = model;
            let report = self.check(&self.model, &self.known);
            let before = std::mem::replace(&mut self.report, report);
            (before, self.record_step(ctx, done)?)
        };
        if writes.iter().any(|(p, _)| p == PART_LOCK) {
            self.lock_on_disk = None;
        }
        warnings.extend(self.conflicts.iter().skip(met).map(in_words));
        self.limit_worker();
        let step_ref = step.as_ref().map(|s| format!("step:{}", s.seq));
        let delta = self.delta(&before, &self.report, step_ref.clone());
        self.emit(SessionEvent {
            uris: if step.is_some() {
                MUTATION_URIS.to_vec()
            } else {
                vec![URI_MODEL, URI_CHECK, URI_FILES]
            },
            origin: ctx.origin,
            step,
        });
        Ok(MutationOut {
            step: step_ref,
            model_hash: self.model.model_hash.clone(),
            dry_run: false,
            files,
            delta,
            warnings,
            solids: None,
            diagnostics: None,
        })
    }

    /// Refuses to write a file whose text on disk the session has not taken in:
    /// one that does not parse, or that waits for one that does not. What the
    /// command was worked out from is not what somebody typed there. The part
    /// lock is nobody's typing: one that does not parse is made again.
    fn refuse_unread(&self, writes: &[(String, Option<String>)]) -> Result<(), ApiError> {
        for (p, _) in writes {
            if p != PART_LOCK && self.external.contains_key(p) {
                return Err(self.has_errors(p, "it cannot be changed; nothing is written"));
            }
            if self.held_back.contains(p) {
                let broken: Vec<String> = self.external.keys().map(|b| format!("`{b}`")).collect();
                let broken = broken.join(", ");
                return Err(with_hint(
                    err(
                        ApiErrorCode::Conflict,
                        format!(
                            "`{p}` was changed on disk and is not read yet, because {broken} has errors; nothing is written"
                        ),
                    ),
                    format!(
                        "mend {broken} first (project_validate lists what is wrong and where), then read the project again"
                    ),
                ));
            }
        }
        Ok(())
    }

    /// The error about a file on disk that does not parse. `so`: what follows.
    fn has_errors(&self, path: &str, so: &str) -> ApiError {
        let mut e = with_hint(
            err(
                ApiErrorCode::InvalidInput,
                format!("{path} has errors, so {so}"),
            ),
            "mend the file; project_validate lists what is wrong and where",
        );
        e.diagnostics = self.external.get(path).cloned().unwrap_or_default();
        e
    }

    /// Copies what is about to be replaced and is in no step of the history: text
    /// that does not parse, that waits for such a file ([`Session::held_back`]),
    /// or that was read when the project was opened beside one. An edit goes on
    /// from the text it changes and its step has that; a restore (`restores`) and
    /// a removal do not. Says where each copy is.
    fn keep_unrecorded(
        &self,
        writes: &[(String, Option<String>)],
        restores: bool,
    ) -> Result<Vec<String>, ApiError> {
        let now = clock::now().1;
        let goes = |p: &str, t: &Option<String>| {
            let typed = p != PART_LOCK && (restores || t.is_none());
            typed || self.external.contains_key(p)
        };
        let head = match &self.history {
            Some(h) if writes.iter().any(|(p, t)| goes(p, t)) => {
                h.head_snapshot().map_err(history_err)?
            }
            _ => Snapshot::new(),
        };
        let mut out = Vec::new();
        for (p, t) in writes.iter().filter(|(p, t)| goes(p, t)) {
            let broken = self.external.contains_key(p);
            if !broken && !self.held_back.contains(p) && self.known.get(p) == head.get(p) {
                continue;
            }
            let what = match broken {
                true => "had errors",
                false => "was changed by hand, which no step of the history has,",
            };
            let goes = match t {
                Some(_) => "replaced",
                None => "removed",
            };
            let kept = journal::keep_found(&self.root, p, &now).map_err(journal_err)?;
            out.extend(kept.map(|copy| {
                format!("{p} {what} and is {goes}; what was in it is kept in `{copy}`")
            }));
        }
        Ok(out)
    }

    /// Writes `writes` all or none and records the step. The report and the
    /// step are made first: from the journal on, a crash must leave
    /// everything the step needs on disk.
    fn write_journaled(
        &mut self,
        writes: &[(String, Option<String>)],
        next_known: &Snapshot,
        model: &EvaluatedModel,
        meta: impl FnOnce(&Session, &CheckReport) -> StepMeta,
    ) -> Result<(CheckReport, Option<rw_api::HistoryStep>), ApiError> {
        let changes: Vec<journal::Change> = writes
            .iter()
            .map(|(p, t)| journal::Change {
                path: p.clone(),
                held: self.held(p),
                text: t.clone(),
            })
            .collect();
        // A file we write is good again.
        let (external, held_back) = (self.external.clone(), self.held_back.clone());
        for (p, _) in writes {
            self.external.remove(p);
            self.held_back.remove(p);
        }
        let report = self.check(model, next_known);
        let mut meta = meta(self, &report);
        let (files, unread) = self.to_record(next_known);
        meta.unread = unread;
        let history = self.require_writable()?;
        match journal::commit(&self.root, history, &changes, &files, &meta) {
            Ok(done) => {
                for (p, t) in writes {
                    self.own_writes
                        .insert(p.clone(), t.as_deref().map(blake3_hex));
                }
                self.note_conflicts(done.conflicts);
                Ok((report, done.step))
            }
            Err(journal::Failed::Before(e)) => {
                (self.external, self.held_back) = (external, held_back);
                Err(journal_err(e))
            }
            Err(journal::Failed::After(e)) => {
                (self.external, self.held_back) = (external, held_back);
                self.unfinished = true;
                self.disk_stamp = None;
                let mut e = with_hint(
                    journal_err(e),
                    "the change is kept and is finished by the next command or when the project opens; look at history_list before trying it again",
                );
                e.outcome = Some(ErrorOutcome::Unknown);
                Err(e)
            }
        }
    }

    /// Hash of what a commit may replace at `path`: the text the session
    /// knows is there, so an edit it has not seen yet is not taken for it.
    /// A file it has seen and not taken in counts as it is now, so that a
    /// restore can replace it ([`Session::keep_unrecorded`] has copied it).
    fn held(&self, path: &str) -> Option<String> {
        if (self.external.contains_key(path) || self.held_back.contains(path))
            && let Ok(b) = std::fs::read(self.root.join(path))
        {
            return Some(journal::content_hash(&b));
        }
        let known = self.known_on_disk(path);
        known.map(|k| journal::content_hash(&text::bytes(k)))
    }

    /// Finishes a commit that failed after its journal was written. The
    /// caller reads the disk next, which takes its files in; the step is
    /// recorded here, so that adds none.
    fn finish_journal(&mut self) -> Result<(), ApiError> {
        let history = self.require_writable()?;
        let done = journal::recover(&self.root, history, &clock::now().1).map_err(journal_err)?;
        self.unfinished = false;
        self.note_conflicts(done.conflicts);
        if let Some(step) = done.step {
            self.emit(SessionEvent {
                uris: vec![URI_HISTORY],
                origin: step.origin,
                step: Some(step),
            });
        }
        Ok(())
    }

    fn step_meta(
        &self,
        model: &EvaluatedModel,
        report: &CheckReport,
        ctx: &CallCtx,
        done: StepWords<'_>,
    ) -> StepMeta {
        StepMeta {
            origin: ctx.origin,
            thread: ctx.thread.clone(),
            tool: done.tool.map(String::from),
            tool_call: ctx.tool_call.clone(),
            kind: done.kind,
            title: done.title,
            parts: done.parts,
            copied_after: done.copied_after,
            model_hash: model.model_hash.clone(),
            metrics: self.checker.metrics(report),
            unread: Vec::new(),
            same: done.same,
            time: clock::now(),
        }
    }

    fn record_step(
        &mut self,
        ctx: &CallCtx,
        done: StepWords<'_>,
    ) -> Result<Option<rw_api::HistoryStep>, ApiError> {
        let (Some(h), true) = (&self.history, self.writable) else {
            return Ok(None);
        };
        let mut meta = self.step_meta(&self.model, &self.report, ctx, done);
        let (files, unread) = self.to_record(&self.known);
        meta.unread = unread;
        h.record(&files, &meta).map_err(history_err)
    }

    /// What a step records when the session has `known`, and the files it cannot
    /// have. A file that does not parse is there all the same: the step has the
    /// text it last had, and where there is none says that it was there. It is
    /// not to look deleted.
    fn to_record<'a>(&self, known: &'a Snapshot) -> (Cow<'a, Snapshot>, Vec<String>) {
        let (mut files, mut unread) = (Cow::Borrowed(known), Vec::new());
        for p in self.external.keys().filter(|p| !known.contains_key(*p)) {
            match self.last_good.get(p) {
                Some(t) => {
                    files.to_mut().insert(p.clone(), t.clone());
                }
                None => unread.push(p.clone()),
            }
        }
        (files, unread)
    }

    // ---- external edits -----------------------------------------------------------

    /// What was done to the parts since the files were `was`, evaluated as
    /// `model`.
    fn steps_since(
        &self,
        was: Option<&TomlStore>,
        model: &EvaluatedModel,
    ) -> Vec<rw_api::PartStepRecord> {
        let was = was.map(|store| End { store, model });
        let now = End {
            store: &self.store,
            model: &self.model,
        };
        parts::steps(was, now, &self.library, None)
    }

    /// Makes the files just read from disk the project's state, and records it
    /// as `step`. The headers of the part lock follow the documents, here as in
    /// a commit: a part edited by hand is pending at once, in this evaluator
    /// and in every other that is given the files. The lock is written with the
    /// step; a session that cannot write keeps it to itself. `was`: the files
    /// before, where they are known.
    fn take_in(
        &mut self,
        step: Option<(&CallCtx, String)>,
        was: Option<&TomlStore>,
    ) -> Result<Option<rw_api::HistoryStep>, ApiError> {
        let mut store = std::mem::take(&mut self.store);
        self.give_files(&mut store);
        self.store = store;
        self.take_limits();
        let lock = self.refreshed(&self.store);
        let Some(lock) = lock else {
            let model = self.evaluate(&self.store, &EvalOptions::default());
            let old = std::mem::replace(&mut self.model, model);
            self.report = self.check(&self.model, &self.known);
            return match step {
                Some((ctx, title)) => {
                    let parts = self.steps_since(was, &old);
                    self.record_step(ctx, StepWords::by_hand(title, parts))
                }
                None => Ok(None),
            };
        };
        let on_disk = self.known.get(PART_LOCK).cloned();
        self.store.set_lock(lock);
        let text = self.store.text(PART_LOCK);
        let mut known = self.known.clone();
        match &text {
            Some(t) => known.insert(PART_LOCK.to_owned(), t.clone()),
            None => known.remove(PART_LOCK),
        };
        let model = self.evaluate(&self.store, &EvalOptions::default());
        let old = std::mem::replace(&mut self.model, model);
        if let (Some((ctx, title)), true) = (step, self.writable) {
            // `held` is asked for the text on disk, so `known` is set after.
            let model = self.model.clone();
            let writes = [(PART_LOCK.to_owned(), text)];
            let parts = self.steps_since(was, &old);
            let written = self.write_journaled(&writes, &known, &model, |s, report| {
                s.step_meta(&model, report, ctx, StepWords::by_hand(title, parts))
            });
            return match written {
                Ok((report, step)) => {
                    self.known.replace(known);
                    self.report = report;
                    Ok(step)
                }
                Err(e) => {
                    self.lock_on_disk = Some(on_disk);
                    self.known.replace(known);
                    self.report = self.check(&self.model, &self.known);
                    Err(e)
                }
            };
        }
        self.lock_on_disk = Some(on_disk);
        self.known.replace(known);
        self.report = self.check(&self.model, &self.known);
        Ok(None)
    }

    /// Re-reads the project and applies external edits (edits made while no
    /// owner ran, tests). Unchanged content (own writes, replayed events,
    /// touches) is a no-op; a file that does not parse keeps the last good
    /// model (`RW-E001`).
    pub fn sync_from_disk(&mut self, origin: Origin) -> Result<SyncOutcome, ApiError> {
        self.sync(origin, None).map(|(o, _)| o)
    }

    /// [`Session::sync_from_disk`] for the watcher. While a changed file was
    /// modified less than `quiet` ago nothing is applied: it may be mid-write
    /// (an in-place save truncates, then writes, and a read in between sees
    /// an empty file that parses), and a debounced batch for another path or
    /// an older event can read it at that moment. Returns, with the outcome,
    /// how long until the youngest such file has been quiet for `quiet`
    /// (`None`: nothing was held back), so the watcher can sync again then.
    pub fn sync_settled(
        &mut self,
        origin: Origin,
        quiet: Duration,
    ) -> Result<(SyncOutcome, Option<Duration>), ApiError> {
        self.sync(origin, Some(quiet))
    }

    fn sync(
        &mut self,
        origin: Origin,
        quiet: Option<Duration>,
    ) -> Result<(SyncOutcome, Option<Duration>), ApiError> {
        if self.unfinished {
            self.finish_journal()?;
        }
        let disk =
            layout::read_project(&self.root).map_err(|e| io_err("reading the project", e))?;
        let lib_hashes = lib_hash_map(&disk.lib);
        let lib_changed = lib_hashes != self.lib_hashes;

        // Own-write records are consumed by the first read of the disk after
        // the write: this read is the echo (or a later edit). Keeping them
        // would hide an editor undo back to tool-written content forever.
        let own_writes = std::mem::take(&mut self.own_writes);
        let mut changed: Vec<(String, Option<String>)> = Vec::new();
        for (p, t) in &disk.sources {
            if self.known_on_disk(p) == Some(t) {
                continue;
            }
            if own_writes.get(p) == Some(&Some(blake3_hex(t))) {
                continue;
            }
            changed.push((p.clone(), Some(t.clone())));
        }
        for p in self.known.keys() {
            if !disk.sources.contains_key(p)
                && self.known_on_disk(p).is_some()
                && own_writes.get(p) != Some(&None)
            {
                changed.push((p.clone(), None));
            }
        }
        // While a changed source was modified within `quiet`, the tree may
        // still be being written: apply nothing yet, and keep the own-write
        // records for the next read. The mtime is read after the text and the
        // clock after the mtime, so a text read mid-write has a recent mtime.
        if let Some(quiet) = quiet {
            let young = changed
                .iter()
                .filter_map(|(p, t)| {
                    t.as_ref()?;
                    let mtime = std::fs::metadata(self.root.join(p)).ok()?.modified().ok()?;
                    let age = match std::time::SystemTime::now().duration_since(mtime) {
                        Ok(age) => age,
                        // Slightly ahead (a clock step) is recent; far ahead
                        // (a skewed clock) would never settle, so it is not.
                        Err(e) if e.duration() < quiet => Duration::ZERO,
                        Err(_) => return None,
                    };
                    (age < quiet).then(|| quiet - age)
                })
                .max();
            if young.is_some() {
                self.own_writes = own_writes;
                return Ok((SyncOutcome::Unchanged, young));
            }
        }
        // A broken file restored to its last good text (or deleted) clears.
        let mut cleared = false;
        let broken: Vec<String> = self.external.keys().cloned().collect();
        for p in broken {
            let on_disk = disk.sources.get(&p);
            if on_disk == self.known_on_disk(&p) || on_disk.is_none() {
                self.external.remove(&p);
                cleared = true;
            }
        }
        self.last_good.retain(|p, _| self.external.contains_key(p));
        // A lock that was held back by such a file, or still speaks of it.
        let lock_behind = cleared
            && self.external.is_empty()
            && (self.refreshed(&self.store).is_some()
                || (self.writable && self.lock_on_disk.is_some()));
        if changed.is_empty() {
            self.held_back.clear();
        }
        if changed.is_empty() && !lib_changed && !lock_behind {
            if cleared {
                self.report = self.check(&self.model, &self.known);
                self.emit(SessionEvent {
                    uris: vec![URI_CHECK],
                    origin,
                    step: None,
                });
            }
            return Ok((SyncOutcome::Unchanged, None));
        }

        let mut next = self.store.clone();
        let mut next_known = self.known.clone();
        let mut failed: BTreeMap<String, Vec<Diagnostic>> = BTreeMap::new();
        for (p, t) in &changed {
            match t {
                Some(t) => match next.insert(p.clone(), t) {
                    Ok(()) => {
                        next_known.insert(p.clone(), t.clone());
                    }
                    Err(ds) => {
                        failed.insert(p.clone(), annotate(p, ds));
                    }
                },
                None => {
                    next.remove(p);
                    next_known.remove(p);
                }
            }
        }
        if !failed.is_empty() {
            let diags: Vec<Diagnostic> = failed.values().flatten().cloned().collect();
            let good = changed.iter().filter(|(p, _)| !failed.contains_key(p));
            self.held_back = good.map(|(p, _)| p.clone()).collect();
            let before = self.external.clone();
            self.external.extend(failed);
            if before != self.external || cleared {
                self.report = self.check(&self.model, &self.known);
                self.emit(SessionEvent {
                    uris: vec![URI_CHECK],
                    origin,
                    step: None,
                });
            }
            return Ok((SyncOutcome::ParseError(diags), None));
        }
        self.held_back.clear();
        for (p, _) in &changed {
            self.external.remove(p);
        }
        if lib_changed {
            self.library
                .replace(Library::load(&disk.lib, manifest_lib(next.sources())));
            self.lib_hashes = lib_hashes;
        } else if changed
            .iter()
            .any(|(p, _)| p == layout::MANIFEST || p == layout::MANIFEST_JSON)
        {
            // The recorded hashes may have changed.
            self.library
                .replace(Library::load(&disk.lib, manifest_lib(next.sources())));
        }
        if let Some(lock) = self.lock_on_disk.take()
            && !changed.iter().any(|(p, _)| p == PART_LOCK)
        {
            // From the files as they are on disk; what the lock lacks is
            // found below. It parsed when it was read.
            match lock {
                Some(t) if next.insert(PART_LOCK, &t).is_ok() => {
                    next_known.insert(PART_LOCK.to_owned(), t);
                }
                _ => {
                    next.remove(PART_LOCK);
                    next_known.remove(PART_LOCK);
                }
            }
        }
        let was = std::mem::replace(&mut self.store, next);
        self.known.replace(next_known);
        let names: Vec<&str> = changed.iter().map(|(p, _)| p.as_str()).collect();
        let title = if names.is_empty() && lock_behind {
            format!("Edited {PART_LOCK}")
        } else if names.is_empty() {
            "Library change".to_string()
        } else {
            format!("Edited {}", names.join(", "))
        };
        let ctx = CallCtx {
            origin,
            thread: None,
            turn: None,
            tool_call: None,
            label: None,
        };
        let step = self.take_in(Some((&ctx, title)), Some(&was))?;
        self.emit(SessionEvent {
            uris: if step.is_some() {
                MUTATION_URIS.to_vec()
            } else {
                vec![URI_MODEL, URI_CHECK, URI_FILES]
            },
            origin,
            step: step.clone(),
        });
        Ok((SyncOutcome::Applied(step.map(Box::new)), None))
    }

    /// Records the sha256 of every library file in `rocketwright.toml
    /// [lib.sha256]` (a normal mutation).
    pub fn lib_record(&mut self, ctx: &CallCtx, dry_run: bool) -> Result<MutationOut, ApiError> {
        let disk =
            layout::read_project(&self.root).map_err(|e| io_err("reading the project", e))?;
        let hashes = lib_hash_map(&disk.lib);
        let mut lib = manifest_lib(self.store.sources())
            .cloned()
            .unwrap_or_default();
        lib.sha256 = hashes;
        let value =
            serde_json::to_value(&lib).map_err(|e| err(ApiErrorCode::Internal, e.to_string()))?;
        let ops = [PatchOp::Add {
            path: "/project/lib".into(),
            value,
        }];
        let out = self.patch(
            &ops,
            dry_run,
            ctx,
            "lib_record",
            "Record library hashes".into(),
        )?;
        if !dry_run {
            self.library
                .replace(Library::load(&disk.lib, manifest_lib(self.store.sources())));
            self.lib_hashes = lib_hash_map(&disk.lib);
            // A font that is used from now on changes what a part is made from.
            self.take_in(Some((ctx, "Record library hashes".into())), None)?;
        }
        Ok(out)
    }

    // ---- history ------------------------------------------------------------------

    /// `history_list` for a caller who reads the list: what each step did to
    /// the parts is in `history_show`. The resource has all of it.
    fn history_list_short(&self, i: &HistoryListIn) -> Result<HistoryListOut, ApiError> {
        let mut out = self.history_list(i)?;
        for s in &mut out.steps {
            s.parts.clear();
        }
        Ok(out)
    }

    fn history_list(&self, i: &HistoryListIn) -> Result<HistoryListOut, ApiError> {
        let Some(h) = &self.history else {
            return Ok(HistoryListOut {
                steps: Vec::new(),
                revisions: Vec::new(),
            });
        };
        let mut steps = h.steps().map_err(history_err)?;
        if let Some(t) = &i.thread {
            steps.retain(|s| {
                s.thread.as_deref() == Some(t.as_str())
                    || (s.thread.is_none()
                        && serde_json::to_value(s.origin)
                            .ok()
                            .and_then(|v| v.as_str().map(String::from))
                            .as_deref()
                            == Some(t.as_str()))
            });
        }
        if let Some(b) = i.before {
            steps.retain(|s| s.seq < b);
        }
        if let Some(n) = i.limit {
            let n = n as usize;
            if steps.len() > n {
                steps.drain(..steps.len() - n);
            }
        }
        Ok(HistoryListOut {
            steps,
            revisions: h.revisions().map_err(history_err)?,
        })
    }

    fn history_show(&self, version: &str) -> Result<HistoryShowOut, ApiError> {
        let h = self
            .history
            .as_ref()
            .ok_or_else(|| err(ApiErrorCode::NotFound, "the project has no history yet"))?;
        let id = h.resolve(version).map_err(history_err)?;
        let step = h.step(id).map_err(history_err)?;
        let b = h.snapshot(id).map_err(history_err)?;
        let (a, a_name) = match &step.prev {
            Some(p) => {
                let pid = gix::ObjectId::from_hex(p.as_bytes())
                    .map_err(|e| err(ApiErrorCode::Internal, e.to_string()))?;
                (
                    h.snapshot(pid).map_err(history_err)?,
                    format!("step:{}", step.seq.saturating_sub(1)),
                )
            }
            None => (Snapshot::new(), "empty".to_string()),
        };
        let diff = model_diff(
            &a_name,
            &value_of(&a),
            &format!("step:{}", step.seq),
            &value_of(&b),
        );
        Ok(HistoryShowOut { step, diff })
    }

    fn model_diff(&self, a: &str, b: &str) -> Result<ModelDiff, ApiError> {
        let (sa, _) = self.store_at(a)?;
        let (sb, _) = self.store_at(b)?;
        Ok(model_diff(
            a,
            &ModelValue::from_sources(sa.sources()).0,
            b,
            &ModelValue::from_sources(sb.sources()).0,
        ))
    }

    fn history_compare(&self, a: &str, b: &str, breakdown: bool) -> Result<CompareOut, ApiError> {
        let (sa, ka) = self.store_at(a)?;
        let (sb, kb) = self.store_at(b)?;
        let model = model_diff(
            a,
            &ModelValue::from_sources(sa.sources()).0,
            b,
            &ModelValue::from_sources(sb.sources()).0,
        );
        let (ea, eb) = (
            self.evaluate(&sa, &EvalOptions::default()),
            self.evaluate(&sb, &EvalOptions::default()),
        );
        let mut metrics = Vec::new();
        // Two runs: their flights first, then the static metrics of their models.
        if let (Some(ra), Some(rb)) = (self.run_of(a), self.run_of(b))
            && let (Ok(x), Ok(y)) = (
                self.runs().summary(&ra.sim, &ra.run_id),
                self.runs().summary(&rb.sim, &rb.run_id),
            )
        {
            metrics.extend(summary_rows(&x, &y));
        }
        let (ca, cb) = (self.check(&ea, &ka), self.check(&eb, &kb));
        metrics.extend(report_rows(&ca, &cb));
        Ok(CompareOut {
            a: a.to_string(),
            b: b.to_string(),
            model,
            metrics,
            marks: component_marks(&ea, &eb),
            breakdown: if breakdown {
                breakdown_rows(&ca, &cb)
            } else {
                Vec::new()
            },
            visual: None,
        })
    }

    /// The run a `run:<ref>` / `rw:run/<ref>` version names.
    fn run_of(&self, version: &str) -> Option<rw_api::RunManifest> {
        let v = version.trim();
        let r = v
            .strip_prefix("run:")
            .or_else(|| v.strip_prefix("rw:run/"))?;
        self.runs().find(r)
    }

    /// The history version a run's model was recorded at: the latest step
    /// with the run's model hash (up to the step current when it ran), else
    /// `live` when the current model is the run's.
    fn version_of_run(&self, version: &str) -> Result<String, ApiError> {
        let m = self.run_of(version).ok_or_else(|| {
            with_hint(
                err(ApiErrorCode::NotFound, format!("unknown run `{version}`")),
                "list runs with `rw sim --list` or `run_list`",
            )
        })?;
        let steps = match &self.history {
            Some(h) => h.steps().map_err(history_err)?,
            None => Vec::new(),
        };
        let upto = m.step.unwrap_or(u32::MAX);
        if let Some(s) = steps
            .iter()
            .rev()
            .find(|s| s.seq <= upto && s.model_hash == m.model_hash)
            .or_else(|| steps.iter().rev().find(|s| s.model_hash == m.model_hash))
        {
            return Ok(format!("step:{}", s.seq));
        }
        if m.model_hash == self.model.model_hash {
            return Ok("live".into());
        }
        Err(with_hint(
            err(
                ApiErrorCode::NotFound,
                format!("run `{}`'s model is not in the history", m.run_id),
            ),
            "compare the run's step instead (`rw history log`)",
        ))
    }

    /// The model at `version` evaluated in `config` (default: the project
    /// default) and its static check report (`rw render --compare`).
    pub fn evaluated_at(
        &self,
        version: &str,
        config: Option<&str>,
    ) -> Result<(EvaluatedModel, CheckReport), ApiError> {
        let (store, known) = self.store_at(version)?;
        let opts = EvalOptions {
            config: config.map(String::from),
            ..EvalOptions::default()
        };
        let m = self.evaluate(&store, &opts);
        let r = self.check(&m, &known);
        Ok((m, r))
    }

    fn history_tag(
        &mut self,
        name: &str,
        version: Option<&str>,
        number: Option<u32>,
        ctx: &CallCtx,
    ) -> Result<rw_api::Revision, ApiError> {
        let h = self.require_writable()?;
        let r = h
            .tag(name, version, number, &clock::now())
            .map_err(history_err)?;
        self.emit(SessionEvent {
            uris: vec![URI_HISTORY],
            origin: ctx.origin,
            step: None,
        });
        Ok(r)
    }
}

fn annotate(path: &str, ds: Vec<Diagnostic>) -> Vec<Diagnostic> {
    ds.into_iter()
        .map(|mut d| {
            d.file.get_or_insert_with(|| path.to_string());
            d
        })
        .collect()
}

fn lib_hash_map(lib: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, String> {
    lib.iter()
        .map(|(p, b)| (p.clone(), sha256_hex(b)))
        .collect()
}

fn ops_title(ops: &[PatchOp]) -> String {
    let path = |op: &PatchOp| match op {
        PatchOp::Add { path, .. }
        | PatchOp::Remove { path }
        | PatchOp::Replace { path, .. }
        | PatchOp::Move { path, .. }
        | PatchOp::Copy { path, .. }
        | PatchOp::Test { path, .. } => path.clone(),
    };
    let edits: Vec<&PatchOp> = ops
        .iter()
        .filter(|o| !matches!(o, PatchOp::Test { .. }))
        .collect();
    match edits.as_slice() {
        [] => "Check".into(),
        [one] => {
            let verb = match one {
                PatchOp::Add { .. } => "Set",
                PatchOp::Remove { .. } => "Remove",
                PatchOp::Replace { .. } => "Set",
                PatchOp::Move { .. } => "Move",
                PatchOp::Copy { .. } => "Copy",
                PatchOp::Test { .. } => "Check",
            };
            format!("{verb} {}", path(one))
        }
        many => format!("{} edits", many.len()),
    }
}

fn output_json(r: &Response) -> Result<Value, ApiError> {
    let v = serde_json::to_value(r).map_err(|e| err(ApiErrorCode::Internal, e.to_string()))?;
    Ok(v.get("output").cloned().unwrap_or(Value::Null))
}

/// The id-keyed model value of a snapshot (unparseable files skipped).
fn value_of(snap: &Snapshot) -> Value {
    let mut store = TomlStore::new();
    for (p, t) in snap {
        let _ = store.insert(p.clone(), t);
    }
    ModelValue::from_sources(store.sources()).0
}

mod catch_up;
mod cfd_cmd;
mod coedit;
mod edition;
mod engine_cmd;
mod import;
pub(crate) mod interop_cmd;
pub mod parts;
mod phases;
mod runs_cmd;
mod visual_cmd;
pub use interop_cmd::export_file_shared;
pub use parts::{
    EditInfo, PartFiller, PartPicture, PartState, Preflight, RocketLook, RocketPicture, Scene,
    asked_for_something_else, builds_parts, component_faces_shared, component_outlines_shared,
    edit_part_shared, execute_answered, execute_json_shared, execute_shared, fill_parts_shared,
    part_help, part_picture_shared, part_preview_shared, part_sketch_shared, rocket_look_shared,
};
pub use runs_cmd::{OR_STATIC_KEYS, schema_get};

#[cfg(test)]
mod journal_tests;
#[cfg(test)]
mod part_tests;
#[cfg(test)]
mod tests;
