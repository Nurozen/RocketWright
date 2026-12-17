//! Writers: checked solids and outlines in, file contents out. No writer
//! touches the filesystem; `rw-project` writes the bytes (and assembles the
//! 3MF zip around [`threemf::threemf_model`]'s XML).
//!
//! Every writer is deterministic: the same input gives the same bytes on
//! every run and target, with no timestamps or anything else that varies.

pub mod dxf;
pub mod stl;
pub mod svg;
pub mod threemf;

use serde::{Deserialize, Serialize};

pub use dxf::dxf;
pub use stl::stl;
pub use svg::svg;
pub use threemf::threemf_model;

/// How many entities of one kind a 2D file holds on one layer (R6.1):
/// `OUTLINE` / `LWPOLYLINE` / 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityCount {
    pub layer: String,
    pub kind: String,
    pub count: u32,
}

/// A binary mesh file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshFile {
    pub bytes: Vec<u8>,
    /// Triangles written, after any merge the format's precision forced.
    pub triangles: u32,
}

/// A text file with a census of what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFile {
    pub text: String,
    /// Sorted by layer, then kind. For a 3MF model: one row per object, on
    /// layer `OBJECT`, counting its triangles.
    pub entities: Vec<EntityCount>,
}
