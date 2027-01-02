//! A commit of several files that happens whole or not at all, also when the
//! process dies in the middle.
//!
//! 1. Every new text is **staged**: written and synced to a hidden file
//!    beside its target.
//! 2. The **journal** ([`JOURNAL`]) is written atomically. That is the commit
//!    point: before it nothing has changed, after it the commit is finished,
//!    by this process or by the next one that opens the project.
//! 3. Each target is replaced (temp file and rename) or removed.
//! 4. The history step is recorded and synced.
//! 5. The journal is removed, then the staged files.
//!
//! The staged files stay until the step is on disk, so the committed text can
//! be recorded whatever happens to the targets meanwhile.
//!
//! **Text from outside is never lost.** Editors and checkouts do not take the
//! project lock, so each target is read just before it is touched. When it
//! holds neither what the journal expects nor the new text, somebody else
//! wrote it: a copy goes to [`CONFLICTS`], the target is left alone, and the
//! step still records the committed text. The next look at the disk then
//! finds the outside text and records it after that step, as any external
//! edit. What remains is the instant between the read and the rename, which
//! every save by rename has.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use rw_api::{HistoryStep, Origin, PartStepRecord, StepMetrics};
use serde::{Deserialize, Serialize};

use crate::history::{History, HistoryError, Snapshot, StepMeta};
use crate::{fsutil, layout, text};

/// The journal of a commit under way, relative to the project.
pub const JOURNAL: &str = ".rw/journal.json";
/// Where outside text a commit met is copied:
/// `<CONFLICTS>/<time>/<path in the project>`.
pub const CONFLICTS: &str = ".rw/conflicts";

/// A journal of another version is not read.
const VERSION: u32 = 1;
/// How deep the search for leftover staged files goes, as the source walk.
const SWEEP_DEPTH: usize = 4;
/// How many conflict folders one second can have.
const CONFLICT_TRIES: u32 = 1000;

/// Text somebody else wrote to a file while a commit was replacing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictCopy {
    /// The project file, left as the outside writer made it.
    pub path: String,
    /// The copy of that text; `None` when a folder is in the file's place,
    /// which is left alone and has no text to copy.
    pub copy: Option<String>,
}

/// One file of a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    pub path: String,
    /// [`content_hash`] of what the file is known to hold (`None`: absent).
    pub held: Option<String>,
    /// The new text (`None`: remove the file).
    pub text: Option<String>,
}

/// A finished commit.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Finished {
    pub step: Option<HistoryStep>,
    pub conflicts: Vec<ConflictCopy>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum JournalError {
    #[error("{0}: {1}")]
    File(String, std::io::Error),
    #[error(transparent)]
    History(#[from] HistoryError),
}

/// Why a commit did not finish.
#[derive(Debug)]
pub(crate) enum Failed {
    /// Before the commit point: nothing changed, nothing is left behind.
    Before(JournalError),
    /// After it: the journal is on disk and [`recover`] finishes the commit.
    After(JournalError),
}

/// The hash the journal names contents by: blake3 of the bytes.
pub(crate) fn content_hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

// ---- the file -------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    version: u32,
    /// The head step when the commit began. A later head means the step is
    /// recorded.
    base: Option<String>,
    step: StepRecord,
    write: Vec<Write>,
    remove: Vec<Remove>,
    /// Files of the step that differ from `base` though this commit does not
    /// touch them (`None`: not in the step). Empty unless the session opened
    /// on a file that does not parse, when the outside edits are not recorded.
    other: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Write {
    path: String,
    held: Option<String>,
    staged: String,
    hash: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Remove {
    path: String,
    held: Option<String>,
}

/// [`StepMeta`] on disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StepRecord {
    origin: Origin,
    thread: Option<String>,
    tool: Option<String>,
    tool_call: Option<String>,
    kind: Option<String>,
    title: String,
    #[serde(default)]
    parts: Vec<PartStepRecord>,
    #[serde(default)]
    copied_after: Option<u32>,
    model_hash: String,
    metrics: MetricBits,
    #[serde(default)]
    unread: Vec<String>,
    #[serde(default)]
    same: bool,
    time: (i64, String),
}

/// Metrics as the bits of each number: reading a decimal back may miss the
/// last bit, and the step must be the one the commit would have recorded.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct MetricBits {
    stability_liftoff: Option<u64>,
    mass_liftoff: Option<u64>,
    apogee_m: Option<u64>,
}

