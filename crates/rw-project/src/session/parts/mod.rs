//! Custom parts in a session: when a part is built, and how what comes out
//! gets into the project (M1, M5, M8).
//!
//! The part lock says what each part came out as ([`rw_model::parts`]). Three
//! rules keep it true:
//!
//! - **The headers follow the documents.** Whatever changes a document, a hand
//!   edit found on disk included, the header is written again
//!   ([`refreshed`]). A row that no longer fits is then pending in every
//!   evaluator, without anything having been built.
//! - **An edit brings its rows.** A commit that leaves a part without a row
//!   ([`Session::settle_parts`]) does not go through: it hands out a
//!   [`BuildTicket`], the parts are built without the session's lock, and the
//!   command is run again from the start on the project as it then is
//!   ([`drive`]). What it needs is then in the cache, unless the project moved
//!   under it. Document and rows are one step.
//! - **Taking a change in never builds.** A sync, an open, an import leave
//!   their rows pending. The [`filler`](fill) builds them later, in steps of
//!   their own. A command that needs the finished shape (`part_names`,
//!   `part_measure`, an export) has it built then, and files the row the same
//!   way.
//!
//! A build that ends in a fault (no worker, a crash, a deadline) has written
//! nothing: nothing is written before every result is there.

mod ask;
mod assembly;
mod axes;
mod body;
mod bring;
mod check;
mod edit;
mod export;
mod faces;
mod fill;
mod find;
mod flat;
mod guard;
mod help;
mod ops;
mod outlines;
mod picture;
mod place;
mod preview;
mod read;
mod rocket;
mod room;
mod settle;
mod shapes;
mod sketch;
mod solids;
mod step;
mod step_picture;
#[cfg(test)]
mod tests;
mod upgrade;
mod what_if;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use rw_api::{ApiError, ApiErrorCode, CallCtx, Command, MutationOut, Origin, Response};
use rw_model::diag::Diagnostic;
use rw_model::parts::{self, FaceUse, PartLock, Rocket};
use rw_model::source::{PART_LOCK, SourceKind, source_kind};
use rw_model::{EvalOptions, EvalShape, EvaluatedModel, PartStatus, PlacedPart};
use rw_part::document::{PartDoc, path_of};
use rw_part::worker::{Call, FeatureStatus, PartBuilt};
use serde_json::Value;

use super::coedit::Writing;
use super::{Session, SharedSession, URI_WRITING, err, with_hint};
use crate::cad::cache::PartCache;
use crate::cad::{CadError, CadErrorCode, CadRole, CadService, api_error};
use crate::store::{self, TomlStore};

pub use faces::component_faces_shared;
pub use fill::{PartFiller, fill_parts_shared};
pub use guard::{Preflight, asked_for_something_else};
pub use help::part_help;
pub use outlines::component_outlines_shared;
pub use picture::{PartPicture, Scene, part_picture_shared};
pub use preview::part_preview_shared;
pub use rocket::{RocketLook, RocketPicture, rocket_look_shared};
use settle::{Fault, Kernel, Wanted, no_such_face, settle};
pub use sketch::part_sketch_shared;
pub(super) use solids::{AskedOpenings, Looked, comparable, wrong_settings};
pub(super) use step::{End, steps};
pub use upgrade::Rebuilt;
pub(super) use what_if::WhatIf;

/// How often a command is worked out again because the project changed while
/// its parts were built.
const REPLAYS: u32 = 3;

/// The project's custom parts, beside what the store holds of them.
#[derive(Debug)]
pub(super) struct Parts {
    cache: Arc<PartCache>,
    missing: Missing,
    /// What the commit that just failed for want of a build would need.
    ticket: Option<Box<BuildTicket>>,
    /// The row key of what the filler has with the kernel.
    building: Option<String>,
    /// The builds the filler has had drawn, each once ([`fill`]).
    drawn: BTreeSet<String>,
    /// What this kernel makes of a part another one built, where the two do
    /// not agree, by the row key both have.
    differs: BTreeMap<String, Rebuilt>,
    /// What was answered about the call that runs now.
    answer: Option<Preflight>,
    /// The time and the memory the manifest last gave the worker.
    limits: Option<(Option<std::time::Duration>, Option<u64>)>,
    /// What `part_sketch` was asked about, the newest last.
    drawings: VecDeque<sketch::Drawing>,
}

impl Parts {
    pub(super) fn new(root: &std::path::Path) -> Self {
        Self {
            cache: Arc::new(PartCache::new(root)),
            missing: Missing::Leave,
            ticket: None,
            building: None,
            drawn: BTreeSet::new(),
            differs: BTreeMap::new(),
            answer: None,
            limits: None,
            drawings: VecDeque::new(),
        }
    }
}

/// What a commit does about a part it changes and nobody has built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Missing {
    /// Commits without its row and says so.
    Leave,
    /// Fails and leaves a ticket. `meshes`: for the mesh files of a part that
    /// is built too, when they are wanted and gone.
    Ask { role: CadRole, meshes: bool },
}

