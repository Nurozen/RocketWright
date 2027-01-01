//! IF8 inputs and outputs of the part tools: reading, editing and measuring
//! custom parts (`parts/<id>.part.toml`).
//!
//! Lengths here are millimetres, areas mm^2, volumes mm^3 and angles degrees,
//! as in a part document, and the field names say so. A *name* is the lasting
//! id of a face, edge, corner or body and means nothing to a reader; a *label*
//! says the same in words.
//!
//! What a feature holds is not in these schemas: `part_help` serves it for one
//! kind at a time, so that the tool list stays small.

use std::borrow::Cow;
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use rw_model::Diagnostic;

use crate::scene::{PictureFrom, SectionCut};
use crate::sketch::{PartSketchChange, PartSketchFrame};
use crate::tools::MutationOut;

// ---- shared ----------------------------------------------------------------

/// Where a part stands with the CAD worker that builds it.
// Variants carry no doc comments so the schema stays a plain `enum`; the
// field's description says what each means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartBuildState {
    Current,
    Pending,
    Building,
    Failed,
    Cyclic,
    Differs,
    Unreadable,
}

/// What this CAD version makes of a part whose numbers are another one's.
// Sorted by what a reader has to know first: the last one of several counts.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PartUpgradeResult {
    Agrees,
    Waiting,
    Differs,
    CannotBuild,
}

/// A part whose numbers another CAD version worked out, looked at again by this
/// one. Nothing of the part is written over by that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartUpgrade {
    /// The CAD kernel the numbers are from.
    pub built_with: String,
    /// The CAD kernel of this version.
    pub now: String,
    /// `agrees`: the same within the tolerance. `waiting`: not looked at yet;
    /// the app does so in the background, and `rw part build`. `differs`: `changes` says how, and the op
    /// `accept_rebuilt` of `part_edit` takes the new numbers. `cannot_build`:
    /// `changes` says why; the old numbers stay.
    pub result: PartUpgradeResult,
    /// Each thing that is not as it was, in words, new before old.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
}

/// How one feature came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartFeatureStatus {
    Ok,
    Suppressed,
    Failed,
    Unknown,
}

/// The finished part in numbers, in its own axes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartNumbers {
    /// How many separate bodies it has.
    pub bodies: u32,
    pub volume_mm3: f64,
    pub area_mm2: f64,
    /// Centre of volume.
    pub center_mm: [f64; 3],
    pub min_mm: [f64; 3],
    pub max_mm: [f64; 3],
}

/// One body in numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartBody {
    pub name: String,
    pub label: String,
    pub volume_mm3: f64,
    pub area_mm2: f64,
    pub center_mm: [f64; 3],
    pub min_mm: [f64; 3],
    pub max_mm: [f64; 3],
}

/// The mesh of one body: a file under `.rw/cache/parts/`, named by its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartMesh {
    pub body: String,
    /// blake3 of the file.
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub key: String,
    pub bytes: u64,
}

/// Something a reference may have meant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartCandidate {
    pub name: String,
    pub label: String,
}

/// A stored reference that names nothing in the shape any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartLostReference {
    /// `face`, `edge`, `vertex` or `body`.
    pub kind: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// What it can be pointed at instead, the likeliest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<PartCandidate>,
}

// ---- part_list -------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartListIn {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartListOut {
    pub parts: Vec<PartEntry>,
    /// The STEP files of other programs that parts can be made with
    /// (`part_import_body`), in no list of features.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<PartBodyFile>,
}

