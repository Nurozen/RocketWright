//! The kernel adapter: the only file in the workspace that names the kernel
//! crate (`cargo xtask audit` checks the manifests; a source scan checks this
//! crate). Everything else in `rw-solid` speaks in [`Solid`], polygons and
//! [`SolidError`].
//!
//! The adapter owns the kernel's pitfalls, so no caller can forget one:
//! - It checks the kernel's status on every operand and every result. The
//!   kernel answers a boolean whose operand failed to import with success and
//!   silently drops that operand.
//! - It turns every contour counter-clockwise (holes clockwise) first, in
//!   the frame the kernel reads it in. The kernel drops a clockwise contour
//!   from a cross-section and revolves a clockwise polygon into an inside-out
//!   mesh, both with a success status. It then measures every primitive and
//!   refuses one whose signed volume is not positive.
//! - It passes the exact boolean engine and an explicit segment count on
//!   every call; the kernel's defaults are process-global.
//! - It hands raw polygons straight to extrude and revolve. The kernel's
//!   cross-section type snaps vertices to a 1e-8 grid, which would move
//!   stated dimensions.
//! - It imports and exports f64 positions with u32 indexes.
//!
//! Frames: the kernel revolves a polygon `(x, y)` about its own Z axis into
//! `(x cos a, x sin a, y)`. The adapter maps that to the tree's convention
//! (profile `[x, r]` about +X, first column on +Y).

use manifold_rust::linalg::{Mat3x4, Vec2, Vec3};
use manifold_rust::manifold::Manifold;
use manifold_rust::types::{BooleanEngine, Error as Status, MeshGLP, OpType, Polygons};

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::RawMesh;
use crate::mesh::check::signed_volume;
use crate::mesh::sample::signed_area2;
use crate::tree::Mat34;

/// A closed polygon: vertices in order, the last joined to the first.
pub type Polygon = Vec<[f64; 2]>;

/// Fewest segments a revolve may take. With two or fewer the kernel falls
/// back to its process-global quality settings.
pub const MIN_REVOLVE_SEGMENTS: u32 = 3;

/// The boolean engine of every call (R4.4): the exact one, named each time
/// so the kernel's process-global default is never read.
const ENGINE: BooleanEngine = BooleanEngine::Exact;

/// A solid held by the kernel. Opaque: no kernel type appears in this
/// crate's API.
#[derive(Clone)]
pub struct Solid(Manifold);

impl Solid {
    /// The polygons, in `[x, r]` with no `r` below zero, revolved a full turn
    /// about +X in `segments` steps, with the first column of vertices on +Y.
    /// The first polygon is the outer boundary and any others are holes in
    /// it; either may run in either direction, the adapter orients them.
    /// cite: n/a kernel adapter (surface of revolution by the kernel), no physics
    pub fn revolve(polygons: &[Polygon], segments: u32) -> Result<Solid, SolidError> {
        if segments < MIN_REVOLVE_SEGMENTS {
            return Err(invalid(format!(
                "a revolve needs at least {MIN_REVOLVE_SEGMENTS} segments, not {segments}"
            )));
        }
        let Ok(segments) = i32::try_from(segments) else {
            return Err(invalid(format!(
                "a revolve cannot take {segments} segments"
            )));
        };
        if polygons.iter().flatten().any(|p| p[1] < 0.0) {
            return Err(invalid(
                "a revolved profile reaches below its axis (a negative radius)",
            ));
        }
        // The kernel revolves a polygon about the polygon's own Y axis, so
        // the radius goes first. That swap mirrors the plane, which is why
        // the polygons are oriented after it and not before.
        let swapped: Vec<Polygon> = polygons
            .iter()
            .map(|poly| poly.iter().map(|p| [p[1], p[0]]).collect())
            .collect();
        let oriented = oriented(&swapped)?;
        let built = Manifold::revolve(&oriented, segments, 360.0);
        ok(&built, "the revolve")?;
        // Kernel `(r cos a, r sin a, x)` to the tree's `(x, r cos a, r sin a)`:
        // a cyclic permutation, exact in floating point.
        let turned = built.transform(&Mat3x4::from_cols(
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
        ));
        Solid(turned).primitive("the revolve")
    }

