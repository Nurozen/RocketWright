//! `part_edit`: a list of ops on one part, all or none.
//!
//! The ops make a new document ([`super::ops`]); the part is built as it was
//! and as it would be; the two are told apart for the reply; and only then is
//! anything written. A call that is wrong about the part, or whose result is
//! not what it asked for, is answered like one that worked, with `applied`
//! false: an agent that sees what the edit would have made needs no second
//! call to find out.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, Command, MutationOut, Origin, PartBodyChange, PartCandidate,
    PartEditIn, PartEditOut, PartExpect, PartFeatureChange, PartFeatureChangeKind as Kind,
    PartFeatureStatus, PartOp, PartRefusal, PartRefusalReason, PartStepRecord,
};
use rw_model::diag::{Diagnostic, E_EXPR_UNKNOWN_REF, Severity};
use rw_model::patch::valid_id;
use rw_part::document::{Feature, PartDoc, path_of};
use rw_part::looks;
use rw_part::worker::{FeatureReport, FeatureStatus, PartBuilt};

use super::ask::{GaveUp, Looked};
use super::find::{Stop, Wrong, feature};
use super::read::{body, hint, lost, numbers, status, thread};
use super::step::same;
use super::{Session, err, used_parts, with_hint};
use crate::session::CommitOptions;

/// How far off a volume may be when the call does not say, in percent.
const VOLUME_WITHIN: f64 = 1.0;
/// How far off a box may be when the call does not say, in mm.
const BOX_WITHIN: f64 = 0.1;

impl Session {
    pub(crate) fn part_edit(
        &mut self,
        i: &PartEditIn,
        ctx: &CallCtx,
    ) -> Result<PartEditOut, ApiError> {
        let mut out = self.edited(i, ctx)?;
        // The document's reader speaks of the file, and these are for a call.
        let refused = out.refused.iter_mut().map(|r| &mut r.hint);
        for h in refused.chain(out.problems.iter_mut().map(|d| &mut d.hint)) {
            *h = h.as_deref().map(as_json);
        }
        self.tell_draft(&mut out, ctx);
        Ok(out)
    }

    fn edited(&mut self, i: &PartEditIn, ctx: &CallCtx) -> Result<PartEditOut, ApiError> {
        let id = i.part.as_str();
        let creates = matches!(i.ops.first(), Some(PartOp::CreatePart { .. }));
        let doc = if creates {
            None
        } else {
            Some(self.document_to_edit(id)?.clone())
        };
        self.at_revision(i)?;
        if i.ops.is_empty() {
            let wrong = Wrong::new("the call has no ops", "part_help lists the ops");
            return Ok(self.refused(i, wrong.refusal(None)));
        }
        if let Err((op, wrong)) = self.sound(i) {
            return Ok(self.refused(i, wrong.refusal(Some(op))));
        }
        self.permit(&Command::PartEdit(i.clone()), ctx)?;
        self.refuse_outside(i, ctx.origin)?;
        match i.ops[0] {
            PartOp::DeletePart {} => return self.delete_part(i, ctx),
            PartOp::AcceptRebuilt {} => return self.accept_part(i, ctx),
            _ => {}
        }

        let start = (doc.clone()).unwrap_or_else(|| PartDoc::new(id));
        let draft = match self.apply_ops(id, start, &i.ops) {
            Ok(d) => d,
            Err((op, Stop::Wrong(w))) => return Ok(self.refused(i, w.refusal(Some(op)))),
            Err((_, Stop::Error(e))) => return Err(e),
        };
        let (next, changes) = match self.store.preview_part(id, Some(&draft.doc)) {
            Ok(n) => n,
            Err(ds) => return Ok(self.refused(i, Wrong::of(&ds).refusal(None))),
        };

        let before = match &doc {
            Some(d) => Some(self.look(id, d, GaveUp::IsAnAnswer)?),
            None => None,
        };
        let after = self.look(id, &draft.doc, GaveUp::IsAnError)?;
        if i.dry_run && ctx.origin == Origin::Ui {
            // The page tries an edit to draw what comes of it.
            self.want_meshes(id, &draft.doc, after.built.as_deref())?;
        }
        let state = |doc, looked| State::of(doc, looked);
        let was = doc.as_ref().zip(before.as_ref()).map(|(d, l)| state(d, l));
        let now = state(&draft.doc, &after);

        let mut out = self.answer(i, self.unchanged(i));
        out.ids = draft.ids;
        out.sketches = draft.sketches;
        if ctx.origin != Origin::Ui {
            for s in &mut out.sketches {
                (s.sketch, s.solved) = (None, None);
            }
        }
        out.features = feature_changes(was.as_ref(), &now, &draft.moved);
        out.bodies = body_changes(was.as_ref(), &now);
        out.numbers = after.built.as_deref().map(|b| numbers(&b.summary));
        out.meshes = after
            .built
            .as_deref()
            .map_or_else(Vec::new, |b| self.meshes(b));
        out.problems = new_problems(was.as_ref(), &now);
        out.refused = refusal(i, was.as_ref(), &now, &out.problems);
        if out.refused.is_none() {
            let title = ctx.label.clone().or_else(|| i.label.clone());
            let title = title.unwrap_or_else(|| title_of(&i.ops, &draft.doc.name));
            let writes = changes.into_iter().map(|c| (c.path, c.text)).collect();
            let options = CommitOptions {
                dry_run: i.dry_run,
                edited: Some(PartStepRecord {
                    part: id.to_owned(),
                    features: Vec::new(),
                    params: Vec::new(),
                    numbers: out.numbers.clone(),
                    expect: i.expect.clone(),
                    problems: out.problems.clone(),
                }),
                ..CommitOptions::default()
            };
            let met = self.conflicts.len();
            out.mutation =
                self.commit_with(next, writes, ctx, Some("part_edit"), title, options)?;
            out.revision = self.part_revision(id);
            if self.met_another(met, id) {
                out.summary = not_kept(id);
                return Ok(out);
            }
            out.applied = !i.dry_run;
        }
        out.summary = summary(&out, was.as_ref(), &now);
        Ok(out)
    }