/// How a commit treats the parts it touches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum PartRules {
    #[default]
    Edit,
    /// The state is one the project was in: taken as it is.
    Restore,
    /// Only the row of this use of a part ([`parts::PartUse::id`]).
    Fill(String),
    /// The rows of these again, in the place of those another kernel made: by
    /// use, the row's key.
    Accept(BTreeMap<String, String>),
}

/// Where a custom part stands.
#[derive(Debug, Clone, PartialEq)]
pub enum PartState {
    Current,
    /// Changed since it was built; it waits for the filler.
    Pending,
    Building,
    /// Its build ended in a fault, and is not tried again until something it
    /// is made from changes.
    Failed(String),
    /// It uses itself.
    Cyclic,
    /// Another kernel built it, and this one makes something else of it, or
    /// nothing: this. [`Session::accept_rebuilt`] takes it.
    Differs(Box<Rebuilt>),
}

/// Everything a command needs built, to be built without the session.
pub(crate) struct BuildTicket {
    /// The project revision it was planned at.
    revision: String,
    /// Names what is asked: a command that leaves the same ticket twice did
    /// not find what the first one brought.
    what: String,
    task: Task,
    cad: Arc<dyn CadService>,
    cache: Arc<PartCache>,
    role: CadRole,
    /// Only for meshes the command can do without.
    spare: bool,
}

enum Task {
    Parts {
        next: Box<TomlStore>,
        rocket: Box<Rocket>,
        wanted: Wanted,
        /// A part the kernel gives up on is no error of the command: that it
        /// did is what the command wants to know.
        forgiving: bool,
    },
    /// Anything else, answered into the cache under `asked`.
    Ask { asked: String, call: Box<Call> },
    /// What is in a STEP file. That it cannot be used is an answer too.
    Read(body::Reading),
    /// Something the worker may refuse: that it did, and why, is then what the
    /// command finds under `key`.
    Tell { key: String, call: Box<Call> },
    /// How solids meet and fit. One that ends in a fault is an answer too: it
    /// was not checked.
    Solids(Vec<solids::Question>),
    /// Rows of another kernel, for the command to compare. A part this one
    /// cannot build is an answer too.
    Compare(Vec<fill::Comparison>),
}

impl std::fmt::Debug for BuildTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuildTicket")
            .field("revision", &self.revision)
            .field("what", &self.what)
            .finish_non_exhaustive()
    }
}

impl BuildTicket {
    /// The names of what is asked. Solids are asked about one by one, and the
    /// set of what is missing is another one each time.
    fn names(&self) -> Vec<String> {
        match &self.task {
            Task::Solids(questions) => questions.iter().map(|q| q.name().to_owned()).collect(),
            _ => vec![self.what.clone()],
        }
    }

    /// Has everything on it answered into the cache. Blocks for as long as the
    /// kernel works.
    fn build(self) -> Result<(), Fault> {
        match self.task {
            Task::Parts {
                mut next,
                mut rocket,
                wanted,
                forgiving,
            } => {
                let kernel = Kernel {
                    cache: &self.cache,
                    pin: self.cad.kernel_pin(),
                    worker: Some((self.cad.as_ref(), self.role)),
                };
                match settle(&mut next, &mut rocket, &wanted, &kernel) {
                    Err(f) if !forgiving || f.is_unavailable() => Err(f),
                    _ => Ok(()),
                }
            }
            Task::Ask { asked, call } => {
                let answer = (self.cache.request(self.role, *call))
                    .and_then(|r| self.cad.call(r))
                    .map_err(|error| Fault { part: None, error })?;
                self.cache.keep_answer(&asked, Arc::new(answer));
                Ok(())
            }
            Task::Read(r) => (r.run(self.cad.as_ref(), self.role, &self.cache))
                .map_err(|error| Fault { part: None, error }),
            Task::Tell { key, call } => {
                let kernel = Kernel {
                    cache: &self.cache,
                    pin: self.cad.kernel_pin(),
                    worker: Some((self.cad.as_ref(), self.role)),
                };
                match kernel.tell(&key, || *call) {
                    Err(error) if error.code != CadErrorCode::BadRequest => {
                        Err(Fault { part: None, error })
                    }
                    _ => Ok(()),
                }
            }
            Task::Solids(questions) => {
                let kernel = Kernel {
                    cache: &self.cache,
                    pin: self.cad.kernel_pin(),
                    worker: Some((self.cad.as_ref(), self.role)),
                };
                (solids::answer(questions, &kernel)).map_err(|error| Fault { part: None, error })
            }
            Task::Compare(rows) => {
                for c in &rows {
                    match c.build(self.role) {
                        Err(error) if unavailable(&error) => {
                            return Err(Fault { part: None, error });
                        }
                        _ => {}
                    }
                }
                Ok(())
            }
        }
    }
}

/// What a command does when one of its builds ends in a fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnFault {
    /// A part edit: nothing is written.
    Refuse,
    /// A rocket edit: a machine that cannot build parts can still edit the
    /// rocket. Any other fault is the edit's own.
    LeaveIfUnavailable,
    /// Going back to a state: always possible.
    Leave,
}

