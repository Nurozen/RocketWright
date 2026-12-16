//! The mesh backend: a solid tree in, a closed triangle mesh out.
//!
//! [`evaluate`] is the only entry point other crates need. It samples every
//! typed contour at the chord tolerance (inscribed: vertices lie on the true
//! curve), builds each leaf with the kernel, folds the booleans, and returns
//! the result only if it passes RocketWright's own check ([`check`]). There
//! is no partial result: a failure names the node and the component.
//!
//! Kernel rules (R4.2 to R4.5), all kept inside [`kernel`], the only file
//! that names the kernel crate:
//! - the status of every operand and every result is checked; a failed
//!   operand is an error, never skipped;
//! - every contour is turned counter-clockwise before the kernel sees it;
//! - the exact engine and explicit segment counts are passed on every call,
//!   because the kernel's defaults are process-global state;
//! - meshes leave the kernel as f64.
//!
//! Determinism (R4.7): every sine, cosine and arccosine here comes from
//! `rw_geom::det`, never from the platform, so a tree evaluates to the same
//! bytes natively and on wasm32.

pub mod check;
pub mod eval;
pub mod kernel;
pub mod loft;
pub mod sample;

use serde::{Deserialize, Serialize};

pub use crate::tree::Bbox;
pub use eval::evaluate;

/// Positions and triangles that have not been measured or checked yet: what
/// the kernel hands back and what a loft hands to it.
pub type RawMesh = (Vec<[f64; 3]>, Vec<[u32; 3]>);

/// How finely a tree is sampled.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MeshOptions {
    /// Chord tolerance, millimetres (R3.2): the largest distance between a
    /// true curve and the polygon that stands for it.
    pub tolerance_mm: f64,
    /// Segments in a full turn for every [`crate::tree::Op::Revolve`] about
    /// the body axis of the tree. All coaxial solids in one file share this
    /// count: that of the largest coaxial radius among them
    /// ([`crate::plan::PlannedSolid::segments`]), every operand of each
    /// tree counted, cutters included ([`eval::body_axis_radius_mm`]).
    /// At least 3.
    ///
    /// The body frame is that of the first node, from the root down, that is
    /// not an [`crate::tree::Op::Transform`]. So the placement that
    /// [`crate::plan::PlannedSolid::placed`] wraps a tree in, and any other
    /// transform at the root, never changes the triangles of a part, only
    /// where they are. Below that node a revolve is about the body axis when
    /// the transforms down to it keep the X axis where it is: none, a shift
    /// along X, a roll about X, a turn end for end.
    ///
    /// A revolve about any other axis (a vent-hole cutter, a rail button
    /// inside a union) takes `rw_geom::segments::circle_segments` of its own
    /// largest radius at `tolerance_mm`, as does a full circle in an extrude
    /// or loft. A tree that is one revolve under transforms alone (a rail
    /// button exported by itself) is about its own body axis and takes
    /// `segments`.
    pub segments: u32,
}

/// An evaluated, checked solid. Millimetres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshSolid {
    pub positions: Vec<[f64; 3]>,
    /// Vertex indexes, wound counter-clockwise seen from outside.
    pub triangles: Vec<[u32; 3]>,
    /// Signed volume of the mesh, mm^3 (positive: the check has passed).
    pub volume: f64,
    /// Surface area, mm^2.
    pub area: f64,
    pub bbox: Bbox,
    /// Connected solids, not boundary shells: a tank with a sealed cavity is
    /// one part with two shells.
    pub parts: u32,
}
