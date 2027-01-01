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
//! - [`PartBuilt::meshes`], one for each body, their files in the payload,
//!   made at [`MESH_CHORD_MM`].
//! - [`PartBuilt::bodies`] and [`PartBuilt::named`]: each body in numbers, and
//!   every face, edge and corner that has a name. The part tools list them,
//!   compare them before and after an edit, and find in them what a caller
//!   means by a label or a point.

use std::collections::BTreeMap;

use rw_model::{PartFrame, PartNames};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{BodyFile, BuiltSketch, ComponentShape};
use crate::document::RefKind;

/// How far a triangle of [`PartBuilt::meshes`] may be from the surface it
/// stands for, in mm: a tenth of what a printer shows. Where that would leave
/// the volume of a body more than 0.1 % wrong, as on a thin pin, they are
/// closer. An export that names no tolerance of its own writes these meshes.
pub const MESH_CHORD_MM: f64 = 0.02;

/// One part to build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildPart {
    /// Names the result: a hash of everything it depends on, the kernel's pin
    /// included. Two requests with one key have one answer, which a worker may
    /// keep.
    pub key: String,
    pub part: PartSource,
    #[serde(flatten)]
    pub uses: MadeWith,
}

/// What else a part is made with. A part that needs nothing but other parts is
/// `parts.into_iter().collect()`, and the parts read as a slice.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MadeWith {
    /// The parts it is made with (`{ part = "<id>" }`), and theirs. Each comes
    /// after the parts it uses itself. One that does not build whole fails the
    /// feature that names it.
    #[serde(default, rename = "uses", skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<PartSource>,
    /// The rocket's components it names, as tools or for their edges, where they
    /// sit in this part's axes. One that is missing fails the feature that names
    /// it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<ComponentShape>,
    /// The STEP files it is made with, named as the parts are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<BodyFile>,
    /// The font files its texts name, and those of the parts it is made with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<BodyFile>,
}

impl FromIterator<PartSource> for MadeWith {
    fn from_iter<T: IntoIterator<Item = PartSource>>(parts: T) -> Self {
        MadeWith {
            parts: parts.into_iter().collect(),
            ..MadeWith::default()
        }
    }
}

impl std::ops::Deref for MadeWith {
    type Target = [PartSource];

    fn deref(&self) -> &[PartSource] {
        &self.parts
    }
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
    /// In the order the kernel holds them, one for each body.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<BodyReport>,
    /// Faces, then edges, then corners, body by body.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<Named>,
}

impl PartBuilt {
    /// The warning on a part that no kernel built ([`PartBuilt::is_made_up`]).
    pub const MADE_UP: &str = "this part was not built: a stand-in made its numbers up";

    /// Whether the tests' stand-in made it. It says nothing then of what a kernel
    /// makes of the part, whatever pin the worker named.
    pub fn is_made_up(&self) -> bool {
        self.warnings.iter().any(|w| w.message == Self::MADE_UP)
    }
}

/// One body in numbers, as [`PartSummary`] has them for the whole part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BodyReport {
    /// Its persistent name.
    pub name: String,
    /// The same in words; empty when the kernel's side has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub volume: f64,
    pub area: f64,
    pub center: [f64; 3],
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// A face, an edge or a corner of a finished body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Named {
    /// [`RefKind::Face`], [`RefKind::Edge`] or [`RefKind::Vertex`].
    pub kind: RefKind,
    /// The name of the body it is on.
    pub body: String,
    /// Its persistent name.
    pub name: String,
    /// The same in words.
    pub label: String,
    /// False: the name was made from where the thing is, and may come to mean
    /// another one. Nothing may refer to it.
    pub exact: bool,
    /// `plane`, `cylinder`, `line`, `circle`, ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    /// mm^2 for a face, mm for an edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    /// A point on it, away from its rim or ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
    /// The id of the feature that made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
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
    /// What kind of failure it is, for a program: `value`, `input`,
    /// `reference_lost`, `depends`, `sketch_conflict`, `kernel`, `not_trusted`,
    /// `warning` or `unsupported`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What would make it build, when the kernel can say: the largest radius
    /// that fits, for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The references it could not find again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<LostReference>,
    /// How long it took. Shown to people, never kept with the part.
    pub ms: u32,
    /// Of a sketch the solver ran on, also when it found no solution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch: Option<Box<BuiltSketch>>,
    /// Of a thread that was built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<Box<ThreadReport>>,
}

