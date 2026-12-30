//! Custom parts as the evaluated model shows them (C4). A part's solid is
//! built elsewhere; the model holds the numbers that were written down when it
//! was, and says whether they are still true.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One custom part at one set of values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EvalPart {
    pub status: PartStatus,
    /// Names the row that would be current: a hash of everything the part is
    /// made from. Absent when that cannot be worked out (`cyclic`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// What was built; only when it is current.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<PartRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartStatus {
    /// `row` was built from exactly what the project says now.
    Current,
    /// Something the part is made from has changed since it was last built.
    /// No older number is shown in its place.
    Pending,
    /// The part uses itself, through the parts it is made with.
    Cyclic,
}

/// What a custom part came out as: one row of the part lock. In SI units and
/// the part's own axes, rounded when written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartRow {
    /// The key of the inputs it was built from.
    pub key: String,
    /// The kernel source that built it.
    pub pin: String,
    /// Every value and outside shape that went into the key.
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
    pub bodies: u32,
    #[schemars(extend("x-unit-dimension" = "volume"))]
    pub volume: f64,
    #[schemars(extend("x-unit-dimension" = "area"))]
    pub area: f64,
    /// Centre of mass at one density throughout.
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub center: [f64; 3],
    /// Inertia tensor about `center` for a density of 1 kg/m^3, in kg*m^2:
    /// xx, yy, zz, xy, xz, yz. The last three are tensor elements, so they
    /// carry the minus sign of the products of inertia.
    pub inertia: [f64; 6],
    /// Corners of the bounding box; both zero for a part with no body.
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub min: [f64; 3],
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub max: [f64; 3],
    /// Mate frames by the id of their feature.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub frames: BTreeMap<String, PartFrame>,
    pub names: PartNames,
}

/// A mate frame. Its y axis is `z` cross `x`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartFrame {
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub origin: [f64; 3],
    pub x: [f64; 3],
    pub z: [f64; 3],
}

/// The persistent names of a part's faces, edges and corners, in short: two
/// builds with the same count and hash have the same set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartNames {
    pub count: u32,
    pub hash: String,
}
