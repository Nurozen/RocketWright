//! Copies of a project from before an agent's turns (R12.1).
//!
//! The design history holds what an agent did, and the agent's own edits make
//! it longer; it is a file in the project, which an agent with a shell can
//! delete with the rest. So the first write of a turn puts a copy of every
//! source and library file into RocketWright's own folder of the user's data
//! ([`crate::SessionOptions::with_copies`]), where no tool reaches it but the
//! two a person has: `snapshot_list` and `snapshot_restore`.
//!
//! `<folder>/<name>-<hash of the project's path>/<id>/copy.json`, and the files
//! beside it under `files/`, laid out as in the project. A copy is made under
//! a temporary name, so a folder with an id is whole.

use std::path::{Path, PathBuf};

use rw_api::{HistoryStep, ProjectCopy};
use serde::{Deserialize, Serialize};

use crate::layout::{self, DiskProject, sha256_hex};
use crate::{clock, fsutil, text};

/// How many a project keeps; the oldest go.
const KEPT: usize = 50;
const ABOUT: &str = "copy.json";
const FILES: &str = "files";
/// Starts the name of one that is being made.
const UNFINISHED: &str = ".tmp-";

/// What is written down of a copy.
#[derive(Debug, Serialize, Deserialize)]
struct About {
    /// The project's folder, for a person who looks in here.
    project: String,
    turn: String,
    /// The commit of [`ProjectCopy::step`]. Older copies have none.
    #[serde(default)]
    after: Option<String>,
    #[serde(flatten)]
    copy: ProjectCopy,
}

/// The copies of one project.
#[derive(Debug)]
pub(crate) struct Copies {
    dir: PathBuf,
    project: String,
}

/// Ends the id of the copy of a turn: a turn has one, whoever asks.
fn mark(thread: Option<&str>, turn: &str) -> String {
    let who = format!("{}\n{turn}", thread.unwrap_or_default());
    sha256_hex(who.as_bytes())[..12].to_owned()
}

impl Copies {
    /// Those of the project at `root` (canonical), under `folder`.
    pub(crate) fn new(folder: &Path, root: &Path) -> Self {
        let project = root.to_string_lossy().into_owned();
        let name: String = (root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars())
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        .take(40)
        .collect();
        let hash = sha256_hex(project.as_bytes());
        Self {
            dir: folder.join(format!("{name}-{}", &hash[..16])),
            project,
        }
    }

    /// Whether the turn has its copy.
    pub(crate) fn has(&self, thread: Option<&str>, turn: &str) -> bool {
        let mark = mark(thread, turn);
        self.ids().iter().any(|id| id.ends_with(&mark))
    }

    /// Copies `files`, as they are before `turn` writes and after `step`.
    pub(crate) fn take(
        &self,
        files: &DiskProject,
        thread: Option<&str>,
        turn: &str,
        step: Option<&HistoryStep>,
    ) -> std::io::Result<()> {
        let ts = clock::now().1;
        let when: String = ts.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let id = format!("{when}-{}", mark(thread, turn));
        let about = About {
            project: self.project.clone(),
            turn: turn.to_owned(),
            after: step.map(|s| s.id.clone()),
            copy: ProjectCopy {
                id: id.clone(),
                ts,
                thread: thread.map(str::to_owned),
                step: step.map(|s| s.seq),
            },
        };
        let making = self.dir.join(format!("{UNFINISHED}{id}"));
        let made = self.write(&making, files, &about);
        let made = made.and_then(|()| std::fs::rename(&making, self.dir.join(&id)));
        if made.is_err() {
            let _ = std::fs::remove_dir_all(&making);
        }
        made?;
        let ids = self.ids();
        for old in ids.iter().take(ids.len().saturating_sub(KEPT)) {
            let _ = std::fs::remove_dir_all(self.dir.join(old));
        }
        Ok(())
    }

