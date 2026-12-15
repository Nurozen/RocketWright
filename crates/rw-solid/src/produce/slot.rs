//! Tab slots (R1.8): a parent tube, nose cone or transition gets one slot for
//! the tab of each fin instance attached to it. The cutter is the tab's
//! placed box, grown by the clearance on each side: its inner face at the
//! fin's root radius less the tab height and the clearance, its outer face
//! 1 mm past the parent's largest outer radius over the tab. A zero-height
//! tab makes no slot, and neither does a fin set merged into the same solid.

use rw_model::EvalComponent;

use crate::error::SolidError;
use crate::produce::ProduceCtx;
use crate::tree::Node;

/// How far a slot cutter runs outward past the parent's surface, millimetres.
pub const SLOT_OVERSHOOT_MM: f64 = 1.0;

/// `tree`, the solid of `parent` in the body frame, with a slot for every fin
/// tab that enters it; and the number of slots cut. Fin sets in `merged` get
/// none.
/// cite: n/a boolean difference of tab footprints, no physics
pub fn tab_slots(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    tree: Node,
    clearance_mm: f64,
    merged: &[String],
) -> Result<(Node, u32), SolidError> {
    let _ = (ctx, parent, tree, clearance_mm, merged);
    Err(SolidError::not_implemented("produce::slot::tab_slots"))
}
