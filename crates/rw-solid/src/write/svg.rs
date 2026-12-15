//! SVG outlines (R5.4): the same region as the DXF, y down, `width` and
//! `height` in `mm` with a `viewBox` in millimetres, so it opens at 1:1. A
//! part is one `<path>` whose subpaths are the outer contour and the holes,
//! with `fill="none"`, `fill-rule="evenodd"` and a hairline stroke. Circles
//! and arcs are arc commands, never polygons.

use crate::error::SolidError;
use crate::tree::Region2;
use crate::write::TextFile;

/// The region as an SVG document, with sampled curves at `tol_mm`, and the
/// count of subpaths per layer (`OUTLINE`, `HOLES`).
/// cite: n/a file format encoding (SVG path data), no physics
pub fn svg(region: &Region2, tol_mm: f64) -> Result<TextFile, SolidError> {
    let _ = (region, tol_mm);
    Err(SolidError::not_implemented("write::svg"))
}
