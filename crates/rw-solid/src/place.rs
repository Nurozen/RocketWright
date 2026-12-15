//! Placement: where an exported solid sits in its file (R2.5).
//!
//! - `design`: the body frame, untouched (+X aft from the nose tip, +Z up),
//!   so separately exported parts reassemble in CAD.
//! - `print`: each solid rests on `z = 0` with its bounding box centred on
//!   the X and Y origin. Which side is down is a rule per kind ([`Rest`]).
//!   Standing a part up is a quarter turn about the body frame's Y axis, in
//!   whichever sense puts the stated end down, and nothing else: no roll
//!   about the part's own axis is added.

use serde::{Deserialize, Serialize};

use rw_model::EvalShape;

use crate::error::SolidError;
use crate::tree::{Bbox, Mat34};

/// The frame a file's solids are written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// Ready for the printer bed.
    #[default]
    Print,
    /// The body frame.
    Design,
}

/// Which side of a part rests on the bed in `print` placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rest {
    /// Standing on its axis with the aft end down: tubes, rings, bulkheads,
    /// a nose cone (its shoulder end is its aft end), a merged solid.
    AftDown,
    /// Standing on its axis with the fore end down: a transition whose fore
    /// end is the larger one.
    ForeDown,
    /// As the producer built it, with no turn: a single fin lying flat (chord
    /// along X, span along Y), a rail button standing on its base.
    AsBuilt,
}

/// The side a component of this shape rests on in `print` placement: R2.5's
/// table, complete for every exportable kind. A kind that cannot be exported
/// is an error.
/// cite: n/a print orientation table, no physics
pub fn rest_for(shape: &EvalShape) -> Result<Rest, SolidError> {
    let _ = shape;
    Err(SolidError::not_implemented("place::rest_for"))
}

/// The turn that puts `rest` down: a quarter turn about +Y one way or the
/// other, or the identity for [`Rest::AsBuilt`].
/// cite: n/a print orientation, no physics
pub fn stand(rest: Rest) -> Result<Mat34, SolidError> {
    let _ = rest;
    Err(SolidError::not_implemented("place::stand"))
}

/// The whole `print` placement of a solid whose bounds, after [`stand`], are
/// `stood`: the turn, then the shift that rests the box on `z = 0` and
/// centres it on the X and Y origin.
/// cite: n/a print placement, no physics
pub fn print_place(rest: Rest, stood: &Bbox) -> Result<Mat34, SolidError> {
    let _ = (rest, stood);
    Err(SolidError::not_implemented("place::print_place"))
}

/// Where each of several solids sits on the bed of one 3MF file: offsets
/// along +X, in order, that leave [`crate::plan::BED_GAP_MM`] between
/// neighbouring boxes. `boxes` holds each placed solid's bounds.
/// cite: n/a bed layout, no physics
pub fn bed_offsets(boxes: &[Bbox]) -> Result<Vec<[f64; 3]>, SolidError> {
    let _ = boxes;
    Err(SolidError::not_implemented("place::bed_offsets"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_names_match_the_contract() {
        assert_eq!(
            serde_json::to_string(&Placement::Print).unwrap(),
            "\"print\""
        );
        assert_eq!(
            serde_json::to_string(&Placement::Design).unwrap(),
            "\"design\""
        );
        assert_eq!(Placement::default(), Placement::Print);
        assert_eq!(
            serde_json::to_string(&Rest::AftDown).unwrap(),
            "\"aft_down\""
        );
    }
}
