//! What a sketch holds: points and curves, the constraints and dimensions on
//! them, and the shapes they were drawn as.
//!
//! Every curve is given by points that are entities of their own, so a point
//! can be shared, constrained and dimensioned. Coordinates are millimetres in
//! the sketch's own axes, as the last solve left them: with every freedom
//! taken they only choose between mirror-image answers, and a dimension's side
//! comes from where its points are drawn.
//!
//! Each way of drawing ends in these entities:
//!
//! | Drawn as | Held as |
//! |---|---|
//! | line, construction line | `line`, with `construction` for the second |
//! | rectangle by corners or centre | four lines, a `rectangle` or `center_rectangle` shape |
//! | circle | `circle` |
//! | arc by three points, centre or tangent | `arc`; a tangent arc also has a `tangent` constraint |
//! | slot | two lines and two arcs, a `slot` shape |
//! | regular polygon | lines on a construction circle, a `polygon` shape |
//! | ellipse, spline through points, point | the entity of that name |
//! | text outline | `text` |
//! | projected edge, outline of a flat face | `projected` |

use serde::Serialize;

use super::value::Value;
use super::{RefKind, Reference};

/// The font that comes with RocketWright. Any other a text names is a file of
/// the project, by its path.
pub const SHIPPED_FONT: &str = "Liberation Sans";

/// The points and lines every sketch has.
pub const ORIGIN: &str = "origin";
pub const X_AXIS: &str = "x_axis";
pub const Y_AXIS: &str = "y_axis";

/// A sketch's content. Its plane is an ordinary field of the feature.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sketch {
    pub entities: Vec<Entity>,
    pub constraints: Vec<Constraint>,
    pub dimensions: Vec<Dimension>,
    /// What several entities were drawn as together.
    pub shapes: Vec<Shape>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    /// Lasting: faces made from a curve are named after it.
    pub id: String,
    /// Helps to place other entities and bounds no profile.
    pub construction: bool,
    pub geometry: Geometry,
}

/// The points of a curve are given by the ids of point entities.
#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    Point {
        at: [f64; 2],
    },
    Line {
        start: String,
        end: String,
    },
    Circle {
        center: String,
        /// Millimetres, as last solved.
        radius: f64,
    },
    /// Counter-clockwise from `start` to `end`.
    Arc {
        center: String,
        start: String,
        end: String,
    },
    Ellipse {
        center: String,
        /// One end of the long axis.
        major: String,
        /// Half the short axis: millimetres, as last solved.
        minor_radius: f64,
    },
    Spline {
        through: Vec<String>,
        closed: bool,
    },
    Text {
        /// The start of the baseline (its middle or end by `align`).
        at: String,
        text: String,
        /// [`SHIPPED_FONT`], or a font file in the project by its path.
        font: String,
        height: Value,
        /// Of the baseline, from the sketch's x axis.
        turn: Value,
        align: String,
        /// Refused where the font has no bold letters, as [`SHIPPED_FONT`] has
        /// none: the kernel makes none up.
        bold: bool,
        italic: bool,
    },
    /// An edge, a corner or a flat face from outside the sketch, seen square to
    /// its plane.
    /// It follows what it was taken from. Its ends and middle are the points
    /// `<id>.start`, `<id>.end` and `<id>.center`. A flat face gives its whole
    /// outline, of which nothing can be named.
    Projected {
        from: Reference,
    },
}

impl Geometry {
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Geometry::Point { .. } => "point",
            Geometry::Line { .. } => "line",
            Geometry::Circle { .. } => "circle",
            Geometry::Arc { .. } => "arc",
            Geometry::Ellipse { .. } => "ellipse",
            Geometry::Spline { .. } => "spline",
            Geometry::Text { .. } => "text",
            Geometry::Projected { .. } => "projected",
        }
    }
}

/// What a sketch can project onto its plane.
pub(crate) const PROJECTED: &[RefKind] = &[
    RefKind::Edge,
    RefKind::Vertex,
    RefKind::SketchCurve,
    RefKind::Face,
];

