//! IF8 tool inputs and outputs (S:85 + D6). MCP input roots are objects, so
//! every input is a struct. Mutating tools return [`MutationOut`] (or embed
//! it), which carries the [`CheckDelta`] (I6). `dry_run` writes nothing.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use rw_check::{CheckDelta, CheckReport};
use rw_model::{Attach, Component, Diagnostic, EvaluatedModel, PatchOp};
use rw_motor::{MotorSource, ThrustCurve};
use rw_sim::RunSummary;
use rw_units::{QImpulse, QLength, QTime};

use crate::error::ApiError;
use crate::history::{ComponentMark, FileChange, HistoryStep, Revision};
use crate::render::{RenderResult, RenderScheme, View};
use crate::run::{JobInfo, Provenance, RunListEntry, RunStatus};
use crate::scene::{PictureFrom, PictureLook, SectionCut};

// ---- shared outputs --------------------------------------------------------

/// Output of every mutating tool (S:86).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MutationOut {
    /// Recorded step (`None` for dry runs and edits that change nothing, D3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[schemars(extend("pattern" = rw_model::HEX64_PATTERN))]
    pub model_hash: String,
    pub dry_run: bool,
    pub files: Vec<FileChange>,
    pub delta: CheckDelta,
    /// What the change left undone, in words: custom parts it affects that are
    /// not rebuilt yet, so that their numbers read as pending, and files that
    /// another program saved in the same moment and that are left as they are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// For a dry run that asked with `solids`: how custom parts would fit their
    /// tubes and meet what is near them. `state` is `unavailable` when there is
    /// no CAD worker to say so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solids: Option<Box<rw_check::SolidsReport>>,
    /// With `solids`: all the checks would say of the rocket then, in place of
    /// what they say now. `delta.new_diagnostics` has those of a code and a path
    /// that were not there; one that stays can have other numbers in its message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<Vec<rw_model::Diagnostic>>,
}

/// One metric compared between two runs, versions, or a run and a golden.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MetricDiffRow {
    /// Metric path (`apogee_m`, `stability.liftoff`).
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_pct: Option<f64>,
    /// Tolerance as given (`3%`, `0.3 s`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<bool>,
    /// Unit of `a`, `b`, and `delta` (`m`, `kg`, `cal`); absent for pure
    /// numbers and unknown keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// Semantic model diff keyed by component id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelDiff {
    pub a: String,
    pub b: String,
    /// Added component ids.
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<FieldChange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FieldChange {
    pub component: String,
    /// Source pointer, e.g. `/c/fins/span`.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<serde_json::Value>,
    /// SI unit of the field (`m`, `kg/m^3`) when a side is a quantity
    /// literal (`"70 mm"`); `old_si`/`new_si` are those sides in that unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_si: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_si: Option<f64>,
}

