//! Lofts as closed meshes. The kernel has no loft, so the mesh backend
//! builds one itself: every section is sampled to the same vertex list
//! (matching segments, shared sample parameters), neighbouring sections are
//! joined by a ruled band between corresponding vertices, and the first and
//! last sections are capped. The result goes to the kernel as an imported
//! mesh.

use crate::error::SolidError;
use crate::mesh::RawMesh;
use crate::tree::LoftSection;

/// The closed, outward-wound mesh of a loft through `sections`, sampled at
/// `tol_mm`. Fewer than two sections, or sections whose segment lists do not
/// match, are an error.
/// cite: n/a ruled surface between corresponding points of planar sections, no physics
pub fn loft_mesh(sections: &[LoftSection], tol_mm: f64) -> Result<RawMesh, SolidError> {
    let _ = (sections, tol_mm);
    Err(SolidError::not_implemented("mesh::loft::loft_mesh"))
}
