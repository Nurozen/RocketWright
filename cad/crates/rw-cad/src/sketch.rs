//! A document's sketch in the kernel's solver.
//!
//! The solver keeps the side a dimension is drawn on, so it is started from
//! the document's stored positions and never from positions worked out here.
//! Once solved, the drawing goes to the kernel's document with every point
//! fixed and no constraints: what was solved and reported is then exactly what
//! the features are built on.
//!
//! [`Sketcher`] keeps a solved one, for the frames of a drag.

mod fights;
mod moved;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use rw_part::document::sketch::{self as doc, Geometry, ORIGIN, X_AXIS, Y_AXIS};
use rw_part::worker::{
    BuiltSketch, Dragged, LoopFault, OutlineCurve, RuleState, SketchDrag, SketchRegions,
    SketchSolved, SketchState, SketchStatus,
};
use solidcraft_sketch::{
    ConstraintKind, CurveKind, LinkGeom, Nurbs, Sketch, SketchError, TextAlign, TextStyle,
};

use crate::drag::{self, Thing};
use crate::fault::{Code, Fault, each};
use crate::flat::{joined, segment};
use crate::fonts;
use crate::place::Frame;
use crate::record::Seen;
use crate::regions;
use crate::vector::vec2;

pub(crate) use fights::{SHRINK_FROM, SHRINK_TO};

pub type P2 = [f64; 2];

/// Lengths and positions closer than this are one, in millimetres: what the
/// solver's own answers are good to.
const NEAR: f64 = 1e-6;

/// In degrees, as the document's angles come: the most two lines can be apart.
const HALF_TURN: f64 = 180.0;

/// What a dimension or constraint that cannot hold is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    /// The constraint's or dimension's id in the sketch.
    pub id: String,
    /// The dimension's name; empty for a constraint, or when it has none.
    pub name: String,
}

/// What the constraints and dimensions leave open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Freedom {
    /// Every point and curve has one place.
    Full,
    /// This many numbers can still change.
    Under(usize),
    /// These say what the others already say; the sketch still solves.
    Over(Vec<Clash>),
    /// These cannot all hold: every one that takes part, not only what the
    /// solver left unmet.
    Conflict(Vec<Clash>),
}

/// How a sketch solved.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchReport {
    /// The sketch feature.
    pub id: String,
    /// Its axes in the part.
    pub frame: Frame,
    pub freedom: Freedom,
    /// The same with where everything is, as it is sent.
    pub state: SketchState,
    /// What is wrong with its loops.
    pub faults: Vec<LoopFault>,
    /// What its record keeps.
    pub seen: Seen,
}

impl SketchReport {
    pub fn wire(&self) -> BuiltSketch {
        BuiltSketch {
            frame: self.frame.wire(),
            state: self.state.clone(),
            faults: self.faults.clone(),
        }
    }
}

/// Something from outside the sketch, seen square to its plane.
#[derive(Clone, Debug, PartialEq)]
pub enum Projection {
    Point(P2),
    Line(P2, P2),
    Circle(P2, f64),
    /// Centre, start and end, counter-clockwise.
    Arc(P2, P2, P2),
    /// Centre, one end of the long axis, half the short axis.
    Ellipse(P2, P2, f64),
    /// A spline.
    Curve(OutlineCurve),
    /// Everything around a flat face, loop by loop, or an edge in pieces.
    Outline(Vec<OutlineCurve>),
}

/// What a sketch takes from the model around it.
#[derive(Clone, Debug, Default)]
pub struct Outside {
    /// By the id of the `projected` entity.
    pub projections: BTreeMap<String, Projection>,
    /// The entities that cannot be projected, and why.
    pub unseen: BTreeMap<String, Fault>,
    /// Where the curve of a `pierce` passes the plane, by the constraint's id.
    pub pierced: BTreeMap<String, P2>,
    /// The digests of the font files its texts may name ([`crate::fonts`]).
    pub fonts: BTreeMap<String, String>,
    /// What the sketch's record has of where things were.
    pub seen: Seen,
}

impl Outside {
    /// Why `id`, an entity or a point of one, is not there.
    fn unseen(&self, id: &str) -> Option<&Fault> {
        self.unseen.get(id.split('.').next().unwrap_or(id))
    }
}

/// A curve of a solved sketch, for features that point at it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Line(P2, P2),
    /// A circle or arc about a centre.
    Round(P2, f64),
    Other,
}

/// A solved sketch.
#[derive(Clone, Debug)]
pub struct Drawing {
    /// Every point fixed, no constraints.
    pub sketch: Sketch,
    pub points: BTreeMap<String, P2>,
    pub curves: BTreeMap<String, Curve>,
    /// Those of them that are a piece of a projected outline, `j1.3`.
    pub traced: BTreeSet<String>,
    /// Whether it encloses anything.
    pub closed: bool,
    /// What is wrong with its loops.
    pub faults: Vec<LoopFault>,
}

impl Drawing {
    /// True for a round curve that does not close.
    pub fn is_arc(&self, id: &str) -> bool {
        let curve = self.sketch.curves.iter().find(|c| c.id == id);
        curve.is_some_and(|c| matches!(c.kind, CurveKind::Arc { .. }))
    }
}

#[derive(Clone, Copy)]
enum Item {
    Point(usize),
    Line(usize),
    Round(usize),
    Other(usize),
    /// Curves that nothing can be said about one by one: `j1.1`, `j1.2`.
    Several,
}

struct Work {
    from: Rc<doc::Sketch>,
    outside: Rc<Outside>,
    sk: Sketch,
    items: BTreeMap<String, Item>,
    /// The document's id and name for each of the solver's constraint ids.
    said: BTreeMap<String, Clash>,
    /// The curves that are a piece of a projected outline.
    traced: BTreeSet<String>,
    /// What keeps a curve where it is, and which one.
    held: Vec<(String, usize)>,
    /// The constraints and dimensions on something that is not there.
    waiting: BTreeSet<String>,
    /// The points that were somewhere else when the sketch was drawn, and where.
    before: Vec<(usize, P2)>,
    /// What the record is to keep.
    seen: Seen,
}