/// `of` names entities of the sketch, or `origin`, `x_axis`, `y_axis`.
#[derive(Debug, Clone, PartialEq)]
pub struct Constraint {
    pub id: String,
    /// One of [`CONSTRAINTS`].
    pub kind: &'static str,
    pub of: Vec<String>,
    /// For `pierce`: the curve that passes through the sketch's plane.
    pub curve: Option<Reference>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dimension {
    pub id: String,
    /// Shown beside the number; empty when nobody named it.
    pub name: String,
    /// One of [`DIMENSIONS`].
    pub kind: &'static str,
    pub of: Vec<String>,
    /// For `distance`: `shortest`, `x` or `y`.
    pub along: &'static str,
    /// For `angle`: measures the other angle the two lines make.
    pub supplement: bool,
    /// What the size is set to; `None` for a driven dimension, which only
    /// reports what it measures.
    pub value: Option<Value>,
}

impl Dimension {
    #[must_use]
    pub const fn is_driven(&self) -> bool {
        self.value.is_none()
    }
}

/// Entities that were drawn as one thing, so that they can be named and picked
/// together. It fixes nothing by itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub id: String,
    pub name: String,
    /// One of [`SHAPES`].
    pub kind: &'static str,
    pub members: Vec<String>,
}

impl Sketch {
    #[must_use]
    pub fn entity(&self, id: &str) -> Option<&Entity> {
        self.entities.iter().find(|e| e.id == id)
    }

    /// The id of everything in the sketch.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        (self.entities.iter().map(|e| &e.id))
            .chain(self.constraints.iter().map(|c| &c.id))
            .chain(self.dimensions.iter().map(|d| &d.id))
            .chain(self.shapes.iter().map(|s| &s.id))
            .map(String::as_str)
    }

    /// The dimension with this name.
    #[must_use]
    pub fn dimension_named(&self, name: &str) -> Option<&Dimension> {
        self.dimensions
            .iter()
            .find(|d| !d.name.is_empty() && d.name == name)
    }

    /// Whether `id` fits what a constraint or dimension may be put on.
    pub(crate) fn fits(&self, id: &str, want: On) -> bool {
        match id {
            ORIGIN => return want == On::Point,
            X_AXIS | Y_AXIS => return matches!(want, On::Line | On::Curve),
            _ => {}
        }
        if let Some((base, end)) = id.split_once('.') {
            let projected = self.entity(base).is_some_and(
                |e| matches!(&e.geometry, Geometry::Projected { from } if from.kind != RefKind::Face),
            );
            return projected && want == On::Point && matches!(end, "start" | "end" | "center");
        }
        let Some(e) = self.entity(id) else {
            return false;
        };
        match (&e.geometry, want) {
            // An outline is many curves, and which is which does not last.
            (Geometry::Projected { from }, _) if from.kind == RefKind::Face => false,
            // What a projected edge looks like is known once it is built.
            (Geometry::Projected { .. }, _)
            | (Geometry::Point { .. }, On::Point)
            | (Geometry::Line { .. }, On::Line | On::Curve)
            | (Geometry::Circle { .. } | Geometry::Arc { .. }, On::Round | On::Curve)
            | (Geometry::Ellipse { .. } | Geometry::Spline { .. }, On::Curve)
            | (Geometry::Ellipse { .. }, On::Centered)
            | (Geometry::Circle { .. } | Geometry::Arc { .. }, On::Centered) => true,
            _ => false,
        }
    }

    /// True when `id` names something in the sketch.
    pub(crate) fn has(&self, id: &str) -> bool {
        matches!(id, ORIGIN | X_AXIS | Y_AXIS)
            || self
                .entity(id.split_once('.').map_or(id, |(base, _)| base))
                .is_some()
    }
}

/// Two lines closer than this, as a sine, are drawn along each other, and closer
/// than this, as a cosine, square to each other.
const ALONG_EACH_OTHER: f64 = 1e-3;

impl Sketch {
    /// Moves what is drawn exactly where no solver finds the way to what is said of
    /// it. One goes where the error gets less. From two lines along each other that
    /// are to be square, turning either way changes it by nothing, and so it does
    /// with lines drawn square that are to be parallel, and with a line through the
    /// middle of a circle that it is to touch: the solver would call it a conflict.
    /// A level line that is to be upright it makes a point.
    ///
    /// A line is turned by a right angle and a line or circle pushed aside by the
    /// radius, where a little would do for the solver, so that they keep their
    /// size. Returns whether anything was moved.
    pub fn give_way(&mut self) -> bool {
        let mut moved = false;
        for c in 0..self.constraints.len() {
            let all = self.constraints[c].of.clone();
            moved |= match (self.constraints[c].kind, all.as_slice()) {
                ("perpendicular", [a, b]) => self.turn(a, b, true),
                ("parallel" | "collinear", [a, b]) => self.turn(a, b, false),
                ("tangent", [a, b]) => self.step_aside(a, b),
                (kind @ ("horizontal" | "vertical"), of) => {
                    let (along, other) = match kind {
                        "horizontal" => (X_AXIS, "vertical"),
                        _ => (Y_AXIS, "horizontal"),
                    };
                    let line = match of {
                        [line] => Some(line.clone()),
                        [p, q] => self.line_between(p, q),
                        _ => None,
                    };
                    // Said to be both, it is a conflict from wherever it is drawn.
                    line.is_some_and(|l| !self.is_said(other, &l) && self.turn(&l, along, false))
                }
                _ => false,
            };
        }
        moved
    }

