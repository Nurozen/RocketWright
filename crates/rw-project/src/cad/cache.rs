//! What the kernel made of each part, by build key (M8): the numbers of the
//! part lock, and what became of each feature. In memory, and in `.rw/parts`
//! for the next session. A build whose result is here is not asked for again,
//! so a change that is worked out a second time costs no second build, and an
//! undo to a state that was built once fills its rows at once.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread::ThreadId;

use rw_part::worker::{BodyFile, Call, Output, PartBuilt};

use super::meshes::MeshStore;
use super::{CadAnswer, CadError, CadErrorCode, CadRequest, CadRole};
use crate::fsutil;

/// Where results are kept, relative to the project.
pub const PART_CACHE: &str = ".rw/parts";
/// What ends the name of an answer.
const ANSWER: &str = ".json";
/// What ends the name of a note that nothing came of it
/// ([`PartCache::keep_fault`]).
const FAILED: &str = ".failed";
/// The most results held in memory, and as many answers about solids, beside
/// what is in use ([`PartCache::keep_all`]).
const IN_MEMORY: usize = 512;
/// The most files, beside those in use. A few kilobytes each.
const ON_DISK: usize = 1000;
/// The most answers to other questions held. Enough for one call to find the
/// ones it asked for; a STEP file among them can be large.
const ANSWERS: usize = 8;

#[derive(Debug)]
pub(crate) struct PartCache {
    root: PathBuf,
    /// What the parts are drawn from.
    pub(crate) meshes: MeshStore,
    pub(crate) in_memory: usize,
    pub(crate) on_disk: usize,
    inner: Mutex<Inner>,
    /// Whose build the worker of each role has ([`PartCache::turn`]).
    turns: Mutex<BTreeMap<&'static str, ThreadId>>,
    turned: Condvar,
}

#[derive(Debug, Default)]
struct Inner {
    built: Kept<PartBuilt>,
    /// Builds that ended in a fault, and how. Nobody asks for one again on
    /// their own: a part that hangs the kernel would do so for ever.
    faults: BTreeMap<String, Fault>,
    /// Rows of another kernel found to be what this one makes too.
    confirmed: BTreeSet<String>,
    /// Answers that are kept as builds are, by a hash of what was asked and the
    /// pin: where a component's faces are, and how solids meet.
    told: Kept<Output>,
    in_use: InUse,
    worker_gone: bool,
    /// The builds that are with a worker now.
    making: Vec<String>,
    /// Measurements and files, by a hash of what was asked, oldest first.
    answers: VecDeque<(String, Arc<CadAnswer>)>,
    /// The files parts are made with, the STEP files and the fonts, by their
    /// digest. The project's state holds them, and a build that was planned with
    /// an older one. Two states may each have read the same file: it is there
    /// for as long as either is.
    files: BTreeMap<String, Vec<Weak<[u8]>>>,
}

/// Why there is no answer.
#[derive(Debug)]
struct Fault {
    how: String,
    /// It ran past a limit, and may not with another one.
    of_limits: bool,
    /// It is about what was asked, and would be the same again; otherwise only
    /// this attempt failed.
    lasting: bool,
}

/// What may not go to make room, in memory or on disk. A rocket of many parts
/// needs more answers than the limits leave room for, and would otherwise ask for
/// each again when the next has pushed it out.
#[derive(Debug, Default)]
struct InUse {
    /// How many are in the middle of something ([`PartCache::keep_all`]).
    runs: usize,
    /// What was looked for or made since the first of them began.
    touched: BTreeSet<String>,
    /// What the last look at the solids of the rocket was made from.
    report: BTreeSet<String>,
}

impl InUse {
    fn touch(&mut self, key: &str) {
        if self.runs > 0 && !self.touched.contains(key) {
            self.touched.insert(key.to_owned());
        }
    }

    fn has(&self, key: &str) -> bool {
        self.touched.contains(key) || self.report.contains(key)
    }
}

