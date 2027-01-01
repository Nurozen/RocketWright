//! Asking the kernel something in the middle of a command: what a part that is
//! not in the project would come out as, a distance, a file.
//!
//! A command asks as if the answer were at hand. When it is not, the question
//! becomes the command's [`BuildTicket`], is put to the kernel without the
//! session, and the command runs again from the start ([`super::drive`]). It
//! then finds the answer in the cache.

use std::collections::BTreeMap;
use std::sync::Arc;

use rw_api::{ApiError, ApiErrorCode};
use rw_model::EvalOptions;
use rw_model::parts::{PartUse, Rocket};
use rw_part::document::PartDoc;
use rw_part::worker::{BuildPart, Call, PartBuilt};

use super::settle::{Wanted, request, settle, source};
use super::{BuildTicket, Missing, Session, Task, err, with_hint};
use crate::cad::CadAnswer;
use crate::store::TomlStore;

/// A part as it is, or as an edit would leave it.
pub(super) struct Looked {
    /// What the kernel makes of it; `None` when it gave up on it before.
    pub built: Option<Arc<PartBuilt>>,
    /// Every number in the document, by [`PartDoc::values`]' pointers. One
    /// that cannot be worked out is in `unresolved`.
    pub values: BTreeMap<String, f64>,
    pub unresolved: Vec<(String, rw_model::expr::ExprError)>,
    pub request: BuildPart,
}

/// A part as a document would have it, and what a worker would be asked for.
pub(super) struct Planned {
    next: TomlStore,
    rocket: Rocket,
    pub request: BuildPart,
    pub unresolved: Vec<(String, rw_model::expr::ExprError)>,
}

/// Whether a part the kernel gave up on ends the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GaveUp {
    IsAnError,
    /// The state before an edit, which may be what mends it, and a picture,
    /// which can do without. So is that there is nobody to ask.
    IsAnAnswer,
}

impl Session {
    /// What `doc` comes to as the part `id`, built if it has to be. Nothing in
    /// the project changes.
    pub(super) fn look(
        &mut self,
        id: &str,
        doc: &PartDoc,
        gave_up: GaveUp,
    ) -> Result<Looked, ApiError> {
        self.look_at(&PartUse::plain(id), doc, gave_up, false)
    }

    /// What building `doc` as the part of `used` would ask for. Nothing is built.
    pub(super) fn planned(&self, used: &PartUse, doc: &PartDoc) -> Result<Planned, ApiError> {
        let id = used.document.as_str();
        let (mut next, _) = (self.store.preview_part(id, Some(doc))).map_err(|ds| {
            let mut e = err(
                ApiErrorCode::InvalidInput,
                format!("the part `{id}` would not read back"),
            );
            e.diagnostics = ds;
            e
        })?;
        if let Some(lock) = self.refreshed(&next) {
            next.set_lock(lock);
        }
        self.refuse_cycle(&next)?;
        let model = self.evaluate(&next, &EvalOptions::default());
        let mut rocket = Rocket::new(self.library.eval_sources(next.sources()), &model);
        // What it is made with first: that may give it another key.
        let first = Wanted::Only(rocket.needs(next.lock(), used));
        settle(&mut next, &mut rocket, &first, &self.at_hand())?;
        let (part, _) = rocket.part(next.lock(), used);
        let Some(key) = part.key else {
            return Err(cyclic(id));
        };
        let pin = self.cad.kernel_pin().to_owned();
        let Some(request) = request(&next, &rocket, used, &key, &pin) else {
            return Err(err(ApiErrorCode::Internal, format!("`{id}` is gone")));
        };
        Ok(Planned {
            unresolved: source(&next, &rocket, used).map_or_else(Vec::new, |s| s.unresolved),
            next,
            rocket,
            request,
        })
    }

    /// [`Session::look`] at a part with the values of `used`. `meshes`: what it
    /// is drawn from has to be at hand too.
    pub(super) fn look_at(
        &mut self,
        used: &PartUse,
        doc: &PartDoc,
        gave_up: GaveUp,
        meshes: bool,
    ) -> Result<Looked, ApiError> {
        let Planned {
            next,
            rocket,
            request,
            unresolved,
        } = self.planned(used, doc)?;
        let looked = |built| Looked {
            built,
            values: request.part.values.clone(),
            unresolved,
            request: request.clone(),
        };
        let held = self.parts.cache.get(&request.key);
        if let Some(b) = held.filter(|b| !meshes || self.parts.cache.meshes.has_all(&b.meshes)) {
            return Ok(looked(Some(b)));
        }
        let nobody = self.parts.missing == Missing::Leave;
        if gave_up == GaveUp::IsAnAnswer
            && (nobody || self.parts.cache.fault(&request.key).is_some())
        {
            return Ok(looked(None));
        }
        // A row says nothing of names or features: it is the answer itself
        // that is wanted.
        let wanted = Wanted::Answer(used.id());
        let what = format!("build {}", request.key);
        Err(self.leave(
            what,
            Task::Parts {
                next: Box::new(next),
                rocket: Box::new(rocket),
                wanted,
                forgiving: gave_up == GaveUp::IsAnAnswer,
            },
        ))
    }

