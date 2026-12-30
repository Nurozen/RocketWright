//! The meshes custom parts are drawn and exported from: one file for each
//! body, named by its bytes. A file never changes, so whoever holds a name may
//! keep what it got. Every one can be made again; the folder can be deleted.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rw_part::worker::{BodyMesh, CadError, CadErrorCode};

use crate::fsutil;

/// Where they are kept, relative to the project. The app server reads them
/// here too.
pub const MESH_CACHE: &str = ".rw/cache/parts";
/// What ends a file's name.
pub const MESH_SUFFIX: &str = ".rwmesh";
/// The most files: some hundred states of a large part.
const ON_DISK: usize = 2000;

#[derive(Debug)]
pub(crate) struct MeshStore {
    dir: PathBuf,
    on_disk: usize,
}

impl MeshStore {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            dir: root.join(MESH_CACHE),
            on_disk: ON_DISK,
        }
    }

    fn file(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}{MESH_SUFFIX}"))
    }

    pub(crate) fn has(&self, key: &str) -> bool {
        self.file(key).is_file()
    }

    pub(crate) fn has_all(&self, meshes: &[BodyMesh]) -> bool {
        meshes.iter().all(|m| self.has(&m.key))
    }

    /// The file named `key`; `None` when it is gone or was damaged.
    pub(crate) fn read(&self, key: &str) -> Option<Vec<u8>> {
        let bytes = std::fs::read(self.file(key)).ok()?;
        (blake3::hash(&bytes).to_hex().as_str() == key).then_some(bytes)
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
            if !self.has(&m.key) {
                let kept = std::fs::create_dir_all(&self.dir)
                    .and_then(|()| fsutil::write_atomic(&self.file(&m.key), file));
                new |= kept.is_ok();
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

    /// Removes the oldest files past the limit, `keep` never.
    fn sweep(&self, keep: &[BodyMesh]) {
        let Ok(dir) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut files: Vec<(SystemTime, PathBuf)> = (dir.flatten())
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        let over = files.len().saturating_sub(self.on_disk);
        if over == 0 {
            return;
        }
        let kept: Vec<PathBuf> = keep.iter().map(|m| self.file(&m.key)).collect();
        files.sort();
        for (_, p) in files.iter().filter(|(_, p)| !kept.contains(p)).take(over) {
            let _ = std::fs::remove_file(p);
        }
    }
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
        // One that was damaged is not given out.
        std::fs::write(s.file(&both[0].key), "0ne").unwrap();
        assert_eq!(s.read(&both[0].key), None);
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
        assert_eq!(std::fs::read_dir(&s.dir).unwrap().count(), 2);
        assert!(s.has(&mesh(&[4]).key));
    }
}