impl From<&StepMeta> for StepRecord {
    fn from(m: &StepMeta) -> Self {
        let StepMeta {
            origin,
            thread,
            tool,
            tool_call,
            kind,
            title,
            parts,
            copied_after,
            model_hash,
            metrics:
                StepMetrics {
                    stability_liftoff,
                    mass_liftoff,
                    apogee_m,
                },
            unread,
            same,
            time,
        } = m.clone();
        StepRecord {
            origin,
            thread,
            tool,
            tool_call,
            kind,
            title,
            parts,
            copied_after,
            model_hash,
            metrics: MetricBits {
                stability_liftoff: stability_liftoff.map(f64::to_bits),
                mass_liftoff: mass_liftoff.map(f64::to_bits),
                apogee_m: apogee_m.map(f64::to_bits),
            },
            unread,
            same,
            time,
        }
    }
}

impl From<StepRecord> for StepMeta {
    fn from(r: StepRecord) -> Self {
        StepMeta {
            origin: r.origin,
            thread: r.thread,
            tool: r.tool,
            tool_call: r.tool_call,
            kind: r.kind,
            title: r.title,
            parts: r.parts,
            copied_after: r.copied_after,
            model_hash: r.model_hash,
            metrics: StepMetrics {
                stability_liftoff: r.metrics.stability_liftoff.map(f64::from_bits),
                mass_liftoff: r.metrics.mass_liftoff.map(f64::from_bits),
                apogee_m: r.metrics.apogee_m.map(f64::from_bits),
            },
            unread: r.unread,
            same: r.same,
            time: r.time,
        }
    }
}

impl Journal {
    /// The journal in `bytes`, if it is one a commit in this project can
    /// have written. A project may come from anywhere, and its journal acts
    /// when the project opens, so no path may lead out of it and nothing but
    /// a staged file may be named as one.
    fn parse(root: &Path, bytes: &[u8]) -> Option<Journal> {
        let j: Journal = serde_json::from_slice(bytes).ok()?;
        let staged_beside = |w: &Write| {
            let (dir, name) = split(&w.staged);
            dir == split(&w.path).0 && fsutil::is_stage_name(name)
        };
        let sound = j.version == VERSION
            && j.write.iter().all(staged_beside)
            && j.targets().all(|p| is_inside(root, p));
        sound.then_some(j)
    }

    fn targets(&self) -> impl Iterator<Item = &str> {
        let writes = self.write.iter().map(|w| w.path.as_str());
        writes.chain(self.remove.iter().map(|r| r.path.as_str()))
    }

    /// The staged texts, in the order of `write`; `None` when one is gone or
    /// is not what was staged.
    fn staged(&self, root: &Path) -> Result<Option<Vec<String>>, JournalError> {
        let mut out = Vec::new();
        for w in &self.write {
            let bytes = match std::fs::read(root.join(&w.staged)) {
                Ok(b) => b,
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(JournalError::File(w.staged.clone(), e)),
            };
            if content_hash(&bytes) != w.hash {
                return Ok(None);
            }
            out.push(text::decode(&bytes));
        }
        Ok(Some(out))
    }
}

/// A project path as folder and name.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// True when `path` is a plain project path whose folder is in the project,
/// links followed. The file itself may be a link: it is replaced, not
/// written through.
fn is_inside(root: &Path, path: &str) -> bool {
    let (dir, _) = split(path);
    layout::is_safe_rel(path)
        && (dir.is_empty() || layout::resolve_inside(root, Path::new(dir)).is_some())
}

/// The folder of `path`.
fn folder(root: &Path, path: &str) -> PathBuf {
    root.join(split(path).0)
}

fn at<T>(path: &str, r: std::io::Result<T>) -> Result<T, JournalError> {
    r.map_err(|e| JournalError::File(path.to_string(), e))
}

/// The files at step `base` (`None`: before the first).
fn base_files(history: &History, base: Option<gix::ObjectId>) -> Result<Snapshot, HistoryError> {
    base.map_or_else(|| Ok(Snapshot::new()), |id| history.snapshot(id))
}

