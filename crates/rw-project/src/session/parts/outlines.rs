//! `component_outlines`: what of one of the rocket's own components a sketch can
//! project, seen on the sketch's plane, for the window that lets a person pick
//! it.
//!
//! The CAD worker builds the component by itself and says what its edges and
//! faces are called. They are then asked about together, as `projected` entities
//! of a sketch that has nothing else in it: what comes back is what the person
//! would get. A projection that cannot be made fails its whole sketch, so a
//! question that fails is halved until the one at fault stands alone.

use std::collections::BTreeMap;
use std::sync::Arc;

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, ComponentOutline, ComponentOutlinesIn, ComponentOutlinesOut,
    ComponentUnseen, PartFrameOut, PartSketchIn,
};
use rw_part::document::RefKind;
use rw_part::worker::{Motion, Named, Output, SketchSolved, SolveSketch};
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
        let flats = self.flats();
        all.sort_by_key(|n| n.kind == RefKind::Face);
        let mut outlines = Vec::new();
        let mut left = Vec::new();
        let mut can = Vec::new();
        for n in all {
            match cannot(n, &flats, frame.normal) {
                None if can.len() < MOST => can.push(n),
                None => left.push(self.unseen(n, "the component has too many")),
                Some(why) => left.push(self.unseen(n, why)),
            }
        }
        self.look(&can, &mut outlines, &mut left)?;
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

    fn look(
        &self,
        all: &[&Named],
        out: &mut Vec<ComponentOutline>,
        left: &mut Vec<ComponentUnseen>,
    ) -> Result<(), ApiError> {
        if all.is_empty() {
            return Ok(());
        }
        let entities = all.iter().enumerate();
        let entities = entities.map(|(k, n)| entity(k, n, &self.component));
        let ask = self.asking(entities.collect());
        match solve(self.cad.as_ref(), &self.cache, ask) {
            Ok(solved) => self.take(all, &solved, out, left),
            Err(e) if e.code != ApiErrorCode::InvalidInput => Err(e),
            Err(e) => match all {
                [n] => {
                    let round = n.shape.as_deref() == Some("circle");
                    left.push(self.unseen(n, if round { ROUND } else { &e.message }));
                    Ok(())
                }
                _ => {
                    let (a, b) = all.split_at(all.len() / 2);
                    self.look(a, out, left)?;
                    self.look(b, out, left)
                }
            },
        }
    }

    fn take(
        &self,
        all: &[&Named],
        solved: &SketchSolved,
        out: &mut Vec<ComponentOutline>,
        left: &mut Vec<ComponentUnseen>,
    ) -> Result<(), ApiError> {
        let mut drawn = told(solved)?.drawn;
        for (k, n) in all.iter().enumerate() {
            let curves = drawn.remove(&format!("j{}", k + 1)).unwrap_or_default();
            if curves.is_empty() {
                left.push(self.unseen(n, "it is seen from its end, as a point"));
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
        Ok(())
    }

    /// Which way each flat face looks, in the rocket's axes.
    fn flats(&self) -> BTreeMap<&str, [f64; 3]> {
        let Output::ShapeBuilt(built) = &*self.built else {
            return BTreeMap::new();
        };
        let flat = |name: &str| {
            let of = built.named.iter().find(|n| n.name == name);
            of.is_some_and(|n| n.shape.as_deref() == Some("plane"))
        };
        (built.frames.iter())
            .filter(|f| flat(&f.face))
            .map(|f| {
                let z = f.frame.z;
                let turned = self.axes.map(|r| r[0] * z[0] + r[1] * z[1] + r[2] * z[2]);
                (f.face.as_str(), turned)
            })
            .collect()
    }

    fn unseen(&self, n: &Named, why: &str) -> ComponentUnseen {
        ComponentUnseen {
            kind: n.kind.key().to_owned(),
            name: n.name.clone(),
            label: n.label.clone(),
            why: why.to_owned(),
        }
    }
}

/// The faces nothing but their own plane shows, and the edges of them that no
/// plane does, are known without asking.
fn cannot(n: &Named, flats: &BTreeMap<&str, [f64; 3]>, normal: [f64; 3]) -> Option<&'static str> {
    // How far a flat is turned out of the sketch's plane, as the cosine.
    let level = |face: &str| {
        let z = flats.get(face)?;
        Some((z[0] * normal[0] + z[1] * normal[1] + z[2] * normal[2]).abs())
    };
    if n.kind == RefKind::Face {
        return (level(&n.name)? < LEVEL).then_some(FACE);
    }
    match n.shape.as_deref() {
        Some("circle") => {
            // It lies in the flat it is the rim of.
            let level = n.name.split('|').find_map(level)?;
            (level < EDGE_ON).then_some(ROUND)
        }
        Some("line") | None => None,
        _ => Some("only a straight or a round edge can be projected"),
    }
}

const FACE: &str = "a face is seen on a plane that is parallel to it";
const ROUND: &str = "a round edge is seen on a plane square to its axis, or at an angle to it when it goes all the way round";
/// Well outside what the worker takes for parallel, and well inside what it
/// takes for seen from the edge: it has the last word on what is between.
const LEVEL: f64 = 0.999;
const EDGE_ON: f64 = 1e-9;
