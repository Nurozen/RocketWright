//! The 3MF model part (R5.2): core specification, `unit="millimeter"`, one
//! object per solid and one build item per object. Metadata is the title and
//! the application only; nothing varies between runs. Numbers are written as
//! the shortest decimals that read back to the same f64, so the values that
//! were checked are the values in the file.
//!
//! This is the XML of `3D/3dmodel.model` only. The zip container, with its
//! fixed entry times, is assembled in `rw-project`.

use crate::error::SolidError;
use crate::mesh::MeshSolid;
use crate::write::TextFile;

/// Where the model part sits in the 3MF package.
pub const MODEL_PATH: &str = "3D/3dmodel.model";

/// One object of a 3MF file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThreeMfObject<'a> {
    /// The object's name: the component's name and id.
    pub name: &'a str,
    /// The solid as placed, before the build-item offset.
    pub solid: &'a MeshSolid,
    /// Where the build item puts the object on the bed, millimetres.
    pub offset_mm: [f64; 3],
}

/// The metadata of a 3MF file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreeMfMeta<'a> {
    /// Project name and part.
    pub title: &'a str,
    /// `RocketWright <version>`.
    pub application: &'a str,
}

/// The model XML for `objects`, in order.
/// cite: n/a file format encoding (3MF core specification), no physics
pub fn threemf_model(
    objects: &[ThreeMfObject<'_>],
    meta: &ThreeMfMeta<'_>,
) -> Result<TextFile, SolidError> {
    let _ = (objects, meta);
    Err(SolidError::not_implemented("write::threemf_model"))
}