/// Solves `from`. The report is there whenever the solver ran, also when the
/// constraints clash.
///
/// `value` gives the number of a value of the sketch by its place:
/// `entities/2/height`, `dimensions/0/value`.
///
/// # Errors
/// What is wrong with the sketch.
pub fn solve(
    id: &str,
    frame: &Frame,
    from: &doc::Sketch,
    outside: &Outside,
    value: &dyn Fn(&str) -> Result<f64, Fault>,
) -> (Option<SketchReport>, Result<Drawing, Fault>) {
    match Work::new(from, outside, value) {
        Ok(work) => work.finish(id, frame, value),
        Err(e) => (None, Err(e)),
    }
}

fn wrong(what: impl std::fmt::Display) -> Fault {
    Fault::kernel(what)
}

/// What the solver made of a sketch.
struct Settled {
    freedom: Freedom,
    state: SketchState,
    /// Why it cannot be used.
    fault: Option<Fault>,
}

impl Work {
    fn new(
        from: &doc::Sketch,
        outside: &Outside,
        value: &dyn Fn(&str) -> Result<f64, Fault>,
    ) -> Result<Work, Fault> {
        let mut work = Work {
            from: Rc::new(from.clone()),
            outside: Rc::new(outside.clone()),
            sk: Sketch::new(),
            items: BTreeMap::from([(ORIGIN.to_owned(), Item::Point(0))]),
            said: BTreeMap::new(),
            traced: BTreeSet::new(),
            held: Vec::new(),
            waiting: BTreeSet::new(),
            before: Vec::new(),
            seen: Seen::new(),
        };
        work.lay_out(value)?;
        work.read_sides();
        Ok(work)
    }

    fn lay_out(&mut self, value: &dyn Fn(&str) -> Result<f64, Fault>) -> Result<(), Fault> {
        let from = Rc::clone(&self.from);
        // Points first: curves name points that may come after them.
        for e in &from.entities {
            if let Geometry::Point { at } = &e.geometry {
                self.point(&e.id, *at, false)?;
            }
        }
        // So may what is projected, whose ends are points too.
        let projected = |e: &&doc::Entity| matches!(e.geometry, Geometry::Projected { .. });
        let outside = Rc::clone(&self.outside);
        let unseen = |id: &String| outside.unseen(id);
        for e in from.entities.iter().filter(projected) {
            if unseen(&e.id).is_none() {
                self.curve(e)?;
            }
        }
        for e in from.entities.iter().filter(|e| !projected(e)) {
            self.curve(e)?;
        }
        // Nothing can be held against what is not there.
        let there = |of: &[String]| !of.iter().any(|id| unseen(id).is_some());
        let (cs, ds) = (from.constraints.iter(), from.dimensions.iter());
        let all = (cs.map(|c| (&c.id, &c.of))).chain(ds.map(|d| (&d.id, &d.of)));
        self.waiting = (all.filter(|(_, of)| !there(of)))
            .map(|(id, _)| id.clone())
            .collect();
        for c in from.constraints.iter().filter(|c| there(&c.of)) {
            self.constrain(c)
                .map_err(|e| at_item(&e, "constraint", &c.id, ""))?;
        }
        for (n, d) in from.dimensions.iter().enumerate() {
            if d.is_driven() || !there(&d.of) {
                continue;
            }
            let v = value(&format!("dimensions/{n}/value"))?;
            self.dimension(d, v)
                .map_err(|e| at_item(&e, "dimension", &d.id, &d.name))?;
        }
        let mut even = self.sk.clone();
        self.even_out(&mut even);
        self.sk = even;
        Ok(())
    }

    fn point(&mut self, id: &str, at: P2, fixed: bool) -> Result<usize, Fault> {
        let p = self.sk.add_point(vec2(at), Some(id)).map_err(wrong)?;
        self.sk.points[p].fixed = fixed;
        self.items.insert(id.to_owned(), Item::Point(p));
        Ok(p)
    }

    fn curve(&mut self, e: &doc::Entity) -> Result<(), Fault> {
        let id = Some(e.id.as_str());
        let item = match &e.geometry {
            // Text is drawn once its anchor is solved.
            Geometry::Point { .. } | Geometry::Text { .. } => return Ok(()),
            Geometry::Line { start, end } => {
                let (a, b) = (self.p(start)?, self.p(end)?);
                Item::Line(self.sk.add_line_pts(a, b, id).map_err(wrong)?)
            }
            Geometry::Circle { center, radius } => {
                let c = self.p(center)?;
                let at = self.sk.points[c].pos;
                Item::Round(
                    self.sk
                        .add_circle(at, *radius, Some(c), id)
                        .map_err(wrong)?,
                )
            }
            Geometry::Arc { center, start, end } => {
                let [c, a, b] = [self.p(center)?, self.p(start)?, self.p(end)?];
                let at = |i: usize| self.sk.points[i].pos;
                let (pc, pa, pb) = (at(c), at(a), at(b));
                let ends = [Some(c), Some(a), Some(b)];
                Item::Round(self.sk.add_arc(pc, pa, pb, ends, id).map_err(wrong)?)
            }
            Geometry::Ellipse {
                center,
                major,
                minor_radius,
            } => {
                let (c, m) = (self.p(center)?, self.p(major)?);
                let kind = CurveKind::Ellipse {
                    c,
                    m,
                    r: *minor_radius,
                };
                Item::Other(self.sk.add_curve(kind, id).map_err(wrong)?)
            }
            Geometry::Spline { through, closed } => {
                let mut pts = through
                    .iter()
                    .map(|p| self.p(p))
                    .collect::<Result<Vec<_>, _>>()?;
                // The kernel wants a closed one to end on the point it starts at.
                if *closed && pts.first() != pts.last() {
                    pts.extend(pts.first().copied());
                }
                let kind = CurveKind::Spline {
                    pts,
                    control: false,
                    degree: 3,
                    periodic: *closed,
                    nurbs: None,
                    handles: Vec::new(),
                };
                Item::Other(self.sk.add_curve(kind, id).map_err(wrong)?)
            }
            Geometry::Projected { .. } => self.projected(e)?,
        };
        if let Item::Line(c) | Item::Round(c) | Item::Other(c) = item {
            self.sk.curves[c].construction = e.construction;
        }
        self.items.insert(e.id.clone(), item);
        Ok(())
    }

