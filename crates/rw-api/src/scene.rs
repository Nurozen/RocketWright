//! Pictures drawn for an agent (S6, C9): what may be asked of one, and
//! [`SceneRequest`], everything a renderer has to know to draw it. The request
//! is made by the session from the project as it is; drawing it needs no
//! window, no model and no kernel, and the same request gives the same file.

use std::collections::{BTreeMap, BTreeSet};

use rw_model::SchemaTag;
use rw_model::components::appearance::Pbr;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The side a picture is taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartView {
    /// From +x, -y and +z.
    #[default]
    Iso,
    /// From +z, +y up.
    Top,
    /// From -z, +y up.
    Bottom,
    /// From -y, +z up.
    Side,
    /// From -x, +z up.
    Front,
    /// From +x, +z up.
    Rear,
}

/// Where a picture is taken from. What is left out comes from the view and
/// from what is drawn. There is no perspective: every place has one scale.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PictureFrom {
    /// The direction from the thing to the eye.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<[f64; 3]>,
    /// The direction that is up in the picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<[f64; 3]>,
    /// The point in the middle of the picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center_mm: Option<[f64; 3]>,
    /// How much the picture shows from its lower to its upper edge: a small
    /// one is a close look.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_mm: Option<f64>,
}

/// A cut through what is drawn. The side `normal` points to is taken away and
/// the cut faces are filled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SectionCut {
    pub normal: [f64; 3],
    /// A point the plane goes through; the middle when it is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub through_mm: Option<[f64; 3]>,
}

/// The light a picture is drawn in.
// The variants have no doc comments, so that the schema stays a plain `enum`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PictureLook {
    // Evenly lit, on white.
    #[default]
    Studio,
    // Dark, and lit by what of it gives off light.
    Night,
}

impl PictureLook {
    pub fn is_studio(&self) -> bool {
        *self == PictureLook::Studio
    }
}

// ---- part_render -----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartRenderIn {
    pub part: String,
    /// Left out: `iso`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<PartView>,
    /// Another direction than the view's, or a closer look, in the part's own
    /// axes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<PictureFrom>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<SectionCut>,
    /// Draw only these bodies, by name or label.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub isolate: Vec<String>,
    /// Leave these bodies out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide: Vec<String>,
    /// Draw these bodies as clear, to see what is behind them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<String>,
    /// `night` draws it in the dark, lit by its own faces and bodies with an
    /// `emission`. Left out: `studio`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<PictureLook>,
    /// Pixels; 1200 by 800 when both are left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 4096))]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 4096))]
    pub height: Option<u32>,
}

/// The MCP reply also carries the PNG as image content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartRenderOut {
    pub part: String,
    pub revision: String,
    /// PNG path (project-relative), named by what is in the picture.
    pub path: String,
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub png_sha256: String,
    pub width: u32,
    pub height: u32,
    /// Where it was taken from; `camera` takes it back, changed or not.
    pub camera: PictureFrom,
    /// The labels of the bodies drawn, or their names.
    pub bodies: Vec<String>,
    /// What in the picture is not as the part is, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

// ---- the request -----------------------------------------------------------

/// Everything a renderer has to know (C9). Lengths are millimetres, in the
/// axes of the rocket, or of the part when that is what is drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneRequest {
    pub schema: SchemaTag,
    pub width: u32,
    pub height: u32,
    pub camera: SceneCamera,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<ScenePlane>,
    pub items: Vec<SceneItem>,
    #[serde(default, skip_serializing_if = "PictureLook::is_studio")]
    pub look: PictureLook,
    #[serde(default, skip_serializing_if = "ScenePaper::is_white")]
    pub paper: ScenePaper,
}

/// What a picture is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenePaper {
    #[default]
    White,
    /// The app's own ground, as a drawing of the cut: all that is cut is of one
    /// grey with a light outline, and what is behind it is faint, so that what
    /// is marked stands out.
    Dark,
}

impl ScenePaper {
    pub fn is_white(&self) -> bool {
        *self == ScenePaper::White
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneCamera {
    /// Unit vector from what is drawn to the eye.
    pub from: [f64; 3],
    /// Unit vector at a right angle to `from`.
    pub up: [f64; 3],
    pub center: [f64; 3],
    /// What the picture shows from its lower to its upper edge.
    pub height: f64,
}

/// What is further along `normal` than `at` is cut away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScenePlane {
    /// Unit length.
    pub normal: [f64; 3],
    pub at: f64,
}

/// One mesh in one place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneItem {
    /// The body's name, or the component's id.
    pub name: String,
    /// BLAKE3 of its mesh file (`rw_part::mesh`), whoever made it.
    pub mesh: String,
    pub pose: ScenePose,
    pub look: Pbr,
    /// Faces that look unlike the rest, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub faces: BTreeMap<String, Pbr>,
    /// Of those, the ones whose line in the plane of the section is drawn in
    /// their colour too: looked at squarely, a cut wall is only that line.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub marked: BTreeSet<String>,
    pub style: SceneStyle,
}

/// A point `p` of the mesh is at `turn` times `p`, plus `at`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScenePose {
    pub turn: [[f64; 3]; 3],
    pub at: [f64; 3],
}

impl ScenePose {
    pub const HERE: ScenePose = ScenePose {
        turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        at: [0.0; 3],
    };

    #[must_use]
    pub fn apply(&self, p: [f64; 3]) -> [f64; 3] {
        let q = self.direction(p);
        [0, 1, 2].map(|i| q[i] + self.at[i])
    }

    #[must_use]
    pub fn direction(&self, v: [f64; 3]) -> [f64; 3] {
        (self.turn).map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneStyle {
    /// As it looks.
    Solid,
    /// So clear that what is behind it is seen.
    Clear,
    /// A box where a part should be that nobody has built: marked, so that it
    /// is not taken for the part.
    StandIn,
}

impl SceneRequest {
    /// What the picture is called: the same for the same request.
    #[must_use]
    pub fn name(&self) -> String {
        use sha2::{Digest, Sha256};
        let text = serde_json::to_string(self).unwrap_or_default();
        let hash = Sha256::digest(text.as_bytes());
        hash[..8].iter().map(|b| format!("{b:02x}")).collect()
    }
}
