//! One sketch of a custom part, solved: as it stands, while something in it is
//! dragged, and after a tool changed it.
//!
//! Positions are millimetres in the sketch's own axes, angles degrees. Things
//! are named by the ids the sketch gives them, `origin`, `x_axis` and `y_axis`,
//! and `<id>.start` for the end of something projected.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

// ---- part_sketch -----------------------------------------------------------

/// Asks how a sketch solves, or what a tool makes of it. Nothing is written.
///
/// A request is whole, and its answer names what it was about in `drawing`. The
/// frames of a drag then send that name and `drag` and nothing of the sketch:
/// only the first is solved from nothing. The same whole request over and over
/// with another `drag.to` comes to the same, at a higher cost.
///
/// Two lines of `sketch` that are to be perpendicular and are drawn along each
/// other are solved from a start where one is turned by a right angle.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartSketchIn {
    pub part: String,
    /// The sketch, by its id or name. Left out: `sketch` is a new one, which the
    /// part does not have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// All of the sketch's fields as the window has them, in the form
    /// `change_feature` takes; of a new one also `on`, as `part_get` names
    /// things. Left out: as the part has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch: Option<Map<String, Value>>,
    /// Only with `drag`, and in place of all else but `part`: the name an
    /// earlier answer gave its sketch. The session keeps the last few; of one it
    /// does not have it answers `not_found`, and the frame is to be sent whole.
    /// The answer to such a frame leaves out `free`, `rules` and `frame`, which
    /// no drag changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<String>,
    /// Where a new sketch goes in the feature list, as in `add_feature`: after
    /// this feature. The last place when neither is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// A tool to use on it, as in `sketch_tool`. `change` of the answer then has
    /// the sketch it makes, and `solved` is of that one. Not with `drag`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag: Option<PartSketchDrag>,
    /// Have `frame` worked out also where the part before the sketch must be
    /// built for it, which takes as long as an edit does, once. What keeps it
    /// from being worked out is then an error. Solving never waits for it
    /// otherwise.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub place: bool,
}

/// Something held by the pointer. A drag goes on from the last answer as long
/// as `of` and `from` stay the same.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartSketchDrag {
    /// The id of a point or a curve.
    pub of: String,
    /// Where a curve was taken hold of. A point is held at itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<[f64; 2]>,
    /// Where the pointer is.
    pub to: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSketchOut {
    pub part: String,
    /// The sketch's id. Of a new one: the id it would have if it were added now.
    pub feature: String,
    /// What to call the sketch that was asked about in the frames of a drag
    /// (`PartSketchIn.drawing`). Absent from the answer to a `tool`, and to a
    /// frame that gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<String>,
    pub solved: PartSketchSolved,
    /// Where it lies on the part. Absent when that is not known without a
    /// build: see `place`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<PartSketchFrame>,
    /// In answer to a `tool`, with `sketch`; `solved` is beside it and not in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<PartSketchChange>,
}

/// The axes of a sketch in the part's: a place [x, y] of the sketch is
/// `origin_mm + x * X + y * Y`. They are of length one and square to each other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSketchFrame {
    pub origin_mm: [f64; 3],
    pub x: [f64; 3],
    pub y: [f64; 3],
    /// The way an extrusion of it goes: out of the face it lies on, unless it is
    /// flipped.
    pub normal: [f64; 3],
}

/// The worst that can be said of a sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartSketchStatus {
    Full,
    Under,
    Over,
    Conflict,
    Failed,
}

/// What a constraint or a dimension does in its sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartSketchRule {
    Satisfied,
    Conflicting,
    Redundant,
}