    fn projected(&mut self, e: &doc::Entity) -> Result<Item, Fault> {
        let id = e.id.as_str();
        let outside = Rc::clone(&self.outside);
        let Some(p) = outside.projections.get(id) else {
            return Err(Fault::input(format!("`{id}` has nothing to project")));
        };
        let end = |what: &str| format!("{id}.{what}");
        Ok(match *p {
            Projection::Outline(ref curves) => {
                for (k, c) in curves.iter().enumerate() {
                    let id = format!("{id}.{}", k + 1);
                    self.outline(&id, &geometry(c), e.construction, true)?;
                    self.traced.insert(id);
                }
                Item::Several
            }
            Projection::Curve(ref c) => {
                let [a, b] = c.ends();
                let (a, b) = (
                    self.point(&end("start"), a, true)?,
                    self.point(&end("end"), b, true)?,
                );
                let LinkGeom::Spline {
                    pts, degree, nurbs, ..
                } = geometry(c)
                else {
                    return Err(Fault::input(format!("`{id}` is no spline")));
                };
                let last = pts.len() - 1;
                let mut at = vec![a];
                for p in &pts[1..last] {
                    let p = self.sk.add_point(*p, None).map_err(wrong)?;
                    self.sk.points[p].fixed = true;
                    at.push(p);
                }
                at.push(b);
                let kind = CurveKind::Spline {
                    pts: at,
                    control: true,
                    degree,
                    periodic: false,
                    nurbs,
                    handles: Vec::new(),
                };
                let k = self.sk.add_curve(kind, Some(id)).map_err(wrong)?;
                self.sk.curves[k].fixed = true;
                Item::Other(k)
            }
            Projection::Point(at) => Item::Point(self.point(id, at, true)?),
            Projection::Line(a, b) => {
                let a = self.point(&end("start"), a, true)?;
                let b = self.point(&end("end"), b, true)?;
                Item::Line(self.sk.add_line_pts(a, b, Some(id)).map_err(wrong)?)
            }
            Projection::Circle(c, r) => {
                let i = self.point(&end("center"), c, true)?;
                let k = self.sk.add_circle(vec2(c), r, Some(i), Some(id));
                let k = k.map_err(wrong)?;
                self.sk.curves[k].fixed = true;
                Item::Round(k)
            }
            Projection::Arc(c, a, b) => {
                let ends = [
                    Some(self.point(&end("center"), c, true)?),
                    Some(self.point(&end("start"), a, true)?),
                    Some(self.point(&end("end"), b, true)?),
                ];
                let k = self.sk.add_arc(vec2(c), vec2(a), vec2(b), ends, Some(id));
                Item::Round(k.map_err(wrong)?)
            }
            Projection::Ellipse(c, m, r) => {
                let c = self.point(&end("center"), c, true)?;
                let m = self.point(&end("major"), m, true)?;
                let kind = CurveKind::Ellipse { c, m, r };
                let k = self.sk.add_curve(kind, Some(id)).map_err(wrong)?;
                self.sk.curves[k].fixed = true;
                Item::Other(k)
            }
        })
    }

    /// What `id` stands for. The sketch's own axes are drawn when first used.
    fn item(&mut self, id: &str) -> Result<Item, Fault> {
        if let Some(i) = self.items.get(id) {
            return Ok(*i);
        }
        let along = match id {
            X_AXIS => [100.0, 0.0],
            Y_AXIS => [0.0, 100.0],
            _ => {
                let unseen = self.outside.unseen(id).cloned();
                return Err(unseen
                    .unwrap_or_else(|| Fault::input(format!("there is no `{id}` in the sketch"))));
            }
        };
        let far = self.sk.add_point(vec2(along), Some(&format!("{id}.far")));
        let far = far.map_err(wrong)?;
        self.sk.points[far].fixed = true;
        let l = self.sk.add_line_pts(0, far, Some(id)).map_err(wrong)?;
        self.sk.curves[l].construction = true;
        self.sk.curves[l].infinite = true;
        self.items.insert(id.to_owned(), Item::Line(l));
        Ok(Item::Line(l))
    }

    fn p(&mut self, id: &str) -> Result<usize, Fault> {
        match self.item(id)? {
            Item::Point(p) => Ok(p),
            _ => Err(Fault::input(format!("`{id}` is not a point"))),
        }
    }

    /// Adds a constraint of the document's item `clash`.
    fn put(&mut self, clash: &Clash, kind: ConstraintKind) -> Result<(), Fault> {
        let id = self.sk.add_constraint(kind, None).map_err(wrong)?;
        self.said.insert(id, clash.clone());
        Ok(())
    }

    fn constrain(&mut self, c: &doc::Constraint) -> Result<(), Fault> {
        use ConstraintKind as K;
        let of = c.of.iter().map(|id| self.item(id));
        let of = of.collect::<Result<Vec<Item>, Fault>>()?;
        let clash = Clash {
            id: c.id.clone(),
            name: String::new(),
        };
        let kind = match (c.kind, of.as_slice()) {
            ("coincident", [Item::Point(p), Item::Point(q)]) => K::Coincident { p: *p, q: *q },
            (
                "coincident",
                [
                    Item::Point(p),
                    Item::Line(c) | Item::Round(c) | Item::Other(c),
                ],
            ) => K::PointOnCurve { p: *p, c: *c },
            ("horizontal", [Item::Line(l)]) => K::Horizontal { l: *l },
            ("horizontal", [Item::Point(p), Item::Point(q)]) => {
                K::HorizontalPoints { p: *p, q: *q }
            }
            ("vertical", [Item::Line(l)]) => K::Vertical { l: *l },
            ("vertical", [Item::Point(p), Item::Point(q)]) => K::VerticalPoints { p: *p, q: *q },
            ("parallel", [Item::Line(a), Item::Line(b)]) => K::Parallel { a: *a, b: *b },
            ("perpendicular", [Item::Line(a), Item::Line(b)]) => K::Perpendicular { a: *a, b: *b },
            (
                "tangent",
                [
                    Item::Line(a) | Item::Round(a) | Item::Other(a),
                    Item::Line(b) | Item::Round(b) | Item::Other(b),
                ],
            ) => K::Tangent { a: *a, b: *b },
            ("equal", [Item::Line(a), Item::Line(b)] | [Item::Round(a), Item::Round(b)]) => {
                K::Equal { a: *a, b: *b }
            }
            ("concentric", [a, b]) => {
                let (p, q) = (self.center(*a)?, self.center(*b)?);
                if p == q {
                    return Ok(());
                }
                K::Coincident { p, q }
            }
            ("midpoint", [Item::Point(p), Item::Line(l)]) => K::Midpoint { p: *p, l: *l },
            ("symmetric", [Item::Point(p), Item::Point(q), Item::Line(l)]) => K::Symmetric {
                p: *p,
                q: *q,
                l: *l,
            },
            ("symmetric", [Item::Line(a), Item::Line(b), Item::Line(l)]) => K::SymmetricLines {
                a: *a,
                b: *b,
                l: *l,
            },
            ("collinear", [Item::Line(a), Item::Line(b)]) => K::Collinear { a: *a, b: *b },
            ("fix", [Item::Point(p)]) => K::Fix { p: *p },
            ("fix", [Item::Line(c) | Item::Round(c) | Item::Other(c)]) => {
                for p in self.sk.curves[*c].kind.point_ids() {
                    self.put(&clash, K::Fix { p })?;
                }
                if !self.sk.curves[*c].fixed || self.held.iter().any(|(_, h)| h == c) {
                    self.held.push((clash.id, *c));
                }
                self.sk.curves[*c].fixed = true;
                return Ok(());
            }
            ("pierce", [Item::Point(p)]) => {
                let Some(at) = self.outside.pierced.get(&c.id).copied() else {
                    return Err(Fault::input("there is no curve to pass through"));
                };
                self.sk.points[*p].pos = vec2(at);
                K::Fix { p: *p }
            }
            (kind, _) => {
                let what = format!("`{kind}` cannot be put on {}", c.of.join(", "));
                return Err(Fault::input(what));
            }
        };
        self.put(&clash, kind)
    }