// ---- project ---------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectCreateIn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Template id from `templates/` (default `minimal`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// `[display_units]` of the new project, e.g. `length = "cm"`; entries
    /// overlay the template's own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub display_units: BTreeMap<String, String>,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRenameIn {
    /// The new name: at most 255 bytes once trimmed.
    pub name: String,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct ProjectValidateIn {
    /// Files to validate; empty = all project files.
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ValidateOut {
    pub ok: bool,
    pub files: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct FmtIn {
    /// Report only; exit 1 when a file would change.
    #[serde(default)]
    pub check: bool,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FmtOut {
    pub changed: Vec<String>,
}

/// `rw://project/files`: every source file's text (the web never reads disk).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectFiles {
    #[schemars(extend("pattern" = rw_model::HEX64_PATTERN))]
    pub model_hash: String,
    /// Project-relative path → text.
    pub files: BTreeMap<String, String>,
}

// ---- model -----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct ModelGetIn {
    /// JSON pointer into the evaluated model (`/components/3`); absent = whole model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `live` (default), `step:<n>`, `rev:<NN>`, `commit:<sha>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelGetOut {
    #[schemars(extend("pattern" = rw_model::HEX64_PATTERN))]
    pub model_hash: String,
    pub path: String,
    /// The whole model, when `path` is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<EvaluatedModel>,
    /// The selected subtree, when `path` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelPatchIn {
    #[schemars(length(min = 1))]
    pub ops: Vec<PatchOp>,
    #[serde(default)]
    pub dry_run: bool,
    /// With `dry_run`: wait until the solids are checked as they would be, and
    /// return what is found in `solids`, and in `diagnostics` all the checks
    /// would say. Every new place takes seconds, so ask
    /// where a part comes to rest and not while it moves.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solids: bool,
    /// Step title override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComponentAddIn {
    #[schemars(extend("pattern" = rw_model::ID_PATTERN))]
    pub id: String,
    pub component: Component,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComponentRemoveIn {
    pub id: String,
    /// More components to remove in the same step (one undo).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// Also remove components attached to any of them (otherwise they error).
    #[serde(default)]
    pub recursive: bool,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComponentMoveIn {
    pub id: String,
    pub attach: Attach,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckSimMode {
    Quick,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct DesignCheckIn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    /// `--set path=value` overrides (not written).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, String>,
    /// Warnings fail (D18).
    #[serde(default)]
    pub strict: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim: Option<CheckSimMode>,
    /// The id of a custom part: only its own problems and, when it is placed,
    /// the checks that involve it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Holes of `part` to look at from both ends, each the id of the feature that
    /// makes it or the name of its round face: whether anything is in the way
    /// within 5 mm of a mouth. Holes marked `keep_clear` are always looked at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<String>,
}

// ---- render ----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RenderIn {
    pub view: View,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
    /// 0..1 (3D views).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub explode: Option<f64>,
    /// Version to diff against (red/amber/green).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<RenderScheme>,
    /// Another direction than the view's, or a closer look, in the rocket's
    /// axes: x aft from the nose tip, z up. With this or any field below, and
    /// for a rocket with custom parts, the engine draws the picture itself
    /// (`backend` is `cpu`) to a file of its own under `renders/views/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<PictureFrom>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<SectionCut>,
    /// Draw only these components, by id. What sits in or on one is not drawn
    /// with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub isolate: Vec<String>,
    /// Leave these components out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide: Vec<String>,
    /// Draw these components as clear, to see what is behind them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<String>,
    /// `night` draws the rocket in the dark, lit by those of its parts
    /// that have an `emission`. Left out: `studio`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<PictureLook>,
}

// ---- library and motors ----------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LibKind {
    Component,
    Material,
    Preset,
    Motor,
    // A file in `lib/fonts/`, which a text of a custom part may name. No doc
    // comment, so that the schema stays a plain `enum`.
    Font,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct LibrarySearchIn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<LibKind>,
    /// Catalog manufacturer, as `facets.manufacturers` lists it (whole name,
    /// any case). Only built-in presets record one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    /// Component type, e.g. `body_tube`, as `facets.component_types` lists it.
    /// Matches parts only, never materials or motors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Matching items to pass over before the first one returned. Page with
    /// `total`: the list is project items, then presets, in a stable order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LibItem {
    /// Library ref, e.g. `preset:bt-55` or `lib:components/fin_can.rw.toml`.
    pub id: String,
    pub kind: LibKind,
    pub name: String,
    /// Origin and license, e.g. `openrocket-database (Apache-2.0)`.
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Source-form fields (units as strings).
    pub data: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LibrarySearchOut {
    pub items: Vec<LibItem>,
    /// Every item matching the search, before `offset` and `limit`.
    pub total: u32,
    pub facets: LibraryFacets,
}

/// The values a search can narrow by. Each facet ignores its own filter, so
/// choosing a manufacturer still lists the others.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct LibraryFacets {
    pub manufacturers: Vec<FacetCount>,
    pub component_types: Vec<FacetCount>,
}

/// One facet value and how many matching items carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FacetCount {
    pub value: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LibraryShowIn {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct MotorSearchIn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// Impulse class letter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter: Option<QLength>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_impulse: Option<QImpulse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_impulse: Option<QImpulse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MotorInfo {
    /// Motor ref usable in a config, e.g. `generic:RW_C6G`.
    pub id: String,
    pub designation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    pub class: String,
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub diameter: f64,
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub length: f64,
    #[schemars(extend("x-unit-dimension" = "impulse"))]
    pub total_impulse: f64,
    #[schemars(extend("x-unit-dimension" = "time"))]
    pub burn_time: f64,
    #[schemars(extend("x-unit-dimension" = "force"))]
    pub average_thrust: f64,
    #[schemars(extend("x-unit-dimension" = "time"))]
    pub delays: Vec<f64>,
    #[schemars(extend("x-unit-dimension" = "mass"))]
    pub total_mass: f64,
    pub source: MotorSource,
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MotorSearchOut {
    pub motors: Vec<MotorInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MotorShowIn {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MotorShowOut {
    pub info: MotorInfo,
    pub curve: ThrustCurve,
}

// ---- runs and jobs ---------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SimulateIn {
    /// Sim id (`sims/<id>.rw.toml`).
    pub sim: String,
    /// Override the sim's config.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
    /// Re-run even on a cache hit.
    #[serde(default)]
    pub force: bool,
    /// Monte Carlo sample count (large counts need approval).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mc: Option<u32>,
}

/// Returns within 100 ms: a cache hit (`Complete`, `summary` set) or a job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SimulateOut {
    pub sim: String,
    #[schemars(extend("pattern" = "^[0-9a-f]{12}$"))]
    pub run_id: String,
    pub status: RunStatus,
    pub cached: bool,
    /// Poll `job_status` or subscribe to `rw://jobs/<id>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<RunSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JobRef {
    pub job_id: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct RunListIn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim: Option<String>,
}

/// `run_delete`: one flight or visual run.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunDeleteIn {
    /// The run: <sim>/<run-id>, rw:run/<run-id>, or its full run id. A sim
    /// id or a shortened run id is refused: deleting takes an exact name.
    pub run: String,
    #[serde(default)]
    pub dry_run: bool,
}

/// `run_list` and `rw://runs/index`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunListOut {
    /// Current model hash (runs with another hash are Outdated).
    #[schemars(extend("pattern" = rw_model::HEX64_PATTERN))]
    pub model_hash: String,
    pub runs: Vec<RunListEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunDiffIn {
    /// Run ref (rw:run/<id> or `<sim>/<run-id>`).
    pub a: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<String>,
    /// Oracle golden path (`tests/oracle/case1-generic.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub golden: Option<String>,
    /// Metric key → tolerance (`apogee_m = "3%"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tol: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunDiffOut {
    pub a: String,
    pub b: String,
    /// Setup mismatches against a golden (geometry, conditions, config,
    /// sim, motor digest). Any mismatch means rows are not scored.
    pub mismatches: Vec<String>,
    pub rows: Vec<MetricDiffRow>,
    /// Flight phases in time order (rail exit, burnout, apogee, the last
    /// deployment, landing): the time, altitude, and speed of each event of
    /// the main flight on both sides (`burnout.velocity_ms`; no apogee speed,
    /// no landing altitude), so where the `a - b` gap opens is read from the
    /// tool. Compared, never gated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phases: Vec<MetricDiffRow>,
    pub pass: bool,
    /// Notes on how the rows were computed (which model the static rows of a
    /// golden diff came from, or why they are missing). Not verdicts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelDiffIn {
    pub a: String,
    pub b: String,
}

// ---- history ---------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct HistoryListIn {
    /// Filter to one thread (`cli`, `ui`, a thread id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Only steps with `seq` below this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u32>,
}

/// `history_list` and `rw://project/history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryListOut {
    pub steps: Vec<HistoryStep>,
    pub revisions: Vec<Revision>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryShowIn {
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryShowOut {
    pub step: HistoryStep,
    /// Diff against the previous step.
    pub diff: ModelDiff,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryCompareIn {
    pub a: String,
    pub b: String,
    /// Also render a visual diff (M2).
    #[serde(default)]
    pub visual: bool,
    /// Also return the per-component mass and CG rows
    /// (`mass.components.<id>.mass|cg`) and the per-component aero terms
    /// (`aero.terms.<id>.cna|cp`) in `breakdown`.
    #[serde(default)]
    pub breakdown: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CompareOut {
    pub a: String,
    pub b: String,
    pub model: ModelDiff,
    pub metrics: Vec<MetricDiffRow>,
    /// Per-component visual-diff marks on the evaluated models (removed
    /// red, changed amber, added green; unmarked components are unchanged).
    #[serde(default)]
    pub marks: Vec<ComponentMark>,
    /// With `breakdown`: one row per component and metric
    /// (`mass.components.<id>.mass`, `mass.components.<id>.cg`,
    /// `aero.terms.<id>.cna`, `aero.terms.<id>.cp`), components in `b`'s
    /// order then those only `a` has; a side without the component has no
    /// value. Which component a change came from is read from these rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breakdown: Vec<MetricDiffRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual: Option<RenderResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryTagIn {
    pub name: String,
    /// Default: the latest step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Revision number (`Rev NN`); default: one above the highest. An
    /// explicit number must exceed every existing one (e.g. continuing a
    /// numbering that started outside RocketWright).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub number: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HistoryRestoreIn {
    pub version: String,
    #[serde(default)]
    pub dry_run: bool,
    /// A person agreed to lose the custom parts, or the most of one, that the
    /// version does not have. Needed only where RocketWright cannot ask them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_delete: bool,
}

// ---- import/export ---------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportKind {
    Ork,
    Motor,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportFileIn {
    pub path: String,
    pub kind: ImportKind,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportOut {
    #[serde(flatten)]
    pub mutation: MutationOut,
    /// Imported component ids (`.ork`) or motor refs (motor file).
    pub imported: Vec<String>,
    /// Import findings: `RW-W010 import-approximated` (something the file
    /// holds that RocketWright approximated or skipped) and `RW-W103
    /// motor-substituted`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<Diagnostic>,
}

/// A file format `export_file` knows. `ork`, `rasp`, `glb` and `csv` hold
/// the whole rocket or a run; `stl` and `3mf` (one file, one object per
/// solid) hold the whole rocket, or parts when `components` is given;
/// `step` (exact solids), `dxf` and `svg` (the 1:1 outline of a flat part,
/// in millimetres) hold parts only. `step` is listed in every build; one without
/// the STEP backend answers "this build cannot write STEP".
// Variants carry no doc comments so the schema stays a plain `enum`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    #[default]
    Ork,
    Rasp,
    Glb,
    Stl,
    Csv,
    #[serde(rename = "3mf")]
    ThreeMf,
    Step,
    Dxf,
    Svg,
}

impl ExportFormat {
    /// Every format, in the order surfaces list them.
    pub const ALL: [ExportFormat; 9] = [
        ExportFormat::Ork,
        ExportFormat::Rasp,
        ExportFormat::Glb,
        ExportFormat::Stl,
        ExportFormat::Csv,
        ExportFormat::ThreeMf,
        ExportFormat::Step,
        ExportFormat::Dxf,
        ExportFormat::Svg,
    ];

    /// The wire name: `ork`, `rasp`, `glb`, `stl`, `csv`, `3mf`, `step`,
    /// `dxf`, `svg`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            ExportFormat::Ork => "ork",
            ExportFormat::Rasp => "rasp",
            ExportFormat::Glb => "glb",
            ExportFormat::Stl => "stl",
            ExportFormat::Csv => "csv",
            ExportFormat::ThreeMf => "3mf",
            ExportFormat::Step => "step",
            ExportFormat::Dxf => "dxf",
            ExportFormat::Svg => "svg",
        }
    }

    /// The format with this wire name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<ExportFormat> {
        ExportFormat::ALL.into_iter().find(|f| f.name() == name)
    }

    /// True when the format can hold selected components (`components`):
    /// `stl`, `3mf`, `step`, `dxf`, `svg`.
    #[must_use]
    pub const fn holds_parts(self) -> bool {
        matches!(
            self,
            ExportFormat::Stl
                | ExportFormat::ThreeMf
                | ExportFormat::Step
                | ExportFormat::Dxf
                | ExportFormat::Svg
        )
    }

    /// True when the format can hold the whole rocket or a run with no
    /// `components`: every format but `step`, `dxf` and `svg`.
    #[must_use]
    pub const fn holds_whole_rocket(self) -> bool {
        matches!(
            self,
            ExportFormat::Ork
                | ExportFormat::Rasp
                | ExportFormat::Glb
                | ExportFormat::Stl
                | ExportFormat::Csv
                | ExportFormat::ThreeMf
        )
    }
}

/// Which instances of a multi-instance component (a fin set) a part export
/// writes: `one` instance, or `all`, each as its own solid named `<id>-<n>`
/// from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportInstances {
    #[default]
    One,
    All,
}