/// Results by key, and the keys, oldest first.
#[derive(Debug)]
struct Kept<T> {
    by_key: BTreeMap<String, Arc<T>>,
    order: VecDeque<String>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            by_key: BTreeMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl<T> Kept<T> {
    /// Keeps one, and lets the oldest go that are past the limit and not in use.
    fn keep(&mut self, key: &str, what: Arc<T>, limit: usize, in_use: &InUse) {
        if self.by_key.insert(key.to_owned(), what).is_none() {
            self.order.push_back(key.to_owned());
        }
        if self.order.len() <= limit {
            return;
        }
        let spare = self.order.iter().filter(|k| !in_use.has(k)).count();
        let mut over = spare.saturating_sub(limit);
        let by_key = &mut self.by_key;
        self.order.retain(|k| {
            let goes = over > 0 && !in_use.has(k);
            if goes {
                over -= 1;
                by_key.remove(k);
            }
            !goes
        });
    }
}

impl PartCache {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            meshes: MeshStore::new(root),
            in_memory: IN_MEMORY,
            on_disk: ON_DISK,
            inner: Mutex::default(),
            turns: Mutex::default(),
            turned: Condvar::new(),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until the worker of `role` has no other build. Whoever has its turn
    /// looks again whether what it wants is there by now: another worker may
    /// have made it in the meantime. `None` for a build in the middle of one's
    /// own, which only a kernel in this process can ask for.
    pub(crate) fn turn(&self, role: CadRole) -> Option<Turn<'_>> {
        let (role, me) = (role.name(), std::thread::current().id());
        let turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        if turns.get(role) == Some(&me) {
            return None;
        }
        let free = self.turned.wait_while(turns, |t| t.contains_key(role));
        (free.unwrap_or_else(|e| e.into_inner())).insert(role, me);
        Some(Turn { cache: self, role })
    }

