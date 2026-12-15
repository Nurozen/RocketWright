//! Thick-walled tubes and discs on the body axis: `body_tube`, `inner_tube`,
//! `coupler`, `centering_ring`, `bulkhead`, `engine_block`. Each is one
//! revolve of a closed meridian of lines.

use rw_model::EvalComponent;

use crate::error::SolidError;
use crate::produce::{Part, ProduceCtx};

/// A body tube: outer and inner cylinder between two end planes.
/// cite: n/a thick-walled tube as a revolved rectangle, no physics
pub fn body_tube(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::revolved::body_tube"))
}

/// An inner tube (motor mount or stuffer), one tree for all its instances.
/// cite: n/a thick-walled tube as a revolved rectangle, no physics
pub fn inner_tube(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::revolved::inner_tube"))
}

/// A coupler tube.
/// cite: n/a thick-walled tube as a revolved rectangle, no physics
pub fn coupler(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::revolved::coupler"))
}

/// A centering ring: a disc with a bore.
/// cite: n/a annular disc as a revolved rectangle, no physics
pub fn centering_ring(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented(
        "produce::revolved::centering_ring",
    ))
}

/// A bulkhead: a solid disc.
/// cite: n/a disc as a revolved rectangle, no physics
pub fn bulkhead(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::revolved::bulkhead"))
}

/// An engine block: a disc with a bore.
/// cite: n/a annular disc as a revolved rectangle, no physics
pub fn engine_block(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented(
        "produce::revolved::engine_block",
    ))
}