/// The frame a part export's solids are written in. `print`: ready for the
/// printer, each solid resting on z = 0 and centred on the X and Y origin.
/// `design`: the rocket's body frame, untouched, so parts exported
/// separately reassemble in CAD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportPlacement {
    #[default]
    Print,
    Design,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportFileIn {
    pub format: ExportFormat,
    /// Output path, project-relative (or absolute inside the project). A part
    /// export of several solids to `stl`, `step`, `dxf` or `svg` needs a
    /// directory (existing, or ending in `/`); any export to a directory
    /// writes its file, or files, inside it. Optional only with `dry_run`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
    /// Run ref (CSV export).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Reserved for the person's own export: `rw export --allow-outside` and
    /// the app's File > Export. Refused on an agent's call.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_outside: bool,
    /// Component ids to export as parts (`stl`, `3mf`, `step`, `dxf`, `svg`),
    /// each as its own closed solid in millimetres. Empty means the whole
    /// rocket, which only `ork`, `rasp`, `glb`, `stl`, `3mf` and `csv` hold.
    /// `include_children`, `merge`, `instances`, `placement` and `bed` choose
    /// or place parts and need `components`; `tolerance`, `tab_slots`,
    /// `slot_clearance` and `min_wall` also apply to the whole rocket as
    /// `stl` or `3mf`; `dry_run` and `approved` apply to every export.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<String>,
    /// A custom part of the project (`part_list`) to export by itself, whether
    /// or not the rocket has it: `stl`, `3mf` or `step`, or `dxf` or `svg` when
    /// it is flat. It has the values of its document; with the id of one component
    /// that places it in `components`, those the component gives it. It is
    /// written where it was drawn unless `placement` is `print`. A STEP file has the part's exact surfaces,
    /// also where this build cannot write STEP for components.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// One `step` file of all the selected components, or of the whole rocket
    /// without `components`: every copy of each a solid of its own, where the
    /// rocket has it, named as in `solids` of the result. The one way to export
    /// custom parts together with what is around them; it needs the CAD worker.
    /// `include_children`, `tab_slots` and `slot_clearance` apply.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub assembly: bool,
    /// Also export the parts mounted on and inside each selected component.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_children: bool,
    /// Union the whole selection into one solid, named after the first id.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub merge: bool,
    /// Default `one`. A custom part (`part`) is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instances: Option<ExportInstances>,
    /// Default `print` for components, `design` for a custom part (`part`):
    /// where it was drawn. `print` lays each body of a custom part on the bed
    /// with the side down that is down (-Z) in the drawing, in an `stl` or a
    /// `3mf`; its `step` file is always `design`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<ExportPlacement>,
    /// Largest distance between a curved surface and its facets, e.g.
    /// `"0.01 mm"` (the default; `"0.02 mm"` for a custom part);
    /// `"0.001 mm"` to `"1 mm"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<QLength>,
    /// Cut a slot in a parent for each fin tab that enters it. Default true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_slots: Option<bool>,
    /// Clearance added to each side of a tab slot, e.g. `"0.2 mm"`; default
    /// `0`, at most `"2 mm"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_clearance: Option<QLength>,
    /// Walls, plates and fins thinner than this are reported as a warning.
    /// Default `"0.8 mm"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_wall: Option<QLength>,
    /// Printer bed `[x, y, z]`; a solid larger than it in `print` placement
    /// is reported as a warning. Default `"256 mm"` each way; for a custom part
    /// (`part`) `bed` of `[cad]` in `rocketwright.toml`, when it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bed: Option<[QLength; 3]>,
    /// Compute the export and return the full result, but write nothing.
    /// `path` may then be omitted; the result's paths are bare file names.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
    /// The `approval` of the dry run the person approved, sent back as it
    /// came. The export then writes only if the model, its files and its
    /// options are still the ones that dry run reported; otherwise it is a
    /// `conflict` error and nothing is written. Optional: without it the export writes
    /// what the current model gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<ExportApproval>,
}

