//! The faces of one of the rocket's own components: what they are called, where
//! they are, and which triangles of its mesh each one is.

use rw_model::ID_PATTERN;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::parts::{PartFrameOut, PartMesh};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComponentFacesIn {
    /// The component's id. For one that is a custom part, `part_get` and
    /// `part_names` have this.
    #[schemars(extend("pattern" = ID_PATTERN))]
    pub component: String,
}

/// Lengths are mm in the rocket's axes: x aft from the nose tip. Every copy of
/// the component is there, in its place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComponentFacesOut {
    pub component: String,
    pub faces: Vec<ComponentFace>,
    /// The component's mesh, for a program that lets a person pick on it: a file
    /// like those of a custom part's bodies, whose faces have the names here.
    /// `body` is the component. Absent when it could not be made; `note` says
    /// why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<PartMesh>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComponentFace {
    /// `outer`, `bore`, `fore`; `outer.2` on the second copy. A mount says it
    /// after the component: `airframe.outer`.
    pub name: String,
    pub label: String,
    /// False: the name may come to mean another face, and nothing may refer to
    /// it.
    pub exact: bool,
    /// `plane`, `cylinder`, ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_mm2: Option<f64>,
    /// A point on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_mm: Option<[f64; 3]>,
    /// Where a part mounted on it goes. Absent for a face nothing can be mounted
    /// on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<PartFrameOut>,
    /// The mesh has it. False where the mesh does not tell it from a face beside
    /// it: it can then be named and not picked.
    pub drawn: bool,
}
