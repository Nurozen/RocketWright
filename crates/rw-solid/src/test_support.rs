//! Fixtures shared by the crate's inline tests.

use crate::mesh::MeshSolid;
use crate::mesh::check::{bounds, part_count, signed_volume, surface_area};
use crate::tree::{Contour2, Node, Op, Point2, Seg2};

/// A triangle mesh as positions and vertex indexes.
pub(crate) type Mesh = (Vec<[f64; 3]>, Vec<[u32; 3]>);

/// The four faces of a tetrahedron on points 0 to 3. Whether they face out
/// depends on the order of the points.
pub(crate) const TETRAHEDRON: [[u32; 3]; 4] = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]];

/// A closed path of lines through `points`, back to the first.
pub(crate) fn lines(points: &[Point2]) -> Contour2 {
    Contour2::Path {
        start: points[0],
        segs: points[1..]
            .iter()
            .chain(std::iter::once(&points[0]))
            .map(|to| Seg2::Line { to: *to })
            .collect(),
    }
}

/// The rectangle from `x[0]` to `x[1]` by `y[0]` to `y[1]`, from the first
/// corner along x first.
pub(crate) fn rect(x: [f64; 2], y: [f64; 2]) -> Contour2 {
    lines(&[[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]])
}

/// `profile` revolved about the axis, with `id` as its node id and source.
pub(crate) fn revolve(id: &str, profile: Contour2) -> Node {
    Node::new(id, Some(id), Op::Revolve { profile })
}

/// A 98 x 94 mm tube, 40 mm long, as a revolved rectangle.
pub(crate) fn tube() -> Node {
    revolve("body", rect([0.0, 40.0], [47.0, 49.0]))
}

/// A box from `min`, `size` along each axis, outward winding.
pub(crate) fn cuboid(min: [f64; 3], size: [f64; 3]) -> Mesh {
    let mut positions = Vec::new();
    for z in [min[2], min[2] + size[2]] {
        for y in [min[1], min[1] + size[1]] {
            for x in [min[0], min[0] + size[0]] {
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

/// Two meshes as one, the second's indexes moved past the first's.
pub(crate) fn joined((mut p, mut t): Mesh, (p2, t2): Mesh) -> Mesh {
    let base = u32::try_from(p.len()).unwrap();
    p.extend(p2);
    t.extend(t2.iter().map(|tri| tri.map(|i| i + base)));
    (p, t)
}

/// A mesh as an evaluated solid, measured but not checked.
pub(crate) fn solid(positions: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> MeshSolid {
    MeshSolid {
        volume: signed_volume(&positions, &triangles),
        area: surface_area(&positions, &triangles),
        bbox: bounds(&positions).unwrap(),
        parts: part_count(&positions, &triangles).unwrap_or(0),
        positions,
        triangles,
    }
}