/// What a dry run computed, for binding the write the person approves to
/// it: the model it read, the files it would write and the options it
/// resolved. A dry run returns it
/// as `approval`; the write sends it back as `approved`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportApproval {
    /// The evaluated model's `model_hash`.
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub model_hash: String,
    /// The bare names of the files, in the order written (`fins-1.stl`,
    /// `fins-2.stl`; `rocket.glb` for a whole-rocket export), whatever
    /// folder or file `path` names.
    pub files: Vec<String>,
    /// Opaque: a digest of the options the dry run resolved (format, parts,
    /// configuration, placement, tolerance, slots and every other option,
    /// defaults filled in). Send it back unchanged.
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub options_digest: String,
}

impl ExportFileIn {
    /// The part options this call sets, by field name, `components` first.
    /// Empty for a whole-rocket or run export, which behaves as it did
    /// before parts could be exported. `dry_run` is not a part option.
    #[must_use]
    pub fn part_options(&self) -> Vec<&'static str> {
        let set = [
            ("components", !self.components.is_empty()),
            ("part", self.part.is_some()),
            ("assembly", self.assembly),
            ("include_children", self.include_children),
            ("merge", self.merge),
            ("instances", self.instances.is_some()),
            ("placement", self.placement.is_some()),
            ("tolerance", self.tolerance.is_some()),
            ("tab_slots", self.tab_slots.is_some()),
            ("slot_clearance", self.slot_clearance.is_some()),
            ("min_wall", self.min_wall.is_some()),
            ("bed", self.bed.is_some()),
        ];
        set.into_iter()
            .filter(|(_, on)| *on)
            .map(|(n, _)| n)
            .collect()
    }
}

