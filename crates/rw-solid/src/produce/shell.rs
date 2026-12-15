//! Shaped shells on the body axis: `nose_cone` (with its shoulder),
//! `transition` (with its shoulders) and `tank`. Each connected region of the
//! meridian section is one revolve: a tube or cone wall is a line, a tangent
//! or secant ogive is one circular arc, every other shape is a sampled curve.
//! A part with no `thickness` is solid. Regions are never unioned: a nose
//! whose shell and shoulder share no material is two bodies.

use rw_model::EvalComponent;

use crate::error::SolidError;
use crate::produce::{Part, ProduceCtx};

/// A nose cone with its shoulder, built tip to base.
/// cite: n/a revolve of rw-geom's typed nose meridian (the shapes cite their equations there)
pub fn nose_cone(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::shell::nose_cone"))
}

/// A transition with its shoulders.
/// cite: n/a revolve of rw-geom's typed transition meridian (the shapes cite their equations there)
pub fn transition(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::shell::transition"))
}

/// A tank: a closed shell around a sealed cavity, so one solid with two
/// shells.
/// cite: n/a revolve of rw-geom's typed tank meridian, no physics
pub fn tank(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::shell::tank"))
}
