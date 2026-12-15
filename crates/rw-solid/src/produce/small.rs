//! Small parts off the body axis: `launch_lug`, `rail_button` and the tubes
//! of a `tube_fin_set`.

use rw_model::EvalComponent;

use crate::error::SolidError;
use crate::produce::{Part, ProduceCtx};

/// A launch lug: a thick-walled tube beside the body.
/// cite: n/a thick-walled tube as a revolved rectangle, no physics
pub fn launch_lug(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::small::launch_lug"))
}

/// A rail button: a spool (base, neck, flange) standing on the body.
/// cite: n/a revolve of the spool profile, no physics
pub fn rail_button(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::small::rail_button"))
}

/// One tube of a tube fin set (R1.10), with an instance transform per tube.
/// cite: n/a thick-walled tube as a revolved rectangle, no physics
pub fn tube_fin_set(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let _ = (ctx, c);
    Err(SolidError::not_implemented("produce::small::tube_fin_set"))
}
