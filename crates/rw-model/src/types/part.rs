//! Custom parts as the evaluated model shows them (C4). A part's solid is
//! built elsewhere; the model holds the numbers that were written down when it
//! was, and says whether they are still true.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::component::Appearance;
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
    /// Bodies and faces that do not look as the component does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<PartLook>,
    pub names: PartNames,
}

/// How some bodies or faces of a built part look. A face looks as the entry
/// that names it says; else as the entry of its body; and what that leaves out,
/// or a face with no entry, as the `appearance` of the component.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct PartLook {
    /// By the names they have in `part_get`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<String>,
    /// By their lasting names, as in the mesh files. The copies a pattern made
    /// of a face are named too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<String>,
    pub look: Appearance,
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
    /// How big it was when it was last built, only while it is `pending`: for
    /// a box to stand in its place on a screen. Nothing is worked out from it,
    /// and `model_hash` leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_box: Option<PartBox>,
    /// Where `mount` puts it, for a component that has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<EvalMount>,
}

/// Corners in the part's own axes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartBox {
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub min: [f64; 3],
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub max: [f64; 3],
}

/// What a frame of the part is joined to, and where that puts the part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EvalMount {
    /// The component the part sits on.
    pub on: String,
    /// The frame there, or the lasting name of the face.
    pub at: String,
    /// True when `at` names a face.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub face: bool,
    pub status: MountStatus,
    /// Takes a point of the part to where it is before the component's own
    /// roll and its copies. Only while `status` is `current`; without it the
    /// part sits where `attach` alone puts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose: Option<PartPose>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MountStatus {
    Current,
    /// The part, the part it sits on, or the face it sits on is not worked out
    /// for what the project says now.
    Pending,
    /// The mount names what is not there.
    Invalid,
}

/// A rigid turn and move: a point `p` goes to `turn` times `p`, plus `at`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartPose {
    /// Row by row.
    pub turn: [[f64; 3]; 3],
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub at: [f64; 3],
}

impl PartPose {
    /// Not turned, its origin at `at`.
    #[must_use]
    pub fn moved(at: [f64; 3]) -> Self {
        PartPose {
            turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            at,
        }
    }

    #[must_use]
    pub fn apply(&self, p: [f64; 3]) -> [f64; 3] {
        let q = self.direction(p);
        [0, 1, 2].map(|i| q[i] + self.at[i])
    }

    /// Where a direction points then.
    #[must_use]
    pub fn direction(&self, v: [f64; 3]) -> [f64; 3] {
        // One zero: a model is compared and hashed by its text.
        self.turn
            .map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2] + 0.0)
    }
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
    /// Bodies and faces that do not look as the component does.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "by_value"
    )]
    pub looks: Vec<PartLook>,
}

/// Reads through a JSON value. `EvalShape` is told apart by a tag, for which
/// serde makes a second reader of everything in it; this keeps 12 kB of that
/// out of the WASM build.
fn by_value<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<PartLook>, D::Error> {
    serde_json::from_value(Value::deserialize(d)?).map_err(D::Error::custom)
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
            looks: r.looks,
        }
    }
}

impl PartSolid {
    /// The corners of the bounding box.
    #[must_use]
    pub fn corners(&self) -> [[f64; 3]; 8] {
        std::array::from_fn(|n| {
            [0, 1, 2].map(|k| {
                if n >> k & 1 == 0 {
                    self.min[k]
                } else {
                    self.max[k]
                }
            })
        })
    }
}

impl PlacedPart {
    /// The pose its mount gives it, if it has one that is worked out.
    #[must_use]
    pub fn mounted(&self) -> Option<&PartPose> {
        self.mount.as_ref()?.pose.as_ref()
    }

    /// The box of the part, turned as its mount turns it: from its fore end to
    /// its aft end along the component's axis. For a part with no mount that
    /// is in its own axes. `None` until the part is built.
    #[must_use]
    pub fn span(&self) -> Option<[f64; 2]> {
        let s = self.solid.as_ref()?;
        let Some(pose) = self.mounted() else {
            return Some([s.min[0], s.max[0]]);
        };
        let x = s.corners().map(|c| pose.apply(c)[0]);
        Some([
            x.into_iter().fold(f64::INFINITY, f64::min),
            x.into_iter().fold(f64::NEG_INFINITY, f64::max),
        ])
    }

    /// Length along the axis; 0 until the part is built.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.span().map_or(0.0, |[a, b]| b - a)
    }

    /// How far the part reaches from the component's axis along Y or Z: the
    /// radius of a round part, half the wider side of a centred box. 0 until
    /// it is built.
    #[must_use]
    pub fn reach(&self) -> f64 {
        let far = |c: [f64; 3]| c[1].abs().max(c[2].abs());
        self.solid.as_ref().map_or(0.0, |s| {
            let corners = s.corners().map(|c| match self.mounted() {
                Some(pose) => far(pose.apply(c)),
                None => far(c),
            });
            corners.into_iter().fold(0.0, f64::max)
        })
    }

    /// From the fore end to the centre of mass, if that is known.
    #[must_use]
    pub fn cg(&self) -> Option<f64> {
        let s = self.solid.as_ref()?;
        let x = match self.mounted() {
            Some(pose) => pose.apply(s.center)[0],
            None => s.center[0],
        };
        Some(x - self.span()?[0])
    }

    /// Where the part is for a component whose fore end is at `x_fore`, before
    /// a copy is turned and moved to its place. The one statement of how a part
    /// sits in its component: its own axis on the component's, unless its mount
    /// says otherwise.
    #[must_use]
    pub fn pose(&self, x_fore: f64) -> PartPose {
        (self.mounted().copied()).unwrap_or_else(|| {
            let own = self.solid.as_ref().map_or(0.0, |s| s.min[0]);
            PartPose::moved([x_fore - own, 0.0, 0.0])
        })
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