    fn write(&self, dir: &Path, files: &DiskProject, about: &About) -> std::io::Result<()> {
        let _ = std::fs::remove_dir_all(dir);
        let all = dir.join(FILES);
        std::fs::create_dir_all(&all)?;
        let sources = files.sources.iter().map(|(p, t)| (p, text::bytes(t)));
        let lib = files.lib.iter().map(|(p, b)| (p, b.into()));
        for (path, bytes) in sources.chain(lib) {
            let to = all.join(path);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(to, bytes)?;
        }
        std::fs::write(dir.join(ABOUT), serde_json::to_vec_pretty(about)?)?;
        fsutil::sync_dir(dir);
        Ok(())
    }

    /// Every whole copy's id, the oldest first: an id starts with its time.
    fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = (std::fs::read_dir(&self.dir).into_iter().flatten().flatten())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.'))
            .collect();
        ids.sort();
        ids
    }

    /// The newest first. One that cannot be read is not among them.
    pub(crate) fn list(&self) -> Vec<ProjectCopy> {
        (self.ids().iter().rev())
            .filter_map(|id| Some(self.about(id)?.copy))
            .collect()
    }

    /// What is written down of the copy in the folder `id`.
    fn about(&self, id: &str) -> Option<About> {
        let text = std::fs::read(self.dir.join(id).join(ABOUT)).ok()?;
        let about: About = serde_json::from_slice(&text).ok()?;
        (about.copy.id == *id).then_some(about)
    }

    /// The commit of the step the copy `id` was taken after.
    pub(crate) fn taken_after(&self, id: &str) -> Option<String> {
        // As in [`Copies::read`], an id is never made into a path.
        let id = self.ids().into_iter().find(|i| i == id)?;
        self.about(&id)?.after
    }

    /// The files of the copy `id`; `None` when there is no such copy.
    pub(crate) fn read(&self, id: &str) -> std::io::Result<Option<DiskProject>> {
        // An id is looked for among those there are, never made into a path.
        if !self.list().iter().any(|c| c.id == id) {
            return Ok(None);
        }
        layout::read_project(&self.dir.join(id).join(FILES)).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn files(text: &str) -> DiskProject {
        DiskProject {
            sources: [("rocket.rw.toml".to_owned(), text.to_owned())].into(),
            lib: [("lib/motors/x.eng".to_owned(), vec![0, 159, 146])].into(),
        }
    }

    #[test]
    fn a_turn_has_one_copy_and_the_oldest_go() {
        let d = TempDir::new("copies");
        let c = Copies::new(d.path(), Path::new("/somewhere/My rocket"));
        assert_eq!(c.list(), []);
        for n in 0..KEPT + 2 {
            let turn = format!("turn {n}");
            assert!(!c.has(Some("t"), &turn));
            c.take(&files(&turn), Some("t"), &turn, None).unwrap();
            assert!(c.has(Some("t"), &turn));
            assert!(!c.has(None, &turn), "another thread's turn");
        }
        let all = c.list();
        assert_eq!(all.len(), KEPT);
        let kept = c.read(&all[0].id).unwrap().unwrap();
        assert_eq!(kept.lib["lib/motors/x.eng"], [0, 159, 146]);
        for id in ["..", "", "../x", "nothing"] {
            assert_eq!(c.read(id).unwrap(), None, "{id}");
        }
        // Another project keeps its own, whatever it is called.
        let other = Copies::new(d.path(), Path::new("/elsewhere/My rocket"));
        assert_eq!(other.list(), []);
    }

    /// One that was cut short is not a copy.
    #[test]
    fn half_a_copy_is_none() {
        let d = TempDir::new("copies-half");
        let c = Copies::new(d.path(), Path::new("/p"));
        std::fs::create_dir_all(c.dir.join(format!("{UNFINISHED}20260101T000000Z-a"))).unwrap();
        std::fs::create_dir_all(c.dir.join("20260101T000000Z-b")).unwrap();
        assert_eq!(c.list(), []);
    }
}
