//! A person and an agent on one project (M6): who writes to a part right now,
//! which parts a person has open with changes of their own, and the copies
//! from before an agent's turns ([`crate::copies`]).

use std::collections::{BTreeMap, BTreeSet};

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, Command, FileChange, FileStatus, MutationOut, Origin,
    PartDraftIn, PartDraftOut, PartEditOut, PartWriting, PartsWriting, SnapshotListOut,
    SnapshotRestoreIn,
};
use rw_model::EvalOptions;

use super::{
    CommitOptions, Session, SessionEvent, SharedSession, URI_CHECK, URI_MODEL, URI_WRITING, err,
    io_err, journal_err, lib_hash_map, parts, with_hint,
};
use crate::copies::Copies;
use crate::layout::{self, DiskProject};
use crate::library::{Library, manifest_lib};
use crate::{clock, fsutil, journal, store::TomlStore};

/// What the session knows of the people and agents on its project.
#[derive(Debug, Default)]
pub(super) struct Coedit {
    /// The calls that write a part and have not ended, by number.
    writing: BTreeMap<u64, PartWriting>,
    calls: u64,
    /// The parts a person has open with changes of their own.
    drafts: BTreeSet<String>,
    /// Where copies are kept; `None`: nowhere, and none are made.
    copies: Option<Copies>,
    /// The turn last seen to have its copy, with its thread.
    copied: Option<(Option<String>, String)>,
}

impl Coedit {
    pub(super) fn new(copies: Option<Copies>) -> Self {
        Self {
            copies,
            ..Self::default()
        }
    }
}

/// A call that writes a part, for as long as it runs.
pub(super) struct Writing<'a> {
    session: &'a SharedSession,
    call: u64,
}

impl<'a> Writing<'a> {
    /// `None` for a command that writes no part. Not to be made or dropped by
    /// who holds the session.
    pub(super) fn begin(session: &'a SharedSession, cmd: &Command, ctx: &CallCtx) -> Option<Self> {
        let Command::PartEdit(i) = cmd else {
            return None;
        };
        if i.dry_run {
            return None;
        }
        let mut s = lock(session);
        s.coedit.calls += 1;
        let call = s.coedit.calls;
        let writing = PartWriting {
            part: i.part.clone(),
            origin: ctx.origin,
            thread: ctx.thread.clone(),
        };
        s.coedit.writing.insert(call, writing);
        s.tell_writing(ctx.origin);
        Some(Self { session, call })
    }
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        let mut s = lock(self.session);
        if let Some(w) = s.coedit.writing.remove(&self.call) {
            s.tell_writing(w.origin);
        }
    }
}

fn lock(session: &SharedSession) -> std::sync::MutexGuard<'_, Session> {
    session.lock().unwrap_or_else(|e| e.into_inner())
}

impl Session {
    fn tell_writing(&self, origin: Origin) {
        self.emit(SessionEvent {
            uris: vec![URI_WRITING],
            origin,
            step: None,
        });
    }

    /// `rw://project/writing`.
    pub(super) fn writing(&self) -> PartsWriting {
        PartsWriting(self.coedit.writing.values().cloned().collect())
    }

    // ---- drafts -------------------------------------------------------------------

    pub(super) fn part_draft(&mut self, i: &PartDraftIn) -> PartDraftOut {
        self.coedit.drafts = i.parts.iter().cloned().collect();
        PartDraftOut {
            parts: self.coedit.drafts.iter().cloned().collect(),
        }
    }

    /// The window that told of drafts is gone.
    pub fn forget_drafts(&mut self) {
        self.coedit.drafts.clear();
    }

    /// Says in the answer to somebody else's edit that a person has the part
    /// open.
    pub(super) fn tell_draft(&self, out: &mut PartEditOut, ctx: &CallCtx) {
        if ctx.origin == Origin::Ui || !self.coedit.drafts.contains(&out.part) {
            return;
        }
        out.draft_open = true;
        out.summary.push_str(match out.applied {
            true => {
                " A person has this part open with changes that are not saved: tell them what you changed."
            }
            false => " A person has this part open with changes that are not saved.",
        });
    }

    // ---- copies -------------------------------------------------------------------

    /// Copies the project before the first write of an agent's turn. The write
    /// goes on without one, and says so.
    pub(super) fn copy_before_turn(&mut self, ctx: &CallCtx) -> Option<String> {
        let (Origin::Mcp, Some(turn), Some(copies)) = (ctx.origin, &ctx.turn, &self.coedit.copies)
        else {
            return None;
        };
        let this = (ctx.thread.clone(), turn.clone());
        if self.coedit.copied.as_ref() == Some(&this) {
            return None;
        }
        if !copies.has(ctx.thread.as_deref(), turn) {
            let step = self.steps().ok().and_then(|mut s| s.pop());
            let taken = layout::read_project(&self.root)
                .and_then(|files| copies.take(&files, ctx.thread.as_deref(), turn, step.as_ref()));
            if let Err(e) = taken {
                return Some(format!(
                    "no copy of the project from before this turn could be kept ({e}); the design history has every step"
                ));
            }
        }
        self.coedit.copied = Some(this);
        None
    }