// ---- commit ---------------------------------------------------------------------

/// Commits `changes` as one step. `files` is every file of the project after
/// it. The step's time also names the folder of any conflict copies.
pub(crate) fn commit(
    root: &Path,
    history: &History,
    changes: &[Change],
    files: &Snapshot,
    meta: &StepMeta,
) -> Result<Finished, Failed> {
    let mut staging = Staging::default();
    let journal = match prepare(root, history, changes, files, meta, &mut staging) {
        Ok(j) => j,
        Err(e) => {
            staging.undo();
            return Err(Failed::Before(e));
        }
    };
    let texts: Vec<&str> = changes.iter().filter_map(|c| c.text.as_deref()).collect();
    reached(Point::Journaled)
        .map_err(|e| JournalError::File(JOURNAL.into(), e))
        .and_then(|()| finish(root, history, &journal, &texts, files, meta, &meta.time.1))
        .map_err(Failed::After)
}

/// What [`prepare`] made, to take back when it fails.
#[derive(Default)]
struct Staging {
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl Staging {
    /// Makes `dir` and its missing parents.
    fn make_dir(&mut self, dir: &Path) -> std::io::Result<()> {
        let missing: Vec<&Path> = dir.ancestors().take_while(|d| !d.exists()).collect();
        for d in missing.into_iter().rev() {
            std::fs::create_dir(d)?;
            self.dirs.push(d.to_path_buf());
        }
        Ok(())
    }

    fn undo(self) {
        for f in self.files {
            let _ = std::fs::remove_file(f);
        }
        // Only an empty folder goes.
        for d in self.dirs.iter().rev() {
            let _ = std::fs::remove_dir(d);
        }
    }
}

/// Everything up to and including the commit point.
fn prepare(
    root: &Path,
    history: &History,
    changes: &[Change],
    files: &Snapshot,
    meta: &StepMeta,
    staging: &mut Staging,
) -> Result<Journal, JournalError> {
    let base = history.head()?;
    let before = base_files(history, base)?;
    let touched: BTreeSet<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    let other = files
        .keys()
        .chain(before.keys())
        .filter(|p| !touched.contains(p.as_str()) && files.get(*p) != before.get(*p))
        .map(|p| (p.clone(), files.get(p).cloned()))
        .collect();
    let mut journal = Journal {
        version: VERSION,
        base: base.map(|id| id.to_string()),
        step: meta.into(),
        write: Vec::new(),
        remove: Vec::new(),
        other,
    };
    for c in changes {
        if !is_inside(root, &c.path) {
            let e = std::io::Error::new(
                ErrorKind::InvalidInput,
                "its folder leads outside the project; nothing written",
            );
            return Err(JournalError::File(c.path.clone(), e));
        }
        let Some(text) = &c.text else {
            journal.remove.push(Remove {
                path: c.path.clone(),
                held: c.held.clone(),
            });
            continue;
        };
        let bytes = text::bytes(text);
        let (dir, _) = split(&c.path);
        at(&c.path, staging.make_dir(&folder(root, &c.path)))?;
        let file = at(&c.path, fsutil::stage(&root.join(&c.path), &bytes))?;
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        staging.files.push(file);
        journal.write.push(Write {
            path: c.path.clone(),
            held: c.held.clone(),
            staged: if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            },
            hash: content_hash(&bytes),
        });
    }
    sync_folders(root, journal.write.iter().map(|w| w.staged.as_str()));
    at(JOURNAL, reached(Point::Staged))?;
    let text = serde_json::to_vec(&journal)
        .map_err(|e| JournalError::File(JOURNAL.into(), std::io::Error::other(e)))?;
    at(JOURNAL, fsutil::write_atomic(&root.join(JOURNAL), &text))?;
    sync_folders(root, [JOURNAL]);
    Ok(journal)
}

fn sync_folders<'a>(root: &Path, paths: impl IntoIterator<Item = &'a str>) {
    let dirs: BTreeSet<PathBuf> = paths.into_iter().map(|p| folder(root, p)).collect();
    for d in dirs {
        fsutil::sync_dir(&d);
    }
}

