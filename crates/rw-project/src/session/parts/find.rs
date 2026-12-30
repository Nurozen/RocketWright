//! From what a caller calls a thing to the name a document stores: a feature
//! by its name, a face by its label or by a point on it.

use std::sync::Arc;

use rw_api::{ApiError, PartCandidate, PartRefusal, PartRefusalReason};
use rw_model::diag::Diagnostic;
use rw_part::document::{Feature, PartDoc, RefKind};
use rw_part::worker::{Call, Named, Output, PartBuilt, PickPart};
use serde_json::Value;

use super::ask::GaveUp;
use super::{Session, bad_answer};

/// The most candidates a refusal lists.
const OFFERED: usize = 8;

/// What stops an edit.
#[derive(Debug)]
pub(super) enum Stop {
    /// The call is wrong about the part: a normal answer.
    Wrong(Wrong),
    /// Nothing can be said about the part: no worker, a fault, or a build to
    /// be made first.
    Error(ApiError),
}

/// Something a caller got wrong, and what it may have meant.
#[derive(Debug, Default)]
pub(super) struct Wrong {
    pub messages: Vec<String>,
    pub hint: Option<String>,
    pub candidates: Vec<PartCandidate>,
}

impl From<ApiError> for Stop {
    fn from(e: ApiError) -> Stop {
        Stop::Error(e)
    }
}

impl From<Wrong> for Stop {
    fn from(w: Wrong) -> Stop {
        Stop::Wrong(w)
    }
}

impl Wrong {
    pub fn new(message: impl Into<String>, hint: impl Into<String>) -> Wrong {
        Wrong {
            messages: vec![message.into()],
            hint: Some(hint.into()),
            candidates: Vec::new(),
        }
    }

    /// `ds` as the answer to an op, their places in terms of the op.
    pub fn of(ds: &[Diagnostic]) -> Wrong {
        let mut hints: Vec<&str> = Vec::new();
        for h in ds.iter().filter_map(|d| d.hint.as_deref()) {
            if !hints.contains(&h) {
                hints.push(h);
            }
        }
        Wrong {
            messages: ds.iter().map(told).collect(),
            hint: (!hints.is_empty()).then(|| hints.join("; ")),
            candidates: Vec::new(),
        }
    }

    pub fn refusal(self, op: Option<usize>) -> PartRefusal {
        PartRefusal {
            reason: PartRefusalReason::Op,
            op: op.and_then(|i| u32::try_from(i).ok()),
            messages: self.messages,
            hint: self.hint,
            candidates: self.candidates,
        }
    }
}

/// `radius: Radius is 0 mm; it must be above 0 mm`.
pub(super) fn told(d: &Diagnostic) -> String {
    match d.path.as_deref().map(|p| p.trim_start_matches('/')) {
        Some(p) if !p.is_empty() => format!("{p}: {}", d.message),
        _ => d.message.clone(),
    }
}

/// Something in a part by the name a reference stores.
#[derive(Debug, Clone)]
pub(super) struct Found {
    pub name: String,
    pub label: String,
}

/// The place of the feature `called`, an id or a name.
pub(super) fn feature(doc: &PartDoc, called: &str) -> Result<usize, Wrong> {
    let by = |f: &dyn Fn(&Feature) -> bool| doc.features.iter().position(f);
    if let Some(i) = by(&|f| f.id == called).or_else(|| by(&|f| f.name == called)) {
        return Ok(i);
    }
    let all: Vec<PartCandidate> = (doc.features.iter())
        .map(|f| candidate(&f.id, &f.name))
        .collect();
    let mut wrong = Wrong::new(
        format!("the part has no feature `{called}`"),
        if all.is_empty() {
            "the part has no features yet"
        } else {
            "name a feature by its id or its name"
        },
    );
    wrong.candidates = nearest(called, all);
    Err(wrong)
}

fn candidate(name: &str, label: &str) -> PartCandidate {
    PartCandidate {
        name: name.to_owned(),
        label: label.to_owned(),
    }
}

/// `all` by how many words they share with `asked`, the most first.
pub(super) fn nearest(asked: &str, all: Vec<PartCandidate>) -> Vec<PartCandidate> {
    let words = |s: &str| -> Vec<String> {
        (s.to_lowercase().split(|c: char| !c.is_alphanumeric()))
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let asked = words(asked);
    let mut ranked: Vec<(usize, PartCandidate)> = (all.into_iter())
        .map(|c| {
            let have = words(&format!("{} {}", c.name, c.label));
            let shared = asked.iter().filter(|w| have.contains(w)).count();
            (shared, c)
        })
        .collect();
    ranked.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    ranked.into_iter().map(|(_, c)| c).take(OFFERED).collect()
}

/// True for what the kernel names: faces, edges, corners, bodies.
pub(super) fn of_the_shape(kind: RefKind) -> bool {
    matches!(
        kind,
        RefKind::Face | RefKind::Edge | RefKind::Vertex | RefKind::Body
    )
}

/// What of `built` is of this kind: name, label, and whether it can be
/// referred to.
fn listed(built: &PartBuilt, kind: RefKind) -> Vec<(&str, &str, bool)> {
    if kind == RefKind::Body {
        let bodies = built.bodies.iter();
        return bodies.map(|b| (&*b.name, &*b.label, true)).collect();
    }
    (built.named.iter())
        .filter(|n: &&Named| n.kind == kind)
        .map(|n| (&*n.name, &*n.label, n.exact))
        .collect()
}

fn article(kind: RefKind) -> &'static str {
    match kind {
        RefKind::Face => "face",
        RefKind::Edge => "edge",
        RefKind::Vertex => "corner",
        _ => "body",
    }
}