/// A screw thread as somebody who taps, cuts or measures it needs to know it.
/// The only trace of one that is not in the shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadReport {
    /// Its name in the tables: `M6`, `1/4-20 UNC`.
    pub size: String,
    /// The largest diameter, in mm.
    pub diameter: f64,
    /// From one turn to the next, in mm.
    pub pitch: f64,
    /// Of the face it is on, in mm.
    pub length: f64,
    /// In a hole; otherwise around a rod.
    pub internal: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left_handed: bool,
    /// Whether its turns are in the shape.
    pub modelled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureStatus {
    Ok,
    /// Switched off in the document.
    Suppressed,
    Failed,
}

/// A reference that names nothing in the shape as the feature found it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LostReference {
    pub kind: RefKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// What it may have become, the likeliest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub name: String,
    pub label: String,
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

/// Measures something of a part, or between two things of it. The worker
/// builds the part when it does not have it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasurePart {
    pub part: BuildPart,
    pub a: Target,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<Target>,
}

/// What a measurement is taken of, by the name a reference would use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub kind: RefKind,
    pub name: String,
}

/// Lengths in mm, angles in degrees. What does not apply is left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    /// The shortest distance between the two; for two bodies, their clearance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<f64>,
    /// Between flat faces, straight edges, and the axes of round ones: 0 to 90.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    /// The first one's radius, when it is round: of a ring, its tube's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// The first one's length, when it is an edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    /// The first one's area, when it is a face.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    /// What the first one is round about, when it is a round face or edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<Round>,
    /// The same of the second one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_round: Option<Round>,
    /// Between the axes of two round things, or of one and a straight line:
    /// what a drawing gives for two holes, where `distance` is wall to wall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axes: Option<Axes>,
}

/// The axis of a hole, a peg or a rim.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Round {
    /// Its point halfway along the face, or the middle of the rim.
    pub at: [f64; 3],
    /// Along it, of length one. Of the two ways, always the same one.
    pub along: [f64; 3],
    /// Absent where it is not one number, as on a cone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter: Option<f64>,
}

/// How two axes lie to each other, both taken without ends.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Axes {
    /// The shortest distance between them: the spacing when they are parallel,
    /// 0 when they are one line or cross.
    pub distance: f64,
    pub parallel: bool,
}

/// Finds the face, edge, corner or body of a finished part that passes within
/// [`PICK_MM`] of a point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickPart {
    pub part: BuildPart,
    pub what: RefKind,
    pub at: [f64; 3],
}

/// How near a picked thing has to be, in mm.
pub const PICK_MM: f64 = 0.01;

/// Everything of the kind asked for that is near enough, the nearest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picked {
    pub found: Vec<Candidate>,
}

/// Writes a part for somebody else. The answer may depend on nothing but the
/// request and the kernel: two processes write the same bytes, so no time, no
/// host and no user in a STEP header.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportPart {
    pub part: BuildPart,
    pub format: PartFormat,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "as")]
pub enum PartFormat {
    /// One STEP file with every body, exact. Its product is called `product`.
    Step { product: String },
    /// A mesh file for each body, no further than `chord_mm` from the shape.
    Mesh { chord_mm: f64 },
}

/// The files are the reply's payload, one after another, `files` in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartExported {
    pub files: Vec<ExportedPart>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedPart {
    /// The body in it; absent for a file that holds them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    pub bytes: u64,
    /// How many faces of each surface type a STEP file holds.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub faces_by_surface: BTreeMap<String, u32>,
}
