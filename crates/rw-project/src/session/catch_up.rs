//! A command reads the project as it is on disk now.
//!
//! The watcher takes in direct edits [`crate::watch::DEBOUNCE`] after their
//! last event, so a command that comes right after an edit (an agent that
//! edits the TOML and then exports) would otherwise read the model from
//! before it. [`Session::catch_up`] runs first in every command
//! ([`Session::execute`]), and again where a long command ends (the write of
//! a part export built without the lock): it compares the size and
//! modification time of every source and library file with what it saw
//! last, and only on a difference takes the change in through the
//! watcher's own sync ([`Session::sync_settled`]), which compares content.
//! Nothing changed costs one listing of the project's folders.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use rw_api::Origin;

use super::Session;
use crate::layout;

/// A file's modification time is trusted to show a change only when it is
/// at least this much older than the look that recorded it: a disk that
/// keeps coarse times gives a file written twice within one tick one time.
const COARSE_TIME: Duration = Duration::from_secs(2);

/// The longest a command waits for a file that is still being written to
/// settle, as the watcher waits ([`Session::sync_settled`]); after that the
/// command reads the model it has.
const SETTLE_LIMIT: Duration = Duration::from_secs(1);

/// What a look at the project's files saw: each source and library file's
/// size and modification time, and when the look was taken.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DiskStamp {
    files: BTreeMap<String, (u64, Option<SystemTime>)>,
    taken: SystemTime,
}

impl DiskStamp {
    /// Looks at the project under `root` now; `None` when it cannot be listed.
    pub(crate) fn take(root: &std::path::Path) -> Option<Self> {
        let taken = SystemTime::now();
        let files = layout::stat_project(root).ok()?;
        Some(Self { files, taken })
    }

    /// True when `now` shows the files as this look saw them, and every
    /// time was old enough at this look to have shown a later write.
    fn same(&self, now: &Self) -> bool {
        self.files == now.files
            && self.files.values().all(|(_, t)| {
                t.and_then(|t| t.checked_add(COARSE_TIME))
                    .is_some_and(|t| t <= self.taken)
            })
    }
}

impl Session {
    /// Takes in the edits made on disk since the session last read it, as
    /// the watcher would (`origin = watcher`), unless nothing changed. A
    /// file modified within the watcher's quiet window may be half written:
    /// it is waited for, up to [`SETTLE_LIMIT`]. An error reading the
    /// project leaves the model as it was; the next command looks again.
    pub fn catch_up(&mut self) {
        let mut waited = Duration::ZERO;
        loop {
            let Some(now) = DiskStamp::take(&self.root) else {
                self.disk_stamp = None;
                return;
            };
            if self.disk_stamp.as_ref().is_some_and(|seen| seen.same(&now)) {
                return;
            }
            match self.sync_settled(Origin::Watcher, crate::watch::DEBOUNCE) {
                Ok((_, Some(wait))) if waited < SETTLE_LIMIT => {
                    let wait = wait.min(SETTLE_LIMIT - waited);
                    std::thread::sleep(wait);
                    waited += wait;
                }
                // Held back past the limit: look again next time.
                Ok((_, Some(_))) | Err(_) => {
                    self.disk_stamp = None;
                    return;
                }
                Ok((_, None)) => {
                    self.disk_stamp = Some(now);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rw_api::{CallCtx, Command, DesignCheckIn, ExportFileIn, ExportFormat, Response};

    use crate::testutil::TempDir;
    use crate::{Session, SessionOptions};

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let dst = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                copy_dir(&e.path(), &dst);
            } else {
                std::fs::copy(e.path(), &dst).unwrap();
            }
        }
    }

    fn kit(tag: &str) -> TempDir {
        let d = TempDir::new(tag);
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/printable-kit");
        copy_dir(&from, d.path());
        d
    }

    fn ctx() -> CallCtx {
        CallCtx {
            origin: rw_api::Origin::Cli,
            thread: None,
            tool_call: None,
            label: None,
        }
    }

    fn fins(path: Option<&str>) -> ExportFileIn {
        ExportFileIn {
            format: ExportFormat::Stl,
            components: vec!["fins".into()],
            dry_run: path.is_none(),
            path: path.map(String::from),
            ..ExportFileIn::default()
        }
    }

    fn export(s: &mut Session, i: ExportFileIn) -> rw_api::ExportOut {
        match s.execute(&Command::ExportFile(i), &ctx()).unwrap() {
            Response::ExportFile(o) => o,
            other => panic!("{other:?}"),
        }
    }

    /// Edits the model as `sed -i` does: a new file renamed over the old.
    fn edit(root: &Path, from: &str, to: &str) {
        let p = root.join("rocket.rw.toml");
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains(from), "the kit no longer holds {from:?}");
        let tmp = root.join("rocket.rw.toml.sed");
        std::fs::write(&tmp, text.replacen(from, to, 1)).unwrap();
        std::fs::rename(&tmp, &p).unwrap();
    }

