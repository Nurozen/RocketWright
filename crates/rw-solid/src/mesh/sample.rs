//! Typed contours to polygons at a chord tolerance (R3.2, R3.3).
//!
//! Every vertex lies on the true curve, so a polygon is inscribed and a
//! stated dimension is exact at its vertices and never exceeded:
//! - a line contributes its end point;
//! - an arc is split into equal steps, as many as its share of
//!   `circle_segments(radius, tol)` rounded up, with its end points kept
//!   exactly as given;
//! - a sampled segment keeps a subset of its own points: the fewest whose
//!   polyline stays within the tolerance of the full list (less the
//!   segment's own `max_dev`). No point is moved or invented.

use crate::error::SolidError;
use crate::tree::{Contour2, Point2, Region2, Seg2};

/// The contour as a closed polygon (the last vertex joins the first; the
/// start point is not repeated), counter-clockwise, sampled at `tol_mm`.
/// A full circle takes `circle_segments(r, tol_mm)` vertices, the first on
/// +x of its centre.
/// cite: n/a inscribed polygon of a typed contour, no physics
pub fn contour_polygon(contour: &Contour2, tol_mm: f64) -> Result<Vec<Point2>, SolidError> {
    let _ = (contour, tol_mm);
    Err(SolidError::not_implemented("mesh::sample::contour_polygon"))
}

/// The region as polygons for the kernel: the outer contour
/// counter-clockwise first, then each hole clockwise.
/// cite: n/a inscribed polygons of a typed region, no physics
pub fn region_polygons(region: &Region2, tol_mm: f64) -> Result<Vec<Vec<Point2>>, SolidError> {
    let _ = (region, tol_mm);
    Err(SolidError::not_implemented("mesh::sample::region_polygons"))
}

/// The points of one segment that starts at `from`, without `from` itself and
/// ending with the segment's end point, sampled at `tol_mm`. A revolve and a
/// loft use this directly so that each segment's vertices stay grouped.
/// cite: n/a inscribed polyline of one typed segment, no physics
pub fn segment_points(from: Point2, seg: &Seg2, tol_mm: f64) -> Result<Vec<Point2>, SolidError> {
    let _ = (from, seg, tol_mm);
    Err(SolidError::not_implemented("mesh::sample::segment_points"))
}

/// Indexes of the points of a sampled segment to keep, in order, first and
/// last always included, so that the polyline through them stays within
/// `tol_mm` of the true curve given that the full list is within `max_dev`.
/// Stations of one loft call this once and share the answer.
/// cite: n/a polyline decimation to a subset of on-curve points, no physics
pub fn decimate(points: &[Point2], max_dev: f64, tol_mm: f64) -> Result<Vec<usize>, SolidError> {
    let _ = (points, max_dev, tol_mm);
    Err(SolidError::not_implemented("mesh::sample::decimate"))
}

/// Twice the signed area of a closed polygon: positive when it runs
/// counter-clockwise.
/// cite: n/a shoelace formula, elementary geometry
#[must_use]
pub fn signed_area2(polygon: &[Point2]) -> f64 {
    let n = polygon.len();
    (0..n)
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_signed_area_follows_direction() {
        let ccw = [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]];
        assert_eq!(signed_area2(&ccw), 4.0);
        let mut cw = ccw;
        cw.reverse();
        assert_eq!(signed_area2(&cw), -4.0);
        assert_eq!(signed_area2(&[]), 0.0);
    }
}