    pub(super) fn snapshot_list(&self) -> SnapshotListOut {
        SnapshotListOut {
            snapshots: self
                .coedit
                .copies
                .as_ref()
                .map_or_else(Vec::new, Copies::list),
        }
    }

    /// The files of a copy.
    pub(super) fn snapshot_files(&self, id: &str) -> Result<DiskProject, ApiError> {
        let found = match &self.coedit.copies {
            Some(c) => c.read(id).map_err(|e| io_err("reading the copy", e))?,
            None => None,
        };
        found.ok_or_else(|| {
            with_hint(
                err(ApiErrorCode::NotFound, format!("there is no copy `{id}`")),
                "snapshot_list has the copies there are",
            )
        })
    }

    /// The step the copy `id` was taken after, if it is one of this history's:
    /// after a history was deleted, another step has the number.
    fn copied_after(&self, id: &str) -> Option<u32> {
        let commit = self.coedit.copies.as_ref()?.taken_after(id)?;
        let steps = self.steps().ok()?;
        steps.iter().find(|s| s.id == commit).map(|s| s.seq)
    }

    /// The sources of a copy, and what is said of those that did not parse
    /// then: they are left as they are now.
    pub(super) fn snapshot_sources(
        files: &DiskProject,
    ) -> (TomlStore, BTreeMap<String, String>, Vec<String>) {
        let mut store = TomlStore::new();
        let (mut texts, mut said) = (BTreeMap::new(), Vec::new());
        for (path, text) in &files.sources {
            if store.insert(path.clone(), text).is_ok() {
                texts.insert(path.clone(), text.clone());
            } else {
                said.push(format!(
                    "`{path}` had errors when the copy was made and is left as it is"
                ));
            }
        }
        (store, texts, said)
    }

    /// Puts every file of a copy back, the sources as one step of the history.
    /// A library file the copy does not have stays: the history does not hold
    /// those, so taking one away could not be undone. Nor could replacing one, so
    /// what was in it is kept.
    pub(super) fn snapshot_restore(
        &mut self,
        i: &SnapshotRestoreIn,
        ctx: &CallCtx,
    ) -> Result<MutationOut, ApiError> {
        let files = self.snapshot_files(&i.id)?;
        let (mut next, texts, said) = Self::snapshot_sources(&files);
        let mut writes = self.writes_to(&texts, &mut next);
        for path in self.known.keys() {
            if files.sources.contains_key(path) && !texts.contains_key(path) {
                writes.retain(|(p, _)| p != path);
                if let Some(text) = self.store.text(path) {
                    let _ = next.insert(path.clone(), &text);
                }
            }
        }
        let now = layout::read_project(&self.root)
            .map_err(|e| io_err("reading the project", e))?
            .lib;
        let lib: Vec<(&String, &Vec<u8>)> = (files.lib.iter())
            .filter(|(p, b)| now.get(*p) != Some(*b))
            .collect();
        let mut then = now.clone();
        then.extend(lib.iter().map(|(p, b)| ((*p).clone(), (*b).clone())));

        let mut kept = Vec::new();
        if !i.dry_run && !lib.is_empty() {
            self.require_writable()?;
            let when = clock::now().1;
            for (p, _) in lib.iter().filter(|(p, _)| now.contains_key(*p)) {
                let copy = journal::keep_found(&self.root, p, &when).map_err(journal_err)?;
                kept.extend(copy.map(|copy| {
                    format!("{p} is replaced, and undo does not bring library files back; what was in it is kept in `{copy}`")
                }));
            }
        }

        let library = Library::load(&then, manifest_lib(next.sources()));
        let library = self.library.replace(library);
        let hashes = std::mem::replace(&mut self.lib_hashes, lib_hash_map(&then));
        let title = (ctx.label.clone())
            .unwrap_or_else(|| "Restore the project from before an agent's turn".to_owned());
        let options = CommitOptions {
            dry_run: i.dry_run,
            journal: true,
            parts: parts::PartRules::Restore,
            copied_after: self.copied_after(&i.id),
            ..CommitOptions::default()
        };
        let done = self.commit_with(next, writes, ctx, Some("snapshot_restore"), title, options);
        if i.dry_run || done.is_err() {
            self.library.replace(library);
            self.lib_hashes = hashes;
        }
        let mut out = done?;
        out.warnings.extend(said);
        out.warnings.extend(kept);
        out.files.extend(lib.iter().map(|(p, _)| FileChange {
            path: (*p).clone(),
            status: match now.contains_key(*p) {
                true => FileStatus::M,
                false => FileStatus::A,
            },
        }));
        if i.dry_run || lib.is_empty() {
            return Ok(out);
        }
        for (path, bytes) in &lib {
            fsutil::write_atomic(&self.root.join(path), bytes).map_err(|e| io_err(path, e))?;
        }
        if out.step.is_none() {
            // Only the library: no source tells anybody of it.
            self.model = self.evaluate(&self.store, &EvalOptions::default());
            self.report = self.check(&self.model, &self.known);
            out.model_hash.clone_from(&self.model.model_hash);
            self.emit(SessionEvent {
                uris: vec![URI_MODEL, URI_CHECK],
                origin: ctx.origin,
                step: None,
            });
        }
        Ok(out)
    }
}
