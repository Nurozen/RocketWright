//! The meshes custom parts are drawn and exported from: one file for each
//! body, named by its bytes. A file never changes, so whoever holds a name may
//! keep what it got. Every one can be made again; the folder can be deleted.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use rw_part::worker::{BodyMesh, CadError, CadErrorCode};

use crate::fsutil;

/// Where they are kept, relative to the project. The app server reads them
/// here too.
pub const MESH_CACHE: &str = ".rw/cache/parts";
/// What ends a file's name.
pub const MESH_SUFFIX: &str = ".rwmesh";
/// The most files: some hundred states of a large part.
const ON_DISK: usize = 2000;
/// The most bytes of them: a part with a dense body of 10 MB has 50 states in it.
const MOST_BYTES: u64 = 512 << 20;
/// A file that is used is marked as used when its mark is older than this.
const USED_AGAIN: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(crate) struct MeshStore {
    root: PathBuf,
    on_disk: usize,
    most_bytes: u64,
    /// The files whose bytes were found to be what their names say, by when they
    /// were written and how long they are.
    sound: Mutex<BTreeMap<String, (SystemTime, u64)>>,
}

impl MeshStore {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            on_disk: ON_DISK,
            most_bytes: MOST_BYTES,
            sound: Mutex::default(),
        }
    }

    /// Where the file named `key` is; `None` when the folder is not there or is
    /// not the project's own.
    fn file(&self, key: &str) -> Option<PathBuf> {
        let dir = fsutil::own_dir(&self.root, MESH_CACHE, false)?;
        Some(dir.join(format!("{key}{MESH_SUFFIX}")))
    }

    /// Whether the file named `key` is there and is what it was. Its bytes are
    /// looked at once, and again after somebody wrote to it: one that was damaged
    /// is removed, so that it is made again.
    pub(crate) fn has(&self, key: &str) -> bool {
        let Some(file) = self.file(key) else {
            return false;
        };
        let Some(stamp) = stamp(&file) else {
            return false;
        };
        if self.sound().get(key) != Some(&stamp) {
            return self.read(key).is_some();
        }
        self.used(key, &file, stamp);
        true
    }

    /// Notes that the sound file `key` was used, in its time: the sweep goes by
    /// that. A disk that refuses it has it swept earlier, no more.
    fn used(&self, key: &str, file: &Path, was: (SystemTime, u64)) {
        let mut now = was;
        if was.0.elapsed().is_ok_and(|age| age > USED_AGAIN) {
            let open = std::fs::File::options().write(true).open(file);
            if open.is_ok_and(|f| f.set_modified(SystemTime::now()).is_ok()) {
                now = stamp(file).filter(|s| s.1 == was.1).unwrap_or(was);
            }
        }
        self.sound().insert(key.to_owned(), now);
    }

    pub(crate) fn has_all(&self, meshes: &[BodyMesh]) -> bool {
        meshes.iter().all(|m| self.has(&m.key))
    }

    /// The file named `key`; `None` when it is gone or was damaged.
    pub(crate) fn read(&self, key: &str) -> Option<Vec<u8>> {
        let file = self.file(key)?;
        let stamp = stamp(&file)?;
        let bytes = std::fs::read(&file).ok()?;
        if blake3::hash(&bytes).to_hex().as_str() != key {
            self.sound().remove(key);
            let _ = std::fs::remove_file(&file);
            return None;
        }
        self.used(key, &file, stamp);
        Some(bytes)
    }

    fn sound(&self) -> MutexGuard<'_, BTreeMap<String, (SystemTime, u64)>> {
        self.sound.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keeps the files a build came with, one after another in `payload`. A
    /// disk that refuses them costs a view later, no more; a payload that is
    /// not what the answer says of it is the worker's fault.
    pub(crate) fn put(&self, meshes: &[BodyMesh], payload: &[u8]) -> Result<(), CadError> {
        let wrong = |what: &str| Err(CadError::new(CadErrorCode::BadReply, what));
        let mut rest = payload;
        let mut new = false;
        for m in meshes {
            let Some((file, after)) =
                (usize::try_from(m.bytes).ok()).and_then(|n| rest.split_at_checked(n))
            else {
                return wrong("the worker sent less of its meshes than it said");
            };
            rest = after;
            if blake3::hash(file).to_hex().as_str() != m.key {
                return wrong("a mesh is not the one the worker named");
            }
            if !self.has(&m.key)
                && let Some(dir) = fsutil::own_dir(&self.root, MESH_CACHE, true)
            {
                let to = dir.join(format!("{}{MESH_SUFFIX}", m.key));
                new |= fsutil::write_atomic(&to, file).is_ok();
            }
        }
        if !rest.is_empty() {
            return wrong("the worker sent more than its meshes");
        }
        if new {
            self.sweep(meshes);
        }
        Ok(())
    }

    /// Removes the files that were not used for longest until the rest is within
    /// both limits, `keep` never.
    fn sweep(&self, keep: &[BodyMesh]) {
        let Some(dir) = fsutil::own_dir(&self.root, MESH_CACHE, false) else {
            return;
        };
        let files = fsutil::kept_files(&dir, &[MESH_SUFFIX]);
        let (mut left, mut bytes) = (files.len(), files.iter().map(|f| f.bytes).sum::<u64>());
        let kept: Vec<PathBuf> = keep.iter().filter_map(|m| self.file(&m.key)).collect();
        for f in files.iter().filter(|f| !kept.contains(&f.path)) {
            if left <= self.on_disk && bytes <= self.most_bytes {
                break;
            }
            if std::fs::remove_file(&f.path).is_ok() {
                left -= 1;
                bytes -= f.bytes;
            }
        }
    }
}