    /// Whether the part's file was left as another program saved it, by a
    /// commit that began when there were `met` conflicts.
    fn met_another(&self, met: usize, id: &str) -> bool {
        let path = path_of(id);
        self.conflicts.iter().skip(met).any(|c| c.path == path)
    }

    /// Refuses an edit of a part that is not the one the caller read.
    fn at_revision(&self, i: &PartEditIn) -> Result<(), ApiError> {
        let Some(asked) = &i.if_revision else {
            return Ok(());
        };
        let now = self.part_revision(&i.part);
        if now.as_ref() == Some(asked) {
            return Ok(());
        }
        Err(with_hint(
            err(
                ApiErrorCode::Conflict,
                match now {
                    Some(_) => format!(
                        "`{}` was changed since that revision; nothing is written",
                        i.part
                    ),
                    None => format!("there is no part `{}` to have a revision", i.part),
                },
            ),
            "read it again with part_get, and send the edit with the revision that gives",
        ))
    }

    /// What can be said of the ops without looking at the part.
    fn sound(&self, i: &PartEditIn) -> Result<(), (usize, Wrong)> {
        for (n, op) in i.ops.iter().enumerate() {
            let alone = matches!(op, PartOp::DeletePart {} | PartOp::AcceptRebuilt {});
            if alone && i.ops.len() > 1 {
                let w = Wrong::new(
                    "this op has to be the only one of its call",
                    "send it in a call of its own",
                );
                return Err((n, w));
            }
            if n > 0 && matches!(op, PartOp::CreatePart { .. }) {
                let w = Wrong::new(
                    "a part is made by the first op of a call",
                    "put create_part first, or make the other part in a call of its own",
                );
                return Err((n, w));
            }
        }
        if !matches!(i.ops[0], PartOp::CreatePart { .. }) {
            return Ok(());
        }
        let wrong = if !valid_id(&i.part) {
            Wrong::new(
                format!("`{}` is not an id a part can have", i.part),
                "use lower-case letters, digits and `_`, starting with a letter",
            )
        } else if self.store.part(&i.part).is_some()
            || self.external.contains_key(&path_of(&i.part))
        {
            Wrong::new(
                format!("there is a part `{}` already", i.part),
                "leave create_part out to edit it, or give the new part another id",
            )
        } else {
            return Ok(());
        };
        Err((0, wrong))
    }

