//! `part_import_body`: a STEP file taken into `lib/bodies/`, where custom parts
//! can be made with it.
//!
//! The CAD worker reads the file before the project has it, so that one it
//! cannot use never gets in. The file is then an ordinary source: it is written
//! in a step of its own, an undo takes it out, and what the part lock says of
//! the parts made with it follows its contents ([`super::refreshed`]). An import
//! never builds: those parts wait, as after a change by hand.

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

use rw_api::{ApiError, ApiErrorCode, CallCtx, PartImportBodyIn, PartImportBodyOut};
use rw_model::diag::Diagnostic;
use rw_model::parts::rounded;
use rw_model::patch::valid_id;
use rw_part::bodies::{id_for, path_of};
use rw_part::worker::{BodyFile, BodyRead, Call, Output, ReadBody};

use super::read::{DIGITS, body, mm};
use super::{Missing, Session, Task, bad_answer, err, unavailable, used_bodies, with_hint};
use crate::cad::cache::PartCache;
use crate::cad::{CadError, CadErrorCode, CadRole, CadService};
use crate::store::TomlStore;

/// The largest file that is taken in. It is kept with every step of the history
/// that changes it, and goes to the CAD worker with every build that uses it.
const LARGEST: u64 = 64 << 20;

/// A file to be read by the CAD worker, before any state of the project has it.
pub(super) struct Reading {
    asked: String,
    file: BodyFile,
    text: Arc<str>,
}

impl Reading {
    /// Puts the answer into `cache`; that the worker cannot use the file, or
    /// comes to no end with it, is one. An error means that nobody read it.
    pub(super) fn run(
        self,
        cad: &dyn CadService,
        role: CadRole,
        cache: &PartCache,
    ) -> Result<(), CadError> {
        let bytes: Arc<[u8]> = self.text.into();
        cache.hold(std::iter::once((&self.file, bytes.clone())));
        let call = Call::ReadBody(Box::new(ReadBody { file: self.file }));
        let request = cache.request(role, call)?;
        match cad.call(request) {
            Ok(a) => cache.keep_answer(&self.asked, Arc::new(a)),
            Err(e) if unavailable(&e) => return Err(e),
            Err(e) => cache.note_fault(&self.asked, why(e)),
        }
        Ok(())
    }
}

/// What a fault says about the file, for a person.
fn why(e: CadError) -> String {
    match e.code {
        CadErrorCode::BadRequest => e.message,
        CadErrorCode::Deadline => "reading it took longer than a call may".to_owned(),
        CadErrorCode::Memory => "reading it took more memory than a call may".to_owned(),
        CadErrorCode::WorkerDied => "the CAD worker stopped while it read it".to_owned(),
        _ => e.to_string(),
    }
}

/// The file cannot be a body.
fn unusable(path: &str, why: &str) -> ApiError {
    let name = Path::new(path).file_name().unwrap_or_default();
    let name = name.to_string_lossy();
    let message = format!("`{name}` cannot be used as a body: {why}");
    let hint = "export it again as solids, in STEP AP214 or AP242, from the program it was made in; \
                a shape that is refused can also be drawn as a custom part";
    let mut d = Diagnostic::new(rw_part::diag::E_BODY, None, message.clone()).with_hint(hint);
    d.file = Some(path.to_owned());
    let mut e = with_hint(err(ApiErrorCode::InvalidInput, message), hint);
    e.diagnostics.push(d);
    e
}

/// STEP is ASCII. A program that wrote a name in Latin-1 is forgiven, as the
/// worker forgives it; the project keeps text.
fn as_text(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(t) => t.into(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    }
}

