//! RocketWright's own check of a finished mesh (R4.8), and the measures the
//! kernel does not give: a signed volume (the kernel's is absolute, so it
//! cannot see an inside-out solid) and a count of connected solids.

use rw_geom::det;

use crate::error::SolidError;
use crate::tree::Bbox;

/// Checks the positions and triangles exactly as they will be written: each
/// directed edge appears once and its reverse once, no triangle repeats an
/// index or has zero area, every index is in range, and the signed volume is
/// positive. A mesh that fails is an error ([`CheckFailed`]), never a file.
///
/// [`CheckFailed`]: crate::error::SolidErrorKind::CheckFailed
/// cite: n/a closed orientable mesh test (edge pairing), no physics
pub fn check_closed(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<(), SolidError> {
    let _ = (positions, triangles);
    Err(SolidError::not_implemented("mesh::check::check_closed"))
}

/// Connected solids in a closed mesh. A shell that lies inside another (a
/// sealed cavity) belongs to the solid around it and is not counted.
/// cite: n/a connected components of a closed mesh, no physics
pub fn part_count(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<u32, SolidError> {
    let _ = (positions, triangles);
    Err(SolidError::not_implemented("mesh::check::part_count"))
}

/// Signed volume of a triangle mesh by the divergence theorem: positive when
/// the triangles wind counter-clockwise seen from outside. Triangles are
/// summed in order, so the result is the same on every run and target.
/// cite: n/a divergence theorem over a closed mesh, sum of p0 . (p1 x p2) / 6
#[must_use]
pub fn signed_volume(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> f64 {
    let mut six_v = 0.0;
    for t in triangles {
        let [a, b, c] = corners(positions, t);
        six_v += a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
    }
    six_v / 6.0
}

/// Surface area of a triangle mesh, summed in order.
/// cite: n/a triangle area, half the cross product of two edges
#[must_use]
pub fn surface_area(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> f64 {
    let mut twice = 0.0;
    for t in triangles {
        let [a, b, c] = corners(positions, t);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        twice += det::sqrt(n[0] * n[0] + n[1] * n[1] + n[2] * n[2]);
    }
    twice / 2.0
}

/// The box around `positions`, or `None` when there are none.
/// cite: n/a bounding box, no physics
#[must_use]
pub fn bounds(positions: &[[f64; 3]]) -> Option<Bbox> {
    let first = *positions.first()?;
    let mut b = Bbox {
        min: first,
        max: first,
    };
    for p in &positions[1..] {
        for (i, v) in p.iter().enumerate() {
            b.min[i] = b.min[i].min(*v);
            b.max[i] = b.max[i].max(*v);
        }
    }
    Some(b)
}

/// The three corners of a triangle. An index outside `positions` reads as
/// the origin here; [`check_closed`] is what rejects it.
fn corners(positions: &[[f64; 3]], t: &[u32; 3]) -> [[f64; 3]; 3] {
    t.map(|i| positions.get(i as usize).copied().unwrap_or([0.0; 3]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 x 3 x 4 box with a corner at (1, 1, 1), outward winding.
    fn cuboid() -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
        let mut positions = Vec::new();
        for z in [1.0, 5.0] {
            for y in [1.0, 4.0] {
                for x in [1.0, 3.0] {
                    positions.push([x, y, z]);
                }
            }
        }
        let triangles = vec![
            [0, 2, 3],
            [0, 3, 1],
            [4, 5, 7],
            [4, 7, 6],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [0, 4, 6],
            [0, 6, 2],
            [1, 3, 7],
            [1, 7, 5],
        ];
        (positions, triangles)
    }

    #[test]
    fn check_measures_a_cuboid_exactly() {
        let (p, t) = cuboid();
        assert_eq!(signed_volume(&p, &t), 24.0);
        assert_eq!(surface_area(&p, &t), 52.0);
        let b = bounds(&p).unwrap();
        assert_eq!(b.min, [1.0, 1.0, 1.0]);
        assert_eq!(b.max, [3.0, 4.0, 5.0]);
        assert_eq!(b.size(), [2.0, 3.0, 4.0]);
    }

    #[test]
    fn check_signed_volume_sees_an_inside_out_mesh() {
        let (p, t) = cuboid();
        let flipped: Vec<[u32; 3]> = t.iter().map(|[a, b, c]| [*a, *c, *b]).collect();
        assert_eq!(signed_volume(&p, &flipped), -24.0);
        assert_eq!(surface_area(&p, &flipped), 52.0);
    }

    #[test]
    fn check_empty_mesh_has_no_bounds() {
        assert_eq!(bounds(&[]), None);
        assert_eq!(signed_volume(&[], &[]), 0.0);
        assert_eq!(surface_area(&[], &[]), 0.0);
    }
}