/// One output solid of a part export. Lengths are millimetres, the unit of
/// the file, and say so in the field name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExportedSolid {
    /// The file stem and object name: `<id>`, `<id>-<n>` for one of several
    /// instances, `<id>-part<n>` for one of a component's separate bodies,
    /// `<first-id>-merged` for a merge.
    pub name: String,
    /// The components whose material is in the solid, first selected first.
    pub component_ids: Vec<String>,
    /// The instance number, from 1, when the solid is one of several
    /// instances of its component (`fins-2` is instance 2 of `fins`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub instance: Option<u32>,
    /// How many instances the component has, when more than one: with
    /// `instances: one` the solid is one of them (`fins` is 1 of 3).
    /// Absent for a merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 2))]
    pub instance_count: Option<u32>,
    /// Bounding-box size `[x, y, z]` in millimetres.
    pub size_mm: [f64; 3],
    /// Bounding-box minimum `[x, y, z]` in the file's frame, millimetres,
    /// after any 3MF build-item offset.
    pub min_mm: [f64; 3],
    /// Bounding-box maximum, as `min_mm`.
    pub max_mm: [f64; 3],
    /// Enclosed volume in cubic millimetres.
    pub volume_mm3: f64,
    /// Connected parts. More than 1 means the solid is loose pieces.
    pub parts: u32,
    /// Triangles written (mesh formats only; absent for STEP).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triangles: Option<u64>,
    /// Cut children subtracted from the solid.
    #[serde(default)]
    pub cuts: u32,
    /// Fin-tab slots cut into the solid.
    #[serde(default)]
    pub tab_slots: u32,
    /// Faces of the exact solid (STEP only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<u32>,
    /// Faces per surface type (STEP only): `plane`, `cylinder`, `cone`,
    /// `sphere`, `torus`, `bspline`, ...
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub faces_by_surface: BTreeMap<String, u32>,
}

