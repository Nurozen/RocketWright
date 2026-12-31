//! IF8 input and output of `part_import_body`: a STEP file of another program
//! taken into the project as a body that custom parts are made with.

use std::collections::BTreeMap;

use rw_model::ID_PATTERN;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::parts::PartBody;
use crate::tools::MutationOut;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartImportBodyIn {
    /// The STEP file: absolute, or relative to the project. It is only read.
    pub path: String,
    /// What parts call it. Without it, the file's name in lower case with `_`
    /// for whatever an id cannot have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("pattern" = ID_PATTERN))]
    pub id: Option<String>,
    /// Puts the file in the place of another one the project has under this id.
    /// The parts made with that one are then built again.
    #[serde(default)]
    pub replace: bool,
    /// Read the file and say what is in it, and write nothing.
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartImportBodyOut {
    /// What a feature names it by: `{"part": "<id>"}`.
    pub id: String,
    /// Where the project keeps the file.
    pub path: String,
    /// True when another file had this id before.
    pub replaced: bool,
    /// How many separate solids the file holds.
    pub body_count: u32,
    /// Each solid, in the order of the file; `label` is what the file calls it.
    pub bodies: Vec<PartBody>,
    /// Of all of them together.
    pub volume_mm3: f64,
    pub area_mm2: f64,
    /// Corners of the box around all of them, in the file's own axes.
    pub min_mm: [f64; 3],
    pub max_mm: [f64; 3],
    /// How many faces lie on each kind of surface: `plane`, `cylinder`, `cone`,
    /// `sphere`, `torus`, `bspline`, `other`. They stay as exact as in the file.
    pub surfaces: BTreeMap<String, u32>,
    /// What the file holds that is not in the solids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The parts that are made with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<String>,
    /// The step, the files and the rocket's checks, as every edit has them.
    #[serde(flatten)]
    pub mutation: MutationOut,
}