    /// The polygons (in the XY plane) swept from `z = 0` to `z = height`.
    /// The first polygon is the outer boundary and any others are holes in
    /// it; either may run in either direction, the adapter orients them.
    /// cite: n/a kernel adapter (linear extrusion by the kernel), no physics
    pub fn extrude(polygons: &[Polygon], height: f64) -> Result<Solid, SolidError> {
        if !(height.is_finite() && height > 0.0) {
            return Err(invalid(format!(
                "an extrude needs a positive height, not {height}"
            )));
        }
        let oriented = oriented(polygons)?;
        // No divisions, no twist, no taper: the top is the bottom moved up.
        let built = Manifold::extrude(&oriented, height, 0, 0.0, Vec2::new(1.0, 1.0));
        ok(&built, "the extrude")?;
        Solid(built).primitive("the extrude")
    }

    /// A closed, outward-wound triangle mesh taken as a solid. A mesh the
    /// kernel does not accept as a manifold is an error, as is one wound
    /// inside out.
    /// cite: n/a kernel adapter (mesh import), no physics
    pub fn from_mesh(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<Solid, SolidError> {
        if positions.iter().flatten().any(|v| !v.is_finite()) {
            return Err(invalid("a mesh holds a position that is not finite"));
        }
        let count = positions.len();
        if triangles.iter().flatten().any(|i| *i as usize >= count) {
            return Err(invalid(
                "a mesh triangle names a vertex the mesh does not have",
            ));
        }
        let mesh: MeshGLP<f64, u32> = MeshGLP {
            num_prop: 3,
            vert_properties: positions.iter().flatten().copied().collect(),
            tri_verts: triangles.iter().flatten().copied().collect(),
            ..MeshGLP::default()
        };
        let built = Manifold::from_mesh_glp(&mesh);
        ok(&built, "the imported mesh")?;
        Solid(built).primitive("the imported mesh")
    }

    /// This solid moved by the rigid transform `m`.
    /// cite: n/a kernel adapter (rigid transform), no physics
    pub fn moved(&self, m: &Mat34) -> Result<Solid, SolidError> {
        self.ok("the solid to move")?;
        if m.iter().flatten().any(|v| !v.is_finite()) {
            return Err(invalid("a transform holds a value that is not finite"));
        }
        let col = |c: usize| Vec3::new(m[0][c], m[1][c], m[2][c]);
        let out = self
            .0
            .transform(&Mat3x4::from_cols(col(0), col(1), col(2), col(3)));
        ok(&out, "the moved solid")?;
        Ok(Solid(out))
    }

    /// Everything in any of `parts`, folded left to right with the exact
    /// engine. No parts is an error.
    /// cite: n/a kernel adapter (boolean union), no physics
    pub fn union(parts: &[Solid]) -> Result<Solid, SolidError> {
        let Some((first, rest)) = parts.split_first() else {
            return Err(invalid("a union needs at least one part"));
        };
        first.fold(rest, OpType::Add, "union")
    }

    /// This solid with every cutter removed, one after another, with the
    /// exact engine.
    /// cite: n/a kernel adapter (boolean difference), no physics
    pub fn difference(&self, cutters: &[Solid]) -> Result<Solid, SolidError> {
        self.fold(cutters, OpType::Subtract, "difference")
    }

    /// What all of `parts` share, folded left to right with the exact engine.
    /// No parts is an error.
    /// cite: n/a kernel adapter (boolean intersection), no physics
    pub fn intersection(parts: &[Solid]) -> Result<Solid, SolidError> {
        let Some((first, rest)) = parts.split_first() else {
            return Err(invalid("an intersection needs at least one part"));
        };
        first.fold(rest, OpType::Intersect, "intersection")
    }

    /// The solid's triangles: f64 positions and u32 indexes, as the kernel
    /// holds them.
    /// cite: n/a kernel adapter (mesh export), no physics
    pub fn to_mesh(&self) -> Result<RawMesh, SolidError> {
        self.ok("the solid to export")?;
        let mesh: MeshGLP<f64, u32> = self.0.get_mesh_glp(-1);
        let stride = mesh.num_prop as usize;
        if stride < 3 {
            return if mesh.tri_verts.is_empty() {
                Ok((Vec::new(), Vec::new()))
            } else {
                Err(kernel("the kernel exported a mesh without positions"))
            };
        }
        let positions = mesh
            .vert_properties
            .chunks_exact(stride)
            .map(|v| [v[0], v[1], v[2]])
            .collect();
        let triangles = mesh
            .tri_verts
            .chunks_exact(3)
            .map(|t| [t[0], t[1], t[2]])
            .collect();
        Ok((positions, triangles))
    }

    /// True when the solid has no triangles: a difference that removed
    /// everything, an intersection of parts that do not overlap.
    /// cite: n/a kernel adapter (query), no physics
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `self` combined with each of `others` in turn. Every operand's status
    /// is read before the kernel sees it, because the kernel answers a
    /// boolean whose operand failed with success and drops that operand; the
    /// status of every intermediate result is read as well.
    fn fold(&self, others: &[Solid], op: OpType, name: &str) -> Result<Solid, SolidError> {
        self.ok(&format!("operand 1 of the {name}"))?;
        for (i, other) in others.iter().enumerate() {
            other.ok(&format!("operand {} of the {name}", i + 2))?;
        }
        let mut acc = self.0.clone();
        for (i, other) in others.iter().enumerate() {
            acc = acc.boolean_with_engine(&other.0, op, ENGINE);
            ok(&acc, &format!("the {name} after operand {}", i + 2))?;
        }
        Ok(Solid(acc))
    }

    fn ok(&self, what: &str) -> Result<(), SolidError> {
        ok(&self.0, what)
    }

    /// A freshly built primitive, accepted only when its signed volume is
    /// positive (R4.3): the kernel reports success for an inside-out or
    /// empty one.
    fn primitive(self, what: &str) -> Result<Solid, SolidError> {
        let (positions, triangles) = self.to_mesh()?;
        let volume = signed_volume(&positions, &triangles);
        if volume > 0.0 {
            Ok(self)
        } else if triangles.is_empty() {
            Err(kernel(format!("{what} has no volume")))
        } else {
            Err(kernel(format!(
                "{what} is inside out (signed volume {volume} mm^3)"
            )))
        }
    }
}

/// The polygons as the kernel takes them: the first counter-clockwise, the
/// rest clockwise. A polygon with fewer than three vertices, a value that is
/// not finite, or no area is an error.
fn oriented(polygons: &[Polygon]) -> Result<Polygons, SolidError> {
    if polygons.is_empty() {
        return Err(invalid("a profile needs at least one contour"));
    }
    let mut out = Polygons::with_capacity(polygons.len());
    for (i, poly) in polygons.iter().enumerate() {
        if poly.len() < 3 {
            return Err(invalid("a contour needs at least three vertices"));
        }
        if poly.iter().flatten().any(|v| !v.is_finite()) {
            return Err(invalid("a contour holds a value that is not finite"));
        }
        let area2 = signed_area2(poly);
        if area2 == 0.0 || !area2.is_finite() {
            return Err(invalid("a contour encloses no area"));
        }
        let want_ccw = i == 0;
        let mut ring: Vec<Vec2> = poly.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        if (area2 > 0.0) != want_ccw {
            // Keep the first vertex first, so a contour gives the same mesh
            // whichever way round it was handed over.
            ring[1..].reverse();
        }
        out.push(ring);
    }
    Ok(out)
}

/// An error unless the kernel reports success for `m`.
fn ok(m: &Manifold, what: &str) -> Result<(), SolidError> {
    match m.status() {
        Status::NoError => Ok(()),
        status => Err(kernel(format!(
            "the kernel rejected {what}: {}",
            status.to_str()
        ))),
    }
}

fn kernel(message: impl Into<String>) -> SolidError {
    SolidError::new(SolidErrorKind::Kernel, message)
}

fn invalid(message: impl Into<String>) -> SolidError {
    SolidError::new(SolidErrorKind::InvalidTree, message)
}

impl std::fmt::Debug for Solid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Solid")
            .field("triangles", &self.0.num_tri())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::check::{check_closed, surface_area};

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    fn volume(s: &Solid) -> f64 {
        let (p, t) = s.to_mesh().unwrap();
        check_closed(&p, &t).unwrap();
        signed_volume(&p, &t)
    }

