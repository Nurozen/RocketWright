//! The faces of one of the rocket's own components: what they are called, where
//! they are, and which triangles of its mesh each one is. And what of it a
//! sketch of a custom part can project.

use rw_model::ID_PATTERN;
use rw_model::parts::LockedFace;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::parts::{PartFrameOut, PartMesh};
use crate::sketch::{PartSketchCurve, PartSketchFrame};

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
    /// Each face with a `frame` as the project keeps it once a part is mounted
    /// on it. Given to the in-page evaluation with the sources, they have a part
    /// that is only being placed there go where it will be. They hold for the
    /// component as it is: a draft that changes its shape has the part wait.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measured: Vec<LockedFace>,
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

/// Asks what of a component can be projected into a sketch. Nothing is written.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComponentOutlinesIn {
    /// The component's id. Not one that is a custom part.
    #[schemars(extend("pattern" = ID_PATTERN))]
    pub component: String,
    pub part: String,
    /// These four say which sketch, and where it lies, as in `part_sketch`. What
    /// is drawn in `sketch` is not looked at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

/// What of a component can be projected into a sketch, as it would be there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComponentOutlinesOut {
    pub component: String,
    pub part: String,
    /// The sketch's id. Of a new one: the id it would have if it were added now.
    pub feature: String,
    /// Where the sketch lies on the part. It is worked out, as with `place` in
    /// `part_sketch`.
    pub frame: PartSketchFrame,
    /// The rocket's axes in the part's: with them the mesh and the faces of
    /// `component_faces` are drawn where an outline is taken from. It is where a
    /// part is to meet the rocket, not where a component has placed it.
    pub rocket: PartFrameOut,
    /// Edges first, then flat faces, each by its name.
    pub outlines: Vec<ComponentOutline>,
    /// The edges and flat faces that have a name to refer to and cannot be seen on
    /// this plane.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<ComponentUnseen>,
}

/// An edge or a face, seen square to a sketch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComponentOutline {
    /// `edge` or `face`. With the name and the component this is the `from` of a
    /// `projected` entity: `{"edge": "bore|fore", "component": "airframe"}`.
    pub kind: String,
    pub name: String,
    pub label: String,
    /// A point on it, in the part's axes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_mm: Option<[f64; 3]>,
    /// In mm in the sketch's axes: what the sketch would have of it.
    pub curves: Vec<PartSketchCurve>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComponentUnseen {
    pub kind: String,
    pub name: String,
    pub label: String,
    /// For people.
    pub why: String,
}
