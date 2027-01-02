//! The tools that change a sketch: trim, extend, rounds and copies.
//!
//! What a tool decides, which piece goes, where an end stops, on which side a copy
//! lies, is upstream's; what it writes is a part document's: lines, arcs,
//! constraints and dimensions, never a relation only the kernel knows. So a
//! changed sketch is one a person could have drawn.
//!
//! A tool works on [`Draft`], a sketch at its solved positions, and places
//! everything so that what it adds already holds. [`apply`] then solves the
//! result, takes back constraints that say what others say, and refuses a
//! change that would move what was there.

mod copies;
mod corner;
mod cut;
mod hits;
mod offset;

use std::collections::{BTreeMap, BTreeSet};

use rw_part::document::QuantityKind;
use rw_part::document::draw::{NewShape, Size};
use rw_part::document::sketch::{
    self as doc, Constraint, Dimension, Entity, Geometry, ORIGIN, X_AXIS, Y_AXIS, id_prefix,
};
use rw_part::worker::{RuleState, SketchSolved, SketchState, SketchStatus, SketchTool};
use solidcraft_kernel::api::Vec2;
use solidcraft_sketch::{Shape, Sketch};

use crate::fault::{Code, Fault};
use crate::sketch::{Outside, P2, Sketcher};
use crate::vector::{Flat, vec2};

/// Two places closer than this, in mm, are one.
const ONE: f64 = 1e-6;
/// The furthest something may move when the changed sketch is solved: the tool
/// placed it, so more means that the tool and the constraints disagree.
const STILL: f64 = 1e-5;
/// How often a constraint is tried without.
const MOST_TRIES: usize = 200;

/// A changed sketch.
pub struct Applied {
    pub sketch: doc::Sketch,
    /// By place: `dimensions/0/value`, `entities/4/height`.
    pub values: BTreeMap<String, f64>,
    pub next_id: u64,
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    pub notes: Vec<String>,
    pub solved: SketchSolved,
}

/// Applies `tool` to `from`; `value` as for [`crate::sketch::solve`].
///
/// # Errors
/// Why the tool cannot do it, in words for whoever picked.
pub fn apply(
    from: &doc::Sketch,
    outside: &Outside,
    value: &dyn Fn(&str) -> Result<f64, Fault>,
    tool: &SketchTool,
    next_id: u64,
) -> Result<Applied, Fault> {
    let before = Sketcher::new(from, outside, value)?;
    let mut d = Draft::new(from, &before, value, next_id)?;
    let start = d.sketch.clone();
    let stands = !unsolved(before.state());
    match tool {
        SketchTool::Draw { shape, name } => draw(&mut d, shape, name)?,
        _ if !stands => {
            let why = before.state().message.clone().unwrap_or_default();
            let what = format!("a tool needs a sketch that solves: {why}");
            return Err(Fault::new(Code::SketchConflict, what));
        }
        SketchTool::Trim { of, at } => cut::trim(&mut d, of, vec2(*at))?,
        SketchTool::Split { of, at } => cut::split(&mut d, of, at)?,
        SketchTool::Extend { of, at } => cut::extend(&mut d, of, vec2(*at))?,
        SketchTool::Fillet { of, near, radius } => {
            let [a, b] = of;
            corner::fillet(&mut d, [a, b], *near, radius)?;
        }
        SketchTool::Chamfer {
            of,
            near,
            distance,
            second,
        } => {
            let [a, b] = of;
            corner::chamfer(&mut d, [a, b], *near, distance, second.as_ref())?;
        }
        SketchTool::Offset {
            of,
            distance,
            toward,
            alone,
        } => offset::offset(&mut d, of, distance, *toward, !alone)?,
        SketchTool::Mirror { of, line } => copies::mirror(&mut d, of, line)?,
        SketchTool::LinearPattern { of, along, across } => {
            copies::linear(&mut d, of, along, across.as_ref())?;
        }
        SketchTool::CircularPattern {
            of,
            center,
            count,
            step,
            clockwise,
        } => copies::circular(&mut d, of, center, *count, step, *clockwise)?,
    }
    let old: BTreeSet<&str> = start.ids().collect();
    if stands {
        settle(&mut d, outside, &old, said_twice(before.state()))?;
    }
    let after = Sketcher::new(&d.sketch, outside, &|at| d.value(at))?;
    if stands && !matches!(tool, SketchTool::Draw { .. }) {
        d.stayed(after.state())?;
    }
    d.write_places(after.state());
    let (added, changed, removed) = difference(&start, &d.sketch);
    Ok(Applied {
        values: d.values(),
        sketch: d.sketch,
        next_id: d.next,
        added,
        changed,
        removed,
        notes: d.notes,
        solved: after.solved(),
    })
}