/// A body that came from a STEP file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartBodyFile {
    /// What a feature names it by: `{"part": "<id>"}`.
    pub id: String,
    pub path: String,
    pub bytes: u64,
    /// The parts that are made with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartEntry {
    /// The part's id: its file is `parts/<id>.part.toml`.
    pub id: String,
    pub name: String,
    /// The one `part_get` gives: another when the part's document or what it is
    /// built as is another. Absent for `unreadable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// `current`: built as it is now. `pending`, `building`: changed since; a
    /// worker builds it in the background. `failed`: the worker gave up on it.
    /// `cyclic`: it is made from itself. `differs`: another CAD version built
    /// it and this one makes something else of it, or cannot build it; see
    /// `upgrade`. `unreadable`: its file has errors.
    pub state: PartBuildState,
    /// Why, for `failed`, `cyclic`, `differs` and `unreadable`, and for which
    /// component when it is one that places the part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_message: Option<String>,
    pub features: u32,
    /// Absent until the part is built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbers: Option<PartNumbers>,
    /// The parts that are made with this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<String>,
    /// The components of the rocket that place it. `state` is about those too:
    /// each may give it values of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placed_by: Vec<String>,
    /// Absent for a part whose numbers are this CAD version's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<PartUpgrade>,
}

// ---- part_build ------------------------------------------------------------

/// Answered with the list, as it is afterwards.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartBuildIn {}

// ---- part_get --------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartGetIn {
    /// The part's id (see `part_list`).
    pub part: String,
    /// Only this feature, by id or name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// The short form: of each feature its status and, in `values`, the sizes
    /// that can be changed, and nothing else of what it holds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outline: bool,
    /// For a program that draws the part: when it is built and its mesh files
    /// are gone from this computer, they are made again first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub meshes: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartGetOut {
    pub part: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Identifies the part as it is now: pass it to `part_edit` as
    /// `if_revision` to edit only what was read here.
    pub revision: String,
    /// As in `part_list`.
    pub state: PartBuildState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_message: Option<String>,
    pub params: Vec<PartParam>,
    /// In the order they are built.
    pub features: Vec<PartFeature>,
    /// Looks of bodies and faces; a later one wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub appearances: Vec<Value>,
    /// Absent until the part is built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbers: Option<PartNumbers>,
    /// Each body. Empty when only the totals are known: the part was built on
    /// another machine.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<PartBody>,
    /// Mate frames by feature id, in the part's axes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub frames: BTreeMap<String, PartFrameOut>,
    /// The meshes at hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meshes: Vec<PartMesh>,
    /// For `differs`: what this CAD version makes of the part. The op
    /// `accept_rebuilt` of `part_edit` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rebuilt: Option<PartNumbers>,
    /// As in `part_list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<PartUpgrade>,
    /// What the CAD worker said of the build.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// What is wrong with the document.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartParam {
    pub name: String,
    /// As it is written: `"54 mm"`, `4`, `"= params.width / 2"`.
    pub value: Value,
    /// What it measures: `length`, `angle`, `count` or `ratio`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The value it comes to, in mm, degrees or as a plain number. Absent when
    /// it cannot be worked out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartFeature {
    pub id: String,
    pub name: String,
    /// `sketch`, `extrude`, `fillet`, ... (see `part_help`).
    pub kind: String,
    /// `unknown` when the build is not at hand on this machine.
    pub status: PartFeatureStatus,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What would make it build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<PartLostReference>,
    /// What it holds, in the form `change_feature` takes.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub fields: Map<String, Value>,
    /// What its expressions come to, by the field's pointer in `fields`
    /// (`/distance`, `/dimensions/0/value`), in mm, degrees or plain numbers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub resolved: BTreeMap<String, f64>,
    /// With `outline`: the sizes it has. Those of a sketch are its dimensions,
    /// by the name `edit_sketch` takes in `set`; those of another feature are
    /// its fields, by the name `change_feature` takes in `set`. A field at its
    /// default is left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<PartFeatureValue>,
    /// The screw thread it is, also when its turns are not in the shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<PartThread>,
    /// Of a sketch: where its axes are in the part. Absent with `outline`, and
    /// where only a build says it that is not at hand on this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<PartSketchFrame>,
}

