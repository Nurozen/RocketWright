//! Atomic file writes: a sibling temp file, `fsync`, then `rename`, so a
//! reader (the watcher, an editor, another process) never sees half a file.

use std::io::Write;
use std::path::{Path, PathBuf};

/// How many temp names [`write_atomic`] tries before it gives up.
const TEMP_TRIES: u32 = 64;

/// The `n`th temp name for `path`: a hidden sibling, by process and try.
fn temp_path(path: &Path, n: u32) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(".{name}.rw-tmp-{}-{n}", std::process::id()))
}

/// Creates a new temp file beside `path`, exclusively: never through a file
/// or link already there. A name that exists, left by a crash or put
/// there by someone else, is skipped, not opened or removed.
fn create_temp(path: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    let mut last = None;
    for n in 0..TEMP_TRIES {
        let tmp = temp_path(path, n);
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
    name.to_lowercase().contains(".rw-tmp-")
}

/// Writes `bytes` to `path` atomically, creating parent directories.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let (tmp, mut f) = create_temp(path)?;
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
            &temp_path(&p, 3).file_name().unwrap().to_string_lossy()
        ));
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
        std::os::unix::fs::symlink(&victim, temp_path(&p, 0)).unwrap();
        std::fs::write(temp_path(&p, 1), "stale").unwrap();
        write_atomic(&p, b"solid").unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "solid");
        assert_eq!(std::fs::read_to_string(temp_path(&p, 1)).unwrap(), "stale");
        assert!(
            temp_path(&p, 0)
                .symlink_metadata()
                .unwrap()
                .file_type()
                .is_symlink()
        );
        // Every name taken: an error, and still nothing written through.
        for n in 2..TEMP_TRIES {
            std::os::unix::fs::symlink(&victim, temp_path(&p, n)).unwrap();
        }
        assert!(write_atomic(&p, b"again").is_err());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "solid");
    }
}