fn unsolved(s: &SketchState) -> bool {
    matches!(s.status, SketchStatus::Conflict | SketchStatus::Failed)
}

fn said_twice(s: &SketchState) -> usize {
    let twice = s.rules.values().filter(|r| **r == RuleState::Redundant);
    twice.count()
}

fn draw(d: &mut Draft, shape: &NewShape, name: &str) -> Result<(), Fault> {
    let mut next = d.next;
    let mut id = |prefix: &'static str| {
        next += 1;
        format!("{prefix}{}", next - 1)
    };
    let place = |p: &str| d.at(p).map(P2::from);
    let new = shape
        .draw(name, &d.sketch, &place, &mut id)
        .map_err(Fault::input)?;
    d.next = next;
    for x in &new.dimensions {
        if let Some(is) = x.value.as_ref().and_then(|v| shape.number_of(v)) {
            d.sizes.insert(x.id.clone(), is);
        }
    }
    d.sketch.entities.extend(new.entities);
    d.sketch.constraints.extend(new.constraints);
    d.sketch.dimensions.extend(new.dimensions);
    d.sketch.shapes.extend(new.shapes);
    Ok(())
}

/// Takes back what is new and says what the rest says, dimensions first, until
/// no more is said twice than before.
fn settle(
    d: &mut Draft,
    outside: &Outside,
    old: &BTreeSet<&str>,
    before: usize,
) -> Result<(), Fault> {
    let look = |d: &Draft| Sketcher::look(&d.sketch, outside, &|at| d.value(at));
    let mut now = look(d)?;
    let mut tries = 0;
    while !unsolved(&now) && said_twice(&now) > before {
        let dimensions = d.sketch.dimensions.iter().map(|x| &x.id);
        let constraints = d.sketch.constraints.iter().rev().map(|x| &x.id);
        let new = (dimensions.chain(constraints)).filter(|id| !old.contains(id.as_str()));
        let (named, others): (Vec<&String>, Vec<&String>) =
            new.partition(|id| now.rules.get(*id) == Some(&RuleState::Redundant));
        let mut better = None;
        for id in named.into_iter().chain(others) {
            tries += 1;
            if tries > MOST_TRIES {
                break;
            }
            let mut without = d.clone();
            without.drop_rule(id);
            let then = look(&without)?;
            let same = !unsolved(&then) && then.freedom == now.freedom;
            if same && said_twice(&then) < said_twice(&now) {
                better = Some((without, then));
                break;
            }
        }
        let Some((without, then)) = better else { break };
        (*d, now) = (without, then);
    }
    if unsolved(&now) {
        let why = now.message.unwrap_or_default();
        let what = format!("the sketch would no longer solve: {why}");
        return Err(Fault::new(Code::SketchConflict, what));
    }
    Ok(())
}

/// What is new in `b`, is another thing there, and is only in `a`.
fn difference(a: &doc::Sketch, b: &doc::Sketch) -> (Vec<String>, Vec<String>, Vec<String>) {
    // The positions that moved are in the answer anyway.
    let shape = |e: &Entity| {
        let mut e = e.clone();
        match &mut e.geometry {
            Geometry::Point { at } => *at = [0.0; 2],
            Geometry::Circle { radius: r, .. }
            | Geometry::Ellipse {
                minor_radius: r, ..
            } => *r = 0.0,
            _ => {}
        }
        format!("{e:?}")
    };
    let list = |s: &doc::Sketch| -> Vec<(String, String)> {
        let entities = s.entities.iter().map(|e| (e.id.clone(), shape(e)));
        let rules = s
            .constraints
            .iter()
            .map(|c| (c.id.clone(), format!("{c:?}")));
        let sizes = s
            .dimensions
            .iter()
            .map(|c| (c.id.clone(), format!("{c:?}")));
        let shapes = s.shapes.iter().map(|c| (c.id.clone(), format!("{c:?}")));
        entities.chain(rules).chain(sizes).chain(shapes).collect()
    };
    let (a, b) = (list(a), list(b));
    let was: BTreeMap<&String, &String> = a.iter().map(|(i, x)| (i, x)).collect();
    let is: BTreeSet<&String> = b.iter().map(|(i, _)| i).collect();
    let (mut added, mut changed) = (Vec::new(), Vec::new());
    for (id, what) in &b {
        match was.get(id) {
            None => added.push(id.clone()),
            Some(old) if *old != what => changed.push(id.clone()),
            Some(_) => {}
        }
    }
    let gone = a.iter().filter(|(id, _)| !is.contains(id));
    (added, changed, gone.map(|(id, _)| id.clone()).collect())
}