/// A point given as three numbers.
fn point(v: &Value) -> Option<[f64; 3]> {
    let v = v.as_array()?;
    let xyz: Vec<f64> = v.iter().filter_map(Value::as_f64).collect();
    <[f64; 3]>::try_from(xyz).ok().filter(|_| v.len() == 3)
}

/// Whether something is wanted that can be stored, or only looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Use {
    Store,
    Look,
}

impl Session {
    /// The face, edge, corner or body `asked` of the part `part`, whose
    /// document is `doc` and whose first `upto` features are built: what a
    /// feature refers to is the shape as the ones before it leave it.
    pub(super) fn find(
        &mut self,
        part: &str,
        doc: &PartDoc,
        upto: usize,
        kind: RefKind,
        asked: &Value,
        r#use: Use,
    ) -> Result<Found, Stop> {
        let what = article(kind);
        let form = format!(
            "give the {what}'s name, its label, or a point on it in mm, as [x, y, z]; part_names lists them"
        );
        // A name the document has already, or the finished part has: no need to
        // build the state in between.
        if let Some(name) = asked.as_str() {
            if let Some(r) = (doc.references()).find(|r| r.kind == kind && r.name == name) {
                return Ok(Found {
                    name: r.name.clone(),
                    label: r.label.clone(),
                });
            }
            if let Some(built) = self.part_built(part)
                && let Some((n, label, exact)) =
                    (listed(&built, kind).into_iter()).find(|(n, _, _)| *n == name)
                && (exact || r#use == Use::Look)
            {
                return Ok(Found {
                    name: n.to_owned(),
                    label: label.to_owned(),
                });
            }
        } else if point(asked).is_none() {
            return Err(Wrong::new(format!("{asked} does not name a {what}"), form).into());
        }

        let mut before = doc.clone();
        if upto < before.features.len() {
            before.features.truncate(upto);
            before.appearances.clear();
        }
        let looked = self.look(part, &before, GaveUp::IsAnError)?;
        let built: Arc<PartBuilt> =
            (looked.built).ok_or_else(|| bad_answer("a part was looked at and is not there"))?;
        let all = listed(&built, kind);
        let offered = |of: &[(&str, &str, bool)]| -> Vec<PartCandidate> {
            (of.iter().filter(|(_, _, exact)| *exact))
                .map(|(n, l, _)| candidate(n, l))
                .collect()
        };
        let hits: Vec<(&str, &str, bool)> = if let Some(at) = point(asked) {
            let answer = self.ask(Call::PickPart(Box::new(PickPart {
                part: looked.request,
                what: kind,
                at,
            })))?;
            let Output::Picked(p) = &answer.output else {
                return Err(bad_answer("the worker answered a point with something else").into());
            };
            all.iter()
                .filter(|(n, _, _)| p.found.iter().any(|c| c.name == *n))
                .copied()
                .collect()
        } else {
            let name = asked.as_str().unwrap_or_default();
            let named = all.iter().find(|(n, _, _)| *n == name).copied();
            let wanted = name.trim().to_lowercase();
            match named {
                Some(n) => vec![n],
                None => (all.iter())
                    .filter(|(_, l, _)| l.to_lowercase() == wanted)
                    .copied()
                    .collect(),
            }
        };
        let place = match upto < doc.features.len() {
            true => " at this place in the feature list",
            false => "",
        };
        match hits[..] {
            [(name, label, exact)] if exact || r#use == Use::Look => Ok(Found {
                name: name.to_owned(),
                label: label.to_owned(),
            }),
            [(_, label, _)] => {
                let mut wrong = Wrong::new(
                    format!(
                        "no feature can refer to the {what} `{label}`: its name would not survive an edit"
                    ),
                    format!(
                        "refer to another {what}, or to the sketch or feature that made this one"
                    ),
                );
                wrong.candidates = nearest(label, offered(&all));
                Err(wrong.into())
            }
            [] => {
                let asked = asked
                    .as_str()
                    .map_or_else(|| asked.to_string(), str::to_owned);
                let mut wrong =
                    Wrong::new(format!("the part has no {what} `{asked}`{place}"), form);
                wrong.candidates = nearest(&asked, offered(&all));
                Err(wrong.into())
            }
            _ => {
                let mut wrong = Wrong::new(
                    format!("{} {what}s fit {asked}", hits.len()),
                    "give the name of the one that is meant",
                );
                if kind == RefKind::Body {
                    wrong.messages = vec![format!("{} bodies fit {asked}", hits.len())];
                }
                wrong.candidates = offered(&hits);
                Err(wrong.into())
            }
        }
    }
}