    fn delete_part(&mut self, i: &PartEditIn, ctx: &CallCtx) -> Result<PartEditOut, ApiError> {
        let id = i.part.as_str();
        let users: Vec<String> = (self.store.parts())
            .filter(|(other, _)| used_parts(self.store.lock(), other).any(|u| u == id))
            .map(|(other, _)| format!("`{other}`"))
            .collect();
        let placed = self.placed_by(id);
        if !placed.is_empty() {
            let wrong = Wrong::new(
                format!("`{id}` is in the rocket as `{}`", placed.join("`, `")),
                "take the component out first (component_remove)",
            );
            return Ok(self.refused(i, wrong.refusal(Some(0))));
        }
        if !users.is_empty() {
            let wrong = Wrong::new(
                format!("`{id}` is used by {}", users.join(", ")),
                "take the feature out of those that uses it, or delete them first",
            );
            return Ok(self.refused(i, wrong.refusal(Some(0))));
        }
        let doc = self.document(id)?.clone();
        let (next, changes) = (self.store.preview_part(id, None)).map_err(|ds| {
            let mut e = err(ApiErrorCode::Internal, "the part could not be taken out");
            e.diagnostics = ds;
            e
        })?;
        let writes = changes.into_iter().map(|c| (c.path, c.text)).collect();
        let title = ctx.label.clone().or_else(|| i.label.clone());
        let title = title.unwrap_or_else(|| format!("Delete the part {}", doc.name));
        let met = self.conflicts.len();
        let done = self.commit(next, writes, i.dry_run, ctx, Some("part_edit"), title)?;
        let mut out = self.answer(i, done);
        if self.met_another(met, id) {
            out.summary = not_kept(id);
            return Ok(out);
        }
        out.applied = !i.dry_run;
        out.revision = self.part_revision(id);
        out.features = (doc.features.iter())
            .map(|f| change(f, None, Kind::Deleted))
            .collect();
        out.summary = match i.dry_run {
            true => format!("Dry run: `{}` would be deleted.", doc.name),
            false => format!("`{}` is deleted. history_restore brings it back.", doc.name),
        };
        Ok(out)
    }

    fn accept_part(&mut self, i: &PartEditIn, ctx: &CallCtx) -> Result<PartEditOut, ApiError> {
        let wrong = if i.dry_run {
            Wrong::new(
                "taking the rebuilt numbers cannot be tried first",
                "part_get shows them as `rebuilt`",
            )
        } else {
            let before = self.row_numbers(&i.part);
            match self.accept_rebuilt(&i.part, ctx) {
                Ok(done) => {
                    let mut out = self.answer(i, done);
                    out.applied = true;
                    out.numbers = self.row_numbers(&i.part);
                    out.summary = "The part has the numbers this CAD version makes of it.".into();
                    if let (Some(a), Some(b)) = (&before, &out.numbers) {
                        let _ = write!(
                            out.summary,
                            " Volume {} mm^3, was {} mm^3.",
                            b.volume_mm3, a.volume_mm3
                        );
                    }
                    return Ok(out);
                }
                Err(e) if e.code == ApiErrorCode::NotFound => Wrong::new(
                    e.message,
                    "only a part whose state is `differs` and that has `rebuilt` (part_get) has anything to accept",
                ),
                Err(e) => return Err(e),
            }
        };
        Ok(self.refused(i, wrong.refusal(Some(0))))
    }

    /// A reply to `i` with nothing about the part itself yet.
    fn answer(&self, i: &PartEditIn, mutation: MutationOut) -> PartEditOut {
        PartEditOut {
            summary: String::new(),
            applied: false,
            refused: None,
            part: i.part.clone(),
            revision: self.part_revision(&i.part),
            ids: BTreeMap::new(),
            features: Vec::new(),
            sketches: Vec::new(),
            bodies: Vec::new(),
            numbers: None,
            meshes: Vec::new(),
            problems: Vec::new(),
            visual: None,
            draft_open: false,
            mutation,
        }
    }

    fn refused(&self, i: &PartEditIn, refusal: PartRefusal) -> PartEditOut {
        let mut out = self.answer(i, self.unchanged(i));
        out.summary = match refusal.op {
            Some(n) => format!(
                "Nothing is written: op {n} is wrong: {}.",
                refusal.messages.join("; ")
            ),
            None => format!("Nothing is written: {}.", refusal.messages.join("; ")),
        };
        out.refused = Some(refusal);
        out
    }

    /// What a write that wrote nothing says of the rocket.
    fn unchanged(&self, i: &PartEditIn) -> MutationOut {
        MutationOut {
            step: None,
            model_hash: self.model.model_hash.clone(),
            dry_run: i.dry_run,
            files: Vec::new(),
            delta: self.checker.delta(&self.report, &self.report, None),
            warnings: Vec::new(),
            solids: None,
            diagnostics: None,
        }
    }
}