/// A sketch a tool is changing, everything at its solved position.
#[derive(Clone)]
struct Draft {
    sketch: doc::Sketch,
    /// The same as the kernel solved it, before the tool: to measure in.
    sk: std::rc::Rc<Sketch>,
    next: u64,
    /// What each dimension with a value comes to.
    sizes: BTreeMap<String, f64>,
    /// `height` and `turn` of a text, by `<id>/height`.
    texts: BTreeMap<String, f64>,
    notes: Vec<String>,
}

impl Draft {
    fn new(
        from: &doc::Sketch,
        solved: &Sketcher,
        value: &dyn Fn(&str) -> Result<f64, Fault>,
        next: u64,
    ) -> Result<Draft, Fault> {
        let mut sizes = BTreeMap::new();
        for (n, x) in from.dimensions.iter().enumerate() {
            if !x.is_driven() {
                sizes.insert(x.id.clone(), value(&format!("dimensions/{n}/value"))?);
            }
        }
        let mut texts = BTreeMap::new();
        for (n, e) in from.entities.iter().enumerate() {
            if let Geometry::Text { .. } = e.geometry {
                for what in ["height", "turn"] {
                    let v = value(&format!("entities/{n}/{what}"))?;
                    texts.insert(format!("{}/{what}", e.id), v);
                }
            }
        }
        let used = from.ids().filter_map(|id| {
            let digits = id.trim_start_matches(|c: char| !c.is_ascii_digit());
            digits.parse::<u64>().ok()
        });
        let mut d = Draft {
            sketch: from.clone(),
            sk: std::rc::Rc::new(solved.sketch().clone()),
            next: next.max(used.max().unwrap_or(0) + 1),
            sizes,
            texts,
            notes: Vec::new(),
        };
        d.write_places(solved.state());
        Ok(d)
    }

    fn write_places(&mut self, state: &SketchState) {
        for e in &mut self.sketch.entities {
            match &mut e.geometry {
                Geometry::Point { at } => {
                    if let Some(p) = state.points.get(&e.id) {
                        *at = p.map(|v| v + 0.0);
                    }
                }
                Geometry::Circle { radius: r, .. }
                | Geometry::Ellipse {
                    minor_radius: r, ..
                } => {
                    if let Some(now) = state.radii.get(&e.id) {
                        *r = *now;
                    }
                }
                Geometry::Arc { start, end, .. } if state.turned.contains(&e.id) => {
                    std::mem::swap(start, end);
                }
                _ => {}
            }
        }
    }

    /// Whether everything is where the tool put it.
    fn stayed(&self, now: &SketchState) -> Result<(), Fault> {
        let moved = self.sketch.entities.iter().find(|e| match &e.geometry {
            Geometry::Point { at } => {
                (now.points.get(&e.id)).is_some_and(|p| vec2(*p).dist(vec2(*at)) > STILL)
            }
            Geometry::Circle { radius: r, .. }
            | Geometry::Ellipse {
                minor_radius: r, ..
            } => (now.radii.get(&e.id)).is_some_and(|n| (n - r).abs() > STILL),
            _ => false,
        });
        match moved {
            None if now.turned.is_empty() => Ok(()),
            _ => Err(Fault::new(
                Code::NotTrusted,
                "the constraints of the sketch would pull the result out of place",
            )),
        }
    }

    /// The number of the value at a place of the changed sketch.
    fn value(&self, at: &str) -> Result<f64, Fault> {
        let missing = || Fault::input(format!("{at} has no value"));
        let mut parts = at.split('/');
        let (list, n) = (
            parts.next(),
            parts.next().and_then(|n| n.parse::<usize>().ok()),
        );
        let what = parts.next().unwrap_or_default();
        let found = match (list, n) {
            (Some("dimensions"), Some(n)) => {
                (self.sketch.dimensions.get(n)).and_then(|d| self.sizes.get(&d.id))
            }
            (Some("entities"), Some(n)) => (self.sketch.entities.get(n))
                .and_then(|e| self.texts.get(&format!("{}/{what}", e.id))),
            _ => None,
        };
        found.copied().ok_or_else(missing)
    }