/// The commands that can be worked out again from the start, and so may have
/// their parts built outside the session's lock.
fn replayable(cmd: &Command) -> Option<OnFault> {
    match cmd {
        Command::ModelPatch(_)
        | Command::ProjectRename(_)
        | Command::ComponentAdd(_)
        | Command::PartPlace(_)
        | Command::ComponentRemove(_)
        | Command::ComponentMove(_) => Some(OnFault::LeaveIfUnavailable),
        Command::HistoryRestore(_) | Command::SnapshotRestore(_) => Some(OnFault::Leave),
        // What is not checked is in the report.
        Command::DesignCheck(_) => Some(OnFault::Leave),
        Command::PartGet(i) if i.meshes => Some(OnFault::Leave),
        Command::PartEdit(_)
        | Command::PartNames(_)
        | Command::PartMeasure(_)
        | Command::ComponentFaces(_)
        | Command::ComponentOutlines(_) => Some(OnFault::Refuse),
        // The file is read, and nothing is built: the parts made with it wait.
        Command::PartImportBody(_) => Some(OnFault::Refuse),
        Command::ExportFile(i) if i.part.is_some() || i.assembly => Some(OnFault::Refuse),
        _ => None,
    }
}

/// True for a command that may build custom parts, which takes as long as the
/// kernel does: run it with [`execute_shared`].
pub fn builds_parts(cmd: &Command) -> bool {
    replayable(cmd).is_some()
}

/// A person at the screen has a worker of their own, so an agent's long batch
/// is not in their way.
fn role_of(ctx: &CallCtx) -> CadRole {
    match ctx.origin {
        Origin::Ui => CadRole::Build,
        _ => CadRole::Batch,
    }
}

enum Attempt<T> {
    Done(Result<T, ApiError>),
    /// Nothing was written: these have to be built first.
    Build(Box<BuildTicket>),
}

/// Runs a command that may need parts built: attempts it, builds what it
/// lacks, and attempts it again. Every attempt starts from the command itself,
/// so its preconditions are checked against the project as it is then.
fn drive<T>(
    on_fault: OnFault,
    role: CadRole,
    mut attempt: impl FnMut(Missing) -> Attempt<T>,
) -> Result<T, ApiError> {
    let mut planned: Option<String> = None;
    let mut asked: BTreeSet<String> = BTreeSet::new();
    let mut moves = 0;
    let mut meshes = true;
    let mut keep = None;
    loop {
        let ticket = match attempt(Missing::Ask { role, meshes }) {
            Attempt::Done(r) => return r,
            Attempt::Build(t) => t,
        };
        let cache = ticket.cache.clone();
        keep.get_or_insert_with(|| cache.keep_all());
        let names = ticket.names();
        let again = names.iter().any(|n| asked.contains(n));
        match planned.replace(ticket.revision.clone()) {
            None => {}
            // One command may need several things, one after another.
            Some(before) if before == ticket.revision && !again => {}
            Some(before) if before == ticket.revision && ticket.spare => {
                meshes = false;
                continue;
            }
            Some(before) if before == ticket.revision => {
                return Err(err(
                    ApiErrorCode::Internal,
                    "a part was built and its result was not kept; nothing is written",
                ));
            }
            Some(_) if moves == REPLAYS => {
                return Err(with_hint(
                    err(
                        ApiErrorCode::Busy,
                        "the project kept changing while this was built; nothing is written",
                    ),
                    "try again when the other edits are done",
                ));
            }
            Some(_) => {
                moves += 1;
                asked.clear();
            }
        }
        let spare = ticket.spare;
        let built = ticket.build();
        // One that ended in a fault may be tried again.
        asked.extend(names.into_iter().filter(|n| cache.fault(n).is_none()));
        let Err(fault) = built else { continue };
        if spare {
            meshes = false;
            continue;
        }
        let leave = match on_fault {
            OnFault::Refuse => false,
            OnFault::LeaveIfUnavailable => fault.is_unavailable(),
            OnFault::Leave => true,
        };
        if !leave {
            return Err(fault.into());
        }
        return match attempt(Missing::Leave) {
            Attempt::Done(r) => r,
            Attempt::Build(_) => Err(err(ApiErrorCode::Internal, "a commit asked for a build")),
        };
    }
}

fn lock(session: &SharedSession) -> std::sync::MutexGuard<'_, Session> {
    session.lock().unwrap_or_else(|e| e.into_inner())
}

/// [`Session::execute`] on a shared session. The lock is free while parts are
/// built, so other commands are answered meanwhile, and may change what this
/// one was worked out from: it is then worked out again.
pub fn execute_shared(
    session: &SharedSession,
    cmd: &Command,
    ctx: &CallCtx,
) -> Result<Response, ApiError> {
    execute_answered(session, cmd, ctx, None)
}

/// [`execute_shared`] with what was answered about the call, when somebody was
/// asked or could have been ([`Session::preflight`]).
pub fn execute_answered(
    session: &SharedSession,
    cmd: &Command,
    ctx: &CallCtx,
    answer: Option<&Preflight>,
) -> Result<Response, ApiError> {
    let _writing = Writing::begin(session, cmd, ctx);
    match replayable(cmd) {
        Some(f) => {
            lock(session).before(cmd, ctx);
            drive(f, role_of(ctx), |m| {
                lock(session).attempt(m, |s| {
                    s.parts.answer = answer.cloned();
                    let r = s.execute_once(cmd, ctx);
                    s.parts.answer = None;
                    r
                })
            })
        }
        None => lock(session).execute_once(cmd, ctx),
    }
}