/// What an edit says whose file another program saved in the same moment.
fn not_kept(id: &str) -> String {
    format!(
        "{} was saved by another program while this was written, and is left as that program wrote it. Read the part again (part_get) and send the edit once more.",
        path_of(id)
    )
}

/// A part's document and what is known of it, by the ids of its features.
struct State<'a> {
    doc: &'a PartDoc,
    built: Option<&'a PartBuilt>,
    values: BTreeMap<String, f64>,
    problems: Vec<Diagnostic>,
}

impl<'a> State<'a> {
    fn of(doc: &'a PartDoc, l: &'a Looked) -> State<'a> {
        let mut problems = doc.check_with(&l.values);
        for (at, e) in &l.unresolved {
            // The check has said it already, with a better hint.
            if problems.iter().any(|d| d.path.as_ref() == Some(at)) {
                continue;
            }
            let mut d = Diagnostic::new(e.kind.code(), Some(at.clone()), e.message.clone());
            d.hint.clone_from(&e.hint);
            problems.push(d);
        }
        if let Some(b) = &l.built {
            problems.extend(looks::problems(doc, &looks::land(doc, &b.bodies, &b.named)));
        }
        for d in &mut problems {
            if let Some(name) = missing_param(d) {
                d.hint = Some(format!(
                    "add it in the same call with {{\"op\": \"set_param\", \"name\": \"{name}\", \
                     \"value\": \"20 mm\"}} and the value it is to have; a parameter of the rocket \
                     is `rocket.params.<name>`"
                ));
            }
            if let Some(p) = &mut d.path {
                *p = by_id(doc, p);
            }
        }
        let values = l.values.iter().map(|(k, v)| (by_id(doc, k), *v)).collect();
        State {
            doc,
            built: l.built.as_deref(),
            values,
            problems,
        }
    }

    fn report(&self, id: &str) -> Option<&'a FeatureReport> {
        self.built?.features.iter().find(|r| r.id == id)
    }

    fn failed(&self) -> impl Iterator<Item = &'a FeatureReport> {
        (self.built.iter().flat_map(|b| &b.features)).filter(|r| r.status == FeatureStatus::Failed)
    }

    /// The numbers of one feature, by field.
    fn values_of(&self, id: &str) -> Vec<(&str, f64)> {
        let at = format!("/features/{id}/");
        (self.values.iter())
            .filter_map(|(k, v)| Some((k.strip_prefix(&at)?, *v)))
            .collect()
    }
}

/// `/features/f3/radius` for `/features/0/radius`: the same thing keeps its
/// place when others move.
fn by_id(doc: &PartDoc, at: &str) -> String {
    let rest = at.strip_prefix("/features/");
    let named = rest.and_then(|r| {
        let (i, rest) = r.split_once('/').map_or((r, None), |(i, r)| (i, Some(r)));
        let f = doc.features.get(i.parse::<usize>().ok()?)?;
        Some(match rest {
            Some(r) => format!("/features/{}/{r}", f.id),
            None => format!("/features/{}", f.id),
        })
    });
    named.unwrap_or_else(|| at.to_owned())
}

fn change(f: &Feature, r: Option<&FeatureReport>, change: Kind) -> PartFeatureChange {
    PartFeatureChange {
        id: f.id.clone(),
        name: f.name.clone(),
        kind: f.kind.name().to_owned(),
        change,
        status: match (change, r) {
            (Kind::Deleted, _) => None,
            (_, r) => Some(r.map_or(PartFeatureStatus::Unknown, |r| status(r.status))),
        },
        was: None,
        message: r.and_then(|r| r.message.clone()),
        hint: r.and_then(hint),
        lost: r.map_or_else(Vec::new, |r| r.lost.iter().map(lost).collect()),
        thread: (r.and_then(|r| r.thread.as_ref())).map(|t| thread(t, None)),
    }
}