    /// Turns `b`, or else `a`, when the two are drawn along each other (`along`) or
    /// square to each other.
    fn turn(&mut self, a: &str, b: &str, along: bool) -> bool {
        let (Some(da), Some(db)) = (self.way(a), self.way(b)) else {
            return false;
        };
        let both = da[0].hypot(da[1]) * db[0].hypot(db[1]);
        let off = match along {
            true => da[0] * db[1] - da[1] * db[0],
            false => da[0] * db[0] + da[1] * db[1],
        };
        // Not for a line without a length, which has no way at all.
        if !matches!((off / both).abs().partial_cmp(&ALONG_EACH_OTHER), Some(o) if o.is_lt()) {
            return false;
        }
        // The one said last gives way, unless something holds its direction.
        let turns = [(b, a), (a, b)].map(|(l, other)| Some((l, self.pivot(l, other)?)));
        let free = turns.iter().flatten().find(|(l, _)| !self.is_held(l));
        let Some((_, (end, about))) = free.or_else(|| turns.iter().flatten().next()) else {
            return false;
        };
        let (end, about) = ((*end).clone(), (*about).clone());
        self.turn_about(&end, &about)
    }

    /// Turns `end` a quarter about the point `about`.
    fn turn_about(&mut self, end: &str, about: &str) -> bool {
        let (Some(p), Some(o)) = (self.at(end), self.at(about)) else {
            return false;
        };
        self.put(end, [o[0] - (p[1] - o[1]), o[1] + (p[0] - o[0])])
    }

    fn put(&mut self, point: &str, to: [f64; 2]) -> bool {
        let of = self.entities.iter_mut().find(|e| e.id == point);
        of.map(|e| e.geometry = Geometry::Point { at: to })
            .is_some()
    }

    /// Takes a line that is to touch a circle or an arc out of its middle.
    fn step_aside(&mut self, a: &str, b: &str) -> bool {
        let (line, round) = match (self.way(a), self.way(b)) {
            (Some(_), None) => (a, b),
            (None, Some(_)) => (b, a),
            _ => return false,
        };
        let Some((way, (center, radius, ends))) = self.way(line).zip(self.round(round)) else {
            return false;
        };
        let (Some(middle), Some(start)) = (self.at(&center), self.start_of(line)) else {
            return false;
        };
        let long = way[0].hypot(way[1]);
        let to = [middle[0] - start[0], middle[1] - start[1]];
        let off = (way[0] * to[1] - way[1] * to[0]) / long;
        if !matches!(off.abs().partial_cmp(&(radius * ALONG_EACH_OTHER)), Some(o) if o.is_lt()) {
            return false;
        }
        // From an end of the arc straight out or in: it turns about that end.
        let own = self.ends(line).map(|ends| ends.map(Clone::clone));
        if let Some([start, end]) = &own {
            for (about, goes) in [(start, end), (end, start)] {
                if ends.contains(about) && *goes != center {
                    return self.goes(goes) && self.turn_about(goes, about);
                }
            }
        }
        let whole = [vec![center], ends].concat();
        let parts = [(line, own.map(Vec::from)), (round, Some(whole))];
        let free = |id: &str, points: &[String]| {
            !self.is_said("fix", id) && points.iter().all(|p| self.goes(p))
        };
        // The one said last, when it can.
        let last = |id: &str| id != b;
        let mut can: Vec<_> = (parts.into_iter())
            .filter_map(|(id, points)| Some((id, points?)))
            .filter(|(id, points)| free(id, points))
            .collect();
        can.sort_by_key(|(id, _)| last(id));
        let Some((_, points)) = can.into_iter().next() else {
            return false;
        };
        let by = [-way[1] / long * radius, way[0] / long * radius];
        for p in &points {
            if let Some(at) = self.at(p) {
                self.put(p, [at[0] + by[0], at[1] + by[1]]);
            }
        }
        true
    }