/// How many entities of one kind a DXF or SVG file holds on one layer
/// (`OUTLINE` / `LWPOLYLINE` / 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExportEntityCount {
    pub layer: String,
    pub kind: String,
    pub count: u32,
}

/// One file of an export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExportedFile {
    /// Where it was written, as `ExportOut.path`; a bare file name on a dry
    /// run with no `path`.
    pub path: String,
    pub bytes: u64,
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub sha256: String,
    /// The components whose material is in the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub component_ids: Vec<String>,
    /// Names of the solids the file holds (`ExportOut.solids[].name`), in
    /// file order: one, except in a 3MF file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solids: Vec<String>,
    /// DXF and SVG only: entities per layer and kind.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entities: Vec<ExportEntityCount>,
}

/// A part that was asked for, directly or as a child, and left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExportSkipped {
    pub id: String,
    /// One sentence saying why.
    pub reason: String,
}

/// The options a part export used, defaults filled in. Lengths are
/// millimetres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExportOptionsUsed {
    pub placement: ExportPlacement,
    pub tolerance_mm: f64,
    pub tab_slots: bool,
    pub slot_clearance_mm: f64,
    pub instances: ExportInstances,
    pub merge: bool,
    pub include_children: bool,
    pub min_wall_mm: f64,
    /// Printer bed `[x, y, z]`.
    pub bed_mm: [f64; 3],
    /// The solids are in one file, where the rocket has them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub assembly: bool,
}

/// Whether one format can be written for this selection by this build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExportFormatAvailability {
    pub format: ExportFormat,
    pub writable: bool,
    /// Why not, when `writable` is false ("DXF and SVG need a flat part",
    /// "this build cannot write STEP").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct ExportOut {
    /// The first file's path (the only one, unless `files` lists more).
    pub path: String,
    pub bytes: u64,
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub sha256: String,
    /// Ids of components the format could not represent and the file leaves
    /// out (`.ork` has no tank or feed parts, `.glb` no custom parts).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
    /// What the format could not hold exactly and the file carries as the
    /// nearest thing it has, one line per component (`.ork` has no wedge fin
    /// cross-section; it is written as airfoil).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approximated: Vec<String>,
    /// True when nothing was written (`dry_run`): `path`, `bytes` and
    /// `sha256` describe the file a real export would write.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
    /// Part exports: every file, in the order written. `path`, `bytes` and
    /// `sha256` above describe the first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ExportedFile>,
    /// Part exports: every output solid, with its size, bounding box, volume
    /// and connected-part count in millimetres, so the file can be trusted
    /// without opening it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solids: Vec<ExportedSolid>,
    /// Custom parts: the screw threads. One that is not `modelled` is in no
    /// file and has to be cut or tapped afterwards.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<crate::parts::PartThread>,
    /// Export warnings (`RW-W300` to `RW-W349`). A warning never blocks the
    /// export.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<Diagnostic>,
    /// Why each part in `skipped` was left out of a part export or a `.glb`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_reasons: Vec<ExportSkipped>,
    /// Part exports: the options used, defaults filled in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<ExportOptionsUsed>,
    /// Part exports: for this selection, each part format with whether it
    /// can be written and, if not, why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formats: Vec<ExportFormatAvailability>,
    /// The formats this build can write. `step` is missing from a build
    /// without the STEP backend. Reported by part exports and dry runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub writable_formats: Vec<ExportFormat>,
    /// The model, files and options this export read and wrote (or, on a
    /// dry run, would write). Send it back as `approved` to write these
    /// files from this model with these options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<ExportApproval>,
}