/// Each feature that is not as it was, in the order of the list.
fn feature_changes(
    was: Option<&State<'_>>,
    now: &State<'_>,
    moved: &BTreeSet<String>,
) -> Vec<PartFeatureChange> {
    let mut out = Vec::new();
    for f in &now.doc.features {
        let report = now.report(&f.id);
        let old = was.and_then(|w| Some((w, w.doc.feature(&f.id)?)));
        let Some((was, old)) = old else {
            out.push(change(f, report, Kind::Added));
            continue;
        };
        let had = was.report(&f.id);
        let said =
            |r: Option<&FeatureReport>| r.map(|r| (r.status, r.message.clone(), r.lost.clone()));
        let kind = if !same(f, old) {
            Kind::Changed
        } else if moved.contains(&f.id) {
            Kind::Moved
        } else if said(report) != said(had) || now.values_of(&f.id) != was.values_of(&f.id) {
            Kind::Rebuilt
        } else {
            continue;
        };
        let mut c = change(f, report, kind);
        c.was = had
            .map(|r| status(r.status))
            .filter(|s| Some(*s) != c.status);
        out.push(c);
    }
    for f in was.iter().flat_map(|w| &w.doc.features) {
        if now.doc.feature(&f.id).is_none() {
            out.push(change(f, None, Kind::Deleted));
        }
    }
    out
}

fn body_changes(was: Option<&State<'_>>, now: &State<'_>) -> Vec<PartBodyChange> {
    let of = |s: Option<&State<'_>>| -> Vec<rw_api::PartBody> {
        let bodies = s.and_then(|s| s.built).into_iter().flat_map(|b| &b.bodies);
        bodies.map(body).collect()
    };
    let (old, new) = (of(was), of(Some(now)));
    let mut out: Vec<PartBodyChange> = (new.iter())
        .map(|b| PartBodyChange {
            name: b.name.clone(),
            before: old.iter().find(|o| o.name == b.name).cloned(),
            after: Some(b.clone()),
        })
        .filter(|c| c.before != c.after)
        .collect();
    for b in old {
        if !new.iter().any(|n| n.name == b.name) {
            out.push(PartBodyChange {
                name: b.name.clone(),
                before: Some(b),
                after: None,
            });
        }
    }
    out
}

/// What is wrong now and was not before, the same thing at another place in
/// the list not counting as new.
fn new_problems(was: Option<&State<'_>>, now: &State<'_>) -> Vec<Diagnostic> {
    let had: Vec<&Diagnostic> = was.iter().flat_map(|w| &w.problems).collect();
    (now.problems.iter())
        .filter(|d| {
            !(had.iter()).any(|h| (&h.code, &h.path, &h.message) == (&d.code, &d.path, &d.message))
        })
        .cloned()
        .collect()
}

