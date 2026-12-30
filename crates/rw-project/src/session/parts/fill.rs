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

use std::collections::BTreeSet;
use std::sync::{Arc, Weak, mpsc};

use rw_api::{ApiError, ApiErrorCode, CallCtx, MutationOut, Origin, STEP_FILL};
use rw_model::parts::{self, Rocket};
use rw_model::{PartRow, PartStatus};
use rw_part::worker::BuildPart;

use super::settle::{Kernel, agree, request, row};
use super::{BuildTicket, PartRules, Session, SharedSession, Task, err, unavailable, used_parts};
use crate::cad::cache::PartCache;
use crate::cad::{CadRole, CadService};
use crate::session::CommitOptions;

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
        super::lock(session).on_event(move |_| {
            let _ = tx.send(());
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
                    let r = fill(|step| {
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
enum Job {
    Fill {
        id: String,
        key: String,
        ticket: Box<BuildTicket>,
    },
    Compare(Box<Comparison>),
}

/// A row of another kernel to be built again.
struct Comparison {
    id: String,
    key: String,
    request: BuildPart,
    cad: Arc<dyn CadService>,
    cache: Arc<PartCache>,
    held: PartRow,
}

/// Runs a step with the session, and returns the next job.
type Step<'a> = dyn FnMut(&mut Session) -> Result<Option<Job>, ApiError> + 'a;

/// Builds everything pending that can be built. `with` gives the session to a
/// step; it is free in between, while the kernel works.
fn fill(
    mut with: impl FnMut(&mut Step<'_>) -> Result<Option<Job>, ApiError>,
) -> Result<(), ApiError> {
    let mut job = with(&mut |s| Ok(s.next_job(None)))?;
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
                    Ok(if gone { None } else { s.next_job(Some(&key)) })
                })?
            }
            Job::Compare(c) => {
                let Some(found) = c.run() else { return Ok(()) };
                with(&mut |s| {
                    if let Some(row) = &found {
                        s.note_difference(&c.id, row);
                    }
                    Ok(s.next_job(None))
                })?
            }
        };
    }
    Ok(())
}

impl Comparison {
    /// The row this kernel makes, if it is another one. `None` when there is
    /// no worker to ask.
    fn run(&self) -> Option<Option<PartRow>> {
        let kernel = Kernel {
            cache: &self.cache,
            pin: self.cad.kernel_pin(),
            worker: Some((self.cad.as_ref(), CadRole::Batch)),
        };
        let build = self.request.key.clone();
        let built = match kernel.get(self.request.clone()) {
            Ok(b) => b,
            Err(e) if unavailable(&e) => return None,
            Err(_) => None,
        };
        self.cache.confirm(&build);
        let row = built.and_then(|b| {
            let inputs = self.held.inputs.clone();
            row(self.key.clone(), kernel.pin, inputs, &b.summary)
        });
        Some(row.filter(|r| !agree(r, &self.held)))
    }
}

/// [`Session::fill_parts`] on a shared session, its lock free while the kernel
/// works.
pub fn fill_parts_shared(session: &SharedSession) -> Result<(), ApiError> {
    fill(|step| step(&mut super::lock(session)))
}

impl Session {
    /// Builds every pending part that can be built, each in a step of its own.
    /// Without a worker they stay pending, which is no error.
    pub fn fill_parts(&mut self) -> Result<(), ApiError> {
        fill(|step| step(self))
    }

    /// The next part to build, or to compare. `last` is the key just built: a
    /// part that still wants it could not be filed.
    fn next_job(&mut self, last: Option<&str>) -> Option<Job> {
        // A file that does not parse holds text this must not write over.
        if !self.writable || !self.external.is_empty() || self.unfinished {
            return None;
        }
        let pin = self.cad.kernel_pin().to_owned();
        let states = &self.model.parts;
        let current = |id: &str| (states.get(id)).is_none_or(|p| p.status == PartStatus::Current);
        let ids = parts::order(self.store.lock()).ids;
        for id in &ids {
            let Some((PartStatus::Pending, Some(key))) =
                states.get(id).map(|p| (p.status, p.key.as_deref()))
            else {
                continue;
            };
            let build = parts::build_key(key, &pin);
            if last == Some(key) && self.parts.cache.fault(&build).is_none() {
                let how = "its result could not be written".to_owned();
                self.parts.cache.note_fault(&build, how);
            }
            if self.parts.cache.fault(&build).is_some()
                || !used_parts(self.store.lock(), id).all(current)
            {
                continue;
            }
            let ticket = BuildTicket {
                revision: self.project_revision(),
                what: String::new(),
                task: Task::Parts {
                    next: Box::new(self.store.clone()),
                    rocket: Box::new(self.rocket()),
                    wanted: BTreeSet::from([id.clone()]),
                    forgiving: false,
                },
                cad: self.cad.clone(),
                cache: self.parts.cache.clone(),
                role: CadRole::Batch,
            };
            let (id, key) = (id.clone(), key.to_owned());
            self.parts.building = Some(id.clone());
            return Some(Job::Fill {
                id,
                key,
                ticket: Box::new(ticket),
            });
        }
        for id in &ids {
            let Some(held) = states.get(id).and_then(|p| p.row.as_ref()) else {
                continue;
            };
            let build = parts::build_key(&held.key, &pin);
            if held.pin == pin || self.parts.cache.is_confirmed(&build) {
                continue;
            }
            let request = request(&self.store, &self.rocket(), id, &held.key, &pin)?;
            return Some(Job::Compare(Box::new(Comparison {
                id: id.clone(),
                key: held.key.clone(),
                request,
                cad: self.cad.clone(),
                cache: self.parts.cache.clone(),
                held: held.clone(),
            })));
        }
        None
    }

    pub(super) fn rocket(&self) -> Rocket {
        Rocket::new(
            &self.library.eval_sources(self.store.sources()),
            &self.model,
        )
    }

    /// Commits the row of `id` from the cache. Writes nothing when the part
    /// has another key by now, or its row already.
    fn commit_fill(&mut self, id: &str) -> Result<(), ApiError> {
        self.catch_up();
        if !self.external.is_empty() {
            return Ok(());
        }
        let ctx = CallCtx {
            origin: Origin::Watcher,
            thread: None,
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

    fn note_difference(&mut self, id: &str, row: &PartRow) {
        self.parts.differs.insert(id.to_owned(), row.clone());
    }

    /// Takes what this kernel makes of a part another one built
    /// ([`super::PartState::Differs`]), as an ordinary step.
    pub fn accept_rebuilt(&mut self, id: &str, ctx: &CallCtx) -> Result<MutationOut, ApiError> {
        let key = self.model.parts.get(id).and_then(|p| p.key.as_ref());
        let row = (self.parts.differs.get(id)).filter(|r| Some(&r.key) == key);
        if row.is_none() {
            return Err(err(
                ApiErrorCode::NotFound,
                format!("nothing is known of `{id}` coming out differently now"),
            ));
        }
        let options = CommitOptions {
            parts: PartRules::Accept(id.to_owned()),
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
        self.parts.differs.remove(id);
        Ok(out)
    }
}