    /// Says that a worker has the build `key`, for as long as the answer lives.
    pub(crate) fn making(&self, key: &str) -> Making<'_> {
        self.inner().making.push(key.to_owned());
        Making {
            cache: self,
            key: key.to_owned(),
        }
    }

    pub(crate) fn is_making(&self, key: &str) -> bool {
        self.inner().making.iter().any(|k| k == key)
    }

    /// The folder, if it is one of the project's own; `make`: made for it.
    fn dir(&self, make: bool) -> Option<PathBuf> {
        fsutil::own_dir(&self.root, PART_CACHE, make)
    }

    fn read(&self, key: &str, ending: &str) -> Option<Vec<u8>> {
        std::fs::read(self.dir(false)?.join(format!("{key}{ending}"))).ok()
    }

    fn write(&self, key: &str, ending: &str, bytes: &[u8]) {
        if let Some(dir) = self.dir(true)
            && fsutil::write_atomic(&dir.join(format!("{key}{ending}")), bytes).is_ok()
        {
            self.sweep(&dir);
        }
    }

    /// Keeps everything that is looked for or made from now on, however much it
    /// is, for as long as the answer lives: a command that is worked out again
    /// has to find what the first round brought.
    pub(crate) fn keep_all(self: &Arc<Self>) -> KeepAll {
        self.inner().in_use.runs += 1;
        KeepAll(self.clone())
    }

    /// Keeps what the report of the rocket is made from, and no longer what the
    /// one before was.
    pub(crate) fn keep_for_report(&self, keys: BTreeSet<String>) {
        self.inner().in_use.report = keys;
    }

    pub(crate) fn get(&self, key: &str) -> Option<Arc<PartBuilt>> {
        {
            let mut inner = self.inner();
            inner.in_use.touch(key);
            if let Some(b) = inner.built.by_key.get(key) {
                return Some(b.clone());
            }
        }
        // One written by another version may not read: it is built again.
        let bytes = self.read(key, ANSWER)?;
        let built: PartBuilt = serde_json::from_slice(&bytes).ok()?;
        let built = Arc::new(built);
        self.inner().keep(key, built.clone(), self.in_memory);
        Some(built)
    }

    /// Keeps a result. A disk that refuses it costs a build later, no more.
    pub(crate) fn put(&self, key: &str, built: Arc<PartBuilt>) {
        self.inner().in_use.touch(key);
        self.keep_json(key, &*built);
        // It is built after all.
        if let Some(dir) = self.dir(false) {
            let _ = std::fs::remove_file(dir.join(format!("{key}{FAILED}")));
        }
        let mut inner = self.inner();
        inner.faults.remove(key);
        inner.keep(key, built, self.in_memory);
    }

    /// Removes the oldest of the files kept in `dir` past the limit.
    fn sweep(&self, dir: &Path) {
        let files = fsutil::kept_files(dir, &[ANSWER, FAILED]);
        if files.len() <= self.on_disk {
            return;
        }
        let inner = self.inner();
        let in_use = |f: &fsutil::Kept| {
            let name = f.path.file_name().and_then(|n| n.to_str());
            let key = name.and_then(|n| n.split_once('.'));
            key.is_some_and(|(key, _)| inner.in_use.has(key))
        };
        let spare: Vec<_> = files.iter().filter(|f| !in_use(f)).collect();
        for f in &spare[..spare.len().saturating_sub(self.on_disk)] {
            let _ = std::fs::remove_file(&f.path);
        }
    }

    /// An answer kept by [`PartCache::tell`]. It outlives the session, so that a
    /// command by itself does not check a whole rocket again.
    pub(crate) fn told(&self, key: &str) -> Option<Arc<Output>> {
        {
            let mut inner = self.inner();
            inner.in_use.touch(key);
            if let Some(o) = inner.told.by_key.get(key) {
                return Some(o.clone());
            }
        }
        let bytes = self.read(key, ANSWER)?;
        let output: Arc<Output> = Arc::new(serde_json::from_slice(&bytes).ok()?);
        self.inner().keep_told(key, output.clone(), self.in_memory);
        Some(output)
    }

    pub(crate) fn tell(&self, key: &str, output: Arc<Output>) {
        self.inner().in_use.touch(key);
        self.keep_json(key, &*output);
        let mut inner = self.inner();
        inner.faults.remove(key);
        inner.keep_told(key, output, self.in_memory);
    }

    /// Forgets every answer, as if somebody emptied the folder.
    #[cfg(test)]
    pub(crate) fn lose(&self) {
        self.inner().told = Kept::default();
        if let Some(dir) = self.dir(false) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    fn keep_json(&self, key: &str, what: &impl serde::Serialize) {
        if let Ok(bytes) = serde_json::to_vec(what) {
            self.write(key, ANSWER, &bytes);
        }
    }

    /// Whether the last question found no worker: what is not known then is not
    /// on its way either.
    pub(crate) fn is_worker_gone(&self) -> bool {
        self.inner().worker_gone
    }

    pub(crate) fn set_worker_gone(&self, gone: bool) {
        self.inner().worker_gone = gone;
    }

    pub(crate) fn note_fault(&self, key: &str, how: String) {
        let fault = Fault {
            how,
            of_limits: false,
            lasting: true,
        };
        self.inner().faults.insert(key.to_owned(), fault);
    }

    /// Notes the fault `e`, told as `how`.
    pub(crate) fn note_error(&self, key: &str, e: &CadError, how: String) {
        let fault = Fault {
            how,
            of_limits: matches!(e.code, CadErrorCode::Deadline | CadErrorCode::Memory),
            lasting: matches!(e.code, CadErrorCode::BadRequest | CadErrorCode::TooLarge),
        };
        self.inner().faults.insert(key.to_owned(), fault);
    }

    /// Has the build `key` tried again if it ended in a fault.
    pub(crate) fn forget_fault(&self, key: &str) {
        let mut inner = self.inner();
        if inner.faults.remove(key).is_some() {
            inner.confirmed.remove(key);
        }
    }

    /// Whether anything ended in a fault; without `limits`, in another one than
    /// of a limit.
    pub(crate) fn has_faults(&self, limits: bool) -> bool {
        (self.inner().faults.values()).any(|f| limits || !f.of_limits)
    }

    /// Has that tried again which the last look at the solids of the rocket
    /// found to have ended in a fault ([`PartCache::keep_for_report`]); without
    /// `limits`, not what ran past one. Returns whether there was any.
    pub(crate) fn forget_looked_at(&self, limits: bool) -> bool {
        let mut inner = self.inner();
        let Inner {
            faults,
            confirmed,
            in_use,
            ..
        } = &mut *inner;
        let before = faults.len();
        faults.retain(|key, f| {
            let goes = in_use.report.contains(key) && (limits || !f.of_limits);
            if goes {
                confirmed.remove(key);
            }
            !goes
        });
        faults.len() < before
    }

    /// Has everything tried again that ran past a limit: there are others now.
    /// Returns whether there was any.
    pub(crate) fn forget_limits(&self) -> bool {
        let mut inner = self.inner();
        let Inner {
            faults, confirmed, ..
        } = &mut *inner;
        let before = faults.len();
        faults.retain(|key, f| {
            if f.of_limits {
                confirmed.remove(key);
            }
            !f.of_limits
        });
        faults.len() < before
    }

    /// A fault for another session to tell of, which is no reason for it not to
    /// try again: [`PartCache::fault`] does not know it.
    pub(crate) fn keep_fault(&self, key: &str, e: &CadError) {
        let how = e.to_string();
        self.write(key, FAILED, how.as_bytes());
        self.note_error(key, e, how);
    }

    /// What [`PartCache::keep_fault`] kept, in whatever session.
    pub(crate) fn kept_fault(&self, key: &str) -> Option<String> {
        String::from_utf8(self.read(key, FAILED)?).ok()
    }

    pub(crate) fn fault(&self, key: &str) -> Option<String> {
        self.inner().faults.get(key).map(|f| f.how.clone())
    }

    /// [`PartCache::fault`], if asking again would come to the same: a worker
    /// that crashed or ran out of time has said nothing of what it was asked.
    pub(crate) fn lasting_fault(&self, key: &str) -> Option<String> {
        let inner = self.inner();
        let fault = inner.faults.get(key).filter(|f| f.lasting);
        fault.map(|f| f.how.clone())
    }

    pub(crate) fn confirm(&self, key: &str) {
        self.inner().confirmed.insert(key.to_owned());
    }

    pub(crate) fn answer(&self, asked: &str) -> Option<Arc<CadAnswer>> {
        let inner = self.inner();
        let found = inner.answers.iter().find(|(k, _)| k == asked);
        found.map(|(_, a)| a.clone())
    }

    pub(crate) fn keep_answer(&self, asked: &str, answer: Arc<CadAnswer>) {
        let mut inner = self.inner();
        inner.answers.retain(|(k, _)| k != asked);
        inner.answers.push_back((asked.to_owned(), answer));
        while inner.answers.len() > ANSWERS {
            inner.answers.pop_front();
        }
    }

    /// Remembers the files of a state of the project for as long as something
    /// holds that state.
    pub(crate) fn hold<'a>(&self, files: impl Iterator<Item = (&'a BodyFile, Arc<[u8]>)>) {
        let mut inner = self.inner();
        inner.files.retain(|_, held| {
            held.retain(|bytes| bytes.strong_count() > 0);
            !held.is_empty()
        });
        for (file, bytes) in files {
            let held = inner.files.entry(file.digest.clone()).or_default();
            let bytes = Arc::downgrade(&bytes);
            if !held.iter().any(|h| h.ptr_eq(&bytes)) {
                held.push(bytes);
            }
        }
    }

    /// `call` with the files it is about, STEP files and fonts alike. There is
    /// no other way to make a request of a part: the worker refuses one that
    /// comes without a file it names.
    ///
    /// # Errors
    /// When one of them was replaced since the call was made.
    pub(crate) fn request(&self, role: CadRole, call: Call) -> Result<CadRequest, CadError> {
        let mut payload = Vec::new();
        for file in call.files() {
            let held = (self.inner().files.get(&file.digest))
                .and_then(|held| held.iter().find_map(Weak::upgrade));
            let bytes = held.ok_or_else(|| {
                let what = format!("the file of `{}` changed meanwhile", file.id);
                CadError::new(CadErrorCode::Superseded, what).with_hint("try again")
            })?;
            payload.extend_from_slice(&bytes);
        }
        Ok(CadRequest::new(role, call).with_payload(payload))
    }

    /// [`PartCache::fault`], which is then forgotten: whoever asks is told, and
    /// the next one has it tried again.
    pub(crate) fn take_fault(&self, key: &str) -> Option<String> {
        self.inner().faults.remove(key).map(|f| f.how)
    }

    pub(crate) fn is_confirmed(&self, key: &str) -> bool {
        self.inner().confirmed.contains(key)
    }
}