/// Everything after the commit point. Safe to run again from the start.
fn finish(
    root: &Path,
    history: &History,
    journal: &Journal,
    texts: &[&str],
    files: &Snapshot,
    meta: &StepMeta,
    now: &str,
) -> Result<Finished, JournalError> {
    let mut conflicts = Vec::new();
    for (i, (w, text)) in journal.write.iter().zip(texts).enumerate() {
        let abs = root.join(&w.path);
        match at(&w.path, look(&abs))? {
            Found::File(b) if content_hash(&b) == w.hash => {}
            Found::File(b) if Some(content_hash(&b)) != w.held => {
                conflicts.push(keep_copy(root, &w.path, &b, now)?);
            }
            // As expected, or deleted from outside: no text to lose.
            Found::File(_) | Found::Nothing => {
                at(&w.path, fsutil::write_atomic(&abs, &text::bytes(text)))?;
            }
            Found::Folder => conflicts.push(ConflictCopy {
                path: w.path.clone(),
                copy: None,
            }),
        }
        at(&w.path, reached(Point::Placed(i)))?;
    }
    for r in &journal.remove {
        let abs = root.join(&r.path);
        match at(&r.path, look(&abs))? {
            Found::File(b) if Some(content_hash(&b)) != r.held => {
                conflicts.push(keep_copy(root, &r.path, &b, now)?);
            }
            Found::File(_) | Found::Nothing => at(&r.path, fsutil::remove_if_exists(&abs))?,
            // The file is gone; the folder is somebody else's.
            Found::Folder => {}
        }
    }
    at(JOURNAL, reached(Point::Removed))?;
    sync_folders(root, journal.targets());
    let step = history.record(files, meta)?;
    at(JOURNAL, reached(Point::Recorded))?;
    history.sync_head()?;
    at(JOURNAL, reached(Point::Durable))?;
    clear(root, journal)?;
    Ok(Finished { step, conflicts })
}

/// Removes the journal, then its staged files. In that order a crash between
/// leaves files [`recover`] sweeps up, not a journal it has to judge.
fn clear(root: &Path, journal: &Journal) -> Result<(), JournalError> {
    at(JOURNAL, fsutil::remove_if_exists(&root.join(JOURNAL)))?;
    sync_folders(root, [JOURNAL]);
    at(JOURNAL, reached(Point::Cleared))?;
    for w in &journal.write {
        let _ = fsutil::remove_if_exists(&root.join(&w.staged));
    }
    Ok(())
}

/// What is at a target now.
enum Found {
    Nothing,
    File(Vec<u8>),
    /// A folder at the path, or a file where one of its folders was.
    Folder,
}

