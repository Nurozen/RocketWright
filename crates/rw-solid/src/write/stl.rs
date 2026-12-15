//! Binary STL (R5.1): millimetres, one solid per file, an 80-byte header
//! naming RocketWright, the part and "mm".
//!
//! STL positions are f32, so the writer rounds to f32 first, merges vertices
//! that become identical, drops triangles that become degenerate, and runs
//! RocketWright's check again on exactly what it is about to write (R4.8). A
//! solid that fails then is an error, not a file. Normals are computed from
//! the f64 positions.

use crate::error::SolidError;
use crate::mesh::MeshSolid;
use crate::write::MeshFile;

/// Length of the STL header, bytes.
pub const HEADER_LEN: usize = 80;

/// The solid as a binary STL named `name` in its header (the solid's name,
/// `fins-2` or `body-merged`).
/// cite: n/a file format encoding (binary STL), no physics
pub fn stl(solid: &MeshSolid, name: &str) -> Result<MeshFile, SolidError> {
    let _ = (solid, name);
    Err(SolidError::not_implemented("write::stl"))
}
