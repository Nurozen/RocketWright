//! Building what a hand edit, a checkout or an import left pending.
//!
//! A fill is a commit of its own ([`rw_api::STEP_FILL`]) of one part's row,
//! and of the records its build added. Undo steps over it: it is not something
//! anybody did. A result is only written while the part still has the key it
//! was built from; otherwise it stays in the cache and the part is looked at
//! again.
//!
//! When nothing is pending, the filler looks at the rows another kernel made.
//! One this kernel agrees with stays as it is; a difference is kept for a
//! person to accept ([`Session::accept_rebuilt`]).
//!
//! A clone has the rows of its parts and nothing they are drawn from. The filler
//! has those made next, from the last part on: whoever opens the project asks for
//! them from the first, of another worker, and the two meet.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Weak, mpsc};

use rw_api::{ApiError, ApiErrorCode, CallCtx, MutationOut, Origin, STEP_FILL};
use rw_model::parts::{self, PartUse, Rocket};
use rw_model::{EvalPart, PartRow, PartStatus};
use rw_part::document::path_of;
use rw_part::worker::{BuildPart, CadError, PartBuilt};

use super::settle::{Kernel, Wanted, face_question, no_such_face, request, row};
use super::upgrade::{Rebuilt, explained};
use super::{BuildTicket, Missing, PartRules, Session, SharedSession, Task, err, unavailable};
use crate::cad::cache::PartCache;
use crate::cad::{CadRole, CadService};
use crate::session::{CommitOptions, SessionEvent, URI_CHECK, URI_MODEL};

/// Builds pending parts in the background. It ends with the session.
pub struct PartFiller {
    pub(super) _thread: std::thread::JoinHandle<()>,
}

impl std::fmt::Debug for PartFiller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PartFiller").finish_non_exhaustive()
    }
}

impl PartFiller {
    /// Starts one for `session`: it looks at the parts now, and again after
    /// every change.
    pub fn start(session: &SharedSession) -> std::io::Result<PartFiller> {
        let (tx, rx) = mpsc::channel::<()>();
        let _ = tx.send(());
        super::lock(session).on_event(move |e| {
            // That a call began or ended changes no part.
            if e.uris != [super::URI_WRITING] {
                let _ = tx.send(());
            }
        });
        let session: Weak<_> = Arc::downgrade(session);
        let thread = std::thread::Builder::new()
            .name("rw-fill".into())
            .spawn(move || {
                // Ends when the session, which holds the sender, is dropped.
                while rx.recv().is_ok() {
                    while rx.try_recv().is_ok() {}
                    // Not held while the kernel works, so that closing the
                    // project does not wait for it.
                    let r = fill(true, |step| {
                        let Some(s) = session.upgrade() else {
                            return Ok(None);
                        };
                        step(&mut super::lock(&s))
                    });
                    if let Err(e) = r {
                        eprintln!("rocketwright: writing a built part: {}", e.message);
                    }
                }
            })?;
        Ok(PartFiller { _thread: thread })
    }
}

/// One thing to do without the session.
pub(super) enum Job {
    Fill {
        id: String,
        key: String,
        ticket: Box<BuildTicket>,
    },
    Compare(Box<Comparison>),
    /// The meshes of a part whose row is there.
    Draw(Box<Drawing>),
    /// Questions about solids the report waits for.
    Solids(Box<BuildTicket>),
}

/// A row of another kernel to be built again.
pub(super) struct Comparison {
    request: BuildPart,
    cad: Arc<dyn CadService>,
    cache: Arc<PartCache>,
    held: PartRow,
}

/// A part to be built for what it is drawn from.
pub(super) struct Drawing {
    pub(super) request: BuildPart,
    cad: Arc<dyn CadService>,
    cache: Arc<PartCache>,
}

/// Runs a step with the session, and returns the next job.
type Step<'a> = dyn FnMut(&mut Session) -> Result<Option<Job>, ApiError> + 'a;

