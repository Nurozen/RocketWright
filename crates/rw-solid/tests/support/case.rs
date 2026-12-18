//! One committed tree (`support/trees.rs`), and everything it evaluates to
//! as bytes: the mesh exactly as evaluated, and the binary STL file.
#![allow(dead_code)]

use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::tree::Node;
use rw_solid::write::stl::stl;
use serde_json::{Value, json};

/// A tree, how finely to sample it, and the name its STL header carries.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub name: String,
    pub options: MeshOptions,
    pub tree: Node,
}

impl Case {
    /// The JSON text of a case: an object of exactly `name`, `options` and
    /// `tree`.
    pub fn from_json(text: &str) -> Result<Case, String> {
        let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let Value::Object(mut fields) = value else {
            return Err("not an object".to_string());
        };
        let mut take = |key: &str| fields.remove(key).ok_or(format!("no `{key}`"));
        let (name, options, tree) = (take("name")?, take("options")?, take("tree")?);
        if let Some(key) = fields.keys().next() {
            return Err(format!("unknown field `{key}`"));
        }
        let field = |e: serde_json::Error| e.to_string();
        Ok(Case {
            name: serde_json::from_value(name).map_err(field)?,
            options: serde_json::from_value(options).map_err(field)?,
            tree: serde_json::from_value(tree).map_err(field)?,
        })
    }

    /// The case as JSON text, which [`Case::from_json`] reads back.
    pub fn to_json(&self) -> String {
        json!({ "name": self.name, "options": self.options, "tree": self.tree }).to_string()
    }
}

/// The case evaluated: the mesh as [`mesh_bytes`] lays it out, and the
/// binary STL file the writer makes of it. A case that does not evaluate
/// panics with its error.
pub fn outputs(case: &Case) -> (Vec<u8>, Vec<u8>) {
    let name = &case.name;
    let solid = evaluate(&case.tree, &case.options).unwrap_or_else(|e| panic!("{name}: {e}"));
    let file = stl(&solid, name).unwrap_or_else(|e| panic!("{name}: {e}"));
    (mesh_bytes(&solid), file.bytes)
}

/// Every bit of an evaluated solid, so that two builds that agree on these
/// bytes agree on the mesh and on each measure taken from it:
///
/// ```text
///  0  u32  vertices          4  u32  triangles
///  8  u32  parts            12  u32  0
/// 16  f64  volume           24  f64  area
/// 32  f64 x 3  bbox.min     56  f64 x 3  bbox.max
/// 80  f64 x 3 per vertex, then u32 x 3 per triangle
/// ```
pub fn mesh_bytes(solid: &MeshSolid) -> Vec<u8> {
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

/// A count as `u32`. Nothing here approaches 4 billion; a count that did
/// would read as `u32::MAX` and change the hash.
fn len_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