    fn center(&self, i: Item) -> Result<usize, Fault> {
        let kind = match i {
            Item::Round(c) | Item::Other(c) => Some(&self.sk.curves[c].kind),
            _ => None,
        };
        match kind {
            Some(
                CurveKind::Circle { c, .. }
                | CurveKind::Arc { c, .. }
                | CurveKind::Ellipse { c, .. },
            ) => Ok(*c),
            _ => Err(Fault::input("only a round curve has a centre")),
        }
    }

    fn dimension(&mut self, d: &doc::Dimension, v: f64) -> Result<(), Fault> {
        use ConstraintKind as K;
        let of = d.of.iter().map(|id| self.item(id));
        let of = of.collect::<Result<Vec<Item>, Fault>>()?;
        let clash = Clash {
            id: d.id.clone(),
            name: d.name.clone(),
        };
        if v < 0.0 {
            let what = "a sketch's size cannot be less than zero: draw it on the other side";
            return Err(Fault::new(Code::Value, format!("{what} ({v})")));
        }
        // The solver reads no side from a distance of nothing, so a zero is
        // said as the constraint it is.
        let zero = v < NEAR;
        let kind = match (d.kind, of.as_slice()) {
            ("length" | "radius" | "diameter", _) if zero => {
                return Err(Fault::new(Code::Value, "it must be more than zero"));
            }
            ("length", [Item::Line(l)]) => K::Length { l: *l, value: v },
            ("radius", [Item::Round(c) | Item::Other(c)]) => K::Radius { c: *c, value: v },
            ("diameter", [Item::Round(c)]) => K::Diameter { c: *c, value: v },
            ("distance", [Item::Point(p), Item::Point(q)]) => {
                let (p, q) = (*p, *q);
                match (d.along, zero) {
                    ("x", false) => K::DistanceX { p, q, value: v },
                    ("x", true) => K::VerticalPoints { p, q },
                    ("y", false) => K::DistanceY { p, q, value: v },
                    ("y", true) => K::HorizontalPoints { p, q },
                    (_, false) => K::Distance { p, q, value: v },
                    (_, true) => K::Coincident { p, q },
                }
            }
            ("distance", [Item::Point(p), Item::Line(l)]) => {
                let (p, l) = (*p, *l);
                if zero {
                    K::PointOnCurve { p, c: l }
                } else {
                    K::PointLineDistance { p, l, value: v }
                }
            }
            ("distance", [Item::Line(a), Item::Line(b)]) => {
                let CurveKind::Line { a: p, .. } = self.sk.curves[*a].kind else {
                    return Err(Fault::input("it is not between lines"));
                };
                if zero {
                    K::PointOnCurve { p, c: *b }
                } else {
                    K::PointLineDistance { p, l: *b, value: v }
                }
            }
            // Beyond half a turn the drawn side and the number say two things.
            ("angle", _) if v > HALF_TURN + NEAR => {
                let what = "an angle in a sketch is 0 to 180 deg: draw it on the other side";
                return Err(Fault::new(Code::Value, format!("{what} ({v})")));
            }
            ("angle", [Item::Line(a), Item::Line(b)]) => {
                let v = v.min(HALF_TURN);
                let drawn = angle_between(self.line(*a), self.line(*b));
                let whole = if d.supplement { HALF_TURN - v } else { v };
                K::Angle {
                    a: *a,
                    b: *b,
                    value: whole.to_radians().copysign(drawn),
                    flip: false,
                }
            }
            (kind, _) => {
                let what = format!("a {kind} cannot be put on {}", d.of.join(", "));
                return Err(Fault::input(what));
            }
        };
        self.put(&clash, kind)
    }

    fn line(&self, l: usize) -> (P2, P2) {
        line(&self.sk, l)
    }