impl Session {
    pub(crate) fn part_import_body(
        &mut self,
        i: &PartImportBodyIn,
        ctx: &CallCtx,
    ) -> Result<PartImportBodyOut, ApiError> {
        let text = self.step_file(&i.path)?;
        let id = match &i.id {
            Some(id) => id.clone(),
            None => {
                let name = Path::new(&i.path).file_name().unwrap_or_default();
                id_for(&name.to_string_lossy())
            }
        };
        if !valid_id(&id) {
            return Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    format!("`{id}` is not an id a body can have"),
                ),
                "use lower-case letters, digits and `_`, starting with a letter",
            ));
        }
        if self.store.part(&id).is_some() {
            return Err(taken_by_a_part(&id));
        }
        let path = path_of(&id);
        let held = self.store.text(&path);
        let replaced = held.as_deref().is_some_and(|h| *h != *text);
        if replaced && !i.replace {
            return Err(with_hint(
                err(
                    ApiErrorCode::Conflict,
                    format!("the project has another file as `{id}` ({path})"),
                ),
                "pass replace: true to put this one in its place, or give it another id",
            ));
        }
        let read = self.read_body(&i.path, &id, &text)?;

        let mut next = self.store.clone();
        let mut writes = Vec::new();
        if held.is_none() || replaced {
            (next.insert(path.clone(), &text)).map_err(|ds| {
                let mut e = err(
                    ApiErrorCode::InvalidInput,
                    format!("`{path}` cannot be kept"),
                );
                e.diagnostics = ds;
                e
            })?;
            writes.push((path.clone(), Some(text.to_string())));
        }
        let used_by: Vec<String> = (next.parts())
            .map(|(part, _)| part)
            .filter(|part| {
                // By the part's document: its header may still say that nothing
                // of this name is there.
                (next.part(part).into_iter())
                    .flat_map(|d| d.lock_header().uses)
                    .any(|u| u.strip_prefix(rw_model::parts::USES_PART) == Some(id.as_str()))
            })
            .map(str::to_owned)
            .collect();
        let title = ctx.label.clone().unwrap_or_else(|| match replaced {
            true => format!("Replace the body {id}"),
            false => format!("Import the body {id}"),
        });
        // From here on nothing is asked of the kernel.
        let missing = std::mem::replace(&mut self.parts.missing, Missing::Leave);
        let mutation = self.commit(
            next,
            writes,
            i.dry_run,
            ctx,
            Some("part_import_body"),
            title,
        );
        self.parts.missing = missing;
        Ok(PartImportBodyOut {
            id,
            path,
            replaced,
            body_count: read.bodies.len() as u32,
            bodies: read.bodies.iter().map(body).collect(),
            volume_mm3: rounded(read.volume, DIGITS),
            area_mm2: rounded(read.area, DIGITS),
            min_mm: mm(read.min),
            max_mm: mm(read.max),
            surfaces: read.surfaces,
            notes: read.notes,
            used_by,
            mutation: mutation?,
        })
    }

    /// The text of the STEP file at `given`.
    fn step_file(&self, given: &str) -> Result<Arc<str>, ApiError> {
        let abs = self.root.join(given);
        let io = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::NotFound => err(
                ApiErrorCode::NotFound,
                format!("there is no file `{given}`"),
            ),
            _ => err(ApiErrorCode::Io, format!("{given}: {e}")),
        };
        let about = std::fs::metadata(&abs).map_err(io)?;
        if !about.is_file() {
            return Err(err(
                ApiErrorCode::InvalidInput,
                format!("`{given}` is not a file"),
            ));
        }
        if about.len() > LARGEST {
            let (size, most) = (about.len() >> 20, LARGEST >> 20);
            return Err(unusable(
                given,
                &format!("it has {size} MB, and {most} MB is the most"),
            ));
        }
        let bytes = std::fs::read(&abs).map_err(io)?;
        Ok(as_text(&bytes).into())
    }

    /// What the CAD worker finds in the file, asked in the middle of the command
    /// ([`super::ask`]).
    fn read_body(&mut self, given: &str, id: &str, text: &Arc<str>) -> Result<BodyRead, ApiError> {
        let file = BodyFile::new(id, text.as_bytes());
        let asked = format!("read {}", file.digest);
        if let Some(why) = self.parts.cache.take_fault(&asked) {
            return Err(unusable(given, &why));
        }
        if let Some(a) = self.parts.cache.answer(&asked) {
            return match &a.output {
                Output::BodyRead(r) => Ok((**r).clone()),
                _ => Err(bad_answer("the worker was asked what is in a file")),
            };
        }
        let text = text.clone();
        let task = Task::Read(Reading {
            asked: asked.clone(),
            file,
            text,
        });
        Err(self.leave(asked, task))
    }

    /// Refuses an edit that gives a part the name of a body: a feature could
    /// not say which it means.
    pub(super) fn refuse_twin(&self, next: &TomlStore) -> Result<(), ApiError> {
        let twin = next.bodies().map(|(b, _)| b.id.as_str());
        let mut twin = twin.filter(|id| next.part(id).is_some());
        match twin.find(|id| self.store.part(id).is_none()) {
            Some(id) => Err(with_hint(
                err(
                    ApiErrorCode::Conflict,
                    format!("`{id}` is the body in {}", path_of(id)),
                ),
                "give the part another id",
            )),
            None => Ok(()),
        }
    }

    /// The parts made with the body `id`.
    pub(super) fn body_used_by(&self, id: &str) -> Vec<String> {
        let lock = self.store.lock();
        (self.store.parts().map(|(part, _)| part))
            .filter(|part| used_bodies(lock, part).any(|b| b == id))
            .map(str::to_owned)
            .collect()
    }
}

fn taken_by_a_part(id: &str) -> ApiError {
    with_hint(
        err(
            ApiErrorCode::Conflict,
            format!("`{id}` is a part of the project, and a feature could not tell them apart"),
        ),
        "give the body another id",
    )
}