/// [`execute_answered`], returning the output JSON (`tools/<name>.output`).
pub fn execute_json_shared(
    session: &SharedSession,
    cmd: &Command,
    ctx: &CallCtx,
    answer: Option<&Preflight>,
) -> Result<Value, ApiError> {
    super::output_json(&execute_answered(session, cmd, ctx, answer)?)
}

/// Works out an edit of the project's parts from the project as it is: the
/// new files and their changes ([`TomlStore::preview_part`]). It may run more
/// than once, each time on the state the edit would then be made to, so
/// everything it depends on is to be read, and every precondition checked,
/// from the session it is given.
pub type PlanEdit<'a> = dyn Fn(&Session) -> Result<PlannedEdit, ApiError> + 'a;
pub type PlannedEdit = (TomlStore, Vec<store::FileChange>);

/// What the step of a part edit says.
#[derive(Debug, Clone, Copy)]
pub struct EditInfo<'a> {
    pub tool: &'a str,
    pub title: &'a str,
    pub dry_run: bool,
}

/// [`Session::edit_part`] on a shared session, its lock free while the parts
/// are built.
pub fn edit_part_shared(
    session: &SharedSession,
    plan: &PlanEdit<'_>,
    info: EditInfo<'_>,
    ctx: &CallCtx,
) -> Result<MutationOut, ApiError> {
    drive(OnFault::Refuse, role_of(ctx), |m| {
        lock(session).attempt(m, |s| s.edit_part_once(plan, info, ctx))
    })
}

impl Session {
    /// The project's files as the session holds them.
    pub fn store(&self) -> &TomlStore {
        &self.store
    }

    fn attempt<T>(
        &mut self,
        missing: Missing,
        run: impl FnOnce(&mut Session) -> Result<T, ApiError>,
    ) -> Attempt<T> {
        self.parts.missing = missing;
        self.parts.ticket = None;
        let r = run(self);
        self.parts.missing = Missing::Leave;
        match self.parts.ticket.take() {
            Some(t) => Attempt::Build(t),
            None => Attempt::Done(r),
        }
    }

    /// Runs one command (I2) on the project as it is on disk now
    /// ([`Session::catch_up`]), with the parts it changes built
    /// ([`execute_shared`] for one whose lock others wait for). Commands whose
    /// bodies land later answer `NotImplemented`.
    pub fn execute(&mut self, cmd: &Command, ctx: &CallCtx) -> Result<Response, ApiError> {
        match replayable(cmd) {
            Some(f) => {
                self.before(cmd, ctx);
                drive(f, role_of(ctx), |m| {
                    self.attempt(m, |s| s.execute_once(cmd, ctx))
                })
            }
            None => self.execute_once(cmd, ctx),
        }
    }

    /// Edits custom parts: the documents and what their parts come out as are
    /// one step. A build that ends in a fault, one for want of a worker
    /// included, writes nothing.
    pub fn edit_part(
        &mut self,
        plan: &PlanEdit<'_>,
        info: EditInfo<'_>,
        ctx: &CallCtx,
    ) -> Result<MutationOut, ApiError> {
        drive(OnFault::Refuse, role_of(ctx), |m| {
            self.attempt(m, |s| s.edit_part_once(plan, info, ctx))
        })
    }

    fn edit_part_once(
        &mut self,
        plan: &PlanEdit<'_>,
        info: EditInfo<'_>,
        ctx: &CallCtx,
    ) -> Result<MutationOut, ApiError> {
        self.catch_up();
        let (next, changes) = plan(self)?;
        let writes = changes.into_iter().map(|c| (c.path, c.text)).collect();
        let title = ctx.label.clone().unwrap_or_else(|| info.title.to_owned());
        self.commit(next, writes, info.dry_run, ctx, Some(info.tool), title)
    }

    /// Where each custom part stands, as its document has it.
    pub fn part_states(&self) -> BTreeMap<String, PartState> {
        (self.model.parts.iter())
            .map(|(id, p)| (id.clone(), self.state_of(p.status, p.key.as_deref())))
            .collect()
    }

    /// The components that place a custom part, and where each one's part
    /// stands at the values the component gives it.
    pub fn placed_states(&self) -> BTreeMap<String, (PlacedPart, PartState)> {
        (placed(&self.model))
            .map(|(id, p)| {
                let state = self.state_of(p.status, p.key.as_deref());
                (id.to_owned(), (p.clone(), state))
            })
            .collect()
    }

    fn state_of(&self, status: PartStatus, key: Option<&str>) -> PartState {
        match (status, key) {
            (PartStatus::Cyclic, _) => PartState::Cyclic,
            (PartStatus::Current, key) => match key.and_then(|k| self.parts.differs.get(k)) {
                Some(r) => PartState::Differs(Box::new(r.clone())),
                None => PartState::Current,
            },
            (PartStatus::Pending, None) => PartState::Pending,
            (PartStatus::Pending, key) if self.parts.building.as_deref() == key => {
                PartState::Building
            }
            (PartStatus::Pending, Some(key)) => {
                let build = parts::build_key(key, self.cad.kernel_pin());
                (self.parts.cache.fault(&build)).map_or(PartState::Pending, PartState::Failed)
            }
        }
    }