// ---- ThrustCurve (opt-in network) -------------------------------------------

/// Search thrustcurve.org's motor database. The only network access in
/// RocketWright, and only when the user asks for it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct ThrustcurveSearchIn {
    /// Designation or common name (`C6`, `H128W`); a leading word may name
    /// the manufacturer (`Estes C6`). A delay suffix (`C6-5`) is ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// Manufacturer name or abbreviation (`Estes`, `AeroTech`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    /// Motor diameter, e.g. `"18 mm"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter: Option<QLength>,
    /// Impulse class letter (`C`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("pattern" = "^(1/8A|1/4A|1/2A|[A-Oa-o])$"))]
    pub impulse_class: Option<String>,
    /// Most motors to return (default 20, at most 100).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
}

/// One ThrustCurve motor (SI units).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThrustcurveMotor {
    /// ThrustCurve motor id (24 hex digits); `thrustcurve_fetch` takes it.
    pub motor_id: String,
    /// Manufacturer abbreviation (`Estes`).
    pub manufacturer: String,
    /// Designation (`C6`).
    pub designation: String,
    /// Common name (`C6`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub common_name: Option<String>,
    /// Impulse class letter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impulse_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub diameter: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub length: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "impulse"))]
    pub total_impulse: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "force"))]
    pub average_thrust: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "time"))]
    pub burn_time: Option<f64>,
    /// `SU`, `reload`, or `hybrid`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motor_type: Option<String>,
    /// Delays as ThrustCurve lists them (`0,3,5,7`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delays: Option<String>,
    /// `regular`, `occasional`, or `OOP` (out of production).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub availability: Option<String>,
    /// Number of data files ThrustCurve holds for the motor.
    pub data_files: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThrustcurveSearchOut {
    pub motors: Vec<ThrustcurveMotor>,
    /// Motors matching every criterion (may exceed `motors.len()`).
    pub matches: u32,
    /// The host that answered (`www.thrustcurve.org`).
    pub host: String,
}

/// Simulator file format at ThrustCurve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThrustcurveFormat {
    /// RASP `.eng`.
    #[default]
    Eng,
    /// RockSim `.rse` (carries mass and CG per sample).
    Rse,
}

/// Download one motor's data file from thrustcurve.org into `lib/motors/`
/// (as `import_file` does with a local file), recording its sha256 and its
/// source under `rocketwright.toml [lib]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThrustcurveFetchIn {
    /// A ThrustCurve motor id (from `thrustcurve_search`), or a designation
    /// (`C6`, `Estes C6-5`) that matches exactly one motor.
    #[schemars(length(min = 1))]
    pub motor: String,
    /// Manufacturer, to narrow a designation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub format: ThrustcurveFormat,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThrustcurveFetchOut {
    #[serde(flatten)]
    pub mutation: MutationOut,
    /// Motor refs of the saved file (`lib:motors/Estes_C6.eng#C6`).
    pub imported: Vec<String>,
    /// The saved file, project-relative (`lib/motors/Estes_C6.eng`).
    pub path: String,
    pub motor: ThrustcurveMotor,
    /// What `rocketwright.toml [lib.source]` records for the file.
    pub source: rw_model::LibSource,
    /// The file's thrust curves, as the library reads them.
    pub curves: Vec<ThrustCurve>,
}

// ---- schema ----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SchemaGetIn {
    /// Registry name (`check-report`); absent = list names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SchemaGetOut {
    pub names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<serde_json::Value>,
}

// ---- the CAD worker ----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct CadDoctorIn {}

/// Whether custom parts work here: the CAD worker found, greeted and tried.
/// Every step that was reached is filled in; `error` says what stopped it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CadDoctorOut {
    pub ok: bool,
    /// The kernel source this build needs its worker made from (`<tag>@<commit>`).
    pub expected_pin: String,
    /// The worker program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    /// The worker's greeting, once accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handshake: Option<CadHandshake>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel: Option<CadKernel>,
    /// A cube of 10 mm the kernel built and measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube: Option<CadCube>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
    /// The end of what a failed worker wrote to stderr.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_stderr: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CadHandshake {
    pub protocol: u32,
    pub kernel_pin: String,
}

