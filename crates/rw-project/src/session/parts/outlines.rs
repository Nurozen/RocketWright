//! `component_outlines`: what of one of the rocket's own components a sketch can
//! project, seen on the sketch's plane, for the window that lets a person pick
//! it.
//!
//! The CAD worker builds the component by itself and says what its edges and
//! faces are called. They are then asked about together, as `projected` entities
//! of a sketch that has nothing else in it: what comes back is what the person
//! would get, and of what cannot be projected why not.

use std::sync::Arc;

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, ComponentOutline, ComponentOutlinesIn, ComponentOutlinesOut,
    ComponentUnseen, PartFrameOut, PartSketchIn,
};
use rw_part::document::RefKind;
use rw_part::worker::{Motion, Named, Output, SolveSketch};
use serde_json::{Map, Value, json};

use super::axes::Place;
use super::sketch::{solve, told};
use super::solids::apply;
use super::{
    Attempt, OnFault, PartCache, Session, SharedSession, bad_answer, drive, err, lock, role_of,
    with_hint,
};
use crate::cad::CadService;
use crate::export_parts::six;

/// More edges and faces than this are not asked about: a grille has thousands,
/// and nobody picks among them.
const MOST: usize = 600;

/// All that is needed of the session: the rest is done without its lock.
pub struct Look {
    component: String,
    part: String,
    built: Arc<Output>,
    /// From the axes the component was built in to the rocket's.
    axes: Motion,
    /// The sketch, with one edge of the component in it to have the worker sent
    /// the component.
    ask: SolveSketch,
    place: Place,
    cad: Arc<dyn CadService>,
    cache: Arc<PartCache>,
}

/// `component_outlines` on a shared session. The lock is free while the worker
/// builds and solves.
pub fn component_outlines_shared(
    session: &SharedSession,
    i: &ComponentOutlinesIn,
    ctx: &CallCtx,
) -> Result<ComponentOutlinesOut, ApiError> {
    let look = drive(OnFault::Refuse, role_of(ctx), |m| -> Attempt<_> {
        lock(session).attempt(m, |s| {
            s.catch_up();
            s.outlines_look(i)
        })
    })?;
    look.told()
}

impl Session {
    pub(crate) fn component_outlines(
        &mut self,
        i: &ComponentOutlinesIn,
    ) -> Result<ComponentOutlinesOut, ApiError> {
        self.outlines_look(i)?.told()
    }

    fn outlines_look(&mut self, i: &ComponentOutlinesIn) -> Result<Look, ApiError> {
        let (built, axes) = self.component_built(&i.component)?;
        let named = named(&built)?;
        let Some(one) = named.iter().find(|n| n.exact) else {
            return Err(err(
                ApiErrorCode::InvalidInput,
                format!("nothing of `{}` has a name to refer to", i.component),
            ));
        };
        let (mut doc, at) = self.drawn_in(&PartSketchIn {
            part: i.part.clone(),
            feature: i.feature.clone(),
            sketch: i.sketch.clone(),
            after: i.after.clone(),
            before: i.before.clone(),
            ..PartSketchIn::default()
        })?;
        let f = &doc.features[at];
        if f.sketch.is_none() {
            return Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    format!("`{}` is {}, not a sketch", f.name, f.kind.name()),
                ),
                "name a sketch; part_get lists the features",
            ));
        }
        let mut fields = super::ops::fields_of(f);
        for list in ["constraints", "dimensions", "shapes"] {
            fields.remove(list);
        }
        fields.insert("entities".to_owned(), json!([entity(0, one, &i.component)]));
        let bare = rw_part::document::feature_from_json(&f.id, &f.name, &fields.into());
        doc.features[at] =
            bare.map_err(|ds| bad_answer(&super::find::Wrong::of(&ds).messages.join("; ")))?;
        let (ask, _, values) = self.sketch_question(&i.part, &doc, at, &[])?;
        Ok(Look {
            component: i.component.clone(),
            part: i.part.clone(),
            built,
            axes,
            ask,
            place: self.sketch_place(&i.part, &doc, at, &values)?,
            cad: self.cad.clone(),
            cache: self.parts.cache.clone(),
        })
    }
}