    /// All the kernel said of a part as it is now: what became of each
    /// feature, warnings, times. `None` when it is not at hand, which says
    /// nothing about the part's row: another machine may have built it.
    pub fn part_built(&self, id: &str) -> Option<Arc<PartBuilt>> {
        let key = self.model.parts.get(id)?.key.as_deref()?;
        let key = parts::build_key(key, self.cad.kernel_pin());
        self.parts.cache.get(&key)
    }

    /// Identifies the part `id` as it is now, for a caller who wants to
    /// change that and nothing else ([`parts::part_revision`]).
    pub fn part_revision(&self, id: &str) -> Option<String> {
        let part = self.store.lock().parts.get(id)?;
        let current = self.model.parts.get(id)?.row.as_ref();
        Some(parts::part_revision(part, current))
    }

    /// Identifies the project's files as they are now
    /// ([`parts::project_revision`]).
    pub fn project_revision(&self) -> String {
        // The STEP files in `lib/bodies/` are among the sources; a font is not.
        let fonts = self.library.fonts.values();
        let fonts = fonts.map(|f| (f.file.id.as_str(), f.file.digest.as_str()));
        parts::project_revision(&self.known, fonts)
    }

    /// Lets the parts of `store` be set in the fonts of the library as it is
    /// now, and has every file they are made with at hand for what is asked of
    /// the kernel.
    pub(super) fn give_files(&self, store: &mut TomlStore) {
        store.set_fonts(self.library.fonts.clone());
        let bodies = store.bodies().map(|(f, bytes)| (f, bytes.clone()));
        let fonts = store.fonts().values().map(|f| (&f.file, f.bytes.clone()));
        self.parts.cache.hold(bodies.chain(fonts));
    }

    /// The part lock of `store` with its headers brought in line with the
    /// documents, or `None` when they are. A document that does not parse
    /// keeps the header and the rows it had.
    pub(super) fn refreshed(&self, store: &TomlStore) -> Option<PartLock> {
        refreshed(store, &|id| self.external.contains_key(&path_of(id)))
    }

    /// The text of `path` as the session last saw it on disk. That is what it
    /// holds, except for a part lock it could not write: a session that only
    /// reads brings its headers in line for itself.
    pub(super) fn known_on_disk(&self, path: &str) -> Option<&String> {
        match &self.lock_on_disk {
            Some(text) if path == PART_LOCK => text.as_ref(),
            _ => self.known.get(path),
        }
    }

    /// Brings the parts of a commit up to date: the headers, the rows that
    /// are at hand, and the files to write. `model` is `next`, evaluated.
    /// Returns what to warn of. When rows are missing and the caller asked for
    /// them, leaves a ticket and fails.
    pub(super) fn settle_parts(
        &mut self,
        next: &mut TomlStore,
        writes: &mut Vec<(String, Option<String>)>,
        model: &mut EvaluatedModel,
        rules: &PartRules,
        dry_run: bool,
    ) -> Result<Vec<String>, ApiError> {
        if next.lock().parts.is_empty() && next.parts().next().is_none() {
            return Ok(Vec::new());
        }
        self.give_files(next);
        if let Some(lock) = self.refreshed(next) {
            next.set_lock(lock);
        }
        if *rules == PartRules::Edit {
            self.refuse_cycle(next)?;
            self.refuse_twin(next)?;
        }
        let mut rocket = Rocket::new(self.library.eval_sources(next.sources()), model);
        self.keep_held(next, &mut rocket, rules);
        let wanted = self.wanted(next, &rocket, rules);
        let left = settle(next, &mut rocket, &wanted, &self.at_hand())?;
        if !left.is_empty()
            && let Missing::Ask { role, .. } = self.parts.missing
            && !self.unfinished
        {
            if !dry_run {
                self.require_writable()?;
            }
            let uses = rocket.uses(next.lock());
            let rows = (left.iter()).filter_map(|id| rocket.part(next.lock(), uses.get(id)?).0.key);
            let faces = rocket.faces().into_iter();
            let faces = faces.filter(|u| left.contains(&u.id())).map(|u| u.key);
            let what: Vec<String> = rows.chain(faces).collect();
            self.parts.ticket = Some(Box::new(BuildTicket {
                revision: self.project_revision(),
                what: format!("rows {}", what.join(" ")),
                task: Task::Parts {
                    next: Box::new(next.clone()),
                    rocket: Box::new(rocket),
                    wanted,
                    forgiving: false,
                },
                cad: self.cad.clone(),
                cache: self.parts.cache.clone(),
                role,
                spare: false,
            }));
            return Err(err(ApiErrorCode::Internal, "parts have to be built first"));
        }
        self.write_parts(next, writes, &rocket);
        let is_placed = rocket.placed().next().is_some();
        if is_placed {
            // Its mass, its length, where it puts what hangs on it, and the
            // hash of the model are those of the rows.
            *model = self.evaluate(next, &EvalOptions::default());
        } else {
            model.parts = rocket.parts(next.lock());
        }
        let mut said = warnings(&left, rules);
        if *rules == PartRules::Edit {
            said.extend(
                self.faces_not_there(next.lock(), &rocket)
                    .into_iter()
                    .map(|(_, why)| why),
            );
        }
        if is_placed && *rules == PartRules::Edit {
            said.extend(self.newly_failed(model));
        }
        Ok(said)
    }