    /// Solves it. Everything that takes part in a conflict is told when `whole`.
    fn settle(&mut self, whole: bool) -> Settled {
        let start = self.sk.clone();
        let mut solved = start.clone();
        let outcome = self.solved(&mut solved);
        let (report, gone) = (&outcome.report, outcome.gone);
        // What has shrunk to nothing is no place to go on from.
        self.sk = if gone { start.clone() } else { solved };
        let clashes = |ids: &[String]| {
            let mut out: Vec<Clash> = Vec::new();
            for c in ids.iter().filter_map(|i| self.said.get(i)) {
                if !out.contains(c) {
                    out.push(c.clone());
                }
            }
            out
        };
        let leaning = self.leaning(&self.sk, &|_| true).err();
        let mut rules: BTreeMap<String, RuleState> = (self.from.constraints.iter())
            .map(|c| &c.id)
            .chain((self.from.dimensions.iter()).filter_map(|d| (!d.is_driven()).then_some(&d.id)))
            .filter(|id| !self.waiting.contains(*id))
            .map(|id| (id.clone(), RuleState::Satisfied))
            .collect();
        let mut failing = clashes(&report.failing);
        for (which, how) in [
            (clashes(&report.redundant), RuleState::Redundant),
            (clashes(&report.folded), RuleState::Conflicting),
            (failing.clone(), RuleState::Conflicting),
        ] {
            rules.extend(which.into_iter().map(|c| (c.id, how)));
        }
        if let Some((id, _)) = &leaning {
            rules.insert(id.clone(), RuleState::Conflicting);
        }
        let known = rules.values().any(|r| *r == RuleState::Conflicting);
        if whole && (known || !outcome.stands()) && report.oversized.is_none() {
            let with = match known {
                true => self.partners(&start, &rules),
                // The solver names none when it is an arc that cannot be one, or
                // when it found a way, and the way is to nothing.
                false => self.cannot_all_hold(&start),
            };
            // What is said of several parts is one thing.
            let named = self.said.values().filter(|c| with.contains(&c.id));
            let named: BTreeMap<&str, &Clash> = named.map(|c| (c.id.as_str(), c)).collect();
            failing.splice(0..0, named.into_values().cloned());
            rules.extend(with.into_iter().map(|id| (id, RuleState::Conflicting)));
        }
        let freedom = if !report.ok() || gone {
            Freedom::Conflict(failing)
        } else if !report.redundant.is_empty() {
            Freedom::Over(clashes(&report.redundant))
        } else if report.shown_dof() > 0 {
            Freedom::Under(report.shown_dof())
        } else {
            Freedom::Full
        };
        let fault = if outcome.stands() {
            leaning.map(|(_, e)| e)
        } else {
            let names = |of: &[Clash]| -> String {
                let names: Vec<String> = of.iter().map(Clash::to_string).collect();
                names.join(", ")
            };
            let folded = clashes(&report.folded);
            let what = match &freedom {
                _ if report.oversized.is_some() => report.failure(str::to_owned),
                // The solver would name its own rules, by ids that look like ours.
                _ if !report.folded.is_empty() => {
                    let which = match folded.as_slice() {
                        [] => String::new(),
                        some => format!(" ({} would change sides)", names(some)),
                    };
                    format!("the new values would flip the sketch over{which}")
                }
                Freedom::Conflict(c) if !c.is_empty() => {
                    let why = if gone {
                        ": a line, circle or arc would have to shrink to nothing"
                    } else {
                        ""
                    };
                    let names = names(c);
                    format!("the sketch cannot be solved: {names} cannot all hold{why}")
                }
                _ => "the sketch cannot be solved".to_owned(),
            };
            Some(Fault::new(Code::SketchConflict, what))
        };
        let clash = rules.values().any(|r| *r == RuleState::Conflicting);
        let status = match (&fault, &freedom) {
            (Some(_), _) | (_, Freedom::Conflict(_)) if clash => SketchStatus::Conflict,
            (Some(_), _) | (_, Freedom::Conflict(_)) => SketchStatus::Failed,
            (None, Freedom::Over(_)) => SketchStatus::Over,
            (None, Freedom::Under(_)) => SketchStatus::Under,
            (None, Freedom::Full) => SketchStatus::Full,
        };
        let open = |known: &[bool], i: usize| known.get(i).is_some_and(|d| !d);
        let free = self.items.iter().filter(|(_, item)| match item {
            Item::Point(p) => open(&report.point_determined, *p),
            Item::Line(c) | Item::Round(c) | Item::Other(c) => open(&report.curve_determined, *c),
            Item::Several => false,
        });
        let state = SketchState {
            status,
            freedom: report.shown_dof() as u32,
            free: free.map(|(id, _)| id.clone()).collect(),
            rules,
            message: fault.as_ref().map(|e| e.message.clone()),
            ..self.places()
        };
        Settled {
            freedom,
            state,
            fault,
        }
    }

    /// Where everything is now.
    fn places(&self) -> SketchState {
        SketchState {
            points: self.points(),
            radii: self.radii(),
            drawn: self.drawn(),
            driven: self.driven(),
            turned: self.turned(),
            unseen: (self.outside.unseen.iter())
                .map(|(id, why)| (id.clone(), why.message.clone()))
                .collect(),
            ..SketchState::default()
        }
    }

    fn finish(
        mut self,
        id: &str,
        frame: &Frame,
        value: &dyn Fn(&str) -> Result<f64, Fault>,
    ) -> (Option<SketchReport>, Result<Drawing, Fault>) {
        let settled = self.settle(true);
        let mut said = SketchReport {
            id: id.to_owned(),
            frame: *frame,
            freedom: settled.freedom,
            state: settled.state,
            faults: Vec::new(),
            seen: std::mem::take(&mut self.seen),
        };
        if let Some(e) = settled.fault {
            return (Some(said), Err(e));
        }
        // What is drawn can be told of; a solid needs all of it.
        if let Err(e) = each(self.outside.unseen.values(), |e| Err::<(), _>(e.clone())) {
            return (Some(said), Err(e));
        }
        if let Err(e) = self.texts(value) {
            return (Some(said), Err(e));
        }
        let closed = !regions::regions(&self.sk, &[]).is_empty();
        said.faults = regions::faults(&self.sk);
        said.state.drawn = self.drawn();
        let curves = self.curves();
        self.sk.constraints.clear();
        for p in self.sk.points.iter_mut() {
            p.fixed = true;
        }
        for c in self.sk.curves.iter_mut() {
            c.fixed = true;
        }
        let drawing = Drawing {
            sketch: self.sk,
            points: said.state.points.clone(),
            curves,
            traced: self.traced,
            closed,
            faults: said.faults.clone(),
        };
        (Some(said), Ok(drawing))
    }

    /// A distance between lines holds the first line's start; that it is the
    /// distance all along needs the lines parallel.
    fn leaning(&self, sk: &Sketch, said: &dyn Fn(&str) -> bool) -> Result<(), (String, Fault)> {
        for d in (self.from.dimensions.iter()).filter(|d| !d.is_driven() && said(&d.id)) {
            let of: Vec<Item> = (d.of.iter())
                .filter_map(|id| self.items.get(id).copied())
                .collect();
            let ("distance", [Item::Line(a), Item::Line(b)]) = (d.kind, of.as_slice()) else {
                continue;
            };
            let turn = angle_between(line(sk, *a), line(sk, *b)).to_radians();
            if turn.sin().abs() > 1e-7 {
                let what = "a distance between lines needs them parallel";
                let e = Fault::new(Code::SketchConflict, what);
                return Err((d.id.clone(), at_item(&e, "dimension", &d.id, &d.name)));
            }
        }
        Ok(())
    }

