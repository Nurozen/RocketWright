//! Cuts (R1.6): every `cut = true` child is subtracted from its parent, at
//! every instance of the child, before anything else is done with the
//! parent. The cutter is the child's solid as the viewport subtracts it (so
//! material inside a cutter's bore stays), extended at least 1 mm past every
//! face of the parent it reaches or crosses, so no cutter face is coplanar
//! with a parent face. The extension exists in the export only.

use rw_model::EvalComponent;

use crate::error::SolidError;
use crate::produce::ProduceCtx;
use crate::tree::Node;

/// How far a cutter runs past a parent face it reaches, millimetres.
pub const CUT_OVERSHOOT_MM: f64 = 1.0;

/// `tree`, the solid of `parent` in the body frame, with every cut child
/// removed; and the number of cutters (child instances) applied.
/// cite: n/a boolean difference of extended child solids, no physics
pub fn cut_children(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    tree: Node,
) -> Result<(Node, u32), SolidError> {
    let _ = (ctx, parent, tree);
    Err(SolidError::not_implemented("produce::cut::cut_children"))
}
