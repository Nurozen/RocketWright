//! Solving one sketch, also while something of it is dragged.
//!
//! Positions are millimetres in the sketch's own axes, angles degrees, as in a
//! part document. Everything is named by the ids the sketch gives it: entities,
//! `origin`, and the ends and middle of a projected edge (`<id>.start`).

use std::collections::BTreeMap;

use rw_model::PartFrame;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{BodyFile, BuildPart, OutlineCurve, OutlineLoop};

/// Asks for a sketch as its constraints and dimensions put it, and for what is
/// left to say of it.
///
/// Every request is whole. The worker keeps the last sketch it solved and knows
/// it again by everything here but `drag`, so a drag is this request over and
/// over with another `drag.to`, and only the first one is solved from nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolveSketch {
    /// The feature's id: `id` is the request's.
    pub feature: String,
    /// The feature as an edit gives it (`rw_part::document::feature_from_json`):
    /// `kind`, `on`, `entities`, `constraints`, `dimensions`, `shapes`, without an
    /// id or a name.
    pub sketch: Map<String, Value>,
    /// The record it has in the document. Without it, the side of a projected edge
    /// that a point is on is read from where the edge is now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<Map<String, Value>>,
    /// The number of every value in it, by its place in the feature:
    /// `dimensions/0/value`, `entities/4/height`, `turn`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, f64>,
    /// The part as the sketch finds it: its document cut short before the
    /// sketch. Only a sketch with a `projected` entity or a `pierce` needs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<Box<BuildPart>>,
    /// The font files its own texts name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<BodyFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag: Option<SketchDrag>,
}

/// Something held by the pointer. A drag begins at the positions the sketch was
/// sent with, and goes on from the last answer as long as `of` and `from` stay
/// the same.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SketchDrag {
    /// A point, or a curve: a line and a spline follow the pointer, a circle
    /// and an arc take its distance for their radius unless that is given, and
    /// then move.
    pub of: String,
    /// Where it was taken hold of. Without it a point is held at itself, and a
    /// curve at `to` of the first request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<[f64; 2]>,
    pub to: [f64; 2],
}

/// How a sketch stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SketchState {
    pub status: SketchStatus,
    /// How many numbers can still change.
    pub freedom: u32,
    /// The entities that can still move, points included.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub free: Vec<String>,
    pub points: BTreeMap<String, [f64; 2]>,
    /// The radius of every circle, and half the short axis of an ellipse.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub radii: BTreeMap<String, f64>,
    /// The shape of what its points do not say: splines, texts, and what is
    /// projected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub drawn: BTreeMap<String, Vec<OutlineCurve>>,
    /// What each driven dimension measures.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub driven: BTreeMap<String, f64>,
    /// Every constraint and every dimension that sets something, by its id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, RuleState>,
    /// The arcs that now run counter-clockwise from their `end` to their
    /// `start`. Exchange the two when the positions are written down.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turned: Vec<String>,
    /// The `projected` entities that cannot be projected, and why, for people.
    /// The rest is solved without them and without the constraints and
    /// dimensions on them, which are not in `rules`. A build fails of them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unseen: BTreeMap<String, String>,
    /// For people: why it cannot be solved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// The worst that can be said of a sketch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SketchStatus {
    /// Everything has one place.
    #[default]
    Full,
    /// Something can still move.
    Under,
    /// Something is said twice. It still solves, and may still have freedom.
    Over,
    /// Some constraints and dimensions cannot all hold: `rules` has which. The
    /// positions are no solution.
    Conflict,
    /// There is no solution, for the reason in `message`.
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleState {
    Satisfied,
    /// It does not hold together with the others that say this. All that take
    /// part are marked, not only what the solver left unmet.
    Conflicting,
    /// The others already say it.
    Redundant,
}

/// The answer to [`SolveSketch`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SketchSolved {
    #[serde(flatten)]
    pub state: SketchState,
    /// The regions, and what is wrong with the loops around them. Absent while
    /// something is dragged and when the sketch does not solve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regions: Option<SketchRegions>,
    /// In answer to a `drag`. `freedom`, `free` and `rules` are then those from
    /// before it: a drag changes none of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag: Option<Dragged>,
}

/// How far a drag got.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Dragged {
    /// Where the place that was taken hold of is now: for the radius of a
    /// circle, the nearest point to the pointer.
    pub at: [f64; 2],
    /// It is where the pointer is. Otherwise it is as near as the sketch lets
    /// it, or fixed.
    pub reached: bool,
    /// The time for one frame ran out on the way: the same request again goes
    /// further.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// What the curves of a sketch enclose.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SketchRegions {
    /// Every region, each one apart: a ring and the disc in it are two.
    pub closed: Vec<SketchRegion>,
    /// What keeps curves from enclosing one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faults: Vec<LoopFault>,
}

/// A closed region.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SketchRegion {
    /// The name of the shape it was drawn as (`Slot 1`), else its curves
    /// (`l1, l2, a1`). No two regions of a sketch have the same.
    pub name: String,
    /// These three are a region of `profiles` in a document, as they are.
    pub outer: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sides: Vec<String>,
    /// mm^2.
    pub area: f64,
    /// Its outline to draw and to pick in, the outer loop first.
    pub loops: Vec<OutlineLoop>,
}

/// Curves that look like the outline of something and are not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoopFault {
    pub what: LoopFaultKind,
    /// The curves of the loop.
    pub curves: Vec<String>,
    /// Where: the loose ends, or the crossings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<[f64; 2]>,
    /// The same in words.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopFaultKind {
    /// It does not come back to where it starts.
    Open,
    /// It passes through itself.
    Crossing,
    /// It encloses nothing.
    Empty,
}

/// A sketch as a build left it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuiltSketch {
    /// Its axes in the part: x and y are the sketch's, z looks at who draws.
    pub frame: PartFrame,
    #[serde(flatten)]
    pub state: SketchState,
    /// What is wrong with its loops. A feature that needs a closed region and
    /// finds none says the same.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faults: Vec<LoopFault>,
}
