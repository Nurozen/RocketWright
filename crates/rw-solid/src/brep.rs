//! Lowering a solid tree to a B-rep program: the exact-geometry backend's
//! half that lives in pure Rust (R9.3, R9.8).
//!
//! [`lower`] takes the same tree the mesh backend evaluates, unchanged, so
//! cutters, overshoot and fuse depth are shared, and decides everything
//! about the exact surfaces here:
//! - a revolved line becomes a plane, cylinder or cone; a revolved arc a
//!   sphere, torus or surface of revolution of that arc; an extruded line a
//!   plane; an extruded arc or circle a cylinder;
//! - a sampled segment becomes one spline, fixed in the program by its fit
//!   points (alternate samples, with their parameters), its check points
//!   (the samples between) and the fit tolerance; the stations of a loft
//!   share parameters, so each side of a shaped fin is one spline face;
//! - a revolved profile that ends on the axis is ordered tip to base (R9.4);
//! - faces on the same plane or cylinder are unified after every union, so
//!   face counts do not depend on the order of operations;
//! - a tree that holds an imported mesh is refused.
//!
//! The program is a flat postfix list for a stack machine. The native shim
//! executes it and names nothing in it that is specific to one kernel, so
//! another kernel can sit behind the same bytes. No pure crate depends on
//! the shim: `rw-project` hands it [`BrepProgram::to_bytes`].

use serde::{Deserialize, Serialize};

use crate::error::SolidError;
use crate::tree::{Mat34, Node, Point2};

/// The program format this build writes. The shim refuses any other.
pub const BREP_VERSION: u32 = 1;

/// A B-rep build program.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrepProgram {
    /// [`BREP_VERSION`].
    pub version: u32,
    /// Postfix operations: each pops its operands from a stack and pushes
    /// its result. A valid program leaves exactly one solid.
    pub ops: Vec<BrepOp>,
}

/// One segment of a wire, from the end of the segment before it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrepSeg {
    /// A straight edge to `to`.
    Line { to: Point2 },
    /// A circular edge to `to` about `center`.
    Arc {
        to: Point2,
        center: Point2,
        radius: f64,
        ccw: bool,
    },
    /// One spline edge interpolated through `fit` at `params`. The shim
    /// measures the spline's distance from every point of `check` and fails
    /// with a typed error when one is further than `tol`.
    Spline {
        fit: Vec<Point2>,
        params: Vec<f64>,
        check: Vec<Point2>,
        tol: f64,
    },
}

/// One operation of a [`BrepProgram`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrepOp {
    /// Names the tree node (and its component) the following operations
    /// belong to, so a failure can name it.
    Mark {
        node: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        component: Option<String>,
    },
    /// Pushes a closed wire in the plane `frame` (`[u, v]` is
    /// `frame * (u, v, 0)`), from `start` through `segs` back to `start`.
    Wire {
        frame: Mat34,
        start: Point2,
        segs: Vec<BrepSeg>,
    },
    /// Pushes a full circle as a closed wire in the plane `frame`.
    CircleWire {
        frame: Mat34,
        center: Point2,
        r: f64,
    },
    /// Pops `holes` wires, then the outer wire under them; pushes the planar
    /// face they bound.
    Face { holes: u32 },
    /// Pops a face; pushes the solid it sweeps in a full turn about the line
    /// through `origin` along `dir`.
    Revolve { origin: [f64; 3], dir: [f64; 3] },
    /// Pops a face; pushes the prism it sweeps along `dir` (direction and
    /// length).
    Prism { dir: [f64; 3] },
    /// Pops `sections` wires (the last pushed is the last section); pushes
    /// the capped ruled solid through them.
    Loft { sections: u32 },
    /// Pops a shape; pushes it moved by the rigid transform `m`.
    Transform { m: Mat34 },
    /// Pops `operands` solids; pushes their union.
    Fuse { operands: u32 },
    /// Pops `cutters` solids, then the base under them; pushes the base with
    /// the cutters removed.
    Cut { cutters: u32 },
    /// Pops `operands` solids; pushes what they share.
    Common { operands: u32 },
    /// Pops a solid; pushes it with faces on the same surface merged.
    Unify,
}

impl BrepProgram {
    /// The program as the bytes the shim reads. The layout is fixed by a
    /// committed fixture; a change to it raises [`BREP_VERSION`].
    /// cite: n/a serialisation, no physics
    pub fn to_bytes(&self) -> Result<Vec<u8>, SolidError> {
        Err(SolidError::not_implemented("brep::BrepProgram::to_bytes"))
    }

    /// Reads a program back from [`BrepProgram::to_bytes`].
    /// cite: n/a serialisation, no physics
    pub fn from_bytes(bytes: &[u8]) -> Result<BrepProgram, SolidError> {
        let _ = bytes;
        Err(SolidError::not_implemented("brep::BrepProgram::from_bytes"))
    }
}

/// Lowers `node` to a B-rep program. `tol_mm` is the tolerance of every
/// spline fit (R9.3); lines, arcs and the surfaces they sweep are exact and
/// do not depend on it.
///
/// Errors: a tree holding an [`crate::tree::Op::Mesh`] node
/// ([`Unsupported`]); a malformed tree ([`InvalidTree`]).
///
/// [`Unsupported`]: crate::error::SolidErrorKind::Unsupported
/// [`InvalidTree`]: crate::error::SolidErrorKind::InvalidTree
/// cite: n/a mapping of typed segments to exact surfaces, no physics
pub fn lower(node: &Node, tol_mm: f64) -> Result<BrepProgram, SolidError> {
    let _ = (node, tol_mm);
    Err(SolidError::not_implemented("brep::lower"))
}