    /// Has the meshes of `built`, which is what `doc` comes to as the part
    /// `id`, made again when they are gone from the disk: they are a cache with
    /// a size, and what is known of a part outlasts them. Goes on without them
    /// when nobody can make them.
    pub(super) fn want_meshes(
        &mut self,
        id: &str,
        doc: &PartDoc,
        built: Option<&PartBuilt>,
    ) -> Result<(), ApiError> {
        let wanted = matches!(self.parts.missing, Missing::Ask { meshes: true, .. });
        if !wanted || built.is_some_and(|b| self.parts.cache.meshes.has_all(&b.meshes)) {
            return Ok(());
        }
        let looked = self.look_at(&PartUse::plain(id), doc, GaveUp::IsAnAnswer, true);
        if let Some(t) = &mut self.parts.ticket {
            t.spare = true;
        }
        looked.map(|_| ())
    }

    /// The part `id` as the project has it. When it had to be built for this,
    /// its row is written down before the command goes on ([`super::fill`]), so
    /// that the revision in the answer is the one the part keeps.
    pub(super) fn look_now(&mut self, id: &str) -> Result<Looked, ApiError> {
        self.look_now_at(&PartUse::plain(id))
    }

    /// [`Session::look_now`] at a part with the values of `used`.
    pub(super) fn look_now_at(&mut self, used: &PartUse) -> Result<Looked, ApiError> {
        let id = used.document.as_str();
        let doc = self.document(id)?.clone();
        let looked = self.look_at(used, &doc, GaveUp::IsAnError, false)?;
        if !self.file_built(&used.id()) {
            return Ok(looked);
        }
        // The build may have added records.
        let doc = self.document(id)?.clone();
        self.look_at(used, &doc, GaveUp::IsAnError, false)
    }

    /// The document of the part `id`, or why there is none.
    pub(super) fn document(&self, id: &str) -> Result<&PartDoc, ApiError> {
        if let Some(doc) = self.store.part(id) {
            return Ok(doc);
        }
        let path = rw_part::document::path_of(id);
        if self.external.contains_key(&path) {
            return Err(self.has_errors(&path, "the part cannot be used"));
        }
        let known: Vec<String> = self.store.parts().map(|(p, _)| format!("`{p}`")).collect();
        Err(with_hint(
            err(ApiErrorCode::NotFound, format!("there is no part `{id}`")),
            if known.is_empty() {
                "the project has no custom parts; make one with part_edit and the op create_part"
                    .to_owned()
            } else {
                format!("the parts are {}", known.join(", "))
            },
        ))
    }

    /// [`Session::document`] for a command that writes it: not the last good one
    /// when somebody is typing in the file.
    pub(super) fn document_to_edit(&self, id: &str) -> Result<&PartDoc, ApiError> {
        self.refuse_unread(&[(rw_part::document::path_of(id), None)])?;
        self.document(id)
    }

    /// The kernel's answer to `call`. The same question has the same answer.
    pub(super) fn ask(&mut self, call: Call) -> Result<Arc<CadAnswer>, ApiError> {
        let text =
            serde_json::to_vec(&call).map_err(|e| err(ApiErrorCode::Internal, e.to_string()))?;
        let asked = blake3::hash(&text).to_hex().to_string();
        if let Some(a) = self.parts.cache.answer(&asked) {
            return Ok(a);
        }
        let what = format!("ask {asked}");
        Err(self.leave(
            what,
            Task::Ask {
                asked,
                call: Box::new(call),
            },
        ))
    }

    /// Leaves a ticket for `task`. The error is nobody's: [`super::drive`]
    /// takes the ticket and runs the command again.
    pub(super) fn leave(&mut self, what: String, task: Task) -> ApiError {
        if let Missing::Ask { role, .. } = self.parts.missing {
            self.parts.ticket = Some(Box::new(BuildTicket {
                revision: self.project_revision(),
                what,
                task,
                cad: self.cad.clone(),
                cache: self.parts.cache.clone(),
                role,
                spare: false,
            }));
        }
        err(
            ApiErrorCode::Internal,
            "the CAD worker has to be asked first",
        )
    }
}

fn cyclic(id: &str) -> ApiError {
    with_hint(
        err(
            ApiErrorCode::InvalidInput,
            format!("the part `{id}` is made from itself, so it cannot be built"),
        ),
        "take the feature out that uses the other part",
    )
}