/// A screw thread, for whoever cuts, taps or measures it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartThread {
    /// The name of the feature it is, where that is not said around it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// `M6`, `1/4-20 UNC`.
    pub size: String,
    /// The largest diameter.
    pub diameter_mm: f64,
    pub pitch_mm: f64,
    pub length_mm: f64,
    /// In a hole; otherwise around a rod.
    pub internal: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left_handed: bool,
    /// False for a cosmetic thread: the shape, and every file written of it, is
    /// smooth there, and the thread is still to be cut.
    pub modelled: bool,
}

/// One size of a feature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartFeatureValue {
    pub name: String,
    /// As it is written: `"54 mm"`, `4`, `"= params.width / 2"`.
    pub value: Value,
    /// What an expression comes to, in mm, degrees or as a plain number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<f64>,
}

/// Where a mate frame is: its origin and two of its axes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartFrameOut {
    pub origin_mm: [f64; 3],
    pub x: [f64; 3],
    pub z: [f64; 3],
}

// ---- part_names ------------------------------------------------------------

/// What `part_names` lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartNameKind {
    Face,
    Edge,
    Vertex,
    Body,
    Profile,
    Frame,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartNamesIn {
    pub part: String,
    /// Only `face`, `edge`, `vertex`, `body`, `profile` (what a sketch
    /// outlines) or `frame` (a mate frame).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<PartNameKind>,
    /// Only what this feature made, by its id or name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Only what is on this body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Only labels that contain this text, in any case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// How many to skip: `next_offset` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    /// At most this many. Default 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 1000))]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartNamesOut {
    pub part: String,
    pub revision: String,
    /// How many match, on every page together.
    pub total: u32,
    /// Absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<u32>,
    pub names: Vec<PartName>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartName {
    pub kind: PartNameKind,
    /// What a reference says: `{"<kind>": "<name>"}`. For a profile it is the
    /// sketch's id: `{"sketch": "<name>"}`.
    pub name: String,
    pub label: String,
    /// False: it can be looked at and measured, and no feature may refer to
    /// it, because the name would not survive an edit.
    pub exact: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// The id of the feature that made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// `plane`, `cylinder`, `line`, `circle`, ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_mm2: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_mm: Option<f64>,
    /// A point on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_mm: Option<[f64; 3]>,
}

// ---- part_edit -------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartEditIn {
    /// The part to edit, or with a first op `create_part` the id of a new one:
    /// lower-case letters, digits and `_`.
    pub part: String,
    /// Applied in order, all or none. An op may use what the ones before it
    /// made.
    pub ops: Vec<PartOp>,
    /// Refuse the call unless the part still has this `revision`
    /// (`part_get`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_revision: Option<String>,
    /// What the result has to be. Nothing is written when it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<PartExpect>,
    /// Build the result and report it, and write nothing.
    #[serde(default)]
    pub dry_run: bool,
    /// Write the result even when it leaves a feature in error that was not
    /// before.
    #[serde(default)]
    pub allow_errors: bool,
    /// A person agreed to lose what this call deletes: the part, or more than
    /// half of its features. Needed only where RocketWright cannot ask them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_delete: bool,
    /// What the history step is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// One change to a part. Features are named by id or by name. A length or
/// angle is written with its unit (`"54 mm"`) or as an expression
/// (`"= params.width / 2"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum PartOp {
    /// Makes the part. Has to come first.
    CreatePart {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
    },
    /// Changes the part's name or description.
    DescribePart {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
    },
    /// Deletes the part and its file. The only op of its call.
    DeletePart {},
    /// Adds a feature. It gets its id from RocketWright; `ids` of the reply
    /// says which.
    AddFeature {
        /// Left out: its kind and a number.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Put it after this feature. Left out: at the end.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        /// Put it before this feature.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
        /// Its `kind` and that kind's fields: `part_help` with the kind as the
        /// topic gives them and an example. A face, edge, corner or body is
        /// `{"face": "<name>"}`, or `{"face": "<label>"}`, or
        /// `{"face": [x, y, z]}` with a point on it in mm. Items of a sketch
        /// may have ids of your own; the reply's `ids` says what they became.
        feature: Map<String, Value>,
    },
    /// Changes some fields of a feature and leaves the others.
    ChangeFeature {
        feature: String,
        /// The fields to change, as in `add_feature`.
        set: Map<String, Value>,
    },
    /// Puts a feature elsewhere in the order. Give `after` or `before`.
    MoveFeature {
        feature: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    /// Switches a feature off, or on again with `suppressed: false`.
    SuppressFeature {
        feature: String,
        #[serde(default = "yes")]
        suppressed: bool,
    },
    /// Deletes a feature. One that uses it is then in error.
    DeleteFeature { feature: String },
    /// Gives a feature another name. What refers to it stays.
    RenameFeature { feature: String, name: String },
    /// Sets a parameter of the part. `value` is `"20 mm"`, a plain number for a
    /// count, or an expression. A name the part does not have adds one, when
    /// something in the same call uses it (`"= params.<name>"`) or `add` is
    /// true; otherwise the call is refused with the names there are.
    SetParam {
        name: String,
        // Any value: a doc comment here would make an object of it in the
        // generated TypeScript, so what it is stands above.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Value>,
        /// What it measures: `length`, `angle`, `count` or `ratio`. Needed for
        /// a new one whose value does not tell.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        /// Add it although nothing uses it yet.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        add: bool,
    },
    /// Deletes a parameter nothing uses.
    DeleteParam { name: String },
    /// Draws in a sketch: removes, then adds, then changes sizes.
    EditSketch {
        feature: String,
        /// Points, lines, circles and the other things a sketch holds
        /// (`part_help` topic `sketch`). Each may have an id of your own, which
        /// later items and ops can use.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        entities: Vec<Value>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraints: Vec<Value>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        dimensions: Vec<Value>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shapes: Vec<Value>,
        /// Ids of items to take out.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        remove: Vec<String>,
        /// New values of dimensions, by id or name.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        set: BTreeMap<String, Value>,
    },
    /// Draws a shape in a sketch, or the curves of a DXF or SVG file (import), or
    /// changes its curves: trim, split, extend, fillet, chamfer, offset, mirror,
    /// linear_pattern, circular_pattern.
    SketchTool {
        feature: String,
        /// `{"do": "trim", "of": "l3", "at": [10, 0]}`. `part_help` topic
        /// `sketch_tool` has what each takes.
        tool: Map<String, Value>,
    },
    /// Sets how bodies or faces look, and with them the copies a pattern makes
    /// of them. With `on` alone it takes their look away.
    SetAppearance {
        /// What it is for: `[{"body": "<name or label>"}, {"face": ...}]`.
        on: Vec<Value>,
        /// `color` (`"#rrggbb"`), `roughness`, `metalness`, `transmission`,
        /// `refractive_index`, `tint`, `emission`, `emission_strength`.
        #[serde(default, skip_serializing_if = "Map::is_empty")]
        look: Map<String, Value>,
    },
    /// Takes what this CAD version makes of a part whose state is `differs`.
    /// The only op of its call.
    AcceptRebuilt {},
}

fn yes() -> bool {
    true
}

/// What an edit has to come to. Leave out what does not matter.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartExpect {
    /// How many bodies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bodies: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_mm3: Option<f64>,
    /// How far off the volume may be, in percent. Default 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_within_pct: Option<f64>,
    /// The bounding box's size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_mm: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_mm: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_mm: Option<[f64; 3]>,
    /// How far off the box may be. Default 0.1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within_mm: Option<f64>,
    /// Status by feature id or name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub features: BTreeMap<String, PartFeatureStatus>,
}