    /// Brings the rows of `next` in line with what the commit is, before
    /// anything is built: a state may come back without a row the project has
    /// by now, and a row that is to be made again has to go.
    fn keep_held(&self, next: &mut TomlStore, rocket: &mut Rocket, rules: &PartRules) {
        let mut lock = next.lock().clone();
        if let PartRules::Accept(rows) = rules {
            for p in lock.parts.values_mut() {
                p.rows.retain(|r| !rows.values().any(|k| *k == r.key));
            }
        } else {
            // One row can give another part its key.
            for _ in 0..=lock.parts.len() {
                let mut found = false;
                for used in rocket.uses(&lock).values() {
                    let p = rocket.part(&lock, used).0;
                    let held = self.store.lock().parts.get(&used.document);
                    if let (PartStatus::Pending, Some(key), Some(held)) = (p.status, &p.key, held)
                        && let Some(row) = held.row(key)
                        && let Some(part) = lock.parts.get_mut(&used.document)
                    {
                        part.put_row(row.clone());
                        found = true;
                    }
                }
                for u in rocket.faces() {
                    let at = |l: &PartLock| l.face(&u.component, &u.face, &u.key).cloned();
                    if at(&lock).is_none()
                        && let Some(row) = at(self.store.lock())
                    {
                        lock.put_face(row);
                        found = true;
                    }
                }
                if !found {
                    break;
                }
                rocket.refresh(&lock);
            }
        }
        if lock != *next.lock() {
            next.set_lock(lock);
            rocket.refresh(next.lock());
        }
    }

    /// What a commit has to bring rows for: everything it leaves pending that
    /// was not so before, and the parts an edit puts into the rocket, which
    /// may have waited since the project was opened with nobody to build them.
    fn wanted(&self, next: &TomlStore, rocket: &Rocket, rules: &PartRules) -> Wanted {
        match rules {
            PartRules::Fill(id) => Wanted::Only(BTreeSet::from([id.clone()])),
            PartRules::Accept(rows) => Wanted::Only(rows.keys().cloned().collect()),
            PartRules::Edit | PartRules::Restore => {
                let plain = self.model.parts.iter();
                let plain = plain.map(|(id, p)| (id.clone(), p.status, p.key.as_ref()));
                let in_rocket = placed(&self.model)
                    .map(|(_, p)| (parts::used_by(p).id(), p.status, p.key.as_ref()));
                let waited: BTreeMap<String, &String> = (plain.chain(in_rocket))
                    .filter(|(_, status, _)| *status == PartStatus::Pending)
                    .filter_map(|(id, _, key)| Some((id, key?)))
                    .collect();
                let had: BTreeSet<(&str, String)> = (placed(&self.model))
                    .map(|(c, p)| (c, parts::used_by(p).id()))
                    .collect();
                let put_in: BTreeSet<String> = (rocket.placed())
                    .map(|(c, p)| (c.id.as_str(), parts::used_by(p).id()))
                    .filter(|p| *rules == PartRules::Edit && !had.contains(p))
                    .map(|(_, used)| used)
                    .collect();
                let still = (rocket.uses(next.lock()).into_iter()).filter(|(id, used)| {
                    !put_in.contains(id)
                        && (waited.get(id)).is_some_and(|k| {
                            rocket.part(next.lock(), used).0.key.as_ref() == Some(*k)
                        })
                });
                let known = self.store.lock();
                let before: BTreeSet<_> = (self.rocket().faces().into_iter())
                    .filter(|u| known.face(&u.component, &u.face, &u.key).is_none())
                    .collect();
                // A mount somebody has just made is wanted, whoever else waits for
                // the same face.
                let mounts = |m: &EvaluatedModel| -> BTreeSet<String> {
                    (placed(m).filter(|(_, p)| p.mount.as_ref().is_some_and(|m| m.face)))
                        .map(|(id, p)| {
                            format!("{id} {:?}", p.mount.as_ref().map(|m| (&m.on, &m.at)))
                        })
                        .collect()
                };
                let new = !mounts(&rocket.model(next.lock())).is_subset(&mounts(&self.model));
                let faces = (rocket.faces().into_iter()).filter(|u| !new && before.contains(u));
                let faces: Vec<String> = faces.map(|u| u.id()).collect();
                Wanted::AllBut(still.map(|(id, _)| id).chain(faces).collect())
            }
        }
    }

