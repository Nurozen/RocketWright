//! DXF outlines (R5.3): a complete AC1015 (R2000) file with header, tables,
//! the model-space and paper-space block records, entities with handles and
//! subclass markers, and objects. One drawing unit is one millimetre
//! (`$INSUNITS = 4`, `$MEASUREMENT = 1`).
//!
//! The outer contour goes on layer `OUTLINE`, holes on `HOLES`. A circle the
//! model defines as a circle is a `CIRCLE` entity; every other contour is a
//! closed `LWPOLYLINE` at the chord tolerance.

use crate::error::SolidError;
use crate::tree::Region2;
use crate::write::TextFile;

/// Layer of the outer contour.
pub const LAYER_OUTLINE: &str = "OUTLINE";
/// Layer of the inner contours.
pub const LAYER_HOLES: &str = "HOLES";

/// The region as a DXF file, with curves other than circles sampled at
/// `tol_mm`, and the count of entities per layer and kind.
/// cite: n/a file format encoding (DXF AC1015), no physics
pub fn dxf(region: &Region2, tol_mm: f64) -> Result<TextFile, SolidError> {
    let _ = (region, tol_mm);
    Err(SolidError::not_implemented("write::dxf"))
}
