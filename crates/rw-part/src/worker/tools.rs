//! Changing a sketch by a tool: one is told what was picked and answers the
//! whole changed sketch, solved.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{SketchSolved, SolveSketch};
use crate::document::draw::{NewShape, Size};

/// Asks for a sketch with something drawn in it, or changed by a tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApplySketchTool {
    /// The sketch as it is, asked about as for solving it. Its `drag` is not
    /// read.
    #[serde(flatten)]
    pub sketch: SolveSketch,
    pub tool: SketchTool,
    /// The document's `next_id`: new items are numbered from it.
    pub next_id: u64,
}

/// What to do, and what was picked for it. Curves and points are named by their
/// ids; a place is in mm in the sketch's axes, near enough to say which side or
/// which piece is meant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum SketchTool {
    /// Draws a new shape.
    Draw {
        #[serde(flatten)]
        shape: NewShape,
        /// What to call it: `Slot 2`.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        name: String,
    },
    /// Takes away the piece of `of` around `at`, as far as the next curve that
    /// crosses it or point that is held on it. Nothing in the way takes the whole
    /// curve.
    Trim { of: String, at: [f64; 2] },
    /// Cuts `of` in two at each place, which moves onto the curve. A circle needs
    /// two places.
    Split { of: String, at: Vec<[f64; 2]> },
    /// Lengthens the end of `of` nearer `at`, to the first curve on its way.
    Extend { of: String, at: [f64; 2] },
    /// Rounds the corner two lines or arcs make. A corner that something is
    /// measured to stays, where the sides would meet.
    Fillet {
        of: [String; 2],
        /// Which corner, when they have two.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        near: Option<[f64; 2]>,
        radius: Size,
    },
    /// Cuts the corner of two lines off. The corner stays as a point, for the
    /// sizes to be measured from.
    Chamfer {
        of: [String; 2],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        near: Option<[f64; 2]>,
        /// Along the first line, and along the second when that has none.
        distance: Size,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        second: Option<Size>,
    },
    /// Copies lines and arcs that follow each other, everywhere as far from them,
    /// or a circle. Every dimension it adds has the same text: the distance is
    /// changed in all of them, or in the parameter it names.
    Offset {
        of: Vec<String>,
        distance: Size,
        /// A place on the side the copy goes.
        toward: [f64; 2],
        /// Only the curves picked, not the ones that follow on from them.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        alone: bool,
    },
    /// Copies curves and points to the other side of a line, and keeps the two
    /// sides alike.
    Mirror {
        of: Vec<String>,
        /// A line of the sketch, `x_axis` or `y_axis`.
        line: String,
    },
    /// Copies curves and points in a row, or in rows. One dimension holds the
    /// spacing of each direction.
    LinearPattern {
        of: Vec<String>,
        along: PatternRow,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        across: Option<PatternRow>,
    },
    /// Copies curves and points around a point. Each copy has a dimension of its
    /// own for the angle, all with one text.
    CircularPattern {
        of: Vec<String>,
        /// A point: `origin`, `p4`.
        center: String,
        /// How many there are with the first.
        count: u32,
        /// From each to the next, at most 180 degrees.
        step: Size,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        clockwise: bool,
    },
}

/// One direction of a pattern.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternRow {
    /// A line of the sketch, `x_axis` or `y_axis`: from its start to its end.
    pub line: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    /// How many there are with the first.
    pub count: u32,
    /// From each to the next.
    pub spacing: Size,
}

/// The answer to [`ApplySketchTool`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SketchChanged {
    /// The whole feature again, as it was sent: to be saved as it is. Its
    /// positions are the solved ones.
    pub sketch: Map<String, Value>,
    /// The number of every value in it, for the next request about it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, f64>,
    /// The document's `next_id` from here on.
    pub next_id: u64,
    /// The entities, constraints, dimensions and shapes that are new, are not as
    /// they were (other than moved), or are gone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    /// For people: what the tool could not keep.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// How it stands, as solving it would answer.
    pub solved: SketchSolved,
}