fn named(built: &Output) -> Result<&[Named], ApiError> {
    match built {
        Output::ShapeBuilt(b) => Ok(&b.named),
        _ => Err(err(
            ApiErrorCode::Internal,
            "the worker answered a component with something else",
        )),
    }
}

/// `n` as the sketch would hold it. A help line, so that nobody looks for what
/// it encloses.
fn entity(k: usize, n: &Named, component: &str) -> Value {
    let mut from = Map::new();
    from.insert(n.kind.key().to_owned(), n.name.clone().into());
    from.insert("component".to_owned(), component.into());
    json!({ "id": format!("j{}", k + 1), "type": "projected", "construction": true, "from": from })
}

impl Look {
    fn told(self) -> Result<ComponentOutlinesOut, ApiError> {
        let (cad, cache) = (self.cad.as_ref(), &*self.cache);
        // First nothing of the component: what is wrong with the sketch's place,
        // or with the part before it, is not the fault of an edge.
        let middle = json!([{ "id": "p1", "type": "point", "at": [0, 0] }]);
        solve(cad, cache, self.asking(middle))?;
        let frame = self.place.frame(cad, cache, true)?;
        let frame = frame.ok_or_else(|| bad_answer("the sketch has no place"))?;

        let mut all: Vec<&Named> = (named(&self.built)?.iter())
            .filter(|n| n.exact && matches!(n.kind, RefKind::Edge | RefKind::Face))
            // No plane shows a round face, and nobody expects one to.
            .filter(|n| {
                n.kind == RefKind::Edge || matches!(n.shape.as_deref(), Some("plane") | None)
            })
            .collect();
        all.sort_by_key(|n| n.kind == RefKind::Face);
        let rest = all.split_off(all.len().min(MOST));
        let (outlines, mut left) = self.look(&all)?;
        let many = |n: &Named| unseen(n, "the component has too many");
        left.extend(rest.into_iter().map(many));
        Ok(ComponentOutlinesOut {
            component: self.component,
            part: self.part,
            feature: self.ask.feature,
            frame,
            rocket: PartFrameOut {
                origin_mm: [0.0; 3],
                x: [1.0, 0.0, 0.0],
                z: [0.0, 0.0, 1.0],
            },
            outlines,
            left,
        })
    }

    /// The sketch with these entities.
    fn asking(&self, entities: Value) -> SolveSketch {
        let mut ask = self.ask.clone();
        ask.sketch.insert("entities".to_owned(), entities);
        ask
    }

    /// What is seen of each, and what is not.
    fn look(
        &self,
        all: &[&Named],
    ) -> Result<(Vec<ComponentOutline>, Vec<ComponentUnseen>), ApiError> {
        let (mut out, mut left) = (Vec::new(), Vec::new());
        if all.is_empty() {
            return Ok((out, left));
        }
        let entities = all.iter().enumerate();
        let entities = entities.map(|(k, n)| entity(k, n, &self.component));
        let ask = self.asking(entities.collect());
        let mut solved = told(&solve(self.cad.as_ref(), &self.cache, ask)?)?;
        for (k, n) in all.iter().enumerate() {
            let id = format!("j{}", k + 1);
            if let Some(whole) = solved.unseen.get(&id) {
                // Which one it is stands beside it.
                let why = whole.split_once(" cannot be projected: ");
                left.push(unseen(n, why.map_or(whole.as_str(), |(_, why)| why)));
                continue;
            }
            let curves = solved.drawn.remove(&id).unwrap_or_default();
            if curves.is_empty() {
                left.push(unseen(n, "it is seen from its end, as a point"));
                continue;
            }
            out.push(ComponentOutline {
                kind: n.kind.key().to_owned(),
                name: n.name.clone(),
                label: n.label.clone(),
                at_mm: n.at.map(|p| apply(&self.axes, p).map(six)),
                curves,
            });
        }
        Ok((out, left))
    }
}

fn unseen(n: &Named, why: &str) -> ComponentUnseen {
    ComponentUnseen {
        kind: n.kind.key().to_owned(),
        name: n.name.clone(),
        label: n.label.clone(),
        why: why.to_owned(),
    }
}