    /// A solid the kernel marked as failed, as an import of a bad mesh
    /// leaves behind. No adapter call returns one; this builds it directly.
    fn failed() -> Solid {
        Solid(Manifold::make_empty(Status::NotManifold))
    }

    #[test]
    fn kernel_extrudes_a_box_exactly() {
        let s = Solid::extrude(&[rect(1.0, 2.0, 4.0, 4.0)], 5.0).unwrap();
        let (p, t) = s.to_mesh().unwrap();
        assert_eq!(t.len(), 12);
        assert_eq!(signed_volume(&p, &t), 30.0);
        assert_eq!(surface_area(&p, &t), 62.0);
        // Raw polygons: no vertex is snapped to a grid.
        let odd = 1.0 + 1.0e-11;
        let s = Solid::extrude(&[rect(0.0, 0.0, odd, 1.0)], 1.0).unwrap();
        let (p, _) = s.to_mesh().unwrap();
        assert!(p.iter().any(|v| v[0] == odd));
    }

    #[test]
    fn kernel_failed_operand_is_error() {
        let good = Solid::extrude(&[rect(0.0, 0.0, 1.0, 1.0)], 1.0).unwrap();
        // The kernel itself answers this union with success and the good
        // operand alone: the reason the adapter reads every status first.
        let raw = good.0.boolean_with_engine(&failed().0, OpType::Add, ENGINE);
        assert_eq!(raw.status(), Status::NoError);

        for result in [
            Solid::union(&[good.clone(), failed()]),
            Solid::union(&[failed(), good.clone()]),
            good.difference(&[failed()]),
            failed().difference(std::slice::from_ref(&good)),
            Solid::intersection(&[good.clone(), failed()]),
            failed().moved(&crate::tree::IDENTITY),
        ] {
            let e = result.unwrap_err();
            assert_eq!(e.kind, SolidErrorKind::Kernel, "{e}");
            assert!(e.message.contains("Not Manifold"), "{e}");
        }
        assert_eq!(failed().to_mesh().unwrap_err().kind, SolidErrorKind::Kernel);
        let e = Solid::union(&[good.clone(), good.clone(), failed()]).unwrap_err();
        assert!(e.message.contains("operand 3 of the union"), "{e}");
    }