/// Why nothing was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartRefusalReason {
    Op,
    Expect,
    FeatureErrors,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartRefusal {
    /// `op`: an op is wrong or names something that is not there, and nothing
    /// was built. `expect`: the result is not what the call expected.
    /// `feature_errors`: a feature that was sound would be left in error.
    pub reason: PartRefusalReason,
    /// The op at fault, from 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op: Option<u32>,
    /// One line for each thing that is wrong.
    pub messages: Vec<String>,
    /// What to do about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// What a name that is not there may have meant.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<PartCandidate>,
}

/// What became of a feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartFeatureChangeKind {
    Added,
    Changed,
    Rebuilt,
    Moved,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartFeatureChange {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// `rebuilt`: what it says is the same, and a number it uses or how it
    /// came out is not.
    pub change: PartFeatureChangeKind,
    /// Absent for one that was deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<PartFeatureStatus>,
    /// The status before, when it was another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<PartFeatureStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<PartLostReference>,
    /// The screw thread it makes, when it makes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<PartThread>,
}

/// What a size is set to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartStepValue {
    /// In mm, degrees or as a plain number. Absent for an expression that came
    /// to nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// The expression it came from, when it is one: `"= params.width / 2"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
}

/// A size a step of the history set to another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartStepSize {
    /// Of a parameter its name, of a feature the name of the field, and in a
    /// sketch that of the dimension, or its id when it has none.
    pub name: String,
    /// In a sketch, the id of the dimension or the text it is the size of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// `length`, `angle`, `count` or `ratio`.
    pub kind: String,
    pub from: PartStepValue,
    pub to: PartStepValue,
}

