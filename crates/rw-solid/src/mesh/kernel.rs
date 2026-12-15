//! The kernel adapter: the only file in the workspace that names the kernel
//! crate (`cargo xtask audit` checks the manifests; a source scan checks this
//! crate). Everything else in `rw-solid` speaks in [`Solid`], polygons and
//! [`SolidError`].
//!
//! The adapter owns the kernel's pitfalls, so no caller can forget one:
//! - It checks the kernel's status on every operand and every result. The
//!   kernel answers a boolean whose operand failed to import with success and
//!   silently drops that operand.
//! - It turns every contour counter-clockwise (holes clockwise) first. The
//!   kernel drops a clockwise contour from a cross-section and revolves a
//!   clockwise polygon into an inside-out mesh, both with a success status.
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

use manifold_rust::manifold::Manifold;

use crate::error::SolidError;
use crate::mesh::RawMesh;
use crate::tree::Mat34;

/// A closed polygon: vertices in order, the last joined to the first.
pub type Polygon = Vec<[f64; 2]>;

/// A solid held by the kernel. Opaque: no kernel type appears in this
/// crate's API.
#[derive(Clone)]
pub struct Solid(Manifold);

impl Solid {
    /// The polygons (outer boundaries counter-clockwise, holes clockwise, in
    /// `[x, r]`) revolved a full turn about +X in `segments` steps, with the
    /// first column of vertices on +Y.
    /// cite: n/a kernel adapter (surface of revolution by the kernel), no physics
    pub fn revolve(polygons: &[Polygon], segments: u32) -> Result<Solid, SolidError> {
        let _ = (polygons, segments);
        Err(SolidError::not_implemented("mesh::kernel::Solid::revolve"))
    }

    /// The polygons (in the XY plane) swept from `z = 0` to `z = height`.
    /// cite: n/a kernel adapter (linear extrusion by the kernel), no physics
    pub fn extrude(polygons: &[Polygon], height: f64) -> Result<Solid, SolidError> {
        let _ = (polygons, height);
        Err(SolidError::not_implemented("mesh::kernel::Solid::extrude"))
    }

    /// A closed, outward-wound triangle mesh taken as a solid. A mesh the
    /// kernel does not accept as a manifold is an error.
    /// cite: n/a kernel adapter (mesh import), no physics
    pub fn from_mesh(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<Solid, SolidError> {
        let _ = (positions, triangles);
        Err(SolidError::not_implemented(
            "mesh::kernel::Solid::from_mesh",
        ))
    }

    /// This solid moved by the rigid transform `m`.
    /// cite: n/a kernel adapter (rigid transform), no physics
    pub fn moved(&self, m: &Mat34) -> Result<Solid, SolidError> {
        let _ = m;
        Err(SolidError::not_implemented("mesh::kernel::Solid::moved"))
    }

    /// Everything in any of `parts`, folded left to right with the exact
    /// engine. No parts is an error.
    /// cite: n/a kernel adapter (boolean union), no physics
    pub fn union(parts: &[Solid]) -> Result<Solid, SolidError> {
        let _ = parts;
        Err(SolidError::not_implemented("mesh::kernel::Solid::union"))
    }

    /// This solid with every cutter removed, one after another, with the
    /// exact engine.
    /// cite: n/a kernel adapter (boolean difference), no physics
    pub fn difference(&self, cutters: &[Solid]) -> Result<Solid, SolidError> {
        let _ = cutters;
        Err(SolidError::not_implemented(
            "mesh::kernel::Solid::difference",
        ))
    }

    /// What all of `parts` share, folded left to right with the exact engine.
    /// No parts is an error.
    /// cite: n/a kernel adapter (boolean intersection), no physics
    pub fn intersection(parts: &[Solid]) -> Result<Solid, SolidError> {
        let _ = parts;
        Err(SolidError::not_implemented(
            "mesh::kernel::Solid::intersection",
        ))
    }

    /// The solid's triangles: f64 positions and u32 indexes, as the kernel
    /// holds them.
    /// cite: n/a kernel adapter (mesh export), no physics
    pub fn to_mesh(&self) -> Result<RawMesh, SolidError> {
        Err(SolidError::not_implemented("mesh::kernel::Solid::to_mesh"))
    }

    /// True when the solid has no triangles: a difference that removed
    /// everything, an intersection of parts that do not overlap.
    /// cite: n/a kernel adapter (query), no physics
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Solid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Solid")
            .field("triangles", &self.0.num_tri())
            .finish()
    }
}
