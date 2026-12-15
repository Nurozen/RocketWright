//! Fins (R1.9): one flat fin of a trapezoidal, elliptical or freeform set,
//! planform and tab as one solid.
//!
//! A `square` section on a straight-edged planform is one extrude of the fin
//! outline. Every other case is a loft through span stations whose sections
//! follow `rw-geom`'s section definitions (the ones mass uses), with the
//! chord fraction taken at each station; the tab is always a flat plate of
//! the fin's thickness, joined to the shaped root.

use rw_model::EvalComponent;

use crate::error::SolidError;
use crate::produce::{Part, ProduceCtx};

/// One fin of a fin set, flat, with an instance transform per fin (roll,
/// root radius, station, cant).
/// cite: n/a extrude or loft of rw-geom's fin outline and sections (they cite their definitions there)
pub fn fin_set(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::fin::fin_set"))
}