/// A feature a step of the history changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartStepFeature {
    pub id: String,
    pub name: String,
    /// `added`, `changed` or `deleted`: what was done to it, not what it only
    /// came out as.
    pub change: PartFeatureChangeKind,
    /// The sizes the step set to others, of a changed feature. Steps recorded
    /// before these were kept have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sizes: Vec<PartStepSize>,
}

/// What one step of the history did to one custom part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartStepRecord {
    pub part: String,
    /// Empty for a step that changed only a parameter, an order, or a look.
    pub features: Vec<PartStepFeature>,
    /// The parameters the step set to other values. What is made with one is not
    /// in `features` for that.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<PartStepSize>,
    /// The part once the step was written. Absent when it was not built then,
    /// or is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbers: Option<PartNumbers>,
    /// What the call expected of the part, as it said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<PartExpect>,
    /// Problems of the part's document that were not there before, where the
    /// step is a `part_edit`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<Diagnostic>,
}

/// A body before and after; one side is absent for a body that is new or gone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartBodyChange {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<PartBody>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<PartBody>,
}

/// The part after an edit, cut open where the edit changed it. What it changed
/// is teal, unless that is most of the part. A part that would stand in a narrow
/// column lies on its side, and of a long one there may be only the piece that
/// changed: `camera` says how it is seen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartStepPicture {
    /// PNG path (project-relative).
    pub path: String,
    pub width: u32,
    pub height: u32,
    /// The plane it is cut with. `part_render` takes it and `camera` for a
    /// larger or a closer look.
    pub section: SectionCut,
    pub camera: PictureFrom,
    /// Whether anything in it is teal: false when most of the part is new, or
    /// when what changed is not known.
    pub marked: bool,
}

/// What an edit did, or would have done: only what changed, and only problems
/// that are new. A refused edit answers with this too, `applied` false.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartEditOut {
    /// The result in a sentence. It opens with the number of bodies when that
    /// changed.
    pub summary: String,
    /// Whether the edit was written. False for a dry run, a refused edit, and
    /// one whose file another program saved in the same moment: the file is
    /// left as that program wrote it.
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<PartRefusal>,
    pub part: String,
    /// The part's revision now: the new one after a write, else the one it
    /// still has. Absent when there is no such part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// What the names a call gave to new things became: a feature's name, or
    /// `<feature id>/<your id>` for an item of a sketch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ids: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<PartFeatureChange>,
    /// What each `sketch_tool` did, in the order of the ops.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sketches: Vec<PartSketchChange>,
    /// The bodies that changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<PartBodyChange>,
    /// The part after the edit. Absent when nothing was built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbers: Option<PartNumbers>,
    /// Meshes of the result.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meshes: Vec<PartMesh>,
    /// Problems of the part's document that were not there before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<Diagnostic>,
    /// The part after the step. Absent for a dry run, a refused edit, the app's
    /// own edits, and when there is nothing to draw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual: Option<PartStepPicture>,
    /// A person has this part open with changes of their own.
    pub draft_open: bool,
    /// The step, the files and the rocket's checks, as every edit has them.
    #[serde(flatten)]
    pub mutation: MutationOut,
}