    #[test]
    fn kernel_clockwise_contour_is_corrected() {
        let ccw = rect(0.0, 0.0, 3.0, 2.0);
        let mut cw = ccw.clone();
        cw.reverse();
        let a = Solid::extrude(std::slice::from_ref(&ccw), 4.0).unwrap();
        let b = Solid::extrude(std::slice::from_ref(&cw), 4.0).unwrap();
        assert_eq!(volume(&a), 24.0);
        assert_eq!(volume(&b), 24.0);

        // A hole given counter-clockwise is turned clockwise.
        let hole = rect(1.0, 0.5, 2.0, 1.5);
        let mut hole_cw = hole.clone();
        hole_cw.reverse();
        for h in [hole, hole_cw] {
            let s = Solid::extrude(&[ccw.clone(), h], 4.0).unwrap();
            assert_eq!(volume(&s), 20.0);
        }

        // A tube wall in `[x, r]`, both ways round: 4 segments make a square
        // tube, 10 long, outer half-diagonal 2, inner 1.
        let wall = rect(0.0, 1.0, 10.0, 2.0);
        let mut wall_back = wall.clone();
        wall_back.reverse();
        for w in [wall, wall_back] {
            let s = Solid::revolve(&[w], 4).unwrap();
            assert!((volume(&s) - 10.0 * (8.0 - 2.0)).abs() < 1e-12);
        }
    }