    /// The centre, the radius and the ends of a circle or an arc.
    fn round(&self, id: &str) -> Option<(String, f64, Vec<String>)> {
        match &self.entity(id)?.geometry {
            Geometry::Circle { center, radius } => Some((center.clone(), *radius, Vec::new())),
            Geometry::Arc { center, start, end } => {
                let (c, a) = (self.at(center)?, self.at(start)?);
                let radius = (a[0] - c[0]).hypot(a[1] - c[1]);
                Some((center.clone(), radius, vec![start.clone(), end.clone()]))
            }
            _ => None,
        }
    }

    fn ends(&self, line: &str) -> Option<[&String; 2]> {
        match &self.entity(line)?.geometry {
            Geometry::Line { start, end } => Some([start, end]),
            _ => None,
        }
    }

    fn start_of(&self, line: &str) -> Option<[f64; 2]> {
        match line {
            X_AXIS | Y_AXIS => Some([0.0; 2]),
            _ => self.at(self.ends(line)?[0]),
        }
    }

    fn line_between(&self, p: &String, q: &String) -> Option<String> {
        let is = |e: &&Entity| {
            self.ends(&e.id)
                .is_some_and(|ends| ends == [p, q] || ends == [q, p])
        };
        self.entities.iter().find(is).map(|e| e.id.clone())
    }

    /// Whether the constraint `kind` is on `id`, or on both ends of the line `id`.
    fn is_said(&self, kind: &str, id: &str) -> bool {
        let ends = self.ends(id);
        (self.constraints.iter())
            .filter(|c| c.kind == kind)
            .any(|c| {
                c.of.iter().any(|o| o == id)
                    || ends.is_some_and(|ends| ends.iter().all(|e| c.of.contains(e)))
            })
    }

    /// Whether the point `p` can be put somewhere else.
    fn goes(&self, p: &str) -> bool {
        let fixed = |c: &Constraint| c.kind == "fix" && c.of.first().is_some_and(|o| o == p);
        p != ORIGIN && !self.constraints.iter().any(fixed)
    }

    /// Where a point of its own, or the origin, is drawn.
    fn at(&self, id: &str) -> Option<[f64; 2]> {
        match &self.entity(id).map(|e| &e.geometry) {
            _ if id == ORIGIN => Some([0.0; 2]),
            Some(Geometry::Point { at }) => Some(*at),
            _ => None,
        }
    }

    /// From the start of a line to its end, as it is drawn.
    fn way(&self, line: &str) -> Option<[f64; 2]> {
        match line {
            X_AXIS => return Some([1.0, 0.0]),
            Y_AXIS => return Some([0.0, 1.0]),
            _ => {}
        }
        let Geometry::Line { start, end } = &self.entity(line)?.geometry else {
            return None;
        };
        let (a, b) = (self.at(start)?, self.at(end)?);
        Some([b[0] - a[0], b[1] - a[1]])
    }

    /// The end of `line` that can be moved, and the one it turns about: one that
    /// is not on `other` too, which would turn with it.
    fn pivot<'s>(&'s self, line: &str, other: &str) -> Option<(&'s String, &'s String)> {
        let [start, end] = self.ends(line)?;
        let shared = self.ends(other);
        let on_other = |p: &String| shared.is_some_and(|ends| ends.contains(&p));
        let ways = [(end, start), (start, end)];
        (ways.iter().find(|(p, _)| self.goes(p) && !on_other(p)))
            .or_else(|| ways.iter().find(|(p, _)| self.goes(p)))
            .copied()
    }

    /// Whether something but the other line says which way `line` runs.
    fn is_held(&self, line: &str) -> bool {
        self.ends(line).is_none()
            || ["horizontal", "vertical", "fix"]
                .iter()
                .any(|kind| self.is_said(kind, line))
    }
}

/// What a constraint or a dimension can be put on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum On {
    Point,
    Line,
    /// A circle or an arc.
    Round,
    /// A circle, an arc or an ellipse.
    Centered,
    /// Anything but a point or text.
    Curve,
}