// ---- part_measure ----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartMeasureIn {
    pub part: String,
    /// What to measure, as a reference: `{"face": "<name>"}`, or its label, or
    /// a point on it (`{"edge": [x, y, z]}`, in mm). Left out: the whole part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<Value>,
    /// The distance and angle from `a` to this. Two bodies give their
    /// clearance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<Value>,
    /// A material's density in kg/m^3, for the mass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density_kg_m3: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartMeasureOut {
    pub part: String,
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<PartCandidate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<PartCandidate>,
    /// The shortest distance from `a` to `b`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_mm: Option<f64>,
    /// Between flat faces, straight edges and the axes of round ones, 0 to 90;
    /// a hole square to a flat face is at 90 to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle_deg: Option<f64>,
    /// Of `a`, when it is round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius_mm: Option<f64>,
    /// Of `a`, when it is an edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_mm: Option<f64>,
    /// Of `a`, when it is a face.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_mm2: Option<f64>,
    /// The axis of `a`, when it is a round face or edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<PartRound>,
    /// The axis of `b`, when that is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_round: Option<PartRound>,
    /// From axis to axis, as a drawing gives the spacing of two holes, or from
    /// the axis of a round thing to a straight line; `distance_mm` is from wall
    /// to wall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axes: Option<PartAxes>,
    /// The whole part, or the body `a`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbers: Option<PartNumbers>,
    /// Of `numbers`, at the density given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
}

/// The axis of a hole, a peg or a rim.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartRound {
    /// The point of it halfway along the face, or the middle of the rim.
    pub at_mm: [f64; 3],
    /// Its direction, of length one. Of the two ways, always the same one.
    pub along: [f64; 3],
    /// Absent where it is not one number, as on a cone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter_mm: Option<f64>,
}

/// How two axes lie to each other, both taken without ends.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartAxes {
    /// The shortest distance between them: the spacing when they are parallel,
    /// 0 when they are one line or cross.
    pub distance_mm: f64,
    pub parallel: bool,
}

// ---- part_help -------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartHelpIn {
    /// A kind of feature (`extrude`), an op of `part_edit` (`add_feature`), or
    /// another topic of the list. Left out: the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// Several of them in one call: `["sketch", "extrude", "hole"]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topics: Option<Vec<String>>,
    /// Adds the JSON Schema of the kind or op. It is long and says nothing
    /// that `fields` does not; it is for programs that make forms of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub schema: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct PartHelpOut {
    /// What the answer is about; absent for the list, and when several topics
    /// were asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// What it does.
    pub summary: String,
    /// The kinds of feature.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<PartHelpTopic>,
    /// The ops of `part_edit`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<PartHelpTopic>,
    /// More to ask for by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<PartHelpTopic>,
    /// One line for each field: its name, its type, limits and default, when
    /// it applies, and what it does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    /// The JSON Schema of a feature of this kind, or of the op, when asked
    /// for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
    /// How values and references are written, and what else to know; of
    /// several topics, what holds for more than one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// An op to put into `part_edit`. Names in `<...>` stand for ones
    /// `part_names` lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<Value>,
    /// One for each topic when several were asked for, in that order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<PartHelpAnswer>,
}

/// The help on one of several topics, as [`PartHelpOut`] has it of one.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct PartHelpAnswer {
    pub topic: String,
    /// What it does.
    pub summary: String,
    /// More to ask for by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<PartHelpTopic>,
    /// One line for each field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
    /// What to know of this one beside the `notes` of them all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// An op to put into `part_edit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartHelpTopic {
    pub name: String,
    pub summary: String,
}