/// The worker of a role, for one build ([`PartCache::turn`]).
#[derive(Debug)]
pub(crate) struct Turn<'a> {
    cache: &'a PartCache,
    role: &'static str,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let turns = &self.cache.turns;
        (turns.lock().unwrap_or_else(|e| e.into_inner())).remove(self.role);
        self.cache.turned.notify_all();
    }
}

/// A build that is with a worker ([`PartCache::making`]).
#[derive(Debug)]
pub(crate) struct Making<'a> {
    cache: &'a PartCache,
    key: String,
}

impl Drop for Making<'_> {
    fn drop(&mut self) {
        let making = &mut self.cache.inner().making;
        if let Some(at) = making.iter().position(|k| *k == self.key) {
            making.swap_remove(at);
        }
    }
}

/// Until this is dropped nothing in use goes ([`PartCache::keep_all`]).
#[derive(Debug)]
pub(crate) struct KeepAll(Arc<PartCache>);

impl Drop for KeepAll {
    fn drop(&mut self) {
        let in_use = &mut self.0.inner().in_use;
        in_use.runs -= 1;
        if in_use.runs == 0 {
            in_use.touched.clear();
        }
    }
}

impl Inner {
    fn keep_told(&mut self, key: &str, output: Arc<Output>, limit: usize) {
        self.told.keep(key, output, limit, &self.in_use);
    }