    /// The fins exported (dry run) by a session that opens the project now.
    fn fresh_fins(root: &Path) -> String {
        let mut s = Session::open(root, SessionOptions::read_only()).unwrap();
        export(&mut s, fins(None)).sha256
    }

    /// An owner with no watcher event yet: a dry run, a write, and a check
    /// right after a direct edit read the file as it is now.
    #[test]
    fn a_command_right_after_a_direct_edit_reads_the_file_as_it_is() {
        let d = kit("cu-edit");
        let root = d.path();
        let mut s = Session::open(root, SessionOptions::writer()).unwrap();
        let before = export(&mut s, fins(None)).sha256;

        edit(root, "root_chord = \"100 mm\"", "root_chord = \"90 mm\"");
        let dry = export(&mut s, fins(None)).sha256;
        assert_ne!(dry, before, "the dry run reads the edit");
        assert_eq!(dry, fresh_fins(root), "as a fresh session reads it");

        edit(root, "root_chord = \"90 mm\"", "root_chord = \"95 mm\"");
        let wrote = export(&mut s, fins(Some("out/fins.stl")));
        assert_eq!(wrote.sha256, fresh_fins(root), "the write reads the edit");

        let hash = s.model().model_hash.clone();
        edit(root, "root_chord = \"95 mm\"", "root_chord = \"85 mm\"");
        match s
            .execute(&Command::DesignCheck(DesignCheckIn::default()), &ctx())
            .unwrap()
        {
            Response::DesignCheck(_) => {}
            other => panic!("{other:?}"),
        }
        assert_ne!(s.model().model_hash, hash, "a check reads the edit too");
    }

    /// An edit made while the solids of a write are built (without the
    /// lock) is seen when the write ends: the model changed, nothing written.
    #[test]
    fn an_edit_during_the_build_is_seen_when_the_write_ends() {
        let d = kit("cu-build");
        let root = d.path();
        let mut s = Session::open(root, SessionOptions::writer()).unwrap();
        let mut ticket = match s.export_start(&fins(Some("out/fins.stl"))).unwrap() {
            super::super::interop_cmd::ExportStart::Parts(t) => t,
            super::super::interop_cmd::ExportStart::Done(_) => panic!("a part export"),
        };
        let computed = ticket.compute().unwrap();
        edit(root, "root_chord = \"100 mm\"", "root_chord = \"90 mm\"");
        let e = s.export_end(ticket, computed).unwrap_err();
        assert_eq!(e.code, rw_api::ApiErrorCode::Conflict, "{e:?}");
        assert!(!root.join("out/fins.stl").exists(), "nothing written");
    }

    /// Nothing changed: no step is recorded and the model is the same one.
    #[test]
    fn nothing_changed_records_nothing() {
        let d = kit("cu-none");
        let root = d.path();
        let mut s = Session::open(root, SessionOptions::writer()).unwrap();
        let hash = s.model().model_hash.clone();
        let steps = |s: &mut Session| match s
            .execute(
                &Command::HistoryList(rw_api::HistoryListIn::default()),
                &ctx(),
            )
            .unwrap()
        {
            Response::HistoryList(h) => h.steps.len(),
            other => panic!("{other:?}"),
        };
        let n = steps(&mut s);
        export(&mut s, fins(None));
        export(&mut s, fins(None));
        assert_eq!(steps(&mut s), n);
        assert_eq!(s.model().model_hash, hash);
    }
}