/// One op of `part_edit`, for `part_help`.
#[derive(Debug, Clone, PartialEq)]
pub struct PartOpHelp {
    pub name: String,
    pub summary: String,
    pub schema: Value,
    pub example: Value,
}

/// A feature's name as one of several in a sentence: in quotes when it would
/// read as more than one, as `Wall tops, inside` and `Nuts and bolts` do.
#[must_use]
pub fn listed(name: &str) -> Cow<'_, str> {
    match name.contains(',') || name.contains(" and ") {
        true => format!("“{name}”").into(),
        false => name.into(),
    }
}

/// Every op, from its type, with an example each.
#[must_use]
pub fn part_op_schemas() -> Vec<PartOpHelp> {
    let schema = schemars::schema_for!(PartOp).to_value();
    let ops = schema.get("oneOf").and_then(Value::as_array);
    (ops.into_iter().flatten())
        .filter_map(|o| {
            let name = o.pointer("/properties/op/const")?.as_str()?.to_owned();
            let mut schema = o.clone();
            let summary = (schema.as_object_mut())
                .and_then(|s| s.remove("description"))
                .and_then(|d| d.as_str().map(|d| d.replace('\n', " ")))
                .unwrap_or_default();
            Some(PartOpHelp {
                example: op_example(&name),
                name,
                summary,
                schema,
            })
        })
        .collect()
}

/// An op of each name. `add_feature` has an example for each kind, in
/// `part_help` of the kind.
fn op_example(name: &str) -> Value {
    let rest = match name {
        "create_part" => {
            json!({ "name": "Camera shroud", "description": "Holds the camera on the side of the tube" })
        }
        "describe_part" => json!({ "name": "Camera shroud, left" }),
        "add_feature" => json!({
            "name": "Shell",
            "feature": {
                "kind": "extrude",
                "profiles": { "sketch": "Sketch", "pick": "material" },
                "distance": "20 mm"
            }
        }),
        "change_feature" => json!({ "feature": "Shell", "set": { "distance": "24 mm" } }),
        "move_feature" => json!({ "feature": "Shell", "after": "Sketch" }),
        "suppress_feature" => json!({ "feature": "Shell", "suppressed": true }),
        "delete_feature" => json!({ "feature": "Shell" }),
        "rename_feature" => json!({ "feature": "Shell", "name": "Outer shell" }),
        "set_param" => json!({ "name": "height", "value": "20 mm" }),
        "delete_param" => json!({ "name": "height" }),
        "edit_sketch" => json!({
            "feature": "Sketch",
            "entities": [
                { "id": "middle", "type": "point", "at": [20, 10] },
                { "id": "bore", "type": "circle", "center": "middle", "radius": 4 }
            ],
            "dimensions": [
                { "name": "Bore", "type": "diameter", "of": ["bore"], "value": "8 mm" }
            ],
            "set": { "Width": "44 mm" }
        }),
        "sketch_tool" => json!({
            "feature": "Sketch",
            "tool": { "do": "draw", "shape": "rectangle", "from": [0, 0], "to": [30, 20], "width": "30 mm" }
        }),
        "set_appearance" => json!({
            "on": [{ "body": "<a body>" }],
            "look": { "color": "#e8e4d8", "roughness": 0.6 }
        }),
        _ => json!({}),
    };
    let mut out = Map::from_iter([("op".to_owned(), Value::from(name))]);
    if let Value::Object(rest) = rest {
        out.extend(rest);
    }
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_op_has_help_and_an_example_that_reads() {
        let ops = part_op_schemas();
        assert_eq!(ops.len(), 15);
        for o in &ops {
            assert!(!o.summary.is_empty(), "{}", o.name);
            let read: PartOp = serde_json::from_value(o.example.clone())
                .unwrap_or_else(|e| panic!("{}: {e}", o.name));
            assert_eq!(serde_json::to_value(read).unwrap()["op"], o.name.as_str());
        }
    }
}
