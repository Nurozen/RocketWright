//! The tree walk of the mesh backend.

use crate::error::SolidError;
use crate::mesh::kernel::Solid;
use crate::mesh::{MeshOptions, MeshSolid};
use crate::tree::Node;

/// Evaluates a tree to a closed, checked triangle mesh, or an error that
/// names the node and component that failed. There is no partial result.
///
/// The result has f64 positions, u32 indexes, outward winding, a positive
/// volume, its surface area, bounding box and connected-part count, and has
/// passed [`crate::mesh::check::check_closed`].
/// cite: n/a evaluation of a solid tree with the kernel, no physics
pub fn evaluate(node: &Node, opts: &MeshOptions) -> Result<MeshSolid, SolidError> {
    let _ = (node, opts);
    Err(SolidError::not_implemented("mesh::evaluate"))
}

/// Builds the kernel solid of `node` without exporting or checking it: the
/// recursive step of [`evaluate`].
/// cite: n/a evaluation of a solid tree with the kernel, no physics
pub fn build(node: &Node, opts: &MeshOptions) -> Result<Solid, SolidError> {
    let _ = (node, opts);
    Err(SolidError::not_implemented("mesh::eval::build"))
}