    fn keep(&mut self, key: &str, built: Arc<PartBuilt>, limit: usize) {
        self.built.keep(key, built, limit, &self.in_use);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use rw_model::PartNames;
    use rw_part::worker::{PartSummary, ReadBody};

    fn built(volume: f64) -> Arc<PartBuilt> {
        Arc::new(PartBuilt {
            summary: PartSummary {
                bodies: 1,
                volume,
                area: 1.0,
                center: [0.0; 3],
                inertia: [0.0; 6],
                min: [0.0; 3],
                max: [1.0; 3],
                frames: BTreeMap::new(),
                names: PartNames {
                    count: 1,
                    hash: "h".into(),
                },
            },
            features: Vec::new(),
            records: BTreeMap::new(),
            meshes: Vec::new(),
            warnings: Vec::new(),
            bodies: Vec::new(),
            named: Vec::new(),
        })
    }

    #[test]
    fn a_result_outlives_the_session_and_a_fault_does_not() {
        let d = TempDir::new("part-cache");
        let cache = PartCache::new(d.path());
        assert_eq!(cache.get("k"), None);
        cache.note_fault("k", "cad_deadline".into());
        cache.put("k", built(2.0));
        assert_eq!(cache.fault("k"), None, "it was built after all");
        cache.note_fault("other", "cad_deadline".into());

        let next = PartCache::new(d.path());
        assert_eq!(next.get("k"), Some(built(2.0)));
        assert_eq!(next.fault("other"), None);
        // One that is kept is told of, and stands in nobody's way.
        cache.keep_fault("third", &late());
        let kept = next.kept_fault("third");
        assert_eq!(kept.as_deref(), Some("cad_deadline: late"));
        assert_eq!(next.fault("third"), None);
        next.put("third", built(1.0));
        assert_eq!(cache.kept_fault("third"), None);
        let bad = next.dir(false).unwrap().join("bad.json");
        std::fs::write(bad, "{").unwrap();
        assert_eq!(next.get("bad"), None);
    }

    #[test]
    fn a_file_is_sent_for_as_long_as_a_state_has_it() {
        let d = TempDir::new("part-cache-files");
        let cache = PartCache::new(d.path());
        let file = BodyFile::new("a", b"one");
        let ask = || {
            let file = file.clone();
            cache.request(CadRole::Batch, Call::ReadBody(Box::new(ReadBody { file })))
        };
        assert_eq!(ask().unwrap_err().code, CadErrorCode::Superseded);
        // Two states that read it for themselves, in the order they come to go.
        for later_goes_first in [true, false] {
            let [first, second]: [Arc<[u8]>; 2] = [(*b"one").into(), (*b"one").into()];
            cache.hold([(&file, first.clone())].into_iter());
            cache.hold([(&file, second.clone())].into_iter());
            let (goes, stays) = match later_goes_first {
                true => (second, first),
                false => (first, second),
            };
            drop(goes);
            assert_eq!(ask().unwrap().payload, b"one");
            drop(stays);
            assert_eq!(ask().unwrap_err().code, CadErrorCode::Superseded);
        }
        cache.hold(std::iter::empty());
        assert!(cache.inner().files.is_empty());
    }

    #[test]
    fn memory_and_disk_have_a_limit() {
        let d = TempDir::new("part-cache-full");
        let mut cache = PartCache::new(d.path());
        (cache.in_memory, cache.on_disk) = (2, 5);
        for i in 0..8 {
            cache.put(&key(i), built(1.0));
        }
        assert_eq!(cache.inner().built.by_key.len(), 2);
        assert_eq!(in_folder(&d.path().join(PART_CACHE)), 5);
        // Out of memory, still on disk.
        assert!(cache.get(&key(5)).is_some());
        assert_eq!(cache.get(&key(0)), None);
    }

    /// What a command works with stays, however much it is, and what the report
    /// is made from stays after it.
    #[test]
    fn what_is_in_use_does_not_go_to_make_room() {
        let d = TempDir::new("part-cache-in-use");
        let mut cache = PartCache::new(d.path());
        (cache.in_memory, cache.on_disk) = (2, 3);
        let cache = Arc::new(cache);
        let told = || Arc::new(Output::PartBuilt(Box::new((*built(1.0)).clone())));
        cache.put(&key(0), built(1.0));
        let runs = [cache.keep_all(), cache.keep_all()];
        assert!(cache.get(&key(0)).is_some());
        for i in 1..6 {
            cache.put(&key(i), built(1.0));
            cache.tell(&key(i + 10), told());
        }
        let [first, second] = runs;
        drop(first);
        cache.put(&key(6), built(1.0));
        let folder = d.path().join(PART_CACHE);
        assert_eq!(in_folder(&folder), 12);
        {
            let inner = cache.inner();
            assert_eq!((inner.built.order.len(), inner.told.order.len()), (7, 5));
            assert_eq!((inner.built.by_key.len(), inner.told.by_key.len()), (7, 5));
        }
        cache.keep_for_report((11..16).map(key).collect());
        drop(second);
        for i in 20..25 {
            cache.put(&key(i), built(1.0));
            cache.tell(&key(i + 10), told());
        }
        assert!((11..16).all(|i| cache.told(&key(i)).is_some()));
        assert_eq!(in_folder(&folder), 5 + 3);
        assert_eq!(cache.inner().built.by_key.len(), 2);
    }

    fn late() -> CadError {
        CadError::new(CadErrorCode::Deadline, "late")
    }

    /// A name as every real one is.
    fn key(i: u8) -> String {
        blake3::hash(&[i]).to_hex().to_string()
    }

    fn in_folder(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().count()
    }

    /// Somebody's own file in the folder is not the engine's to remove, however
    /// old it is.
    #[test]
    fn only_what_the_engine_named_is_swept() {
        let d = TempDir::new("part-cache-theirs");
        let mut cache = PartCache::new(d.path());
        cache.on_disk = 2;
        let dir = d.path().join(PART_CACHE);
        std::fs::create_dir_all(dir.join(format!("{}.json", key(9)))).unwrap();
        for name in ["notes.txt", "a.json", &format!("{}.txt", key(0))] {
            std::fs::write(dir.join(name), "theirs").unwrap();
        }
        // Left by a program that ended while it wrote.
        let left = dir.join(format!(".{}.json.rw-tmp-1-0", key(8)));
        std::fs::write(&left, "").unwrap();
        for i in 1..6 {
            cache.put(&key(i), built(1.0));
        }
        assert_eq!(in_folder(&dir), 4 + 2);
        assert!(!left.exists());
    }

    /// A project may come from somebody else with a link in it.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_is_a_link_is_left_alone() {
        for link in [".rw/parts", ".rw"] {
            let d = TempDir::new("part-cache-link");
            let theirs = d.path().join("theirs");
            let sub = match link {
                ".rw" => theirs.join("parts"),
                _ => theirs.clone(),
            };
            std::fs::create_dir_all(&sub).unwrap();
            for i in 10..20 {
                std::fs::write(sub.join(format!("{}.json", key(i))), "theirs").unwrap();
            }
            let root = d.path().join("project");
            std::fs::create_dir_all(root.join(link).parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&theirs, root.join(link)).unwrap();
            let mut cache = PartCache::new(&root);
            cache.on_disk = 2;
            for i in 0..5 {
                cache.put(&key(i), built(1.0));
                cache.keep_fault(&key(i + 5), &late());
            }
            assert_eq!(in_folder(&sub), 10, "{link}");
            assert!(cache.get(&key(0)).is_some(), "it is in memory");
            assert_eq!(cache.kept_fault(&key(5)), None);
        }
    }
}