    fn points(&self) -> BTreeMap<String, P2> {
        (self.items.iter())
            .filter_map(|(id, i)| match i {
                Item::Point(p) => Some((id.clone(), self.sk.points[*p].pos.into())),
                _ => None,
            })
            .collect()
    }

    fn radii(&self) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for c in self.sk.curves.iter() {
            if let CurveKind::Circle { r, .. } | CurveKind::Ellipse { r, .. } = c.kind {
                out.insert(c.id.clone(), r);
            }
        }
        out
    }

    /// The arcs whose ends the solver exchanged.
    fn turned(&self) -> Vec<String> {
        let arcs = self.from.entities.iter().filter(|e| {
            let Geometry::Arc { start, .. } = &e.geometry else {
                return false;
            };
            let (Some(Item::Round(c)), Some(Item::Point(p))) =
                (self.items.get(&e.id), self.items.get(start))
            else {
                return false;
            };
            matches!(self.sk.curves[*c].kind, CurveKind::Arc { a, .. } if a != *p)
        });
        arcs.map(|e| e.id.clone()).collect()
    }

    /// The splines, what is projected, and the texts once they are drawn.
    fn drawn(&self) -> BTreeMap<String, Vec<OutlineCurve>> {
        let mut out = BTreeMap::new();
        for e in &self.from.entities {
            let shape = match &e.geometry {
                Geometry::Spline { .. } => (self.items.get(&e.id)).map(|i| match i {
                    Item::Other(c) => smooth(joined(self.pieces(*c))),
                    _ => Vec::new(),
                }),
                Geometry::Projected { .. }
                    if let Some(Projection::Curve(c)) = self.outside.projections.get(&e.id) =>
                {
                    Some(vec![c.clone()])
                }
                Geometry::Projected { .. } => (self.items.get(&e.id)).map(|i| match i {
                    Item::Line(c) | Item::Round(c) | Item::Other(c) => joined(self.pieces(*c)),
                    Item::Point(_) => Vec::new(),
                    Item::Several => self.pieces_of(&e.id),
                }),
                Geometry::Text { .. } => Some(self.pieces_of(&e.id)),
                _ => None,
            };
            if let Some(shape) = shape.filter(|s: &Vec<OutlineCurve>| !s.is_empty()) {
                out.insert(e.id.clone(), shape);
            }
        }
        out
    }

    /// Of the entity `id`, which became several curves.
    fn pieces_of(&self, id: &str) -> Vec<OutlineCurve> {
        let of = format!("{id}.");
        let own = (0..self.sk.curves.len()).filter(|&c| {
            let id = &self.sk.curves[c].id;
            id.starts_with(&of) && !self.items.contains_key(id)
        });
        own.flat_map(|c| self.pieces(c)).collect()
    }

    fn pieces(&self, c: usize) -> Vec<OutlineCurve> {
        self.sk.exact_pieces(c).into_iter().map(segment).collect()
    }

    fn curves(&self) -> BTreeMap<String, Curve> {
        let at = |i: usize| <P2>::from(self.sk.points[i].pos);
        let mut out = BTreeMap::new();
        for c in self.sk.curves.iter() {
            let curve = match c.kind {
                CurveKind::Line { a, b } => Curve::Line(at(a), at(b)),
                CurveKind::Circle { c, r } => Curve::Round(at(c), r),
                CurveKind::Arc { c, a, .. } => Curve::Round(at(c), distance(at(c), at(a))),
                _ => Curve::Other,
            };
            out.insert(c.id.clone(), curve);
        }
        out
    }

    /// What the driven dimensions measure. One that cannot be measured is
    /// left out.
    fn driven(&self) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for d in self.from.dimensions.iter().filter(|d| d.is_driven()) {
            let of: Vec<Item> = (d.of.iter())
                .filter_map(|id| self.items.get(id).copied())
                .collect();
            if let Some(v) = self.measure(d, &of) {
                out.insert(d.id.clone(), v);
            }
        }
        out
    }

    fn measure(&self, d: &doc::Dimension, of: &[Item]) -> Option<f64> {
        let at = |i: usize| <P2>::from(self.sk.points[i].pos);
        let radius = |c: usize| match self.sk.curves[c].kind {
            CurveKind::Circle { r, .. } | CurveKind::Ellipse { r, .. } => Some(r),
            CurveKind::Arc { c, a, .. } => Some(distance(at(c), at(a))),
            _ => None,
        };
        // One whose ends are one point has no direction to measure from.
        let directed = |l: usize| Some(self.line(l)).filter(|(a, b)| distance(*a, *b) > NEAR);
        let from_line = |p: P2, l: usize| {
            let (a, b) = directed(l)?;
            let (u, w) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
            Some(((u[0] * w[1] - u[1] * w[0]) / u[0].hypot(u[1])).abs())
        };
        Some(match (d.kind, of) {
            ("length", [Item::Line(l)]) => {
                let (a, b) = self.line(*l);
                distance(a, b)
            }
            ("radius", [Item::Round(c) | Item::Other(c)]) => radius(*c)?,
            ("diameter", [Item::Round(c)]) => 2.0 * radius(*c)?,
            ("distance", [Item::Point(p), Item::Point(q)]) => {
                let (p, q) = (at(*p), at(*q));
                match d.along {
                    "x" => (p[0] - q[0]).abs(),
                    "y" => (p[1] - q[1]).abs(),
                    _ => distance(p, q),
                }
            }
            ("distance", [Item::Point(p), Item::Line(l)]) => from_line(at(*p), *l)?,
            ("distance", [Item::Line(a), Item::Line(b)]) => from_line(self.line(*a).0, *b)?,
            ("angle", [Item::Line(a), Item::Line(b)]) => {
                let v = angle_between(directed(*a)?, directed(*b)?).abs();
                if d.supplement { HALF_TURN - v } else { v }
            }
            _ => return None,
        })
    }

    /// Draws every text as plain curves at its solved anchor. The curves are
    /// numbered in the order the font gives them: `t5.1`, `t5.2`.
    fn texts(&mut self, value: &dyn Fn(&str) -> Result<f64, Fault>) -> Result<(), Fault> {
        let from = Rc::clone(&self.from);
        for (n, e) in from.entities.iter().enumerate() {
            let Geometry::Text {
                at,
                text,
                font,
                align,
                bold,
                italic,
                ..
            } = &e.geometry
            else {
                continue;
            };
            let p = self.p(at)?;
            let height = value(&format!("entities/{n}/height"))?;
            let turn = value(&format!("entities/{n}/turn"))?;
            let style = TextStyle {
                bold: *bold,
                italic: *italic,
                align: match align.as_str() {
                    "center" => TextAlign::Center,
                    "right" => TextAlign::Right,
                    _ => TextAlign::Left,
                },
                ..TextStyle::default()
            };
            let at = self.sk.points[p].pos;
            let turn = turn.to_radians();
            let files = &self.outside.fonts;
            let geom = fonts::outlines(font, files, text, at, (height, turn), &style)?;
            for (k, g) in geom.iter().enumerate() {
                self.outline(&format!("{}.{}", e.id, k + 1), g, e.construction, false)?;
            }
        }
        Ok(())
    }

    /// Draws `g`. What is `fixed` ends on points of its own kind only: one that a
    /// constraint can move would take it along.
    fn outline(
        &mut self,
        id: &str,
        g: &LinkGeom,
        construction: bool,
        fixed: bool,
    ) -> Result<(), Fault> {
        let sk = &mut self.sk;
        let had = sk.points.len();
        // Ends that meet must be one point for the outline to close.
        let point = |sk: &mut Sketch, at: solidcraft_kernel::api::Vec2| {
            let near = sk
                .points
                .iter()
                .position(|p| (p.fixed || !fixed) && distance(p.pos.into(), at.into()) < NEAR);
            if let Some(near) = near {
                return Ok::<usize, SketchError>(near);
            }
            let new = sk.add_point(at, None)?;
            sk.points[new].fixed = fixed;
            Ok(new)
        };
        let made = match g {
            LinkGeom::Point(_) => return Ok(()),
            LinkGeom::Line(a, b) => {
                let a = point(sk, *a).map_err(wrong)?;
                let b = point(sk, *b).map_err(wrong)?;
                if a == b {
                    return Ok(());
                }
                sk.add_line_pts(a, b, Some(id))
            }
            LinkGeom::Circle(c, r) => sk.add_circle(*c, *r, None, Some(id)),
            LinkGeom::Arc { c, a, b } => {
                let ends = [
                    None,
                    Some(point(sk, *a).map_err(wrong)?),
                    Some(point(sk, *b).map_err(wrong)?),
                ];
                sk.add_arc(*c, *a, *b, ends, Some(id))
            }
            LinkGeom::Conic { a, apex, b, rho } => {
                let a = point(sk, *a).map_err(wrong)?;
                let b = point(sk, *b).map_err(wrong)?;
                let apex = sk.add_point(*apex, None).map_err(wrong)?;
                let kind = CurveKind::Conic {
                    a,
                    b,
                    apex,
                    rho: *rho,
                };
                sk.add_curve(kind, Some(id))
            }
            LinkGeom::Ellipse { c, major, minor } => {
                let c = sk.add_point(*c, None).map_err(wrong)?;
                let m = sk.add_point(*major, None).map_err(wrong)?;
                sk.add_curve(CurveKind::Ellipse { c, m, r: *minor }, Some(id))
            }
            LinkGeom::Spline {
                pts,
                control,
                degree,
                periodic,
                nurbs,
            } => {
                let last = pts.len().saturating_sub(1);
                let mut at = Vec::new();
                for (i, p) in pts.iter().enumerate() {
                    at.push(if i == 0 || i == last {
                        point(sk, *p).map_err(wrong)?
                    } else {
                        sk.add_point(*p, None).map_err(wrong)?
                    });
                }
                let kind = CurveKind::Spline {
                    pts: at,
                    control: *control,
                    degree: *degree,
                    periodic: *periodic,
                    nurbs: nurbs.clone(),
                    handles: Vec::new(),
                };
                sk.add_curve(kind, Some(id))
            }
        };
        let made = made.map_err(wrong)?;
        sk.curves[made].construction = construction;
        sk.curves[made].fixed = fixed;
        for p in had..sk.points.len() {
            sk.points[p].fixed |= fixed;
        }
        Ok(())
    }
}