fn look(path: &Path) -> std::io::Result<Found> {
    match std::fs::read(path) {
        Ok(b) => Ok(Found::File(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Found::Nothing),
        Err(e) if matches!(e.kind(), ErrorKind::IsADirectory | ErrorKind::NotADirectory) => {
            Ok(Found::Folder)
        }
        Err(e) => Err(e),
    }
}

/// Copies outside text to `.rw/conflicts/<now>/<path>`, or to `<now>-2` when
/// that holds other text already.
fn keep_copy(
    root: &Path,
    path: &str,
    bytes: &[u8],
    now: &str,
) -> Result<ConflictCopy, JournalError> {
    let stamp = now.replace(':', "");
    for n in 1..=CONFLICT_TRIES {
        let copy = match n {
            1 => format!("{CONFLICTS}/{stamp}/{path}"),
            n => format!("{CONFLICTS}/{stamp}-{n}/{path}"),
        };
        let abs = root.join(&copy);
        match at(&copy, look(&abs))? {
            Found::Nothing => at(&copy, fsutil::write_atomic(&abs, bytes))?,
            Found::File(b) if b == bytes => {}
            Found::File(_) | Found::Folder => continue,
        }
        return Ok(ConflictCopy {
            path: path.to_string(),
            copy: Some(copy),
        });
    }
    let e = std::io::Error::other("no name is free for a copy of the text found there");
    Err(JournalError::File(path.to_string(), e))
}

/// Copies what `path` holds now to [`CONFLICTS`], and says where the copy is.
/// `None`: there is no text.
pub(crate) fn keep_found(
    root: &Path,
    path: &str,
    now: &str,
) -> Result<Option<String>, JournalError> {
    match at(path, look(&root.join(path)))? {
        Found::File(b) => Ok(keep_copy(root, path, &b, now)?.copy),
        Found::Nothing | Found::Folder => Ok(None),
    }
}

// ---- recovery -------------------------------------------------------------------

/// Finishes the commit a journal on disk describes, with the step it would
/// have recorded, and removes what commits left behind. A journal that cannot
/// be read, or whose staged files are gone, is a commit that did not happen.
/// `now` (RFC 3339) names the folder of any conflict copies. The caller holds
/// the project lock.
pub(crate) fn recover(root: &Path, history: &History, now: &str) -> Result<Finished, JournalError> {
    let finished = match std::fs::read(root.join(JOURNAL)) {
        Ok(bytes) => resume(root, history, &bytes, now)?,
        Err(e) if e.kind() == ErrorKind::NotFound => Finished::default(),
        Err(e) => return Err(JournalError::File(JOURNAL.into(), e)),
    };
    sweep(root, 1);
    Ok(finished)
}

fn resume(
    root: &Path,
    history: &History,
    bytes: &[u8],
    now: &str,
) -> Result<Finished, JournalError> {
    let Some(journal) = Journal::parse(root, bytes) else {
        at(JOURNAL, fsutil::remove_if_exists(&root.join(JOURNAL)))?;
        return Ok(Finished::default());
    };
    let head = history.head()?;
    // Every other step waits for the journal, so a head that moved is this
    // commit's step: a file that differs now was changed after it.
    let recorded = head.map(|id| id.to_string()) != journal.base;
    let staged = if recorded {
        None
    } else {
        journal.staged(root)?
    };
    let Some(texts) = staged else {
        clear(root, &journal)?;
        return Ok(Finished::default());
    };
    let mut files = base_files(history, head)?;
    for (p, t) in &journal.other {
        match t {
            Some(t) => files.insert(p.clone(), t.clone()),
            None => files.remove(p),
        };
    }
    for r in &journal.remove {
        files.remove(&r.path);
    }
    for (w, t) in journal.write.iter().zip(&texts) {
        files.insert(w.path.clone(), t.clone());
    }
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let meta = StepMeta::from(journal.step.clone());
    finish(root, history, &journal, &texts, &files, &meta, now)
}

/// Removes staged files no journal names (a crash before the commit point).
/// Best effort: a leftover is hidden and harmless.
fn sweep(dir: &Path, depth: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_file() && fsutil::is_stage_name(&name) {
            let _ = std::fs::remove_file(e.path());
        } else if kind.is_dir() && !name.starts_with('.') && depth < SWEEP_DEPTH {
            sweep(&e.path(), depth + 1);
        }
    }
}

// ---- fault injection ------------------------------------------------------------

/// A boundary a crash can fall on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Point {
    /// Every text is staged; no journal yet.
    Staged,
    /// The journal is written.
    Journaled,
    /// The `n`th file is in place.
    Placed(usize),
    /// Every file is in place or removed.
    Removed,
    /// The step is in the history.
    Recorded,
    /// The step is synced; the journal is still there.
    Durable,
    /// The journal is gone; the staged files are still there.
    Cleared,
}

/// Tells a test the commit got to `point`. The test may change files there,
/// fail it, or end it as a crash does (a panic: no cleanup runs).
#[cfg(not(test))]
fn reached(_: Point) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
pub(crate) use hook::{on_point, reached};

#[cfg(test)]
mod hook {
    use super::Point;
    use std::cell::RefCell;

    type Hook = Box<dyn FnMut(Point) -> std::io::Result<()>>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    /// Runs `f` at every [`Point`] this thread reaches (`None`: stop).
    pub(crate) fn on_point(f: Option<Hook>) {
        HOOK.with(|h| *h.borrow_mut() = f);
    }

    pub(crate) fn reached(point: Point) -> std::io::Result<()> {
        HOOK.with(|h| h.borrow_mut().as_mut().map_or(Ok(()), |f| f(point)))
    }
}
