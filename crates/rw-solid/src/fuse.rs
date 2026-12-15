//! Merging a selection into one solid (R2.3).
//!
//! Parts that are meant to fuse must end up as one connected part, and parts
//! that only touch (a fin root resting on a tube) would not: the union of
//! two solids that share a face but no volume is still two pieces to a
//! slicer. So each child is extended into its parent by the fuse depth
//! before the union:
//! - a fin's root is dropped straight down along its whole chord, leaving
//!   the planform above the root unchanged; its tab goes through the wall as
//!   it is;
//! - a rail button's base is sunk into the parent;
//! - a launch lug is joined by a rib half its outer diameter wide, along its
//!   length, from its wall down to the fuse depth; its bore stays clear.
//!
//! A merge always uses every instance, is named `<first-id>-merged`, and
//! stands on its aft end in `print` placement. Parts that still do not touch
//! leave more than one connected part: the export succeeds and reports the
//! count. Parts that touch only along a line or at a point cannot be one
//! solid and are a typed error naming both.

use crate::error::SolidError;
use crate::plan::Topology;
use crate::produce::ProduceCtx;
use crate::tree::Node;

/// Deepest a child is ever extended into its parent, millimetres.
pub const MAX_FUSE_DEPTH_MM: f64 = 1.0;

/// The fuse depth for a parent whose wall is `wall_mm` thick (`None` for a
/// solid parent): half the wall, at most [`MAX_FUSE_DEPTH_MM`], and that
/// maximum for a solid parent. It never reaches the parent's bore.
/// cite: n/a fuse depth rule, no physics
#[must_use]
pub fn fuse_depth_mm(wall_mm: Option<f64>) -> f64 {
    match wall_mm {
        Some(wall) if wall > 0.0 => (wall / 2.0).min(MAX_FUSE_DEPTH_MM),
        _ => MAX_FUSE_DEPTH_MM,
    }
}

/// A merged selection as one tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    /// The union, in the body frame.
    pub tree: Node,
    /// The components in it, first selected first.
    pub component_ids: Vec<String>,
    /// Cut children subtracted across all members.
    pub cuts: u32,
    /// Tab slots cut across all members (none for a fin set that is itself a
    /// member).
    pub tab_slots: u32,
    /// Expected topology before evaluation; the caller replaces `solids`
    /// with the connected-part count the mesh evaluation finds.
    pub expect: Topology,
    /// The largest radius about the body axis among the members,
    /// millimetres.
    pub coaxial_radius_mm: Option<f64>,
}

/// Unions the components `ids` (already expanded with children, in selection
/// order), every instance of each, with cuts applied, slots cut only for fin
/// sets that are not members, and each child extended into its parent by the
/// fuse depth.
/// cite: n/a boolean union of fused child solids, no physics
pub fn merge(
    ctx: &ProduceCtx<'_>,
    ids: &[String],
    tab_slots: bool,
    slot_clearance_mm: f64,
) -> Result<Merged, SolidError> {
    let _ = (ctx, ids, tab_slots, slot_clearance_mm);
    Err(SolidError::not_implemented("fuse::merge"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuse_depth_is_half_the_wall_up_to_a_millimetre() {
        assert_eq!(fuse_depth_mm(Some(2.0)), 1.0);
        assert_eq!(fuse_depth_mm(Some(1.5)), 0.75);
        assert_eq!(fuse_depth_mm(Some(0.4)), 0.2);
        assert_eq!(fuse_depth_mm(Some(10.0)), 1.0);
        // A solid parent.
        assert_eq!(fuse_depth_mm(None), 1.0);
        // Half the wall never reaches the bore.
        for wall in [0.1, 0.8, 2.0, 5.0] {
            assert!(fuse_depth_mm(Some(wall)) < wall);
        }
    }
}
