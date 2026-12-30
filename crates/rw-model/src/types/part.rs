//! Custom parts as the evaluated model shows them (C4). A part's solid is
//! built elsewhere; the model holds the numbers that were written down when it
//! was, and says whether they are still true.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::eval::EvalParam;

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

/// A custom part as one component places it (`type = "part"`). In SI and the
/// part's own axes: +X aft, with the X axis on the component's axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlacedPart {
    /// The part document's id.
    pub document: String,
    /// The parameters the component gives a value of its own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, EvalParam>,
    /// Whether `solid` is there, and why not.
    pub status: PartStatus,
    /// Names the row of the part lock that is, or would be, current. Absent
    /// when the document or a value cannot be read, or the part is `cyclic`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Stated mass of one copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "mass"))]
    pub mass: Option<f64>,
    /// What was built, only when it is current. No older number is ever shown
    /// in its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solid: Option<PartSolid>,
}

/// The numbers of a built part that a rocket is worked out from: a [`PartRow`]
/// without what says who built it, so that the same numbers from another CAD
/// version are the same rocket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSolid {
    pub bodies: u32,
    #[schemars(extend("x-unit-dimension" = "volume"))]
    pub volume: f64,
    #[schemars(extend("x-unit-dimension" = "area"))]
    pub area: f64,
    /// Centre of mass at one density throughout.
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub center: [f64; 3],
    /// Inertia tensor about `center` for a density of 1 kg/m^3, in kg*m^2:
    /// xx, yy, zz, xy, xz, yz, as in the part lock.
    pub inertia: [f64; 6],
    /// Corners of the bounding box.
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub min: [f64; 3],
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub max: [f64; 3],
    /// Mate frames by the id of their feature.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub frames: BTreeMap<String, PartFrame>,
}

impl From<PartRow> for PartSolid {
    fn from(r: PartRow) -> Self {
        PartSolid {
            bodies: r.bodies,
            volume: r.volume,
            area: r.area,
            center: r.center,
            inertia: r.inertia,
            min: r.min,
            max: r.max,
            frames: r.frames,
        }
    }
}

impl PlacedPart {
    /// Length along the axis; 0 until the part is built.
    #[must_use]
    pub fn length(&self) -> f64 {
        (self.solid.as_ref()).map_or(0.0, |s| s.max[0] - s.min[0])
    }

    /// How far the part reaches from its own axis along Y or Z: the radius of
    /// a round part, half the wider side of a centred box. 0 until it is built.
    #[must_use]
    pub fn reach(&self) -> f64 {
        self.solid.as_ref().map_or(0.0, |s| {
            [s.min[1], s.min[2], s.max[1], s.max[2]]
                .into_iter()
                .fold(0.0, |a: f64, v| a.max(v.abs()))
        })
    }

    /// From the fore end to the centre of mass, if that is known.
    #[must_use]
    pub fn cg(&self) -> Option<f64> {
        self.solid.as_ref().map(|s| s.center[0] - s.min[0])
    }

    /// Where the origin of the part's own axes is for a component whose fore
    /// end is at `x_fore`, before a copy is turned and moved to its place. The
    /// one statement of how a part sits in its component.
    #[must_use]
    pub fn origin(&self, x_fore: f64) -> [f64; 3] {
        [
            x_fore - self.solid.as_ref().map_or(0.0, |s| s.min[0]),
            0.0,
            0.0,
        ]
    }

    /// Mass of one copy: as stated, or the volume at `density` (kg/m^3).
    /// `None` when neither is known.
    #[must_use]
    pub fn copy_mass(&self, density: Option<f64>) -> Option<f64> {
        self.mass
            .or_else(|| Some(self.solid.as_ref()?.volume * density?))
    }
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
