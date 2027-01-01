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

/// Two lines closer than this, as a sine, are drawn along each other.
const ALONG_EACH_OTHER: f64 = 1e-3;

impl Sketch {
    /// Turns one of two lines by a right angle where they are to be square and are
    /// drawn along each other. A solver goes where the error gets less, and from
    /// there turning either way changes it by nothing: it would call the two a
    /// conflict. Turned all the way, as a little would do for the solver, the line
    /// keeps its length. Returns whether anything was moved.
    pub fn give_way(&mut self) -> bool {
        let mut moved = false;
        for c in 0..self.constraints.len() {
            if self.constraints[c].kind != "perpendicular" {
                continue;
            }
            let [a, b] = self.constraints[c].of.as_slice() else {
                continue;
            };
            let (Some(da), Some(db)) = (self.way(a), self.way(b)) else {
                continue;
            };
            let sine = (da[0] * db[1] - da[1] * db[0]) / (da[0].hypot(da[1]) * db[0].hypot(db[1]));
            // Not for a line without a length, which has no way at all.
            if !matches!(sine.abs().partial_cmp(&ALONG_EACH_OTHER), Some(o) if o.is_lt()) {
                continue;
            }
            // The one said last gives way, unless something holds its direction.
            let turns = [(b, a), (a, b)].map(|(l, other)| Some((l, self.pivot(l, other)?)));
            let free = turns.iter().flatten().find(|(l, _)| !self.is_held(l));
            let Some((_, (end, about))) = free.or_else(|| turns.iter().flatten().next()) else {
                continue;
            };
            let (Some(p), Some(o)) = (self.at(end), self.at(about)) else {
                continue;
            };
            let to = [o[0] - (p[1] - o[1]), o[1] + (p[0] - o[0])];
            let end = (*end).clone();
            for e in self.entities.iter_mut().filter(|e| e.id == end) {
                e.geometry = Geometry::Point { at: to };
                moved = true;
            }
        }
        moved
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
        let ends = |l: &str| match &self.entity(l)?.geometry {
            Geometry::Line { start, end } => Some([start, end]),
            _ => None,
        };
        let [start, end] = ends(line)?;
        let shared = ends(other).unwrap_or([start, start]);
        let on_other = |p: &String| ends(other).is_some() && shared.contains(&p);
        let fixed = |p: &String| {
            (self.constraints.iter()).any(|c| c.kind == "fix" && c.of.first() == Some(p))
        };
        let goes = |p: &String| *p != ORIGIN && !fixed(p);
        let ways = [(end, start), (start, end)];
        (ways.iter().find(|(p, _)| goes(p) && !on_other(p)))
            .or_else(|| ways.iter().find(|(p, _)| goes(p)))
            .copied()
    }

    /// Whether something but the other line says which way `line` runs.
    fn is_held(&self, line: &str) -> bool {
        let ends = match self.entity(line).map(|e| &e.geometry) {
            Some(Geometry::Line { start, end }) => [start, end],
            _ => return true,
        };
        self.constraints.iter().any(|c| match c.kind {
            "horizontal" | "vertical" | "fix" => {
                c.of.iter().any(|o| o == line) || ends.iter().all(|e| c.of.contains(e))
            }
            _ => false,
        })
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