    /// What the kernel has answered already, with nobody to ask for more.
    fn at_hand(&self) -> Kernel<'_> {
        Kernel {
            cache: &self.parts.cache,
            pin: self.cad.kernel_pin(),
            worker: None,
        }
    }

    /// The faces parts are to be mounted on that the kernel says are not there,
    /// and what it says.
    fn faces_not_there(&self, lock: &PartLock, rocket: &Rocket) -> Vec<(FaceUse, String)> {
        (rocket.faces().into_iter())
            .filter_map(|u| {
                let why = no_such_face(lock, rocket, &u, &self.at_hand())?;
                Some((u, why))
            })
            .collect()
    }

    /// Features that fail at the values the rocket now gives a placed part:
    /// the edit goes through, as it does for a part that is not placed, but
    /// the rocket has a part without them.
    fn newly_failed(&self, model: &EvaluatedModel) -> Vec<String> {
        let before: BTreeSet<&String> = (placed(&self.model))
            .filter_map(|(_, p)| p.key.as_ref())
            .collect();
        (placed(model))
            .filter_map(|(id, p)| {
                let key = p.key.as_ref().filter(|k| !before.contains(k))?;
                let built =
                    (self.parts.cache).get(&parts::build_key(key, self.cad.kernel_pin()))?;
                let failed: Vec<String> = (failed(self.store.part(&p.document), &built).iter())
                    .map(|(name, _)| format!("`{name}`"))
                    .collect();
                (!failed.is_empty()).then(|| {
                    format!(
                        "`{id}` places the part `{}`, which at these values comes out without {}",
                        p.document,
                        failed.join(", ")
                    )
                })
            })
            .collect()
    }

    /// Puts the part files `next` has and the disk does not into `writes`,
    /// without the rows nothing refers to any more.
    fn write_parts(
        &self,
        next: &mut TomlStore,
        writes: &mut Vec<(String, Option<String>)>,
        rocket: &Rocket,
    ) {
        // Records a build added. A file that does not parse is left as it is,
        // unless the commit replaces it.
        let paths: Vec<String> = next.parts().map(|(id, _)| path_of(id)).collect();
        for path in paths {
            let text = next.text(&path);
            if let Some(w) = writes.iter_mut().find(|(p, _)| *p == path) {
                w.1 = text;
            } else if !self.external.contains_key(&path)
                && self.known_on_disk(&path) != text.as_ref()
            {
                writes.push((path, text));
            }
        }
        if next.text(PART_LOCK).as_ref() != self.known_on_disk(PART_LOCK) {
            let mut lock = next.lock().clone();
            let mut keys: BTreeMap<String, Option<BTreeSet<String>>> = BTreeMap::new();
            for used in rocket.uses(&lock).into_values() {
                let p = rocket.part(&lock, &used).0;
                let of = keys
                    .entry(used.document)
                    .or_insert_with(|| Some(BTreeSet::new()));
                match (p.status, p.key) {
                    (PartStatus::Current, Some(key)) => {
                        if let Some(keys) = of {
                            keys.insert(key);
                        }
                    }
                    // The rows of a pending part may be wanted again: an edit
                    // by hand is often taken back by hand.
                    _ => *of = None,
                }
            }
            for (id, keys) in keys {
                if let (Some(keys), Some(part)) = (keys, lock.parts.get_mut(&id)) {
                    part.keep_rows(&keys.iter().map(String::as_str).collect());
                }
            }
            // A face nothing is mounted on any more goes. A stale row stays,
            // as the rows of a pending part do.
            let faces = rocket.faces();
            lock.faces.retain(|f| {
                (faces.iter()).any(|u| (&u.component, &u.face) == (&f.component, &f.face))
            });
            if lock != *next.lock() {
                next.set_lock(lock);
            }
        }
        // A restore brings its own lock along; what counts is `next`'s.
        writes.retain(|(p, _)| p != PART_LOCK);
        let text = next.text(PART_LOCK);
        if self.external.contains_key(PART_LOCK) || self.known_on_disk(PART_LOCK) != text.as_ref() {
            writes.push((PART_LOCK.to_owned(), text));
        }
    }

    /// Refuses an edit that makes a part use itself.
    fn refuse_cycle(&self, next: &TomlStore) -> Result<(), ApiError> {
        let Some(circle) = parts::order(next.lock()).cycle else {
            return Ok(());
        };
        if parts::order(self.store.lock()).cycle.is_some() {
            // It was there before, and this edit may be the first half of
            // taking it apart.
            return Ok(());
        }
        let message = format!(
            "a part cannot be made from itself: {}",
            circle.join(" uses ")
        );
        let mut d = Diagnostic::new(rw_part::diag::E_CYCLE, None, message.clone());
        d.file = circle.first().map(|id| path_of(id));
        let mut e = with_hint(
            err(ApiErrorCode::InvalidInput, message),
            "cut the parts with a third one, or draw one of them without the other",
        );
        e.diagnostics.push(d);
        Err(e)
    }
}

/// True when `path` holds a part document, the part lock or a body: a commit
/// that writes one goes through the journal, alone or not.
pub(super) fn is_part_file(path: &str) -> bool {
    matches!(
        source_kind(path),
        Some(SourceKind::Part | SourceKind::PartLock | SourceKind::Body)
    )
}

/// The components of `model` that place a custom part.
fn placed(model: &EvaluatedModel) -> impl Iterator<Item = (&str, &PlacedPart)> {
    model.components.iter().filter_map(|c| match &c.shape {
        EvalShape::Part(p) => Some((c.id.as_str(), &**p)),
        _ => None,
    })
}

