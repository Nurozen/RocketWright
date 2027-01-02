//! Atomic file writes: a sibling temp file, `fsync`, then `rename`, so a
//! reader (the watcher, an editor, another process) never sees half a file.

use std::io::Write;
use std::path::{Path, PathBuf};

/// How many temp names [`write_atomic`] tries before it gives up.
const TEMP_TRIES: u32 = 64;

/// Marks a temp file [`write_atomic`] renames into place at once.
const TEMP_MARK: &str = ".rw-tmp-";
/// Marks a file [`stage`]d for a commit: it stays until the commit is in the
/// history, and only a commit makes one, so a leftover is safe to remove.
const STAGE_MARK: &str = ".rw-tmp-stage-";

/// The `n`th temp name for `path`: a hidden sibling, by process and try.
fn temp_path(path: &Path, mark: &str, n: u32) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(".{name}{mark}{}-{n}", std::process::id()))
}

/// Creates a new temp file beside `path`, exclusively: never through a file
/// or link already there. A name that exists, left by a crash or put
/// there by someone else, is skipped, not opened or removed.
fn create_temp(path: &Path, mark: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    let mut last = None;
    for n in 0..TEMP_TRIES {
        let tmp = temp_path(path, mark, n);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no temp file name is free")))
}

/// True for the temp files [`write_atomic`] creates (the watcher and
/// discovery skip them), in any letter case: a disk that ignores case
/// takes `.RW-TMP-` for the same name, so every check must too.
pub fn is_temp_name(name: &str) -> bool {
    name.to_lowercase().contains(TEMP_MARK)
}

/// True for the temp files [`stage`] creates.
pub(crate) fn is_stage_name(name: &str) -> bool {
    name.starts_with('.') && name.contains(STAGE_MARK)
}

/// Writes `bytes` to a new synced file beside `path`, whose folder must
/// exist, and returns where. The caller removes it.
pub(crate) fn stage(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let (tmp, mut f) = create_temp(path, STAGE_MARK)?;
    if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(tmp)
}

/// Asks the disk to keep the names in `dir` (files created, renamed or
/// removed there) through a power cut. Best effort: some systems cannot
/// sync a folder, and the files themselves are synced already.
pub(crate) fn sync_dir(dir: &Path) {
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
}

/// The folder `rel` of the project at `root`, where only the engine writes;
/// `make`: made when it is not there. `None` when it is not there, or when any
/// part of it is a link: a project that came from somebody else may have one to
/// the user's own files, and nothing is to be written or cleared out there.
pub(crate) fn own_dir(root: &Path, rel: &str, make: bool) -> Option<PathBuf> {
    let mut dir = root.to_path_buf();
    for seg in rel.split('/') {
        dir.push(seg);
        if make && let Err(e) = std::fs::create_dir(&dir) {
            (e.kind() == std::io::ErrorKind::AlreadyExists).then_some(())?;
        }
        (std::fs::symlink_metadata(&dir).ok()?.is_dir()).then_some(())?;
    }
    Some(dir)
}

/// The files of `dir` whose name is a hash and one of `endings`, as the engine
/// names what it keeps, the longest unused first. Those [`write_atomic`] did not
/// live to rename are among them; whatever else is there is not the engine's.
pub(crate) fn kept_files(dir: &Path, endings: &[&str]) -> Vec<Kept> {
    let ours = |name: &str| {
        let name = match name.strip_prefix('.').and_then(|n| n.split_once(TEMP_MARK)) {
            Some((name, _)) => name,
            None => name,
        };
        (name.split_at_checked(64)).is_some_and(|(hash, end)| {
            endings.contains(&end) && hash.bytes().all(|b| b.is_ascii_hexdigit())
        })
    };
    let Ok(all) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<Kept> = (all.flatten())
        .filter(|e| e.file_name().to_str().is_some_and(ours))
        .filter_map(|e| {
            // Of a link, not of what it leads to.
            let m = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
            Some(Kept {
                used: m.modified().ok()?,
                path: e.path(),
                bytes: m.len(),
            })
        })
        .collect();
    files.sort();
    files
}

/// One of [`kept_files`].
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Kept {
    pub used: std::time::SystemTime,
    pub path: PathBuf,
    pub bytes: u64,
}

/// Writes `bytes` to `path` atomically, creating parent directories.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let (tmp, mut f) = create_temp(path, TEMP_MARK)?;
    let result = (|| {
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Removes `path`; a missing file is not an error.
pub fn remove_if_exists(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_replaces_atomically() {
        let dir = crate::testutil::TempDir::new("fsutil");
        let p = dir.path().join("a/b/c.txt");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "two");
        let names: Vec<_> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["c.txt"], "no temp file left behind");
        remove_if_exists(&p).unwrap();
        remove_if_exists(&p).unwrap();
        assert!(is_temp_name(".c.txt.rw-tmp-12"));
        assert!(is_temp_name(
            &temp_path(&p, TEMP_MARK, 3)
                .file_name()
                .unwrap()
                .to_string_lossy()
        ));
    }

    /// A staged file is a sibling every reader skips, told apart from the
    /// temp file of a single write.
    #[test]
    fn a_staged_file_is_a_temp_file_of_its_own_kind() {
        let dir = crate::testutil::TempDir::new("fsutil-stage");
        let p = dir.path().join("a.rw.toml");
        let staged = stage(&p, b"new").unwrap();
        assert_eq!(staged.parent(), p.parent());
        assert_eq!(std::fs::read(&staged).unwrap(), b"new");
        let name = staged.file_name().unwrap().to_string_lossy();
        assert!(is_temp_name(&name) && is_stage_name(&name), "{name}");
        assert!(!p.exists());
        let temp = temp_path(&p, TEMP_MARK, 0);
        assert!(!is_stage_name(&temp.file_name().unwrap().to_string_lossy()));
    }

    /// A file or link already at a temp name is never written through:
    /// the write takes another name, and what was there is untouched.
    #[cfg(unix)]
    #[test]
    fn a_temp_name_already_taken_is_never_written_through() {
        let dir = crate::testutil::TempDir::new("fsutil-excl");
        let victim = dir.path().join("rocket.rw.toml");
        std::fs::write(&victim, "precious").unwrap();
        let p = dir.path().join("out.stl");
        std::os::unix::fs::symlink(&victim, temp_path(&p, TEMP_MARK, 0)).unwrap();
        std::fs::write(temp_path(&p, TEMP_MARK, 1), "stale").unwrap();
        write_atomic(&p, b"solid").unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "solid");
        assert_eq!(
            std::fs::read_to_string(temp_path(&p, TEMP_MARK, 1)).unwrap(),
            "stale"
        );
        assert!(
            temp_path(&p, TEMP_MARK, 0)
                .symlink_metadata()
                .unwrap()
                .file_type()
                .is_symlink()
        );
        // Every name taken: an error, and still nothing written through.
        for n in 2..TEMP_TRIES {
            std::os::unix::fs::symlink(&victim, temp_path(&p, TEMP_MARK, n)).unwrap();
        }
        assert!(write_atomic(&p, b"again").is_err());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "solid");
    }
}