    #[test]
    fn kernel_revolve_follows_the_tree_frame() {
        // Profile [x, r]: a cylinder of radius 2 from x = 1 to x = 4.
        let s = Solid::revolve(&[rect(1.0, 0.0, 4.0, 2.0)], 8).unwrap();
        let (p, t) = s.to_mesh().unwrap();
        check_closed(&p, &t).unwrap();
        let xs: Vec<f64> = p.iter().map(|v| v[0]).collect();
        assert!(xs.iter().all(|x| *x == 1.0 || *x == 4.0));
        // The first column is on +Y, and the quarter points are exact.
        for want in [
            [1.0, 2.0, 0.0],
            [1.0, 0.0, 2.0],
            [4.0, -2.0, 0.0],
            [4.0, 0.0, -2.0],
        ] {
            assert!(p.contains(&want), "{want:?} missing from {p:?}");
        }
        // An octagonal prism: area 2 sqrt(2) r^2.
        let want = 2.0 * 2.0_f64.sqrt() * 4.0 * 3.0;
        assert!((signed_volume(&p, &t) - want).abs() < 1e-12);
    }

    #[test]
    fn kernel_refuses_bad_primitives() {
        let unit = rect(0.0, 0.0, 1.0, 1.0);
        for (result, kind) in [
            (Solid::extrude(&[], 1.0), SolidErrorKind::InvalidTree),
            (
                Solid::extrude(std::slice::from_ref(&unit), 0.0),
                SolidErrorKind::InvalidTree,
            ),
            (
                Solid::extrude(std::slice::from_ref(&unit), f64::NAN),
                SolidErrorKind::InvalidTree,
            ),
            (
                Solid::extrude(&[vec![[0.0, 0.0], [1.0, 0.0]]], 1.0),
                SolidErrorKind::InvalidTree,
            ),
            (
                Solid::extrude(&[vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]], 1.0),
                SolidErrorKind::InvalidTree,
            ),
            (
                Solid::revolve(std::slice::from_ref(&unit), 2),
                SolidErrorKind::InvalidTree,
            ),
            (
                Solid::revolve(&[rect(0.0, -1.0, 1.0, 1.0)], 8),
                SolidErrorKind::InvalidTree,
            ),
            (Solid::union(&[]), SolidErrorKind::InvalidTree),
            (Solid::intersection(&[]), SolidErrorKind::InvalidTree),
        ] {
            assert_eq!(result.unwrap_err().kind, kind);
        }
    }

    #[test]
    fn kernel_imports_a_mesh_and_refuses_a_bad_one() {
        let (p, t) = Solid::extrude(&[rect(0.0, 0.0, 1.0, 2.0)], 3.0)
            .unwrap()
            .to_mesh()
            .unwrap();
        let back = Solid::from_mesh(&p, &t).unwrap();
        assert_eq!(volume(&back), 6.0);

        // One triangle missing: not a manifold.
        let e = Solid::from_mesh(&p, &t[1..]).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::Kernel);
        assert!(e.message.contains("Not Manifold"), "{e}");

        // Inside out: the kernel accepts it, the adapter does not.
        let flipped: Vec<[u32; 3]> = t.iter().map(|[a, b, c]| [*a, *c, *b]).collect();
        let e = Solid::from_mesh(&p, &flipped).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::Kernel);
        assert!(e.message.contains("inside out"), "{e}");

        let e = Solid::from_mesh(&p, &[[0, 1, 99]]).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree);
        let e = Solid::from_mesh(&[[f64::NAN, 0.0, 0.0]], &[]).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree);
    }

    #[test]
    fn kernel_empty_results_are_not_errors() {
        let a = Solid::extrude(&[rect(0.0, 0.0, 1.0, 1.0)], 1.0).unwrap();
        let far = Solid::extrude(&[rect(5.0, 5.0, 6.0, 6.0)], 1.0).unwrap();
        let none = Solid::intersection(&[a.clone(), far]).unwrap();
        assert!(none.is_empty());
        assert_eq!(none.to_mesh().unwrap().1.len(), 0);
        let gone = a.difference(std::slice::from_ref(&a)).unwrap();
        assert!(gone.is_empty());
        // An empty cutter leaves the base as it was.
        assert_eq!(volume(&a.difference(&[none]).unwrap()), 1.0);
    }
}