/// Builds everything pending that can be built. `with` gives the session to a
/// step; it is free in between, while the kernel works. `solids`: then has the
/// meshes made and the solids checked too, for the people who look at them.
pub(super) fn fill(
    solids: bool,
    mut with: impl FnMut(&mut Step<'_>) -> Result<Option<Job>, ApiError>,
) -> Result<(), ApiError> {
    let next = |s: &mut Session, last: Option<(&str, &str)>| {
        let job = s.next_job(last);
        if !solids {
            return job;
        }
        job.or_else(|| s.next_drawing())
            .or_else(|| s.next_solids().map(Job::Solids))
    };
    let mut keep = None;
    // The questions about solids that were answered in this run.
    let mut answered: BTreeSet<String> = BTreeSet::new();
    let mut job = with(&mut |s| {
        keep = Some(s.parts.cache.keep_all());
        Ok(next(s, None))
    })?;
    while let Some(now) = job {
        job = match now {
            Job::Fill { id, key, ticket } => {
                let result = ticket.build();
                let gone = result.as_ref().is_err_and(|f| f.is_unavailable());
                let built = result.is_ok();
                with(&mut |s| {
                    s.parts.building = None;
                    if built {
                        s.commit_fill(&id)?;
                    }
                    // With no worker there is none for the next part either.
                    Ok(if gone {
                        None
                    } else {
                        next(s, Some((&id, &key)))
                    })
                })?
            }
            Job::Compare(c) => {
                let Some(found) = c.run() else { return Ok(()) };
                with(&mut |s| {
                    s.look_taken(&c, found.clone());
                    Ok(next(s, None))
                })?
            }
            Job::Draw(d) => {
                let gone = d.run();
                with(&mut |s| Ok(if gone { None } else { next(s, None) }))?
            }
            Job::Solids(ticket) => {
                let (cache, names) = (ticket.cache.clone(), ticket.names());
                // Asked again, it would be asked for ever.
                let lost: Vec<&String> = names.iter().filter(|n| answered.contains(*n)).collect();
                for name in &lost {
                    cache.note_fault(name, "its answer could not be kept".to_owned());
                }
                let gone = lost.is_empty() && ticket.build().is_err();
                answered.extend(names.into_iter().filter(|n| cache.fault(n).is_none()));
                with(&mut |s| {
                    if s.look_again() {
                        s.emit(SessionEvent {
                            uris: vec![URI_CHECK],
                            origin: Origin::Watcher,
                            step: None,
                        });
                    }
                    Ok(if gone { None } else { next(s, None) })
                })?
            }
        };
    }
    Ok(())
}

impl Drawing {
    /// Returns whether there is no worker to ask. A part this kernel gives up on
    /// has its row, and is looked at as such by whoever asks for it.
    fn run(self) -> bool {
        let kernel = Kernel {
            cache: &self.cache,
            pin: self.cad.kernel_pin(),
            worker: Some((self.cad.as_ref(), CadRole::Batch)),
        };
        (kernel.get(self.request)).is_err_and(|e| unavailable(&e))
    }
}

impl Comparison {
    /// What this kernel makes, if that is something else. `None` when there is
    /// no worker to ask.
    fn run(&self) -> Option<Option<Rebuilt>> {
        if self.build(CadRole::Batch).is_err_and(|e| unavailable(&e)) {
            return None;
        }
        let found = self.known()?;
        self.cache.confirm(&self.request.key);
        Some(found)
    }

    /// Has the answer put into the cache, or why there is none.
    pub(super) fn build(&self, role: CadRole) -> Result<(), CadError> {
        let kernel = Kernel {
            cache: &self.cache,
            pin: self.cad.kernel_pin(),
            worker: Some((self.cad.as_ref(), role)),
        };
        let built = kernel.get(self.request.clone()).map(|_| ());
        if let Err(e) = built.as_ref()
            && !unavailable(e)
        {
            self.cache.keep_fault(&self.request.key, e);
        }
        built
    }

    /// [`Comparison::run`] of what is in the cache, `None` when nothing is.
    fn known(&self) -> Option<Option<Rebuilt>> {
        if let Some(b) = self.cache.get(&self.request.key) {
            if b.is_made_up() {
                // No kernel made it: it is no reason to doubt what one did.
                return Some(None);
            }
            return Some(self.compared(&b, self.cad.kernel_pin()));
        }
        // The part it was is still in the project, and may be in the rocket:
        // that nobody can make it here any more has to be said.
        let how = self.cache.fault(&self.request.key)?;
        Some(Some(not_built(how)))
    }

    fn compared(&self, now: &PartBuilt, pin: &str) -> Option<Rebuilt> {
        let part = &self.request.part;
        let doc = rw_part::document::parse(&path_of(&part.id), &part.document).ok();
        let (key, inputs) = (self.held.key.clone(), self.held.inputs.clone());
        let Some(row) = row(key, pin, inputs, now, doc.as_ref()) else {
            return Some(Rebuilt {
                row: None,
                changes: vec!["it measures something that is not a number".to_owned()],
            });
        };
        let was = parts::build_key(&self.held.key, &self.held.pin);
        let was = self.cache.get(&was);
        let changes = explained((&self.held, &row), was.as_deref(), now, doc.as_ref());
        (!changes.is_empty()).then_some(Rebuilt {
            row: Some(row),
            changes,
        })
    }
}

fn not_built(how: String) -> Rebuilt {
    Rebuilt {
        row: None,
        changes: vec![how],
    }
}

/// [`Session::fill_parts`] on a shared session, its lock free while the kernel
/// works.
pub fn fill_parts_shared(session: &SharedSession) -> Result<(), ApiError> {
    fill(false, |step| step(&mut super::lock(session)))
}

impl Session {
    /// Builds every pending part that can be built, each in a step of its own.
    /// Without a worker they stay pending, which is no error.
    pub fn fill_parts(&mut self) -> Result<(), ApiError> {
        fill(false, |step| step(self))
    }

    /// [`Session::fill_parts`] for somebody who asks for it: what ended in a fault
    /// is tried once more, which nobody does on their own.
    pub(in crate::session) fn build_again(&mut self) -> Result<(), ApiError> {
        let (lock, rocket, pin) = (self.store.lock(), self.rocket(), self.cad.kernel_pin());
        for used in rocket.uses(lock).values() {
            if let Some(key) = rocket.part(lock, used).0.key {
                (self.parts.cache).forget_fault(&parts::build_key(&key, pin));
            }
        }
        for face in rocket.faces() {
            if let Some(asked) = face_question(lock, &rocket, &face, pin) {
                self.parts.cache.forget_fault(&asked);
            }
        }
        self.fill_parts()
    }

    /// Keeps what a comparison found, and tells whoever shows the parts: an
    /// agreement is news too, for a report that says a part is not looked at.
    fn look_taken(&mut self, c: &Comparison, found: Option<Rebuilt>) {
        match found {
            Some(r) => self.parts.differs.insert(c.held.key.clone(), r),
            None => self.parts.differs.remove(&c.held.key),
        };
        self.emit(SessionEvent {
            uris: vec![URI_MODEL],
            origin: Origin::Watcher,
            step: None,
        });
    }

    /// The next part to build, or to compare. `last` is the use just built and
    /// its key: if it still wants that, it could not be filed. Another part may
    /// have the same key, when one document is a copy of the other.
    fn next_job(&mut self, last: Option<(&str, &str)>) -> Option<Job> {
        self.limit_worker();
        // A file that does not parse holds text this must not write over.
        if !self.writable || !self.external.is_empty() || self.unfinished {
            return None;
        }
        let pin = self.cad.kernel_pin().to_owned();
        let lock = self.store.lock();
        let rocket = self.rocket();
        let uses = rocket.uses(lock);
        let now: BTreeMap<&String, EvalPart> = (uses.iter())
            .map(|(id, used)| (id, rocket.part(lock, used).0))
            .collect();
        let current = |id: &String| (now.get(id)).is_none_or(|p| p.status == PartStatus::Current);
        // A document as it is first: its placed values find its records then.
        let plain = parts::order(lock).ids;
        let placed = uses.keys().filter(|id| !plain.contains(id));
        let ids: Vec<&String> = plain.iter().chain(placed).collect();
        for id in &ids {
            let Some((PartStatus::Pending, Some(key))) =
                now.get(id).map(|p| (p.status, p.key.as_deref()))
            else {
                continue;
            };
            let build = parts::build_key(key, &pin);
            if last == Some((id.as_str(), key)) && self.parts.cache.fault(&build).is_none() {
                let how = "its result could not be written".to_owned();
                self.parts.cache.note_fault(&build, how);
            }
            if self.parts.cache.fault(&build).is_some()
                || !rocket.needs(lock, &uses[*id]).iter().all(current)
            {
                continue;
            }
            let ticket = self.fill_ticket(&rocket, id);
            let (id, key) = ((*id).clone(), key.to_owned());
            self.parts.building = Some(key.clone());
            return Some(Job::Fill { id, key, ticket });
        }
        for u in rocket.faces() {
            let (id, key) = (u.id(), u.key.clone());
            // One just measured that is still not there could not be written.
            if lock.face(&u.component, &u.face, &u.key).is_some()
                || last == Some((id.as_str(), key.as_str()))
                || no_such_face(lock, &rocket, &u, &self.at_hand()).is_some()
            {
                continue;
            }
            let ticket = self.fill_ticket(&rocket, &id);
            self.parts.building = Some(key.clone());
            return Some(Job::Fill { id, key, ticket });
        }
        for id in &ids {
            let Some(held) = now.get(id).and_then(|p| p.row.as_ref()) else {
                continue;
            };
            let build = parts::build_key(&held.key, &pin);
            if held.pin == pin || self.parts.cache.is_confirmed(&build) {
                continue;
            }
            let c = self.comparison(&rocket, &uses[*id], held)?;
            return Some(Job::Compare(Box::new(c)));
        }
        None
    }

    /// To build `held`, the row of a use of a part, again with this kernel.
    fn comparison(&self, rocket: &Rocket, used: &PartUse, held: &PartRow) -> Option<Comparison> {
        let pin = self.cad.kernel_pin();
        Some(Comparison {
            request: request(&self.store, rocket, used, &held.key, pin)?,
            cad: self.cad.clone(),
            cache: self.parts.cache.clone(),
            held: held.clone(),
        })
    }

    /// The rows another kernel made which this session has not compared, of the
    /// part `id` or of all.
    fn uncompared(&self, id: Option<&str>) -> Vec<Comparison> {
        let pin = self.cad.kernel_pin();
        let (lock, rocket) = (self.store.lock(), self.rocket());
        (rocket.uses(lock).into_values())
            .filter(|used| id.is_none_or(|id| used.document == id))
            .filter_map(|used| {
                let held = rocket.part(lock, &used).0.row?;
                let build = parts::build_key(&held.key, pin);
                let done = held.pin == pin || self.parts.cache.is_confirmed(&build);
                (!done).then(|| self.comparison(&rocket, &used, &held))?
            })
            .collect()
    }

    /// Takes up what an earlier session found of the rows another kernel made:
    /// the build it compared is kept, and so is that there was none. A command
    /// that runs by itself builds nothing to say how a part is, and would call
    /// one that was compared a minute ago not compared. A part that could not be
    /// built is told of, and tried again by whoever builds.
    pub(in crate::session) fn recall_comparisons(&mut self) {
        for c in self.uncompared(None) {
            let key = &c.request.key;
            let found = match c.known() {
                Some(found) => {
                    c.cache.confirm(key);
                    found
                }
                None => c.cache.kept_fault(key).map(not_built),
            };
            if let Some(r) = found {
                self.parts.differs.insert(c.held.key.clone(), r);
            }
        }
    }

    /// Compares the rows another kernel made of the part `id` where nobody has
    /// yet: a program that answers one command has no filler that did. Fails
    /// with a ticket when they have to be built first.
    fn compare_now(&mut self, id: &str) -> Result<(), ApiError> {
        let open = self.uncompared(Some(id));
        let mut unbuilt = Vec::new();
        for c in open {
            match c.known() {
                Some(found) => {
                    c.cache.confirm(&c.request.key);
                    self.look_taken(&c, found);
                }
                None => unbuilt.push(c),
            }
        }
        if unbuilt.is_empty() || self.parts.missing == Missing::Leave {
            return Ok(());
        }
        let keys: Vec<&str> = unbuilt.iter().map(|c| c.request.key.as_str()).collect();
        let what = format!("compare {}", keys.join(" "));
        Err(self.leave(what, Task::Compare(unbuilt)))
    }

    /// The next part whose meshes are gone, or were never made here. One that
    /// another worker has now is left to it, and none is made twice: more parts
    /// than the disk is given room for would go round for ever.
    pub(super) fn next_drawing(&mut self) -> Option<Job> {
        if !self.external.is_empty() || self.unfinished {
            return None;
        }
        let pin = self.cad.kernel_pin().to_owned();
        let lock = self.store.lock();
        let rocket = self.rocket();
        let uses = rocket.uses(lock);
        let cache = &self.parts.cache;
        let request = uses.values().rev().find_map(|used| {
            let held = rocket.part(lock, used).0.row?;
            let build = parts::build_key(&held.key, &pin);
            let there = cache.get(&build);
            if there.is_some_and(|b| cache.meshes.has_all(&b.meshes))
                || self.parts.drawn.contains(&build)
                || cache.is_making(&build)
                || cache.fault(&build).is_some()
            {
                return None;
            }
            request(&self.store, &rocket, used, &held.key, &pin)
        })?;
        self.parts.drawn.insert(request.key.clone());
        Some(Job::Draw(Box::new(Drawing {
            request,
            cad: self.cad.clone(),
            cache: self.parts.cache.clone(),
        })))
    }

    /// To build the use or measure the face `id` by itself.
    fn fill_ticket(&self, rocket: &Rocket, id: &str) -> Box<BuildTicket> {
        Box::new(BuildTicket {
            revision: self.project_revision(),
            what: String::new(),
            task: Task::Parts {
                next: Box::new(self.store.clone()),
                rocket: Box::new(rocket.clone()),
                wanted: Wanted::Only(BTreeSet::from([id.to_owned()])),
                forgiving: false,
            },
            cad: self.cad.clone(),
            cache: self.parts.cache.clone(),
            role: CadRole::Batch,
            spare: false,
        })
    }

    pub(super) fn rocket(&self) -> Rocket {
        Rocket::new(self.library.eval_sources(self.store.sources()), &self.model)
    }

    /// Writes down the row of the use `id` ([`parts::PartUse::id`]) as it is
    /// now, when a command has just had it built: what a build made is in the project whoever asked for
    /// it. Returns whether there was anything to write. A project this session
    /// may not write keeps its pending row, which is no error of a read.
    pub(super) fn file_built(&mut self, id: &str) -> bool {
        let pending = self.pending().any(|(used, _)| used == id);
        if !pending || !self.writable || !self.external.is_empty() || self.unfinished {
            return false;
        }
        // A fill leaves what is not in the cache; it never asks for a build.
        let missing = std::mem::replace(&mut self.parts.missing, Missing::Leave);
        let done = self.commit_fill(id);
        self.parts.missing = missing;
        if let Err(e) = &done {
            eprintln!("rocketwright: writing a built part: {}", e.message);
        }
        done.is_ok()
    }

    /// True when a session that only reads has a build of a part at hand which
    /// the project does not have the row of. Whoever may write can then file it
    /// by running the same command.
    pub fn has_unfiled_builds(&self) -> bool {
        let pin = self.cad.kernel_pin();
        let built = |k: &str| self.parts.cache.get(&parts::build_key(k, pin)).is_some();
        !self.writable && self.pending().any(|(_, key)| built(key))
    }

    /// What waits for its row, by [`parts::PartUse::id`], and its key: parts as
    /// their documents are, and at the values the rocket gives them.
    fn pending(&self) -> impl Iterator<Item = (String, &str)> {
        let plain = self.model.parts.iter();
        let plain = plain.map(|(id, p)| (id.clone(), p.status, &p.key));
        let placed = super::placed(&self.model);
        let placed = placed.map(|(_, p)| (parts::used_by(p).id(), p.status, &p.key));
        plain
            .chain(placed)
            .filter(|(_, status, _)| *status == PartStatus::Pending)
            .filter_map(|(id, _, key)| Some((id, key.as_deref()?)))
    }

    /// Commits the row of the use `id` from the cache. Writes nothing when it
    /// has another key by now, or its row already, or nobody uses it any more.
    fn commit_fill(&mut self, id: &str) -> Result<(), ApiError> {
        self.catch_up();
        if !self.external.is_empty() {
            return Ok(());
        }
        let ctx = CallCtx {
            origin: Origin::Watcher,
            thread: None,
            turn: None,
            tool_call: None,
            label: None,
        };
        let options = CommitOptions {
            kind: Some(STEP_FILL.to_owned()),
            parts: PartRules::Fill(id.to_owned()),
            ..CommitOptions::default()
        };
        let title = format!("Built {id}");
        self.commit_with(
            self.store.clone(),
            Vec::new(),
            &ctx,
            Some("part_fill"),
            title,
            options,
        )
        .map(|_| ())
    }

    /// Takes what this kernel makes of a part another one built
    /// ([`super::PartState::Differs`]), at its own values and at those it is
    /// placed with, as an ordinary step.
    pub fn accept_rebuilt(&mut self, id: &str, ctx: &CallCtx) -> Result<MutationOut, ApiError> {
        self.compare_now(id)?;
        let (lock, rocket) = (self.store.lock(), self.rocket());
        let rows: BTreeMap<String, String> = (rocket.uses(lock).into_iter())
            .filter(|(_, used)| used.document == id)
            .filter_map(|(name, used)| Some((name, rocket.part(lock, &used).0.row?.key)))
            .filter(|(_, key)| self.parts.differs.get(key).is_some_and(|r| r.row.is_some()))
            .collect();
        if rows.is_empty() && self.cannot_build(id) {
            return Err(err(
                ApiErrorCode::NotFound,
                format!(
                    "this CAD version cannot build `{id}`, so there are no new numbers to take"
                ),
            ));
        }
        if rows.is_empty() {
            return Err(err(
                ApiErrorCode::NotFound,
                format!("`{id}` does not come out differently with this CAD version"),
            ));
        }
        let options = CommitOptions {
            parts: PartRules::Accept(rows.clone()),
            ..CommitOptions::default()
        };
        let title = format!("Accept the new numbers of {id}");
        let out = self.commit_with(
            self.store.clone(),
            Vec::new(),
            ctx,
            Some("part_accept"),
            title,
            options,
        )?;
        self.parts
            .differs
            .retain(|k, _| !rows.values().any(|r| r == k));
        Ok(out)
    }
}