impl On {
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            On::Point => "point",
            On::Line => "line",
            On::Round => "circle or arc",
            On::Centered => "circle, arc or ellipse",
            On::Curve => "curve",
        }
    }
}

/// A kind of constraint or dimension, and what it can be put on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RuleDef {
    pub name: &'static str,
    /// Each entry is one accepted set, in the order `of` lists it.
    pub of: &'static [&'static [On]],
    pub summary: &'static str,
}

/// A named kind with nothing more to say about it than a line.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct KindDef {
    pub name: &'static str,
    pub summary: &'static str,
}

const fn rule(name: &'static str, of: &'static [&'static [On]], summary: &'static str) -> RuleDef {
    RuleDef { name, of, summary }
}

const fn kind(name: &'static str, summary: &'static str) -> KindDef {
    KindDef { name, summary }
}

/// The letter an id begins with, for a new item of the list `list` that is of
/// the type `ty`. It only helps a reader: the number is what tells ids apart.
#[must_use]
pub fn id_prefix(list: &str, ty: &str) -> &'static str {
    match (list, ty) {
        ("constraints", _) => "k",
        ("dimensions", _) => "d",
        ("shapes", _) => "s",
        (_, "point") => "p",
        (_, "circle") => "c",
        (_, "arc") => "a",
        (_, "ellipse") => "e",
        (_, "spline") => "b",
        (_, "text") => "t",
        (_, "projected") => "j",
        _ => "l",
    }
}

pub static ENTITIES: &[KindDef] = &[
    kind("point", "A point, at its x and y in mm."),
    kind("line", "A straight line between two points."),
    kind("circle", "A circle about a point."),
    kind(
        "arc",
        "Part of a circle about a point, counter-clockwise from start to end.",
    ),
    kind(
        "ellipse",
        "An ellipse by its centre, one end of its long axis and half its short axis.",
    ),
    kind("spline", "A smooth curve through points."),
    kind("text", "The outlines of a line of text."),
    kind(
        "projected",
        "An edge or corner of the part, or of a component of the rocket, seen square to the sketch's plane. A flat face parallel to it gives its whole outline, its holes included; nothing can be put on that outline.",
    ),
];

pub static CONSTRAINTS: &[RuleDef] = &[
    rule(
        "coincident",
        &[&[On::Point, On::Point], &[On::Point, On::Curve]],
        "Two points are one, or a point lies on a curve.",
    ),
    rule(
        "horizontal",
        &[&[On::Line], &[On::Point, On::Point]],
        "A line, or the line between two points, runs along the sketch's x axis.",
    ),
    rule(
        "vertical",
        &[&[On::Line], &[On::Point, On::Point]],
        "A line, or the line between two points, runs along the sketch's y axis.",
    ),
    rule(
        "parallel",
        &[&[On::Line, On::Line]],
        "Two lines run the same way.",
    ),
    rule(
        "perpendicular",
        &[&[On::Line, On::Line]],
        "Two lines are square to each other.",
    ),
    rule(
        "tangent",
        &[&[On::Curve, On::Curve]],
        "Two curves touch without crossing.",
    ),
    rule(
        "equal",
        &[&[On::Line, On::Line], &[On::Round, On::Round]],
        "Two lines have one length, or two circles or arcs one radius.",
    ),
    rule(
        "concentric",
        &[&[On::Centered, On::Centered]],
        "Two circles, arcs or ellipses share their centre.",
    ),
    rule(
        "midpoint",
        &[&[On::Point, On::Line]],
        "A point is the middle of a line.",
    ),
    rule(
        "symmetric",
        &[
            &[On::Point, On::Point, On::Line],
            &[On::Line, On::Line, On::Line],
        ],
        "Two points, or two lines, mirror each other in a third line.",
    ),
    rule(
        "collinear",
        &[&[On::Line, On::Line]],
        "Two lines lie on one straight line.",
    ),
    rule(
        "fix",
        &[&[On::Point], &[On::Curve]],
        "A point or curve stays where it is drawn.",
    ),
    rule(
        "pierce",
        &[&[On::Point]],
        "A point is where a curve from outside the sketch passes through its plane; `curve` names it.",
    ),
];

