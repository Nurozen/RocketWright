//! RocketWright's own check of a finished mesh (R4.8), and the measures the
//! kernel does not give: a signed volume (the kernel's is absolute, so it
//! cannot see an inside-out solid) and a count of connected solids.
//!
//! Nothing here asks the kernel anything. The check reads the positions and
//! triangles exactly as a writer will write them, so it also judges a mesh
//! after a writer has rounded it (STL's f32 positions).

use rw_geom::det;

use crate::error::{SolidError, SolidErrorKind};
use crate::tree::Bbox;

/// Checks the positions and triangles exactly as they will be written: each
/// directed edge appears once and its reverse once, no triangle repeats an
/// index or has zero area, every index is in range, every position is
/// finite, and the signed volume is positive. A mesh that fails is an error
/// ([`CheckFailed`]), never a file.
///
/// A triangle has zero area when its corners are collinear to within the
/// rounding of the cross product; two corners at one position are the
/// plainest case.
///
/// [`CheckFailed`]: crate::error::SolidErrorKind::CheckFailed
/// cite: n/a closed orientable mesh test (edge pairing), no physics
pub fn check_closed(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<(), SolidError> {
    if triangles.is_empty() {
        return Err(failed("the mesh has no triangles"));
    }
    if positions.iter().flatten().any(|v| !v.is_finite()) {
        return Err(failed("the mesh holds a position that is not finite"));
    }
    let count = positions.len();
    if let Some(t) = triangles
        .iter()
        .position(|t| t.iter().any(|i| *i as usize >= count))
    {
        return Err(failed(format!(
            "triangle {t} names a vertex the mesh does not have"
        )));
    }
    let repeated = triangles
        .iter()
        .filter(|[a, b, c]| a == b || b == c || a == c)
        .count();
    if repeated > 0 {
        return Err(failed(format!(
            "{repeated} triangle(s) repeat a vertex index"
        )));
    }
    let flat = triangles
        .iter()
        .filter(|t| zero_area(corners(positions, t)))
        .count();
    if flat > 0 {
        return Err(failed(format!(
            "{flat} triangle(s) have zero area: two features of the part meet almost, but not \
             exactly, closer than a file can hold them apart; moving one of them by a \
             hundredth of a millimetre clears it"
        )));
    }
    let edges = EdgeTable::new(triangles);
    let (unpaired, repeated) = edges.faults();
    if unpaired > 0 || repeated > 0 {
        return Err(failed(format!(
            "the mesh is not closed: {unpaired} edge(s) have no opposite edge and {repeated} are used more than once in one direction; two features of the part touch along a line or at a point, which is not a solid"
        )));
    }
    let volume = signed_volume(positions, triangles);
    if volume > 0.0 {
        Ok(())
    } else {
        Err(failed(format!(
            "the mesh is inside out or has no volume (signed volume {volume} mm^3)"
        )))
    }
}

/// Most passes [`flip_flat_triangles`] makes over a mesh.
const FLIP_PASSES: usize = 8;

/// Turns each triangle of no area (corners collinear, as [`check_closed`]
/// judges it) into nothing by flipping its longest edge, and returns the
/// indexes of the triangles it rewrote. The mesh keeps its triangle count.
///
/// Such a triangle is a corner `b` lying on the edge `a c` opposite it. Its
/// neighbour across that edge, `c a d`, is replaced by `c b d` and `b a d`,
/// which cover exactly what it covered, and the flat triangle by nothing:
/// its two short edges now belong to those two. So the surface is unchanged
/// and every edge stays paired. A flip that would repeat an edge the mesh
/// already has, or leave a triangle of no area, is not made; what is left
/// is for [`check_closed`] to reject.
///
/// This is what rounding positions to a coarser grid (an STL file's f32)
/// does to two features less than a grid step apart: a corner lands on an
/// edge it was just off.
/// cite: n/a edge flip of a degenerate triangle in a closed mesh, no physics
pub fn flip_flat_triangles(positions: &[[f64; 3]], triangles: &mut [[u32; 3]]) -> Vec<usize> {
    let count = positions.len();
    let mut rewritten: Vec<usize> = Vec::new();
    if triangles.iter().flatten().any(|i| *i as usize >= count) {
        return rewritten;
    }
    let flat = |t: &[u32; 3]| {
        t[0] != t[1] && t[1] != t[2] && t[0] != t[2] && zero_area(corners(positions, t))
    };
    for _ in 0..FLIP_PASSES {
        if !triangles.iter().any(flat) {
            break;
        }
        let edges = EdgeTable::new(triangles);
        let mut touched = vec![false; triangles.len()];
        // Edges made in this pass, which the table does not hold yet.
        let mut made: Vec<u64> = Vec::new();
        let has = |key: u64, made: &[u64]| {
            edges.triangle_on(key).is_some()
                || edges.triangle_on(reverse(key)).is_some()
                || made.contains(&key)
                || made.contains(&reverse(key))
        };
        let mut flipped = false;
        for t in 0..triangles.len() {
            let tri = triangles[t];
            if touched[t] || !flat(&tri) {
                continue;
            }
            // The longest edge `a c`; `b` lies on it.
            let [p, q, r] = corners(positions, &tri);
            let lengths = [len2(sub(q, p)), len2(sub(r, q)), len2(sub(p, r))];
            let k = if lengths[0] >= lengths[1] && lengths[0] >= lengths[2] {
                0
            } else if lengths[1] >= lengths[2] {
                1
            } else {
                2
            };
            let (a, c, b) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
            let Some(n) = edges.triangle_on(key(c, a)).map(|n| n as usize) else {
                continue;
            };
            if n == t || touched[n] {
                continue;
            }
            let other = triangles[n];
            let Some(&d) = other.iter().find(|v| **v != a && **v != c) else {
                continue;
            };
            if d == b || has(key(b, d), &made) {
                continue;
            }
            let (one, two) = ([c, b, d], [b, a, d]);
            if flat(&one) || flat(&two) {
                continue;
            }
            triangles[t] = one;
            triangles[n] = two;
            touched[t] = true;
            touched[n] = true;
            made.push(key(b, d));
            for i in [t, n] {
                if !rewritten.contains(&i) {
                    rewritten.push(i);
                }
            }
            flipped = true;
        }
        if !flipped {
            break;
        }
    }
    rewritten.sort_unstable();
    rewritten
}

/// The triangles that come in twins, the same three corners once each way
/// round, as indexes, ascending; each twin pair is listed whole, and a
/// triangle is in at most one pair.
///
/// A twin pair is a skin of no thickness: it encloses nothing and its edges
/// pair with each other, so dropping it leaves every other edge as paired
/// as it was and the volume as it was. Rounding positions to a coarser grid
/// makes one where two corners a hair apart (a sliver the kernel left)
/// become one corner; the skin then shares its edges with the triangles
/// round it, an edge used more than once in one direction.
/// cite: n/a removal of a zero-volume double-sided triangle pair from a mesh, no physics
#[must_use]
pub fn twin_triangles(triangles: &[[u32; 3]]) -> Vec<usize> {
    // Each triangle turned to start at its lowest corner: a twin is then the
    // same first corner with the other two swapped.
    let mut keyed: Vec<([u32; 3], bool, usize)> = triangles
        .iter()
        .enumerate()
        .filter(|(_, [a, b, c])| a != b && b != c && a != c)
        .map(|(i, t)| {
            let k = (0..3).min_by_key(|k| t[*k]).unwrap_or(0);
            let (m, x, y) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            ([m, x.min(y), x.max(y)], x < y, i)
        })
        .collect();
    keyed.sort_unstable();
    let mut out: Vec<usize> = Vec::new();
    let mut at = 0;
    while at < keyed.len() {
        let end = at
            + keyed[at..]
                .iter()
                .take_while(|k| k.0 == keyed[at].0)
                .count();
        let group = &keyed[at..end];
        let one_way = group.iter().filter(|k| k.1).map(|k| k.2);
        let other_way = group.iter().filter(|k| !k.1).map(|k| k.2);
        for (one, two) in one_way.zip(other_way) {
            out.extend([one, two]);
        }
        at = end;
    }
    out.sort_unstable();
    out
}

/// The key of the directed edge `from -> to` in an [`EdgeTable`].
fn key(from: u32, to: u32) -> u64 {
    (u64::from(from) << 32) | u64::from(to)
}

fn len2(v: [f64; 3]) -> f64 {
    v[0] * v[0] + v[1] * v[1] + v[2] * v[2]
}

/// Connected solids in a closed mesh. A shell that lies inside another (a
/// sealed cavity) belongs to the solid around it and is not counted: a shell
/// counts when its own signed volume is positive, that is, when it bounds
/// material from outside. Two shells are one when a triangle of each shares
/// an edge; shells that meet only at a vertex are separate, as they are to a
/// slicer.
///
/// The mesh must pass the edge test of [`check_closed`]; a cavity shell with
/// no solid around it is an error.
/// cite: n/a connected components of a closed mesh, no physics
pub fn part_count(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<u32, SolidError> {
    let shells = shells(positions, triangles)?;
    let outer: Vec<&Shell> = shells.iter().filter(|s| s.volume > 0.0).collect();
    for cavity in shells.iter().filter(|s| s.volume <= 0.0) {
        // A cavity is inside the solid it belongs to, so that solid's box
        // holds the cavity's. This catches an inside-out shell on its own;
        // it is not a full containment test.
        if !outer.iter().any(|o| o.bbox_holds(cavity)) {
            return Err(failed("a shell is inside out and no solid encloses it"));
        }
    }
    Ok(count_u32(outer.len()))
}

/// Boundary shells in a closed mesh: every connected surface, the outside of
/// each solid and each sealed cavity alike. More shells than
/// [`part_count`] means the mesh has a sealed cavity.
/// cite: n/a connected components of a closed mesh, no physics
pub fn shell_count(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<u32, SolidError> {
    Ok(count_u32(shells(positions, triangles)?.len()))
}

/// One connected closed surface of a mesh.
struct Shell {
    /// Signed volume it encloses, mm^3: negative for a cavity.
    volume: f64,
    min: [f64; 3],
    max: [f64; 3],
}

impl Shell {
    fn bbox_holds(&self, inner: &Shell) -> bool {
        (0..3).all(|i| self.min[i] <= inner.min[i] && inner.max[i] <= self.max[i])
    }
}

/// The shells of a mesh, in the order of each one's first triangle.
fn shells(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<Vec<Shell>, SolidError> {
    let count = positions.len();
    if triangles.iter().flatten().any(|i| *i as usize >= count) {
        return Err(failed("a triangle names a vertex the mesh does not have"));
    }
    let edges = EdgeTable::new(triangles);
    // Union-find over triangles, joined across every shared edge.
    let mut parent: Vec<u32> = (0..count_u32(triangles.len())).collect();
    for &(key, tri) in &edges.sorted {
        let Some(other) = edges.triangle_on(reverse(key)) else {
            return Err(failed(
                "the mesh is not closed: an edge has no opposite edge",
            ));
        };
        let (a, b) = (find(&mut parent, tri), find(&mut parent, other));
        if a != b {
            // The lower index stays the root, so a shell is named by its
            // first triangle.
            parent[a.max(b) as usize] = a.min(b);
        }
    }
    let mut slot = vec![usize::MAX; triangles.len()];
    let mut origins: Vec<[f64; 3]> = Vec::new();
    let mut six_volumes: Vec<f64> = Vec::new();
    let mut out: Vec<Shell> = Vec::new();
    for (t, tri) in triangles.iter().enumerate() {
        let root = find(&mut parent, count_u32(t)) as usize;
        let [a, b, c] = corners(positions, tri);
        if slot[root] == usize::MAX {
            slot[root] = out.len();
            // Each shell is measured from its own first corner, so a small
            // shell far from the origin keeps its sign.
            origins.push(a);
            six_volumes.push(0.0);
            out.push(Shell {
                volume: 0.0,
                min: a,
                max: a,
            });
        }
        let s = slot[root];
        let o = origins[s];
        let (a, b, c) = (sub(a, o), sub(b, o), sub(c, o));
        six_volumes[s] += triple(a, b, c);
        for p in corners(positions, tri) {
            for (i, v) in p.iter().enumerate() {
                out[s].min[i] = out[s].min[i].min(*v);
                out[s].max[i] = out[s].max[i].max(*v);
            }
        }
    }
    for (shell, six) in out.iter_mut().zip(&six_volumes) {
        shell.volume = six / 6.0;
    }
    Ok(out)
}

/// Every directed edge of a mesh with the triangle it belongs to, sorted, so
/// an edge and its opposite are found by search. Sorting (not hashing) keeps
/// the order of work the same on every run and target.
struct EdgeTable {
    /// `(from << 32 | to, triangle)`, ascending.
    sorted: Vec<(u64, u32)>,
}

impl EdgeTable {
    fn new(triangles: &[[u32; 3]]) -> EdgeTable {
        let mut sorted = Vec::with_capacity(triangles.len() * 3);
        for (t, [a, b, c]) in triangles.iter().enumerate() {
            let t = count_u32(t);
            for (from, to) in [(a, b), (b, c), (c, a)] {
                sorted.push(((u64::from(*from) << 32) | u64::from(*to), t));
            }
        }
        sorted.sort_unstable();
        EdgeTable { sorted }
    }

    /// The triangle that has the directed edge `key` (the first, should the
    /// mesh repeat it).
    fn triangle_on(&self, key: u64) -> Option<u32> {
        let at = self.sorted.partition_point(|(k, _)| *k < key);
        match self.sorted.get(at) {
            Some((k, t)) if *k == key => Some(*t),
            _ => None,
        }
    }

    /// `(edges with no opposite edge, edges used more than once in one
    /// direction)`.
    fn faults(&self) -> (usize, usize) {
        let mut unpaired = 0;
        let mut repeated = 0;
        for (i, (key, _)) in self.sorted.iter().enumerate() {
            if i > 0 && self.sorted[i - 1].0 == *key {
                repeated += 1;
            }
            if self.triangle_on(reverse(*key)).is_none() {
                unpaired += 1;
            }
        }
        (unpaired, repeated)
    }
}

/// The key of the same edge run the other way.
fn reverse(key: u64) -> u64 {
    key.rotate_left(32)
}

fn find(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        // Path halving.
        parent[i as usize] = parent[parent[i as usize] as usize];
        i = parent[i as usize];
    }
    i
}

/// A count as `u32`. Triangles are indexed by `u32` vertex indexes, and a
/// mesh past four thousand million triangles cannot be held, so the
/// saturation never happens.
fn count_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(u: [f64; 3], v: [f64; 3]) -> [f64; 3] {
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

fn norm(v: [f64; 3]) -> f64 {
    det::sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
}

/// `a . (b x c)`: six times the signed volume of the tetrahedron from the
/// origin to the triangle.
fn triple(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0])
}

/// True when the corners are collinear to within the rounding of the cross
/// product of two edges: `|u x v| <= 4 eps |u| |v|`.
fn zero_area([a, b, c]: [[f64; 3]; 3]) -> bool {
    let (u, v) = (sub(b, a), sub(c, a));
    norm(cross(u, v)) <= 4.0 * f64::EPSILON * norm(u) * norm(v)
}

fn failed(message: impl Into<String>) -> SolidError {
    SolidError::new(SolidErrorKind::CheckFailed, message)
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
        six_v += triple(a, b, c);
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
        twice += norm(cross(sub(b, a), sub(c, a)));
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

    /// `mesh` with `other` appended, indexes shifted.
    fn joined(
        mesh: (Vec<[f64; 3]>, Vec<[u32; 3]>),
        other: (Vec<[f64; 3]>, Vec<[u32; 3]>),
    ) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
        let (mut p, mut t) = mesh;
        let base = u32::try_from(p.len()).unwrap();
        p.extend(other.0);
        t.extend(other.1.iter().map(|tri| tri.map(|i| i + base)));
        (p, t)
    }

    /// `mesh` scaled about its own centre by `k` and shifted by `by`.
    fn scaled(
        (p, t): (Vec<[f64; 3]>, Vec<[u32; 3]>),
        k: f64,
        by: [f64; 3],
    ) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
        let centre = [2.0, 2.5, 3.0];
        let p = p
            .iter()
            .map(|v| [0, 1, 2].map(|i| centre[i] + k * (v[i] - centre[i]) + by[i]))
            .collect();
        (p, t)
    }

    fn inside_out((p, t): (Vec<[f64; 3]>, Vec<[u32; 3]>)) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
        (p, t.iter().map(|[a, b, c]| [*a, *c, *b]).collect())
    }

    fn message(r: Result<(), SolidError>) -> String {
        let e = r.unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
        e.message
    }

    #[test]
    fn check_accepts_a_closed_outward_mesh() {
        let (p, t) = cuboid();
        check_closed(&p, &t).unwrap();
        assert_eq!(part_count(&p, &t).unwrap(), 1);
        assert_eq!(shell_count(&p, &t).unwrap(), 1);
    }

    #[test]
    fn check_rejects_open_edges() {
        let (p, t) = cuboid();
        // One triangle missing leaves three edges with no opposite.
        let m = message(check_closed(&p, &t[..11]));
        assert!(m.contains("3 edge(s) have no opposite edge"), "{m}");
        assert!(part_count(&p, &t[..11]).is_err());
        // One triangle turned over: its three edges now run the same way as
        // their neighbours'.
        let mut turned = t.clone();
        turned[0] = [t[0][0], t[0][2], t[0][1]];
        let m = message(check_closed(&p, &turned));
        assert!(m.contains("3 are used more than once"), "{m}");
        // A triangle listed twice.
        let mut twice = t.clone();
        twice.push(t[3]);
        let m = message(check_closed(&p, &twice));
        assert!(
            m.contains("0 edge(s) have no opposite edge and 3 are used more than once"),
            "{m}"
        );
        // Two boxes sharing one edge's vertices: four triangles on an edge.
        let (q, u) = cuboid();
        let mut fused = joined((p.clone(), t.clone()), scaled((q, u), 1.0, [2.0, 3.0, 0.0]));
        // Box two's corner (3, 4, z) is box one's: weld those two vertices.
        for tri in &mut fused.1 {
            for i in tri.iter_mut() {
                if *i == 8 {
                    *i = 3;
                } else if *i == 12 {
                    *i = 7;
                }
            }
        }
        let m = message(check_closed(&fused.0, &fused.1));
        assert!(m.contains("used more than once"), "{m}");
    }

    #[test]
    fn check_rejects_zero_area_triangle() {
        let (mut p, mut t) = cuboid();
        // Split the edge from vertex 0 to vertex 1 (two triangles use it)
        // with a vertex on it, and fill the gap with a triangle whose three
        // corners are in line.
        p.push([2.0, 1.0, 1.0]);
        let mid = 8;
        // [0, 3, 1] and [0, 1, 5] share the edge 0-1.
        t.retain(|tri| *tri != [0, 3, 1]);
        t.push([0, 3, mid]);
        t.push([mid, 3, 1]);
        t.push([0, mid, 1]);
        let m = message(check_closed(&p, &t));
        assert!(m.contains("1 triangle(s) have zero area"), "{m}");

        // Two corners at one position.
        let (mut p, mut t) = cuboid();
        p.push(p[1]);
        t.retain(|tri| *tri != [0, 3, 1]);
        t.push([0, 3, mid]);
        t.push([mid, 3, 1]);
        t.push([0, mid, 1]);
        let m = message(check_closed(&p, &t));
        assert!(m.contains("triangle(s) have zero area"), "{m}");

        // A repeated index.
        let (p, mut t) = cuboid();
        t.push([0, 0, 1]);
        let m = message(check_closed(&p, &t));
        assert!(m.contains("repeat a vertex index"), "{m}");
    }

    #[test]
    fn check_rejects_inside_out_empty_and_out_of_range() {
        let (p, t) = cuboid();
        let (fp, ft) = inside_out((p.clone(), t.clone()));
        let m = message(check_closed(&fp, &ft));
        assert!(m.contains("inside out"), "{m}");
        let m = message(check_closed(&p, &[]));
        assert!(m.contains("no triangles"), "{m}");
        let mut bad = t.clone();
        bad[4] = [0, 1, 80];
        let m = message(check_closed(&p, &bad));
        assert!(m.contains("triangle 4 names a vertex"), "{m}");
        assert!(part_count(&p, &bad).is_err());
        let mut nan = p.clone();
        nan[2][1] = f64::NAN;
        let m = message(check_closed(&nan, &t));
        assert!(m.contains("not finite"), "{m}");
    }

    #[test]
    fn check_parts_count_solids_not_shells() {
        // Two boxes apart: two solids, two shells.
        let two = joined(cuboid(), scaled(cuboid(), 1.0, [10.0, 0.0, 0.0]));
        check_closed(&two.0, &two.1).unwrap();
        assert_eq!(part_count(&two.0, &two.1).unwrap(), 2);
        assert_eq!(shell_count(&two.0, &two.1).unwrap(), 2);

        // A box with a sealed cavity: one solid, two shells.
        let tank = joined(cuboid(), inside_out(scaled(cuboid(), 0.5, [0.0; 3])));
        check_closed(&tank.0, &tank.1).unwrap();
        assert_eq!(part_count(&tank.0, &tank.1).unwrap(), 1);
        assert_eq!(shell_count(&tank.0, &tank.1).unwrap(), 2);
        assert_eq!(signed_volume(&tank.0, &tank.1), 24.0 - 3.0);

        // A loose piece inside the cavity is a second solid.
        let rattle = joined(tank.clone(), scaled(cuboid(), 0.25, [0.0; 3]));
        assert_eq!(part_count(&rattle.0, &rattle.1).unwrap(), 2);
        assert_eq!(shell_count(&rattle.0, &rattle.1).unwrap(), 3);

        // The same far from the origin: each shell keeps its sign.
        let far: Vec<[f64; 3]> = tank
            .0
            .iter()
            .map(|v| [v[0] + 1.0e6, v[1] - 1.0e6, v[2] + 1.0e6])
            .collect();
        assert_eq!(part_count(&far, &tank.1).unwrap(), 1);

        // An inside-out shell with nothing around it is not a cavity.
        let stray = joined(
            cuboid(),
            inside_out(scaled(cuboid(), 0.5, [10.0, 0.0, 0.0])),
        );
        let e = part_count(&stray.0, &stray.1).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
    }

    #[test]
    fn check_shells_joined_at_one_vertex_are_two_parts() {
        // Two boxes that share one vertex index (a pinch): every edge is
        // still paired, and a slicer sees two parts.
        let mut pinched = joined(cuboid(), scaled(cuboid(), 1.0, [2.0, 3.0, 4.0]));
        // Box two's corner (3, 4, 5) is box one's vertex 7.
        for tri in &mut pinched.1 {
            for i in tri.iter_mut() {
                if *i == 8 {
                    *i = 7;
                }
            }
        }
        check_closed(&pinched.0, &pinched.1).unwrap();
        assert_eq!(part_count(&pinched.0, &pinched.1).unwrap(), 2);
    }

    /// A tetrahedron whose edge A-B carries its midpoint M on one side only:
    /// the face A B C is split at M, and a triangle of no area, B M A, closes
    /// the mesh against the whole face B A D.
    fn split_edge() -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
        let positions = vec![
            [0.0, 0.0, 0.0], // A
            [4.0, 0.0, 0.0], // B
            [0.0, 4.0, 0.0], // C
            [0.0, 0.0, 4.0], // D
            [2.0, 0.0, 0.0], // M
        ];
        let mut triangles = vec![
            [0, 2, 4],
            [4, 2, 1],
            [1, 4, 0],
            [1, 0, 3],
            [0, 2, 3],
            [2, 1, 3],
        ];
        // Every face wound outward, judged from a point inside.
        let centre = [1.0, 1.0, 1.0];
        for t in &mut triangles {
            let [a, b, c] = corners(&positions, t);
            let n = cross(sub(b, a), sub(c, a));
            let out = sub(a, centre);
            if n[0] * out[0] + n[1] * out[1] + n[2] * out[2] < 0.0 {
                t.swap(1, 2);
            }
        }
        // The flat one has no normal to judge by: it runs against B A D.
        triangles[2] = [0, 4, 1];
        (positions, triangles)
    }

    #[test]
    fn check_flat_triangle_is_flipped_away_with_its_neighbour() {
        let (positions, mut triangles) = split_edge();
        let before = signed_volume(&positions, &triangles);
        let m = check_closed(&positions, &triangles).unwrap_err().message;
        assert!(m.starts_with("1 triangle(s) have zero area"), "{m}");
        let rewritten = flip_flat_triangles(&positions, &mut triangles);
        assert_eq!(rewritten, [2, 3]);
        check_closed(&positions, &triangles).unwrap();
        assert!((signed_volume(&positions, &triangles) - before).abs() < 1e-12);
        assert!((before - 64.0 / 6.0).abs() < 1e-12);
        // A closed mesh is left alone.
        let (positions, triangles) = cuboid();
        let mut same = triangles.clone();
        assert!(flip_flat_triangles(&positions, &mut same).is_empty());
        assert_eq!(same, triangles);
    }

    #[test]
    fn check_twin_triangles_are_found_in_pairs() {
        let (positions, mut triangles) = cuboid();
        assert!(twin_triangles(&triangles).is_empty());
        let n = triangles.len();
        // A skin of no thickness: one triangle each way round, the second
        // turned to start elsewhere.
        triangles.push([0, 1, 2]);
        triangles.push([1, 0, 2]);
        // An odd one out stays: it has no twin of its own.
        triangles.push([2, 1, 0]);
        assert_eq!(twin_triangles(&triangles), [n, n + 1]);
        let kept: Vec<[u32; 3]> = triangles[..n].to_vec();
        check_closed(&positions, &kept).unwrap();
    }
}