/// A curve of an outline as the sketch draws it: an arc always turns left.
fn geometry(c: &OutlineCurve) -> LinkGeom {
    match c {
        OutlineCurve::Line { from, to } => LinkGeom::Line(vec2(*from), vec2(*to)),
        OutlineCurve::Circle { center, radius, .. } => LinkGeom::Circle(vec2(*center), *radius),
        OutlineCurve::Arc {
            from,
            to,
            center,
            ccw,
            ..
        } => {
            let (a, b) = if *ccw { (from, to) } else { (to, from) };
            LinkGeom::Arc {
                c: vec2(*center),
                a: vec2(*a),
                b: vec2(*b),
            }
        }
        OutlineCurve::Spline {
            degree,
            knots,
            points,
            weights,
        } => LinkGeom::Spline {
            pts: points.iter().map(|p| vec2(*p)).collect(),
            control: true,
            degree: *degree as u8,
            periodic: false,
            nurbs: Some(Nurbs {
                knots: knots.clone(),
                weights: weights.clone(),
            }),
        },
    }
}

/// Cubic pieces that go on from each other as one spline.
fn smooth(pieces: Vec<OutlineCurve>) -> Vec<OutlineCurve> {
    let mut all: Vec<P2> = Vec::new();
    let mut ks = vec![0.0; 4];
    for (i, p) in pieces.iter().enumerate() {
        match p {
            OutlineCurve::Spline {
                degree: 3,
                points,
                weights,
                ..
            } if points.len() == 4 && weights.is_empty() => {
                all.extend(&points[usize::from(i > 0)..]);
                ks.extend([(i + 1) as f64; 3]);
            }
            _ => return pieces,
        }
    }
    ks.push(pieces.len() as f64);
    vec![OutlineCurve::Spline {
        degree: 3,
        knots: ks,
        points: all,
        weights: Vec::new(),
    }]
}

/// What is dragged, and where the place it was taken hold of is by now.
struct Grab {
    of: String,
    from: Option<P2>,
    thing: Option<Thing>,
    at: P2,
    blocked: Option<drag::Blocked>,
}