/// The kernel's versions, as the worker reports them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CadKernel {
    pub solidcraft: String,
    pub solidcore: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CadCube {
    pub volume_mm3: f64,
    pub expected_mm3: f64,
}

// ---- liquid (M4) -----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EngineDesignIn {
    /// Engine id (`engines/<id>.rw.toml`).
    pub engine: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EnginePerformance {
    #[schemars(extend("x-unit-dimension" = "time"))]
    pub isp_vac: f64,
    #[schemars(extend("x-unit-dimension" = "time"))]
    pub isp_sl: f64,
    #[schemars(extend("x-unit-dimension" = "velocity"))]
    pub c_star: f64,
    #[schemars(extend("x-unit-dimension" = "force"))]
    pub thrust: f64,
    #[schemars(extend("x-unit-dimension" = "mass_flow"))]
    pub mdot: f64,
    #[schemars(extend("x-unit-dimension" = "mass_flow"))]
    pub mdot_ox: f64,
    #[schemars(extend("x-unit-dimension" = "mass_flow"))]
    pub mdot_fuel: f64,
    #[schemars(extend("x-unit-dimension" = "temperature"))]
    pub chamber_temperature: f64,
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub throat_diameter: f64,
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub exit_diameter: f64,
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub chamber_diameter: f64,
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub chamber_length: f64,
    pub expansion_ratio: f64,
}

impl From<&rw_liquid::sizing::Sizing> for EnginePerformance {
    /// The headline numbers of a sizing (`isp_*` in seconds: Isp / g0).
    fn from(s: &rw_liquid::sizing::Sizing) -> Self {
        let g0 = rw_liquid::G0;
        EnginePerformance {
            isp_vac: s.isp_vac / g0,
            isp_sl: s.isp / g0,
            c_star: s.c_star,
            thrust: s.thrust,
            mdot: s.mdot,
            mdot_ox: s.mdot_ox,
            mdot_fuel: s.mdot_fuel,
            chamber_temperature: s.chamber_temperature,
            throat_diameter: s.throat_diameter,
            exit_diameter: s.exit_diameter,
            chamber_diameter: s.chamber_diameter,
            chamber_length: s.chamber_length,
            expansion_ratio: s.expansion_ratio,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EngineDesignOut {
    pub engine: String,
    /// Absent while the chamber inputs (area ratio or exit pressure, L*,
    /// contraction ratio, injector drop) are missing or the thermochemistry
    /// is unavailable. `isp_*` in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performance: Option<EnginePerformance>,
    /// Source pointers of unset inputs (`Missing inputs · N`).
    pub missing_inputs: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
    /// The full design (SI): sizing, injector, feed budget per propellant,
    /// tanks, blowdown totals, assumptions. The feed, tank, and blowdown
    /// parts are absent while feed inputs are missing (M4.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<rw_liquid::Design>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EngineSimulateIn {
    pub engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<QTime>,
}

// ---- CFD -------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CfdImportIn {
    /// A CSV file (one step) or a directory of `<prefix>_t<seconds>.csv`
    /// steps (R6.15); absolute or relative to the project.
    pub path: String,
    /// Dataset id (`[a-z0-9_-]`); default: the file prefix before `_t<s>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study: Option<String>,
    #[serde(default)]
    pub dry_run: bool,
}

/// One scalar column's range over every point of the dataset's steps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScalarRange {
    pub name: String,
    pub min: f64,
    pub max: f64,
    /// Unit from the `# rw-cfd: units=` line, as written (`Pa`, `K`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CfdDataset {
    pub id: String,
    /// Run directory under `runs/` (`cfd.<id>`).
    pub sim: String,
    /// First 12 hex of blake3 over the source files' hashes (I7); the
    /// record is `runs/<sim>/<run_id>/cfd.json`.
    #[schemars(extend("pattern" = "^[0-9a-f]{12}$"))]
    pub run_id: String,
    /// Source files, project-relative when inside the project, by time.
    pub files: Vec<String>,
    #[schemars(extend("x-unit-dimension" = "time"))]
    pub times: Vec<f64>,
    pub scalars: Vec<ScalarRange>,
    pub has_velocity: bool,
    /// Points over all steps.
    pub point_count: u64,
    /// Always `cfd` (I13).
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CfdImportOut {
    #[serde(flatten)]
    pub mutation: MutationOut,
    pub dataset: CfdDataset,
}

/// `JobInfo` is the output of `job_status` and `job_cancel`.
pub type JobStatusOut = JobInfo;
/// `history_tag` output.
pub type HistoryTagOut = Revision;
/// `design_check` output.
pub type DesignCheckOut = CheckReport;