/// `hint` with what it writes in TOML, `{ face = "..." }` or `name = "Plate"`, the
/// way an op has it.
fn as_json(hint: &str) -> String {
    let mut out = String::with_capacity(hint.len() + 8);
    let mut rest = hint;
    let mut depth = 0i32;
    while let Some(at) = rest.find(" = ") {
        let (before, after) = (&rest[..at], &rest[at + 3..]);
        depth += before.matches('{').count() as i32 - before.matches('}').count() as i32;
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let head = before.trim_end_matches(word);
        let key = &before[head.len()..];
        let value = after.starts_with(['"', '[', '{']);
        out.push_str(head);
        if !key.is_empty() && (depth > 0 || value || head.ends_with('`')) {
            out.push_str(&format!("\"{key}\": "));
        } else {
            out.push_str(key);
            out.push_str(" = ");
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The parameter `d` says the part does not have, when it has none that could be
/// meant. Its hint is for who writes the file.
fn missing_param(d: &Diagnostic) -> Option<&str> {
    let hint = d.hint.as_deref()?;
    (d.code == E_EXPR_UNKNOWN_REF && hint.contains("[params"))
        .then(|| d.message.split('`').nth(1))
        .flatten()
}

/// Why the result is not to be written, if it is not.
fn refusal(
    i: &PartEditIn,
    was: Option<&State<'_>>,
    now: &State<'_>,
    problems: &[Diagnostic],
) -> Option<PartRefusal> {
    let failed_before: BTreeSet<&str> = (was.iter().flat_map(|w| w.failed()))
        .map(|r| r.id.as_str())
        .collect();
    let mut messages: Vec<String> = Vec::new();
    let mut hints: Vec<String> = Vec::new();
    let mut candidates: Vec<PartCandidate> = Vec::new();
    if !i.allow_errors {
        for d in problems.iter().filter(|d| d.severity == Severity::Error) {
            messages.push(match name_at(now.doc, d.path.as_deref()) {
                Some(name) => format!("`{name}`: {}", d.message),
                None => d.message.clone(),
            });
            hints.extend(d.hint.clone());
        }
        let failed = now
            .failed()
            .filter(|r| !failed_before.contains(r.id.as_str()));
        for r in failed {
            let name = now.doc.feature(&r.id).map_or(r.id.as_str(), |f| &f.name);
            let why = r.message.as_deref().unwrap_or("it does not build");
            messages.push(format!("`{name}` fails: {why}"));
            hints.extend(hint(r));
            candidates.extend((r.lost.iter()).flat_map(|l| lost(l).candidates));
        }
    }
    let reason = match messages.is_empty() {
        true => PartRefusalReason::Expect,
        false => PartRefusalReason::FeatureErrors,
    };
    if reason == PartRefusalReason::FeatureErrors {
        hints.push("mend it in the same call, or set allow_errors to write it as it is".into());
    }
    let missed = (i.expect.as_ref()).map_or_else(Vec::new, |e| expected(e, now));
    if messages.is_empty() && !missed.is_empty() {
        hints.push(
            "look at `bodies` and `features`: either the edit or the expectation is wrong".into(),
        );
    }
    messages.extend(missed);
    if messages.is_empty() {
        return None;
    }
    let mut seen = BTreeSet::new();
    hints.retain(|h| seen.insert(h.clone()));
    let mut seen = BTreeSet::new();
    candidates.retain(|c| seen.insert(c.name.clone()));
    Some(PartRefusal {
        reason,
        op: None,
        messages,
        hint: Some(hints.join("; ")),
        candidates,
    })
}

/// The name of the feature or parameter a problem's path is in.
fn name_at(doc: &PartDoc, at: Option<&str>) -> Option<String> {
    let mut parts = at?.trim_start_matches('/').split('/');
    match (parts.next()?, parts.next()?) {
        ("features", id) => Some(doc.feature(id)?.name.clone()),
        ("params", name) => Some(name.to_owned()),
        _ => None,
    }
}

/// What the result is not, of what was expected of it.
fn expected(e: &PartExpect, now: &State<'_>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(built) = now.built else {
        return vec!["the part does not build, so nothing expected of it holds".into()];
    };
    let n = numbers(&built.summary);
    if let Some(want) = e.bodies.filter(|w| *w != n.bodies) {
        out.push(format!("{want} bodies were expected; it has {}", n.bodies));
    }
    if let Some(want) = e.volume_mm3 {
        let within = e.volume_within_pct.unwrap_or(VOLUME_WITHIN);
        let near = (n.volume_mm3 - want).abs() <= want.abs() * within / 100.0;
        if !near {
            out.push(format!(
                "a volume of {want} mm^3 within {within} % was expected; it is {} mm^3",
                n.volume_mm3
            ));
        }
    }
    let within = e.within_mm.unwrap_or(BOX_WITHIN);
    let size = [0, 1, 2].map(|k| n.max_mm[k] - n.min_mm[k]);
    for (what, want, is) in [
        ("a box of size", e.size_mm, size),
        ("a box from", e.min_mm, n.min_mm),
        ("a box up to", e.max_mm, n.max_mm),
    ] {
        let Some(want) = want else { continue };
        if !want.iter().zip(is).all(|(w, x)| (w - x).abs() <= within) {
            out.push(format!(
                "{what} {} mm within {within} mm was expected; it is {} mm",
                triple(want),
                triple(is)
            ));
        }
    }
    for (called, want) in &e.features {
        let Ok(k) = feature(now.doc, called) else {
            out.push(format!(
                "`{called}` was expected, and there is no such feature"
            ));
            continue;
        };
        let f = &now.doc.features[k];
        let is = now
            .report(&f.id)
            .map_or(PartFeatureStatus::Unknown, |r| status(r.status));
        if is != *want {
            out.push(format!(
                "`{}` was expected to be {}; it is {}",
                f.name,
                word(*want),
                word(is)
            ));
        }
    }
    out
}

fn triple(v: [f64; 3]) -> String {
    let v = v.map(|x| format!("{}", (x * 1e4).round() / 1e4 + 0.0));
    format!("[{}]", v.join(", "))
}

fn word(s: PartFeatureStatus) -> &'static str {
    match s {
        PartFeatureStatus::Ok => "ok",
        PartFeatureStatus::Suppressed => "suppressed",
        PartFeatureStatus::Failed => "failed",
        PartFeatureStatus::Unknown => "unknown",
    }
}

/// What the history calls an edit nobody named.
fn title_of(ops: &[PartOp], part: &str) -> String {
    let what = match ops {
        [PartOp::CreatePart { .. }, ..] => return format!("Create the part {part}"),
        [PartOp::AddFeature { name: Some(n), .. }] => format!("add {n}"),
        [PartOp::AddFeature { .. }] => "add a feature".to_owned(),
        [
            PartOp::ChangeFeature { feature, .. }
            | PartOp::EditSketch { feature, .. }
            | PartOp::SuppressFeature { feature, .. },
        ] => format!("change {feature}"),
        [PartOp::SketchTool { feature, tool }] => super::sketch::in_words(tool, feature),
        [PartOp::MoveFeature { feature, .. }] => format!("move {feature}"),
        [PartOp::DeleteFeature { feature }] => format!("delete {feature}"),
        [PartOp::RenameFeature { feature, name }] => format!("rename {feature} to {name}"),
        [PartOp::SetParam { name, .. }] => format!("set {name}"),
        [PartOp::DeleteParam { name }] => format!("delete {name}"),
        [PartOp::SetAppearance { .. }] => "set how it looks".to_owned(),
        [_] => "describe it".to_owned(),
        _ => format!("{} changes", ops.len()),
    };
    format!("{part}: {what}")
}

fn summary(out: &PartEditOut, was: Option<&State<'_>>, now: &State<'_>) -> String {
    let count = |s: &State<'_>| s.built.map(|b| b.summary.bodies);
    let bodies = |n: u32| match n {
        1 => "1 body".to_owned(),
        n => format!("{n} bodies"),
    };
    let mut text = String::new();
    if let (Some(a), Some(b)) = (was.and_then(count), count(now))
        && a != b
    {
        let _ = write!(
            text,
            "The number of bodies changes: {}, was {a}. ",
            bodies(b)
        );
    }
    if let Some(r) = &out.refused {
        let _ = write!(text, "Nothing is written: {}.", r.messages.join("; "));
        return text;
    }
    if out.mutation.dry_run {
        text.push_str("Dry run, nothing is written. ");
    }
    let mut parts: Vec<String> = Vec::new();
    for (kind, word) in [
        (Kind::Added, "added"),
        (Kind::Changed, "changed"),
        (Kind::Moved, "moved"),
        (Kind::Deleted, "deleted"),
        (Kind::Rebuilt, "rebuilt"),
    ] {
        let names: Vec<_> = (out.features.iter())
            .filter(|f| f.change == kind)
            .map(|f| rw_api::listed(&f.name))
            .collect();
        match &names[..] {
            [] => {}
            [a] => parts.push(format!("{word} {a}")),
            [a, b] => parts.push(format!("{word} {a} and {b}")),
            _ => parts.push(format!("{word} {} features", names.len())),
        }
    }
    let failed = now.failed().count();
    if parts.is_empty() {
        parts.push(match out.mutation.files.is_empty() {
            true => "nothing changed".to_owned(),
            false => "no feature changed".to_owned(),
        });
    }
    let list = parts.join(", ");
    let mut letters = list.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    let _ = write!(text, "{}{}.", first.unwrap_or_default(), letters.as_str());
    match failed {
        0 => {}
        1 => text.push_str(" 1 feature is in error."),
        n => {
            let _ = write!(text, " {n} features are in error.");
        }
    }
    if let Some(n) = &out.numbers {
        let _ = write!(text, " {}, {} mm^3.", bodies(n.bodies), n.volume_mm3);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::as_json;

    #[test]
    fn hints_for_ops_are_in_json() {
        let same = |h: &str| assert_eq!(as_json(h), h);
        for (toml, json) in [
            (
                r#"write it as { edge = "...", label = "..." }"#,
                r#"write it as { "edge": "...", "label": "..." }"#,
            ),
            (
                r#"list each as { outer = [the ids] }, or use pick = "material""#,
                r#"list each as { "outer": [the ids] }, or use "pick": "material""#,
            ),
            (
                r#"such as `on = [{ body = "..." }]`"#,
                r#"such as `"on": [{ "body": "..." }]`"#,
            ),
        ] {
            assert_eq!(as_json(toml), json);
        }
        same(r#"such as "54 mm", or as an expression, such as "= params.width / 2""#);
        same("where a = b, nothing is to be written");
    }
}