/// When a file of the folder was written and how long it is. `None` for what is
/// no file, a link included.
fn stamp(file: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::symlink_metadata(file).ok()?;
    m.is_file().then_some((m.modified().ok()?, m.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn mesh(file: &[u8]) -> BodyMesh {
        BodyMesh {
            body: "b".into(),
            key: blake3::hash(file).to_hex().to_string(),
            bytes: file.len() as u64,
        }
    }

    #[test]
    fn a_file_is_found_by_its_bytes() {
        let d = TempDir::new("mesh-store");
        let s = MeshStore::new(d.path());
        let both = [mesh(b"one"), mesh(b"three")];
        s.put(&both, b"onethree").unwrap();
        assert!(s.has_all(&both));
        assert_eq!(s.read(&both[1].key).as_deref(), Some(&b"three"[..]));
        // One that was damaged is not given out, is not there, and is made good
        // by the next build, whoever looks at it first.
        for (look, harm) in [(true, "0ne"), (false, "0ne"), (true, ""), (false, "")] {
            let file = s.file(&both[0].key).unwrap();
            std::fs::write(&file, harm).unwrap();
            if look {
                assert!(!s.has_all(&both), "{harm:?}");
                assert!(!file.exists());
            }
            s.put(&both, b"onethree").unwrap();
            assert_eq!(s.read(&both[0].key).as_deref(), Some(&b"one"[..]));
        }
        for payload in [&b"onethre"[..], b"onethree!", b"twothree"] {
            let e = s.put(&both, payload).unwrap_err();
            assert_eq!(e.code, CadErrorCode::BadReply, "{e}");
        }
    }

    #[test]
    fn the_oldest_go_and_the_new_ones_stay() {
        let d = TempDir::new("mesh-store-full");
        let mut s = MeshStore::new(d.path());
        s.on_disk = 2;
        for i in 0..5_u8 {
            s.put(&[mesh(&[i])], &[i]).unwrap();
        }
        assert_eq!(
            std::fs::read_dir(d.path().join(MESH_CACHE))
                .unwrap()
                .count(),
            2
        );
        assert!(s.has(&mesh(&[4]).key));
    }

    /// The limit is on the bytes too, and what goes is what nobody used for
    /// longest, however long ago it was written.
    #[test]
    fn what_is_used_stays_and_the_rest_goes_by_size() {
        let d = TempDir::new("mesh-store-size");
        let mut s = MeshStore::new(d.path());
        s.most_bytes = 100;
        let file = |i: u8| [i; 30];
        for i in 0..3 {
            s.put(&[mesh(&file(i))], &file(i)).unwrap();
            let path = s.file(&mesh(&file(i)).key).unwrap();
            let f = std::fs::File::options().write(true).open(path).unwrap();
            let ago = Duration::from_secs(3600 * (10 - u64::from(i)));
            f.set_modified(SystemTime::now() - ago).unwrap();
        }
        // The first is read, and the second is built again.
        assert!(s.read(&mesh(&file(0)).key).is_some());
        s.put(&[mesh(&file(1))], &file(1)).unwrap();
        s.put(&[mesh(&file(3))], &file(3)).unwrap();
        let there: Vec<bool> = (0..4).map(|i| s.has(&mesh(&file(i)).key)).collect();
        assert_eq!(there, [true, true, false, true]);
        // One larger than all there is room for is there for who asked for it.
        let large = [9; 200];
        s.put(&[mesh(&large)], &large).unwrap();
        assert!(s.has(&mesh(&large).key));
        assert_eq!(
            std::fs::read_dir(d.path().join(MESH_CACHE))
                .unwrap()
                .count(),
            1
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_is_a_link_is_left_alone() {
        let d = TempDir::new("mesh-store-link");
        let theirs = d.path().join("theirs");
        std::fs::create_dir_all(&theirs).unwrap();
        for i in 0..5_u8 {
            let key = mesh(&[i]).key;
            std::fs::write(theirs.join(format!("{key}{MESH_SUFFIX}")), [i]).unwrap();
        }
        std::fs::create_dir_all(d.path().join(".rw/cache")).unwrap();
        std::os::unix::fs::symlink(&theirs, d.path().join(MESH_CACHE)).unwrap();
        let mut s = MeshStore::new(d.path());
        s.on_disk = 2;
        for i in 5..9_u8 {
            s.put(&[mesh(&[i])], &[i]).unwrap();
        }
        assert_eq!(std::fs::read_dir(&theirs).unwrap().count(), 5);
        assert_eq!(s.read(&mesh(&[0]).key), None);
    }
}