    fn values(&self) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for (n, x) in self.sketch.dimensions.iter().enumerate() {
            if let Some(v) = self.sizes.get(&x.id) {
                out.insert(format!("dimensions/{n}/value"), *v);
            }
        }
        for (n, e) in self.sketch.entities.iter().enumerate() {
            for what in ["height", "turn"] {
                if let Some(v) = self.texts.get(&format!("{}/{what}", e.id)) {
                    out.insert(format!("entities/{n}/{what}"), *v);
                }
            }
        }
        out
    }

    // ---- looking ----------------------------------------------------------

    /// Where a point is, one of a projected edge too.
    fn at(&self, point: &str) -> Option<Vec2> {
        if point == ORIGIN {
            return Some(Vec2::ZERO);
        }
        if let Some(Geometry::Point { at }) = self.sketch.entity(point).map(|e| &e.geometry) {
            return Some(vec2(*at));
        }
        let p = self.sk.points.iter().find(|p| p.id == point)?;
        Some(p.pos)
    }

    fn place(&self, point: &str) -> Result<Vec2, Fault> {
        (self.at(point)).ok_or_else(|| Fault::input(format!("there is no point `{point}`")))
    }

    /// The curve `id`, which a tool is to change.
    fn own(&self, id: &str) -> Result<&Entity, Fault> {
        let e = match (id, self.sketch.entity(id)) {
            (X_AXIS | Y_AXIS, _) => {
                return Err(Fault::input("the sketch's own axes stay as they are"));
            }
            (_, None) => return Err(Fault::input(format!("there is no curve `{id}`"))),
            (_, Some(e)) => e,
        };
        match e.geometry.kind() {
            "projected" => Err(Fault::input(format!(
                "`{id}` follows an edge outside the sketch: it cannot be changed here"
            ))),
            "point" | "text" => Err(Fault::input(format!("`{id}` is no curve"))),
            _ => Ok(e),
        }
    }

    /// A line, circle or arc as it was before the tool.
    fn shape(&self, id: &str) -> Option<Shape> {
        self.sk
            .shape(self.sk.curves.iter().position(|c| c.id == id)?)
    }

    /// The points a line or arc ends at.
    fn ends(&self, id: &str) -> Option<[String; 2]> {
        match &self.sketch.entity(id)?.geometry {
            Geometry::Line { start, end } | Geometry::Arc { start, end, .. } => {
                Some([start.clone(), end.clone()])
            }
            Geometry::Projected { .. } => {
                let ends = ["start", "end"].map(|e| format!("{id}.{e}"));
                ends.iter().all(|e| self.at(e).is_some()).then_some(ends)
            }
            _ => None,
        }
    }

    fn is_line(&self, id: &str) -> bool {
        let e = self.sketch.entity(id);
        e.is_some_and(|e| matches!(e.geometry, Geometry::Line { .. }))
    }

    /// The entities drawn from the point `p`.
    fn users(&self, p: &str) -> Vec<&Entity> {
        let all = self.sketch.entities.iter();
        all.filter(|e| points_of(&e.geometry).contains(&p))
            .collect()
    }

    /// Every point that a constraint makes one with `p`, itself too.
    fn joined(&self, p: &str) -> BTreeSet<String> {
        let mut all = BTreeSet::from([p.to_owned()]);
        loop {
            let had = all.len();
            for c in &self.sketch.constraints {
                if let ("coincident", [a, b]) = (c.kind, c.of.as_slice())
                    && self.at(a).is_some()
                    && self.at(b).is_some()
                    && (all.contains(a) || all.contains(b))
                {
                    all.extend([a.clone(), b.clone()]);
                }
            }
            if all.len() == had {
                return all;
            }
        }
    }

    // ---- changing ---------------------------------------------------------

    fn take_id(&mut self, list: &str, ty: &str) -> String {
        self.next += 1;
        format!("{}{}", id_prefix(list, ty), self.next - 1)
    }

    fn add(&mut self, geometry: Geometry, construction: bool) -> String {
        let id = self.take_id("entities", geometry.kind());
        self.sketch.entities.push(Entity {
            id: id.clone(),
            construction,
            geometry,
        });
        id
    }

    fn add_point(&mut self, at: Vec2) -> String {
        let at = P2::from(at).map(|v| v + 0.0);
        self.add(Geometry::Point { at }, false)
    }

    fn add_line(&mut self, start: &str, end: &str, construction: bool) -> String {
        let (start, end) = (start.to_owned(), end.to_owned());
        self.add(Geometry::Line { start, end }, construction)
    }

    fn rule(&mut self, kind: &'static str, of: &[&str]) {
        let of: Vec<String> = of.iter().map(|s| (*s).to_owned()).collect();
        let there = |c: &Constraint| c.kind == kind && c.of == of;
        if self.sketch.constraints.iter().any(there) {
            return;
        }
        let id = self.take_id("constraints", kind);
        self.sketch.constraints.push(Constraint {
            id,
            kind,
            of,
            curve: None,
        });
    }

    /// Adds a dimension of `size`.
    fn size(&mut self, kind: &'static str, of: &[&str], size: &Size) -> Result<(), Fault> {
        let quantity = match kind {
            "angle" => QuantityKind::Angle,
            _ => QuantityKind::Length,
        };
        let value = size.read(quantity).map_err(Fault::input)?;
        let id = self.take_id("dimensions", kind);
        self.sizes.insert(id.clone(), size.is);
        self.sketch.dimensions.push(Dimension {
            id,
            name: String::new(),
            kind,
            of: of.iter().map(|s| (*s).to_owned()).collect(),
            along: if kind == "distance" { "shortest" } else { "" },
            supplement: false,
            value: Some(value),
        });
        Ok(())
    }

    fn drop_rule(&mut self, id: &str) {
        self.sketch.constraints.retain(|c| c.id != id);
        self.sketch.dimensions.retain(|x| x.id != id);
        self.sizes.remove(id);
    }

    /// Takes away a curve, the points only it used, and what was said of them.
    fn remove(&mut self, id: &str) {
        let points: Vec<String> = (self.sketch.entity(id))
            .map(|e| points_of(&e.geometry).into_iter().map(str::to_owned))
            .into_iter()
            .flatten()
            .collect();
        self.forget(id);
        for p in points {
            self.drop_loose(&p);
        }
    }

    /// Takes away the point `p` when nothing is drawn from it any more.
    fn drop_loose(&mut self, p: &str) {
        if self.sketch.entity(p).is_some() && self.users(p).is_empty() {
            self.forget(p);
        }
    }

    fn forget(&mut self, id: &str) {
        let named = |of: &[String]| {
            of.iter()
                .any(|o| o == id || o.split_once('.').is_some_and(|(base, _)| base == id))
        };
        self.sketch.entities.retain(|e| e.id != id);
        self.sketch.constraints.retain(|c| !named(&c.of));
        let gone: Vec<String> = (self.sketch.dimensions.iter())
            .filter(|x| named(&x.of))
            .map(|x| x.id.clone())
            .collect();
        for x in gone {
            self.drop_rule(&x);
        }
        // What is left of it is no longer the shape it was drawn as.
        (self.sketch.shapes).retain(|s| !s.members.iter().any(|m| m == id));
    }

    fn geometry_mut(&mut self, id: &str) -> Option<&mut Geometry> {
        let e = self.sketch.entities.iter_mut().find(|e| e.id == id);
        e.map(|e| &mut e.geometry)
    }

    /// Lets the line or arc `id` end on `new` instead of `old`.
    fn end_on(&mut self, id: &str, old: &str, new: &str) {
        if let Some(Geometry::Line { start, end } | Geometry::Arc { start, end, .. }) =
            self.geometry_mut(id)
        {
            for p in [start, end] {
                if p == old {
                    new.clone_into(p);
                }
            }
        }
    }
}

/// The points an entity is drawn from.
fn points_of(g: &Geometry) -> Vec<&str> {
    match g {
        Geometry::Point { .. } | Geometry::Projected { .. } => Vec::new(),
        Geometry::Line { start, end } => vec![start, end],
        Geometry::Circle { center, .. } => vec![center],
        Geometry::Arc { center, start, end } => vec![center, start, end],
        Geometry::Ellipse { center, major, .. } => vec![center, major],
        Geometry::Spline { through, .. } => through.iter().map(String::as_str).collect(),
        Geometry::Text { at, .. } => vec![at],
    }
}

/// The parameter of `p` on `sh`, when it lies on it, its ends included.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs:on_bounded
fn on(sh: &Shape, p: Vec2) -> Option<f64> {
    if sh.dist(p) > ONE {
        return None;
    }
    let t = sh.param(p);
    let (t0, t1) = sh.range();
    let slack = match *sh {
        Shape::Line { a, b } => ONE / a.dist(b).max(1e-12),
        Shape::Round { r, .. } => ONE / r.max(1e-12),
    };
    (sh.is_full() || (t >= t0 - slack && t <= t1 + slack)).then_some(t)
}