pub static DIMENSIONS: &[RuleDef] = &[
    rule("length", &[&[On::Line]], "The length of a line."),
    rule(
        "distance",
        &[
            &[On::Point, On::Point],
            &[On::Point, On::Line],
            &[On::Line, On::Line],
        ],
        "The distance between two points (straight, or along one axis with `along`), from a point to a line, or between parallel lines.",
    ),
    rule(
        "radius",
        &[&[On::Centered]],
        "The radius of a circle or arc, or half an ellipse's short axis.",
    ),
    rule(
        "diameter",
        &[&[On::Round]],
        "The diameter of a circle or arc.",
    ),
    rule(
        "angle",
        &[&[On::Line, On::Line]],
        "The angle between two lines.",
    ),
];

pub static SHAPES: &[KindDef] = &[
    kind("rectangle", "Four lines, drawn from corner to corner."),
    kind("center_rectangle", "Four lines, drawn from the middle."),
    kind("slot", "Two lines and two round ends."),
    kind(
        "polygon",
        "Three or more lines of one length, end to end each equal to the next, with every corner on a construction circle. For a size across flats, one line is also tangent to a second circle, which has the dimension.",
    ),
];

/// What a distance is measured along.
pub static ALONG: &[KindDef] = &[
    kind("shortest", "The straight distance."),
    kind("x", "The distance along the sketch's x axis."),
    kind("y", "The distance along the sketch's y axis."),
];

pub static ALIGN: &[KindDef] = &[
    kind("left", "The text starts at the point."),
    kind("center", "The point is the middle of the text."),
    kind("right", "The text ends at the point."),
];

#[cfg(test)]
mod tests {
    use serde_json::{Value as Json, json};

    use crate::document::feature_from_json;

    /// Two lines, and where the ends of the second, `c` and `d`, are after
    /// [`Sketch::give_way`]; `None` when nothing was moved.
    fn given_way(c: [f64; 2], d: [f64; 2], rules: Json) -> Option<[[f64; 2]; 3]> {
        let p = |id: &str, at: [f64; 2]| json!({ "id": id, "type": "point", "at": at });
        let f = feature_from_json(
            "f1",
            "Sketch",
            &json!({ "kind": "sketch", "on": { "plane": "xy" }, "constraints": rules, "entities": [
                p("p1", [0.0, 0.0]), p("p2", [30.0, 0.0]), p("p3", c), p("p4", d),
                { "id": "l1", "type": "line", "start": "p1", "end": "p2" },
                { "id": "l2", "type": "line", "start": "p3", "end": "p4" },
                { "id": "l3", "type": "line", "start": "p2", "end": "p3" }] }),
        );
        let mut s = f.unwrap().sketch.unwrap();
        let was = s.clone();
        let moved = s.give_way();
        assert_eq!(moved, s != was);
        moved.then(|| ["p2", "p3", "p4"].map(|id| s.at(id).unwrap()))
    }

    fn square(a: &str, b: &str) -> Json {
        json!([{ "id": "k1", "type": "perpendicular", "of": [a, b] }])
    }

    #[test]
    fn of_two_lines_along_each_other_the_last_is_turned() {
        let apart = ([5.0, 10.0], [25.0, 10.0]);
        let moved = given_way(apart.0, apart.1, square("l1", "l2")).unwrap();
        assert_eq!(moved, [[30.0, 0.0], [5.0, 10.0], [5.0, 30.0]]);
        // The one that says which way it runs stays.
        let mut rules = square("l1", "l2");
        let all = rules.as_array_mut().unwrap();
        all.push(json!({ "id": "k2", "type": "horizontal", "of": ["l2"] }));
        let moved = given_way(apart.0, apart.1, rules).unwrap();
        assert_eq!(moved, [[0.0, 30.0], [5.0, 10.0], [25.0, 10.0]]);
        // About the end they share.
        let moved = given_way([50.0, 0.0], [60.0, 9.0], square("l3", "l1")).unwrap();
        assert_eq!(moved[0], [30.0, 0.0]);
        // And about an axis there is only one to turn.
        let moved = given_way(apart.0, apart.1, square("l2", "x_axis")).unwrap();
        assert_eq!(moved[2], [5.0, 30.0]);
    }

    fn said(kind: &str, of: &[&str]) -> Json {
        json!([{ "id": "k1", "type": kind, "of": of }])
    }

