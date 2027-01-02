//! Flat parts: whether a body is a plate, and the exact outline of a flat face,
//! which is what a DXF or an SVG of the part is drawn from.

use rw_model::PartFrame;
use serde::{Deserialize, Serialize};

use super::BuildPart;

/// Asks whether a body of a finished part is a plate: two flat faces side by
/// side with the same way through everywhere, and every other face square to
/// them. Only then does one outline say all there is to say of it. A bar that is
/// longer than its outline is wide is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckPlate {
    pub part: BuildPart,
    /// The body's persistent name.
    pub body: String,
}

/// Exactly one of the two is there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlateCheck {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plate: Option<Plate>,
    /// What makes it no plate, for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A body that can be cut from a sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plate {
    /// mm.
    pub thickness: f64,
    /// Its two flat faces, by the names [`super::Named`] gives them. `face` is
    /// the one that looks along the greater of the part's axes; either has the
    /// whole outline, the other one's mirrored.
    pub face: String,
    pub opposite: String,
}

/// Asks for the outline of a flat face.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutlineFace {
    pub part: BuildPart,
    /// The face's name, as [`super::Named`] gives it.
    pub face: String,
}

/// The outline of a flat face as the shape has it: nothing is sampled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceOutline {
    /// The axes the numbers below are in: x and y lie in the face, z looks out
    /// of the part. The same as those of a sketch on this face.
    pub frame: PartFrame,
    /// The outer one first, then the holes. The outer one runs
    /// counter-clockwise seen from outside the part, a hole clockwise.
    pub loops: Vec<OutlineLoop>,
}

/// A closed row of curves: each starts where the one before it ends, and the
/// last ends where the first starts. A circle is alone in its loop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutlineLoop {
    pub curves: Vec<OutlineCurve>,
}

/// Lengths in mm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutlineCurve {
    Line {
        from: [f64; 2],
        to: [f64; 2],
    },
    /// Part of a circle. `ccw`: it turns left on the way.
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
    /// A B-spline clamped at its ends, so that it starts at the first of
    /// `points` and ends at the last. `weights` is empty when all are one;
    /// else it has one for each point. There are `degree + 1` more `knots`
    /// than points.
    Spline {
        degree: u32,
        knots: Vec<f64>,
        points: Vec<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        weights: Vec<f64>,
    },
}

impl OutlineCurve {
    /// Where it starts and ends; for a circle, the point at its right.
    #[must_use]
    pub fn ends(&self) -> [[f64; 2]; 2] {
        match self {
            OutlineCurve::Line { from, to } | OutlineCurve::Arc { from, to, .. } => [*from, *to],
            OutlineCurve::Circle { center, radius, .. } => [[center[0] + radius, center[1]]; 2],
            OutlineCurve::Spline { points, .. } => {
                let end = |p: Option<&[f64; 2]>| p.copied().unwrap_or_default();
                [end(points.first()), end(points.last())]
            }
        }
    }

    /// The same curve run the other way.
    #[must_use]
    pub fn reversed(self) -> Self {
        match self {
            OutlineCurve::Line { from, to } => OutlineCurve::Line { from: to, to: from },
            OutlineCurve::Arc {
                from,
                to,
                center,
                radius,
                ccw,
            } => OutlineCurve::Arc {
                from: to,
                to: from,
                center,
                radius,
                ccw: !ccw,
            },
            OutlineCurve::Circle {
                center,
                radius,
                ccw,
            } => OutlineCurve::Circle {
                center,
                radius,
                ccw: !ccw,
            },
            OutlineCurve::Spline {
                degree,
                knots,
                mut points,
                mut weights,
            } => {
                let sum = knots.first().unwrap_or(&0.0) + knots.last().unwrap_or(&0.0);
                points.reverse();
                weights.reverse();
                OutlineCurve::Spline {
                    degree,
                    knots: knots.iter().rev().map(|k| sum - k).collect(),
                    points,
                    weights,
                }
            }
        }
    }
}
