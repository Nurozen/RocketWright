//! Building a part: what the session sends and what it needs back.
//!
//! Lengths here are millimetres, angles degrees, and counts and ratios plain
//! numbers, as in a part document. The session turns the answer into the SI
//! numbers of the part lock.
//!
//! # What a worker must fill in
//!
//! - [`PartSummary`], from the finished shape. All of it goes into a file
//!   people commit, so it may depend on nothing but the request and the
//!   kernel: not on what was built before, nor on time or place.
//! - [`PartBuilt::features`], one for each feature of the document, in its
//!   order. A feature that fails says why, and the part is what the others
//!   make without it.
//! - [`PartBuilt::records`], what has to be remembered of a feature to build
//!   it the same way again. Send one only for a feature that has none, or
//!   whose record no longer fits what the feature says; it is then in the
//!   document of every later request, and the row of this build is filed
//!   under the document that holds it.
//! - [`PartBuilt::meshes`], one for each body, their files in the payload.

use std::collections::BTreeMap;

use rw_model::{PartFrame, PartNames};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One part to build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildPart {
    /// Names the result: a hash of everything it depends on, the kernel's pin
    /// included. Two requests with one key have one answer, which a worker may
    /// keep.
    pub key: String,
    pub part: PartSource,
    /// The parts it is made with (`{ part = "<id>" }`), and theirs. Each comes
    /// after the parts it uses itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<PartSource>,
}

/// A part document and what its expressions come to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartSource {
    pub id: String,
    /// Its text (`rw_part::document::parse`).
    pub document: String,
    /// The number of every value in the document by the pointer
    /// `PartDoc::values` gives it. One that is missing could not be worked
    /// out: the feature it belongs to fails.
    pub values: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartBuilt {
    pub summary: PartSummary,
    pub features: Vec<FeatureReport>,
    /// By feature id. No `null` inside: a document cannot hold one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub records: BTreeMap<String, Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meshes: Vec<BodyMesh>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<PartWarning>,
}

/// The finished part in numbers, in its own axes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartSummary {
    pub bodies: u32,
    /// mm^3.
    pub volume: f64,
    /// mm^2.
    pub area: f64,
    pub center: [f64; 3],
    /// Inertia tensor about `center` at a density of one per mm^3, in mm^5:
    /// xx, yy, zz, xy, xz, yz, the last three with the tensor's minus sign.
    pub inertia: [f64; 6],
    /// Corners of the exact bounding box; zeros with no body.
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// By the id of the mate frame feature.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub frames: BTreeMap<String, PartFrame>,
    /// How many persistent names there are, and a hash of the sorted list.
    pub names: PartNames,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureReport {
    pub id: String,
    pub status: FeatureStatus,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// How long it took. Shown to people, never kept with the part.
    pub ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureStatus {
    Ok,
    /// Switched off in the document.
    Suppressed,
    Failed,
}

/// The mesh file (`rw_part::mesh`) of one body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyMesh {
    /// The body's persistent name.
    pub body: String,
    /// blake3 of the file, which names it.
    pub key: String,
    /// The length of its file in the payload.
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartWarning {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    pub message: String,
}