    #[test]
    fn a_line_is_turned_to_what_it_cannot_be_moved_to() {
        // `l1` is level, and `l2` upright.
        let up = ([5.0, 10.0], [5.0, 30.0]);
        for kind in ["parallel", "collinear"] {
            let moved = given_way(up.0, up.1, said(kind, &["l1", "l2"])).unwrap();
            assert_eq!(moved, [[30.0, 0.0], [5.0, 10.0], [-15.0, 10.0]], "{kind}");
        }
        let moved = given_way(up.0, up.1, said("horizontal", &["l2"])).unwrap();
        assert_eq!(moved[2], [-15.0, 10.0]);
        // Its ends are as good as the line.
        let moved = given_way(up.0, up.1, said("vertical", &["p1", "p2"])).unwrap();
        assert_eq!(moved[0], [0.0, 30.0]);
        assert_eq!(given_way(up.0, up.1, said("vertical", &["p1", "p4"])), None);
        // Nothing is as it should be already, or is said to be both.
        assert_eq!(given_way(up.0, up.1, said("vertical", &["l2"])), None);
        let mut both = said("horizontal", &["l1"]);
        let more = json!({ "id": "k2", "type": "vertical", "of": ["l1"] });
        both.as_array_mut().unwrap().push(more);
        assert_eq!(given_way(up.0, up.1, both), None);
    }

    /// A circle `c1` of radius 4 about `p5`, an arc `a1` of 10 about it, and the line
    /// `l1` from `p1` to `p2`; what of `p1`, `p2` and `p5` was moved.
    fn stepped_aside(line: [[f64; 2]; 2], of: [&str; 2], fix: &[&str]) -> Option<[[f64; 2]; 3]> {
        let p = |id: &str, at: [f64; 2]| json!({ "id": id, "type": "point", "at": at });
        let mut rules = vec![json!({ "id": "k1", "type": "tangent", "of": of })];
        rules.extend(
            (fix.iter().enumerate())
                .map(|(n, of)| json!({ "id": format!("k{}", n + 2), "type": "fix", "of": [of] })),
        );
        let f = feature_from_json(
            "f1",
            "Sketch",
            &json!({ "kind": "sketch", "on": { "plane": "xy" }, "constraints": rules, "entities": [
                p("p1", line[0]), p("p2", line[1]), p("p5", [20.0, 0.0]), p("p6", [20.0, 10.0]),
                { "id": "l1", "type": "line", "start": "p1", "end": "p2" },
                { "id": "c1", "type": "circle", "center": "p5", "radius": 4.0 },
                { "id": "a1", "type": "arc", "center": "p5", "start": "p2", "end": "p6" }] }),
        );
        let mut s = f.unwrap().sketch.unwrap();
        s.give_way()
            .then(|| ["p1", "p2", "p5"].map(|id| s.at(id).unwrap()))
    }

    #[test]
    fn a_line_through_a_middle_steps_aside() {
        let through = [[0.0, 0.0], [30.0, 0.0]];
        let still = [[0.0, 0.0], [30.0, 0.0], [20.0, 0.0]];
        let moved = |of, fix: &[&str]| stepped_aside(through, of, fix);
        // The one said last, or the other when that one is fixed.
        let circle = Some([still[0], still[1], [20.0, 4.0]]);
        let line = Some([[0.0, 4.0], [30.0, 4.0], still[2]]);
        assert_eq!(moved(["l1", "c1"], &[]), circle);
        assert_eq!(moved(["c1", "l1"], &[]), line);
        assert_eq!(moved(["c1", "l1"], &["l1"]), circle);
        assert_eq!(moved(["l1", "c1"], &["p5"]), line);
        assert_eq!(moved(["l1", "c1"], &["p5", "p1"]), None);
        // Out from the end of an arc it turns about that end.
        let turned = Some([[30.0, -30.0], still[1], still[2]]);
        assert_eq!(moved(["l1", "a1"], &[]), turned);
        // Beside the middle the solver finds its way.
        assert_eq!(
            stepped_aside([[0.0, 1.0], [30.0, 1.0]], ["l1", "c1"], &[]),
            None
        );
    }

    #[test]
    fn lines_that_cross_are_left_as_they_are() {
        // A little off is enough for a solver.
        assert_eq!(
            given_way([5.0, 10.0], [25.0, 11.0], square("l1", "l2")),
            None
        );
        // One without a length has no direction.
        assert_eq!(
            given_way([5.0, 10.0], [5.0, 10.0], square("l1", "l2")),
            None
        );
        let level = json!([{ "id": "k1", "type": "parallel", "of": ["l1", "l2"] }]);
        assert_eq!(given_way([5.0, 10.0], [25.0, 10.0], level), None);
    }
}