/// How a sketch stands, and all there is to draw of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSketchSolved {
    /// `full`: everything has one place. `under`: something can still move.
    /// `over`: something is said twice, and it still solves. `conflict`: some
    /// constraints and dimensions cannot all hold (`rules` has which), and the
    /// positions are no solution. `failed`: there is none, for the reason in
    /// `message`.
    pub status: PartSketchStatus,
    /// How many numbers can still change: the degrees of freedom.
    pub freedom: u32,
    /// The entities that can still move, points included.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub free: Vec<String>,
    pub points: BTreeMap<String, [f64; 2]>,
    /// The radius of every circle, and half the short axis of an ellipse.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub radii: BTreeMap<String, f64>,
    /// The curves of what its points do not say: splines, texts, and what is
    /// projected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub drawn: BTreeMap<String, Vec<PartSketchCurve>>,
    /// What each driven dimension measures.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub driven: BTreeMap<String, f64>,
    /// Every constraint, and every dimension that sets something, by its id.
    /// The conflicting ones cannot all hold, and all that take part are marked;
    /// a redundant one says what the others already do.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, PartSketchRule>,
    /// The arcs that now run counter-clockwise from their `end` to their
    /// `start`. Exchange the two when the positions are written down.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turned: Vec<String>,
    /// The `projected` entities that cannot be projected, and why, for people.
    /// The rest is solved without them and without the constraints and
    /// dimensions on them, which are not in `rules`. The part does not build
    /// until they are gone or refer to something else.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unseen: BTreeMap<String, String>,
    /// For people: why it cannot be solved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Absent while something is dragged and when the sketch does not solve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regions: Option<PartSketchRegions>,
    /// In answer to a `drag`. `freedom`, `free` and `rules` are then those from
    /// before it: a drag changes none of them, and a frame that names its
    /// `drawing` is answered without the last two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag: Option<PartSketchDragged>,
}

/// How far a drag got.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSketchDragged {
    /// Where the place that was taken hold of is now.
    pub at: [f64; 2],
    /// It is where the pointer is. Otherwise it is as near as the sketch lets
    /// it.
    pub reached: bool,
    /// The time for one frame ran out on the way: the same request again goes
    /// further.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// What the curves of a sketch enclose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSketchRegions {
    /// Every region, each one apart: a ring and the disc in it are two.
    pub closed: Vec<PartSketchRegion>,
    /// What keeps curves from enclosing one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faults: Vec<PartSketchFault>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSketchRegion {
    /// The name of the shape it was drawn as, else its curves (`l1, l2, a1`).
    pub name: String,
    /// These three are a region of `profiles`, as they are.
    pub outer: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sides: Vec<String>,
    /// mm^2.
    pub area: f64,
    /// Its outline to draw and to pick in, the outer loop first.
    pub loops: Vec<PartSketchLoop>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSketchLoop {
    pub curves: Vec<PartSketchCurve>,
}

/// Curves that look like the outline of something and are not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSketchFault {
    /// `open`: it does not come back to where it starts. `crossing`: it passes
    /// through itself. `empty`: it encloses nothing.
    pub what: String,
    pub curves: Vec<String>,
    /// Where: the loose ends, or the crossings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<[f64; 2]>,
    /// The same in words.
    pub message: String,
}

/// A piece of an outline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PartSketchCurve {
    Line {
        from: [f64; 2],
        to: [f64; 2],
    },
    /// `ccw`: it turns left on the way.
    Arc {
        from: [f64; 2],
        to: [f64; 2],
        center: [f64; 2],
        radius: f64,
        ccw: bool,
    },
    Circle {
        center: [f64; 2],
        radius: f64,
        ccw: bool,
    },
    /// A B-spline clamped at its ends. `weights` is absent when all are one.
    Spline {
        degree: u32,
        knots: Vec<f64>,
        points: Vec<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        weights: Vec<f64>,
    },
}

// ---- the op sketch_tool ----------------------------------------------------

/// What a sketch tool did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSketchChange {
    /// The sketch's id.
    pub feature: String,
    /// Ids of what is new, of what is not as it was (other than moved), and of
    /// what is gone: entities, constraints, dimensions and shapes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    /// What the tool could not keep.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// `full`, `under` (something can still move), `over` (something is said
    /// twice), `conflict` or `failed`.
    pub status: PartSketchStatus,
    /// How many numbers can still change: the degrees of freedom.
    pub freedom: u32,
    /// The constraints and dimensions that cannot all hold.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<String>,
    /// Why it cannot be solved, or what keeps its curves from enclosing a
    /// region.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
    /// The whole sketch as it is now, for the app's window. An agent reads it
    /// with `part_get`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch: Option<Map<String, Value>>,
    /// The same solved, for the app's window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solved: Option<Box<PartSketchSolved>>,
}