/// A solved sketch that stays, so that each frame of a drag goes on from the
/// one before.
pub struct Sketcher {
    work: Work,
    /// As it solved, before anything was dragged.
    rest: Sketch,
    solved: SketchSolved,
    grab: Option<Grab>,
}

impl Sketcher {
    /// Solves `from`; `value` as for [`solve`].
    ///
    /// # Errors
    /// What is wrong with the sketch. One that cannot be solved is no error.
    pub fn new(
        from: &doc::Sketch,
        outside: &Outside,
        value: &dyn Fn(&str) -> Result<f64, Fault>,
    ) -> Result<Sketcher, Fault> {
        let mut work = Work::new(from, outside, value)?;
        let mut settled = work.settle(true);
        let rest = work.sk.clone();
        let mut found = None;
        if settled.fault.is_none() {
            work.texts(value)?;
            found = Some(SketchRegions {
                closed: regions::regions(&work.sk, &from.shapes),
                faults: regions::faults(&work.sk),
            });
            settled.state.drawn = work.drawn();
            work.sk.clone_from(&rest);
        }
        Ok(Sketcher {
            work,
            rest,
            solved: SketchSolved {
                state: settled.state,
                regions: found,
                drag: None,
            },
            grab: None,
        })
    }

    /// How `from` stands, without its regions and texts. Of a conflict only what
    /// the solver left unmet is marked.
    ///
    /// # Errors
    /// As for [`Sketcher::new`].
    pub(crate) fn look(
        from: &doc::Sketch,
        outside: &Outside,
        value: &dyn Fn(&str) -> Result<f64, Fault>,
    ) -> Result<SketchState, Fault> {
        Ok(Work::new(from, outside, value)?.settle(false).state)
    }

    /// The solver's sketch, as it solved.
    pub(crate) fn sketch(&self) -> &Sketch {
        &self.rest
    }

    pub(crate) fn state(&self) -> &SketchState {
        &self.solved.state
    }

    pub(crate) fn solved(self) -> SketchSolved {
        self.solved
    }

    /// The sketch at rest. It ends a drag.
    pub fn at_rest(&mut self) -> SketchSolved {
        self.grab = None;
        self.solved.clone()
    }

    /// The next frame of a drag, or the first of another one.
    ///
    /// # Errors
    /// When the sketch has nothing of that name.
    pub fn drag(&mut self, to: &SketchDrag) -> Result<SketchSolved, Fault> {
        let same = |g: &Grab| g.of == to.of && g.from == to.from;
        let mut grab = match self.grab.take().filter(same) {
            Some(g) => g,
            None => self.take_hold(to)?,
        };
        let mut more = false;
        if let Some(thing) = grab.thing {
            let (at, to) = (vec2(grab.at), vec2(to.to));
            let got = drag::drag(&mut self.work.sk, thing, at, to, &mut grab.blocked);
            grab.at = got.at.into();
            more = got.more;
        }
        let drag = Dragged {
            at: grab.at,
            reached: distance(grab.at, to.to) <= NEAR,
            more,
        };
        self.grab = Some(grab);
        let rest = &self.solved.state;
        let mut now = self.work.places();
        for (id, shape) in &rest.drawn {
            // A text goes with its point, and is drawn again when it is dropped.
            if !now.drawn.contains_key(id) {
                now.drawn.insert(id.clone(), shape.clone());
            }
        }
        Ok(SketchSolved {
            state: SketchState {
                status: rest.status,
                freedom: rest.freedom,
                free: rest.free.clone(),
                rules: rest.rules.clone(),
                message: rest.message.clone(),
                ..now
            },
            regions: None,
            drag: Some(drag),
        })
    }

    fn take_hold(&mut self, to: &SketchDrag) -> Result<Grab, Fault> {
        self.work.sk.clone_from(&self.rest);
        let anchor = self.work.from.entity(&to.of).map(|e| &e.geometry);
        let of = match anchor {
            Some(Geometry::Text { at, .. }) => at,
            _ => &to.of,
        };
        let known =
            match of.as_str() {
                X_AXIS | Y_AXIS => None,
                _ => Some((self.work.items.get(of)).ok_or_else(|| {
                    Fault::input(format!("there is no `{}` in the sketch", to.of))
                })?),
            };
        let thing = match known {
            Some(Item::Point(p)) => Some(Thing::Point(*p)),
            Some(Item::Line(c) | Item::Round(c) | Item::Other(c)) => Some(Thing::Curve(*c)),
            None | Some(Item::Several) => None,
        };
        let own = match thing {
            Some(Thing::Point(p)) => self.work.sk.point(p).map(P2::from),
            _ => None,
        };
        let solved = !matches!(
            self.solved.state.status,
            SketchStatus::Conflict | SketchStatus::Failed
        );
        // What the constraints determine cannot follow, and holding it
        // somewhere else would only cost a failing solve.
        let moves = solved && self.solved.state.free.contains(of);
        Ok(Grab {
            of: to.of.clone(),
            from: to.from,
            thing: thing.filter(|_| moves),
            at: own.or(to.from).unwrap_or(to.to),
            blocked: None,
        })
    }
}

impl std::fmt::Display for Clash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.name.is_empty() {
            write!(f, "`{}`", self.id)
        } else {
            write!(f, "\"{}\"", self.name)
        }
    }
}

fn line(sk: &Sketch, l: usize) -> (P2, P2) {
    let at = |i: usize| <P2>::from(sk.points[i].pos);
    match sk.curves[l].kind {
        CurveKind::Line { a, b } => (at(a), at(b)),
        _ => ([0.0; 2], [0.0; 2]),
    }
}

fn at_item(e: &Fault, what: &str, id: &str, name: &str) -> Fault {
    let clash = Clash {
        id: id.to_owned(),
        name: name.to_owned(),
    };
    Fault {
        message: format!("{what} {clash}: {}", e.message),
        ..e.clone()
    }
}

fn distance(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// From the first line's direction to the second's, -180 to 180 degrees,
/// counter-clockwise.
fn angle_between(a: (P2, P2), b: (P2, P2)) -> f64 {
    let dir = |l: (P2, P2)| [l.1[0] - l.0[0], l.1[1] - l.0[1]];
    let (u, w) = (dir(a), dir(b));
    let (cross, dot) = (u[0] * w[1] - u[1] * w[0], u[0] * w[0] + u[1] * w[1]);
    cross.atan2(dot).to_degrees()
}