/// The features `built` is without, each by its name in `doc`, and why.
fn failed(doc: Option<&PartDoc>, built: &PartBuilt) -> Vec<(String, String)> {
    (built.features.iter())
        .filter(|r| r.status == FeatureStatus::Failed)
        .map(|r| {
            let f = doc.and_then(|d| d.features.iter().find(|f| f.id == r.id));
            let why = r.message.as_deref().unwrap_or("it does not build");
            (f.map_or(&r.id, |f| &f.name).clone(), why.to_owned())
        })
        .collect()
}

/// Refuses to export `built`, the part `id`, when it is without a feature its
/// document has: nobody is to print what looks finished and is not.
fn refuse_failed(id: &str, doc: &PartDoc, built: &PartBuilt) -> Result<(), ApiError> {
    let failed = failed(Some(doc), built);
    if failed.is_empty() {
        return Ok(());
    }
    let mut d = rw_check::failed_features(None, id, &failed);
    d.file = Some(path_of(id));
    let names: Vec<String> = failed.iter().map(|(n, _)| format!("`{n}`")).collect();
    let mut e = with_hint(
        err(
            ApiErrorCode::InvalidInput,
            format!(
                "the part `{id}` is not exported, as it comes out without {}",
                names.join(", ")
            ),
        ),
        "mend or delete what does not build with part_edit, or suppress it if the part is meant \
         to be without",
    );
    e.diagnostics.push(d);
    Err(e)
}

/// The parts `id` is made with.
fn used_parts<'l>(lock: &'l PartLock, id: &str) -> impl Iterator<Item = &'l str> {
    (lock.parts.get(id).into_iter())
        .flat_map(|p| &p.uses)
        .filter_map(|u| u.strip_prefix(parts::USES_PART))
}

/// The files `id` is made with.
fn used_bodies<'l>(lock: &'l PartLock, id: &str) -> impl Iterator<Item = &'l str> {
    (lock.parts.get(id).into_iter())
        .flat_map(|p| &p.uses)
        .filter_map(|u| Some(parts::body_used(u)?.0))
}

fn refreshed(store: &TomlStore, unread: &dyn Fn(&str) -> bool) -> Option<PartLock> {
    let old = store.lock();
    let mut lock = PartLock {
        faces: old.faces.clone(),
        ..PartLock::default()
    };
    for (id, doc) in store.parts() {
        let mut header = doc.lock_header();
        // A document does not know whether a name is a part's or a file's, nor
        // what is in the file. Where both are there the part is meant, also
        // when it cannot be read just now.
        for u in &mut header.uses {
            if let Some(other) = u.strip_prefix(parts::USES_PART)
                && store.part(other).is_none()
                && !(unread(other) && old.parts.contains_key(other))
                && let Some(b) = store.body(other)
            {
                *u = parts::uses_body(other, &b.digest);
            }
        }
        header.uses.extend(doc.fonts().into_iter().map(|f| {
            let digest = store.fonts().get(f).map(|x| x.file.digest.as_str());
            parts::uses_font(f, digest)
        }));
        header.uses.sort();
        if let Some(p) = old.parts.get(id) {
            header.rows.clone_from(&p.rows);
        }
        lock.parts.insert(id.to_owned(), header);
    }
    for (id, p) in &old.parts {
        if !lock.parts.contains_key(id) && unread(id) {
            lock.parts.insert(id.clone(), p.clone());
        }
    }
    (lock.parts != old.parts).then_some(lock)
}

fn warnings(left: &[String], rules: &PartRules) -> Vec<String> {
    if left.is_empty() || matches!(rules, PartRules::Fill(_) | PartRules::Accept(_)) {
        return Vec::new();
    }
    // The name of a face is in quotes already ([`FaceUse::id`]).
    let (faces, parts): (Vec<&String>, Vec<&String>) =
        left.iter().partition(|id| id.starts_with('`'));
    let mut out = Vec::new();
    if !parts.is_empty() {
        let names: Vec<String> = parts.iter().map(|id| format!("`{id}`")).collect();
        let them = match names.len() {
            1 => "this part has",
            _ => "these parts have",
        };
        out.push(format!(
            "not built yet: {}; {them} no volume, mass or box until the CAD worker has built what changed",
            names.join(", ")
        ));
    }
    if !faces.is_empty() {
        let names: Vec<&str> = faces.iter().map(|f| f.as_str()).collect();
        out.push(format!(
            "not worked out yet: where {} is; what is mounted there sits where `attach` alone puts it until the CAD worker has looked",
            names.join(", ")
        ));
    }
    out
}

impl From<Fault> for ApiError {
    fn from(f: Fault) -> Self {
        let mut e = api_error(f.error);
        if let Some(part) = f.part {
            e.message = format!(
                "part `{part}` could not be built, and nothing is written: {}",
                e.message
            );
        }
        e
    }
}

impl Fault {
    /// There is no worker to ask, or not the right one: nothing is wrong with
    /// the part.
    fn is_unavailable(&self) -> bool {
        unavailable(&self.error)
    }
}

fn bad_answer(message: &str) -> ApiError {
    api_error(CadError::new(CadErrorCode::BadReply, message))
}

fn unavailable(e: &CadError) -> bool {
    matches!(
        e.code,
        CadErrorCode::Unavailable | CadErrorCode::ProtocolMismatch | CadErrorCode::PinMismatch
    )
}
