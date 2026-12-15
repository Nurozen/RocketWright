//! One committed tree, and everything it evaluates to as bytes.
//!
//! This file is compiled twice: into `examples/wasm_eval.rs`, the wasm32
//! module that `make solid-wasm` builds, and into `tests/wasm_native.rs`,
//! which runs it natively. Both sides therefore run the same code on the
//! same JSON text, and any difference in the bytes is a difference in how
//! the target evaluates the solid layer (R4.7).

use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::tree::Node;
use rw_solid::write::stl::stl;
use serde::{Deserialize, Serialize};

/// A file of `tests/trees/`: a tree, how finely to sample it, and the name
/// its STL header carries (the file's stem).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub name: String,
    pub options: MeshOptions,
    pub tree: Node,
}

/// Bytes before the two payloads of [`run`]'s result.
pub const HEAD_LEN: usize = 16;

/// The status word of a case that evaluated and was written.
pub const STATUS_OK: u32 = 1;

/// The status word of a case that failed: the first payload is then the
/// error as text and the second is empty.
pub const STATUS_FAILED: u32 = 0;

/// Evaluates the case in `input` (the JSON text of a [`Case`]) and returns,
/// little-endian throughout:
///
/// ```text
///  0  u32  status: 1 evaluated, 0 failed
///  4  u32  length of the first payload
///  8  u32  length of the second payload
/// 12  u32  0
/// 16  first payload:  the mesh exactly as evaluated (see `mesh_bytes`),
///                     or the error text when the status is 0
///     second payload: the binary STL file the writer makes of it
/// ```
/// cite: n/a test harness encoding, no physics
pub fn run(input: &[u8]) -> Vec<u8> {
    match evaluated(input) {
        Ok((mesh, stl)) => framed(STATUS_OK, &mesh, &stl),
        Err(message) => framed(STATUS_FAILED, message.as_bytes(), &[]),
    }
}

fn evaluated(input: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let case: Case = serde_json::from_slice(input).map_err(|e| format!("not a case: {e}"))?;
    let solid = evaluate(&case.tree, &case.options).map_err(|e| e.to_string())?;
    let file = stl(&solid, &case.name).map_err(|e| e.to_string())?;
    Ok((mesh_bytes(&solid), file.bytes))
}

fn framed(status: u32, first: &[u8], second: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEAD_LEN + first.len() + second.len());
    for word in [status, len_u32(first.len()), len_u32(second.len()), 0] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(first);
    out.extend_from_slice(second);
    out
}

/// Every bit of an evaluated solid, so that two targets that agree on these
/// bytes agree on the mesh and on each measure taken from it:
///
/// ```text
///  0  u32  vertices          4  u32  triangles
///  8  u32  parts            12  u32  0
/// 16  f64  volume           24  f64  area
/// 32  f64 x 3  bbox.min     56  f64 x 3  bbox.max
/// 80  f64 x 3 per vertex, then u32 x 3 per triangle
/// ```
fn mesh_bytes(solid: &MeshSolid) -> Vec<u8> {
    let mut out = Vec::with_capacity(80 + solid.positions.len() * 24 + solid.triangles.len() * 12);
    let counts = [
        len_u32(solid.positions.len()),
        len_u32(solid.triangles.len()),
        solid.parts,
        0,
    ];
    for word in counts {
        out.extend_from_slice(&word.to_le_bytes());
    }
    let measures = [solid.volume, solid.area]
        .into_iter()
        .chain(solid.bbox.min)
        .chain(solid.bbox.max);
    for v in measures.chain(solid.positions.iter().flatten().copied()) {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for i in solid.triangles.iter().flatten() {
        out.extend_from_slice(&i.to_le_bytes());
    }
    out
}

/// A length as `u32`. Nothing here approaches 4 GiB (wasm32 cannot hold it),
/// and a length that did would read back as a truncated payload and fail the
/// comparison.
fn len_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
