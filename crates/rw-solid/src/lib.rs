//! The solid layer: exportable parts as closed solids.
//!
//! The data path is `rw-model` (the evaluated model), `rw-geom` (typed 2D
//! contours in metres), this crate, then `rw-project`, the only place that
//! writes a file:
//!
//! 1. [`plan::plan`] resolves a request into output solids and files. Each
//!    solid is a [`tree::Node`]: revolves, extrudes and lofts of typed
//!    contours, in millimetres, joined by booleans. A tree is plain `serde`
//!    data and holds no polygons.
//! 2. A backend evaluates each tree. [`mesh::evaluate`] samples it at the
//!    chord tolerance and returns a checked triangle mesh; [`brep::lower`]
//!    maps the same tree to exact surfaces for the STEP shim.
//! 3. A writer in [`mod@write`] turns a checked solid or an outline into file
//!    contents, without I/O.
//!
//! Rules this crate keeps:
//! - Pure (invariant I5): it builds for native and wasm32 with no
//!   filesystem, clock, randomness or threads, enforced by the root
//!   `clippy.toml`.
//! - It is the only crate that depends on the boolean kernel, and
//!   [`mesh::kernel`] is the only file that names it (`cargo xtask audit`).
//!   `rw-api` and `rw-wasm` never reach this crate.
//! - Deterministic: the same model and options give the same bytes on macOS
//!   arm64, Linux x86_64 and wasm32. Transcendental math goes through
//!   `rw_geom::det`; lengths enter a tree through [`tree::mm`] and angles
//!   through [`tree::snap_angle`].
//! - All or nothing: an export gives a complete, checked solid or a
//!   [`SolidError`] naming the node and component that failed.
#![deny(clippy::disallowed_methods, clippy::disallowed_types)]

pub mod brep;
pub mod diag;
pub mod error;
pub mod fuse;
pub mod mesh;
pub mod outline;
pub mod place;
pub mod plan;
pub mod produce;
pub mod tree;
pub mod write;

pub use error::{SolidError, SolidErrorKind};
pub use mesh::{MeshOptions, MeshSolid};
pub use place::Placement;
pub use plan::{
    BuildCaps, ExportOptions, ExportPlan, FormatAvailability, Instances, PartFormat, PartRequest,
    PlannedFile, PlannedSolid, Skipped, Topology, plan,
};
pub use tree::{Bbox, Contour2, LoftSection, Mat34, Node, Op, Point2, Region2, Seg2};
