//! Part export: selected components as closed solids in millimetres, and
//! the one place an export writes a file.
//!
//! `rw-solid` plans, evaluates and encodes without I/O; this module drives
//! it for the session and owns the order (R7.2):
//!
//! 1. [`plan_parts`] turns the call into an `rw-solid` plan: which solids,
//!    in which files, with every default filled in.
//! 2. [`targets`] decides where each file goes, so a path outside the
//!    project or a folder that is missing fails before any geometry is built.
//! 3. [`compute`] evaluates and checks every solid and produces every
//!    file's bytes. A kernel panic is caught here, per solid, and becomes an
//!    error naming the component (R4.6): the session and the sidecar live on.
//!    A merged solid is also checked for parts that only touch. Then each
//!    solid's evaluation settles the plan (`ExportPlan::settle`): its part
//!    and shell counts become the expected ones, and a part a cut lifted
//!    off the bed rests on it again, in every format alike. A DXF
//!    or SVG file is the plan's flat outline of its one solid, written
//!    after that solid is checked like any other; its writer's census
//!    becomes `files[].entities` (R5.3, R5.4, R6.1). A STEP file is the
//!    exact solid of the same tree, built, checked against the plan's
//!    expected counts, measured, written and read back by
//!    [`step_dispatch`] (R9.1, R9.6, R9.7); its faces per surface type and
//!    exact box and volume describe the solid. Last come the warnings
//!    (R6.2, `rw_solid::diag::export_warnings`): thin wall, too big, loose
//!    parts, a shaped fin drawn flat, a sealed cavity, and for STEP a
//!    volume past R3.4's bound of the mesh's (`RW-W305`). They are reported
//!    beside the files and never stop the export (R6.4); a STEP volume past
//!    that bound by more than 1% of the part is not a warning but an error
//!    (`rw_solid::diag::step_volume`).
//! 4. [`deliver`] writes, and only now: every byte exists before the first
//!    write, a dry run stops short of it, and a write that fails part-way
//!    says which files are already on disk.
//!
//! The whole rocket as STL or 3MF ([`export_rocket`], R7.5) takes all four
//! steps with a plan of every component. The other whole-rocket and run
//! exports (`ork`, `rasp`, `glb`, `csv`) make their bytes in
//! `session/interop_cmd.rs` and share steps 2 and 4.

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use rw_api::{
    ApiError, ApiErrorCode, ExportApproval, ExportEntityCount, ExportFileIn, ExportFormat,
    ExportFormatAvailability, ExportInstances, ExportOptionsUsed, ExportOut, ExportPlacement,
    ExportSkipped, ExportedFile, ExportedSolid,
};
use rw_model::source::DocKind;
use rw_model::{EvalShape, EvaluatedModel, Severity};
use rw_solid::{
    BuildCaps, ExportPlan, Instances, MeshOptions, MeshSolid, PartFormat, PartRequest, Placement,
    PlannedSolid, SolidError, SolidErrorKind,
};
use rw_units::QLength;

use crate::fsutil;
use crate::layout::{self, sha256_hex};
use crate::step_dispatch;

/// True when this build links the STEP kernel (R9.9): the one place the
/// session learns it.
pub(crate) const STEP_BACKEND: bool = step_dispatch::BACKEND;

/// The stable answer to a STEP export from a build without the backend
/// (R5.6). Surfaces match on this text.
pub(crate) const STEP_UNAVAILABLE: &str = "this build cannot write STEP";

/// True when this build writes parts in `format`. A part format joins here
/// when its writer is wired in; until then it answers "not available yet".
/// STEP is written only by a build with the backend ([`STEP_BACKEND`]);
/// without it the answer is [`STEP_UNAVAILABLE`]. DXF and SVG take flat
/// parts only; the plan refuses any other (R5.5).
pub(crate) const fn writes_parts(format: ExportFormat) -> bool {
    match format {
        ExportFormat::Stl | ExportFormat::ThreeMf | ExportFormat::Dxf | ExportFormat::Svg => true,
        ExportFormat::Step => STEP_BACKEND,
        _ => false,
    }
}

/// True for the 1:1 cutting outline formats (R5.3, R5.4).
const fn is_outline(format: ExportFormat) -> bool {
    matches!(format, ExportFormat::Dxf | ExportFormat::Svg)
}

/// The hint of a DXF or SVG export refused for a part that is not flat
/// (R5.5): the kinds that are, as the model spells them.
fn flat_kinds_hint() -> String {
    let kinds: Vec<&str> = rw_solid::outline::FLAT_KINDS
        .iter()
        .map(|k| k.name())
        .collect();
    format!(
        "DXF and SVG take flat parts: {}; export the others as stl or 3mf",
        kinds.join(", ")
    )
}

/// The bytes before an STL file's first triangle: the header and the
/// triangle count.
const STL_HEAD: usize = rw_solid::write::stl::HEADER_LEN + 4;

/// One file of an export, computed and not yet written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileBytes {
    /// The bare file name (`fins.stl`), used when the call names a folder or
    /// no path at all.
    pub name: String,
    pub bytes: Vec<u8>,
}

/// An export with every byte computed and nothing written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Computed {
    /// What the call reports. [`deliver`] fills in the paths, the first
    /// file's size and hash, and `dry_run`.
    pub out: ExportOut,
    /// The files, in the order written: one per entry of `out.files`, or the
    /// single file of a whole-rocket export, which lists none.
    pub files: Vec<FileBytes>,
}

/// Where one file goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    /// `None` on a dry run that gave no path.
    abs: Option<PathBuf>,
    /// The path the result reports: project-relative when inside the
    /// project, a bare file name when the call gave no path.
    shown: String,
    /// The path as the caller wrote it, for an I/O error.
    what: String,
    /// How to judge the destination again right before the write; `None`
    /// with no path.
    again: Option<Again>,
}

/// What a [`Target`] was judged from, to judge it again at the write: the
/// build runs without the session lock, and a folder on the way may have
/// been replaced (by a link into the project, say) meanwhile.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Again {
    root: PathBuf,
    /// The path as given, joined to the folder when it named one.
    path: PathBuf,
    allow_outside: bool,
    /// The nearest folder on the way that existed when the target was
    /// judged (the file's own folder, when it existed), and its identity.
    /// A folder the write creates is bound to it: replaced, it may hold
    /// the same path below it to someone else's file.
    anchor: Option<(PathBuf, (u64, u64))>,
}

fn err(code: ApiErrorCode, message: impl Into<String>) -> ApiError {
    ApiError {
        outcome: None,
        code,
        message: message.into(),
        hint: None,
        diagnostics: Vec::new(),
    }
}

fn with_hint(mut e: ApiError, hint: impl Into<String>) -> ApiError {
    e.hint = Some(hint.into());
    e
}

/// "`<format>` export is not available yet": the format is in the contract
/// and its writer has not landed.
pub(crate) fn not_available_yet(what: &str) -> ApiError {
    with_hint(
        err(
            ApiErrorCode::NotImplemented,
            format!("{what} is not available yet"),
        ),
        "parts export as stl or 3mf (flat parts also as dxf or svg); the whole rocket exports as ork, glb, stl or 3mf",
    )
}

/// A length option in SI metres. The same rule as every other quantity a
/// tool takes (`quantity` in `session/runs_cmd.rs`): a literal with a unit,
/// never an expression. Its range is checked by the plan.
fn length(q: &QLength, what: &str) -> Result<f64, ApiError> {
    match q.literal() {
        Ok(Some(v)) => Ok(v.value),
        Ok(None) => Err(err(
            ApiErrorCode::InvalidInput,
            format!("`{what}` must be a literal quantity, not an expression"),
        )),
        Err(e) => Err(err(ApiErrorCode::InvalidInput, format!("`{what}`: {e}"))),
    }
}

pub(crate) fn optional_length(q: Option<&QLength>, what: &str) -> Result<Option<f64>, ApiError> {
    q.map(|q| length(q, what)).transpose()
}

fn part_format(format: ExportFormat) -> Option<PartFormat> {
    Some(match format {
        ExportFormat::Stl => PartFormat::Stl,
        ExportFormat::ThreeMf => PartFormat::ThreeMf,
        ExportFormat::Step => PartFormat::Step,
        ExportFormat::Dxf => PartFormat::Dxf,
        ExportFormat::Svg => PartFormat::Svg,
        ExportFormat::Ork | ExportFormat::Rasp | ExportFormat::Glb | ExportFormat::Csv => {
            return None;
        }
    })
}

const fn api_format(format: PartFormat) -> ExportFormat {
    match format {
        PartFormat::Stl => ExportFormat::Stl,
        PartFormat::ThreeMf => ExportFormat::ThreeMf,
        PartFormat::Step => ExportFormat::Step,
        PartFormat::Dxf => ExportFormat::Dxf,
        PartFormat::Svg => ExportFormat::Svg,
    }
}

/// The plan's request for a tool call: the same options, lengths in metres.
fn part_request(i: &ExportFileIn) -> Result<PartRequest, ApiError> {
    let Some(format) = part_format(i.format) else {
        return Err(err(
            ApiErrorCode::InvalidInput,
            format!(
                "`components` does not apply to {}, which holds the whole rocket",
                i.format.name()
            ),
        ));
    };
    let bed = match &i.bed {
        None => None,
        Some([x, y, z]) => Some([length(x, "bed")?, length(y, "bed")?, length(z, "bed")?]),
    };
    Ok(PartRequest {
        components: i.components.clone(),
        format,
        include_children: i.include_children,
        merge: i.merge,
        instances: match i.instances.unwrap_or_default() {
            ExportInstances::One => Instances::One,
            ExportInstances::All => Instances::All,
        },
        placement: i.placement.map(|p| match p {
            ExportPlacement::Print => Placement::Print,
            ExportPlacement::Design => Placement::Design,
        }),
        tolerance: optional_length(i.tolerance.as_ref(), "tolerance")?,
        tab_slots: i.tab_slots,
        slot_clearance: optional_length(i.slot_clearance.as_ref(), "slot_clearance")?,
        min_wall: optional_length(i.min_wall.as_ref(), "min_wall")?,
        bed,
    })
}

/// A solid-layer error as the tool's error (R6.3). A request the caller can
/// fix is `invalid_input` or `not_found`; a solid that could not be built or
/// failed its check is `internal`, names the component, and says that
/// nothing was written.
pub(crate) fn api_error(e: &SolidError) -> ApiError {
    let id = e.component.as_deref();
    let named = |text: &str| match id {
        Some(id) => format!("`{id}`: {text}"),
        None => text.to_string(),
    };
    match e.kind {
        SolidErrorKind::UnknownComponent => with_hint(
            err(
                ApiErrorCode::NotFound,
                match id {
                    Some(id) => format!("no component `{id}`"),
                    None => e.message.clone(),
                },
            ),
            "see model_get for the component ids",
        ),
        SolidErrorKind::NotExportable => with_hint(
            err(
                ApiErrorCode::InvalidInput,
                match id {
                    Some(id) => format!("`{id}` cannot be exported: {}", e.message),
                    None => e.message.clone(),
                },
            ),
            // One hint for both ways a cut can leave no part: the cut has
            // no solid of its own, or it takes all of the part.
            if e.in_cut() {
                "give the cut a length and a diameter if it has none, move or shrink it if it \
                 takes the whole part, or delete it: a part is never exported without its cuts"
            } else {
                "export a component that has a solid of its own (see model_get)"
            },
        ),
        // A shape the format or the model has no answer for: the message says
        // what to change, so it is the caller's to fix, not a fault to report.
        SolidErrorKind::Unsupported => err(ApiErrorCode::InvalidInput, named(&e.message)),
        SolidErrorKind::ZeroThickness => with_hint(
            err(
                ApiErrorCode::InvalidInput,
                match id {
                    Some(id) => format!("`{id}` cannot be exported: {}", e.message),
                    None => e.message.clone(),
                },
            ),
            "move or resize the cut so it stays clear of that surface or breaks through it",
        ),
        SolidErrorKind::InvalidRequest | SolidErrorKind::WrongFormat => {
            err(ApiErrorCode::InvalidInput, named(&e.message))
        }
        // The message names the two parts itself.
        SolidErrorKind::NoSharedVolume => with_hint(
            err(ApiErrorCode::InvalidInput, named(&e.message)),
            "export them without merge, as one part each; a merge fuses fins, lugs, buttons and inner parts that fit a bore into their parent, but other parts that only touch, such as a nose shoulder inside the next tube, cannot be joined",
        ),
        SolidErrorKind::StepUnavailable => with_hint(
            err(ApiErrorCode::InvalidInput, STEP_UNAVAILABLE),
            "export stl or 3mf instead; STEP needs a RocketWright build with the STEP backend",
        ),
        SolidErrorKind::NotImplemented | SolidErrorKind::FormatUnavailable => with_hint(
            err(ApiErrorCode::NotImplemented, named(&e.message)),
            "parts export as stl or 3mf; see model_get for the component ids",
        ),
        SolidErrorKind::InvalidTree
        | SolidErrorKind::Kernel
        | SolidErrorKind::KernelPanic
        | SolidErrorKind::CheckFailed
        | SolidErrorKind::Brep => {
            let subject = match (id, e.node.as_deref()) {
                (Some(id), Some(node)) if node != id => format!("`{id}` (node {node})"),
                (Some(id), _) => format!("`{id}`"),
                (None, Some(node)) => format!("node {node}"),
                (None, None) => "the solid".to_string(),
            };
            with_hint(
                err(
                    ApiErrorCode::Internal,
                    format!(
                        "could not build {subject}: {}; nothing was written",
                        e.message
                    ),
                ),
                "the model is unchanged; try another tolerance, and report this with the project if it persists",
            )
        }
    }
}

/// The plan for a part export: its solids, files, filled options and what
/// was skipped. `step` says whether this build has the STEP backend.
///
/// The model is checked first: an evaluation error in anything the
/// selection is built from refuses the export, its dry run and its preview
/// with the model's own diagnostics, before a producer can fail on the
/// stand-in value with an error of its own. The plan is checked again for
/// what it brought (children, skipped parts) and for file names that are
/// not plain names.
pub(crate) fn plan_parts(
    model: &EvaluatedModel,
    i: &ExportFileIn,
    step: bool,
) -> Result<ExportPlan, ApiError> {
    let request = part_request(i)?;
    let mut asked: Vec<&str> = i.components.iter().map(String::as_str).collect();
    if i.include_children {
        // The children the plan brings, as the plan finds them.
        for id in &i.components {
            if let Some(c) = model.components.iter().find(|c| &c.id == id) {
                asked.extend(
                    rw_solid::plan::children_of(model, c)
                        .into_iter()
                        .map(|c| c.id.as_str()),
                );
            }
        }
    }
    let slots = i.tab_slots.unwrap_or(true);
    refuse_model_errors(model, Scope::Parts { ids: &asked, slots })?;
    let plan = rw_solid::plan(model, &request, BuildCaps { step }).map_err(|e| {
        let mut out = api_error(&e);
        if e.kind == SolidErrorKind::UnknownComponent {
            let ids: Vec<&str> = model
                .components
                .iter()
                .filter(|c| !c.cut)
                .map(|c| c.id.as_str())
                .collect();
            out.hint = Some(format!("components: {}", ids.join(", ")));
        }
        // The one other way out of a custom part, in the format asked for.
        let custom = model.components.iter().find_map(|c| match &c.shape {
            EvalShape::Part(p) if e.component.as_ref() == Some(&c.id) => Some(&p.document),
            _ => None,
        });
        if let Some(part) = custom
            && e.kind == SolidErrorKind::NotExportable
        {
            out.hint = Some(format!(
                "leave it out of `components` and export it in a call of its own with \
                 `part`: \"{part}\" (`rw export {} <path> --part {part}`)",
                i.format.name()
            ));
        }
        // A part that is not flat, or a merge, asked of an outline format:
        // name the kinds that are flat (R5.5).
        if e.kind == SolidErrorKind::WrongFormat && is_outline(i.format) {
            out.hint = Some(flat_kinds_hint());
        }
        out
    })?;
    refuse_model_errors(
        model,
        Scope::Parts {
            ids: &planned_ids(&plan),
            slots,
        },
    )?;
    plain_file_names(&plan)?;
    Ok(plan)
}

/// Every id a plan holds: its solids' components and what it skipped.
fn planned_ids(plan: &ExportPlan) -> Vec<&str> {
    plan.solids
        .iter()
        .flat_map(|s| s.component_ids.iter().map(String::as_str))
        .chain(plan.skipped.iter().map(|s| s.id.as_str()))
        .collect()
}

/// What a diagnostic of the model reaches, for the model check
/// ([`refuse_model_errors`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Reach<'a> {
    /// The components its path may point into. A pointer spells a dotted
    /// id (`ring.aft`) as `/c/ring/aft/...`, so a path can fit more than
    /// one id; each that fits is listed, and the error counts for all.
    Components(Vec<&'a str>),
    /// A configuration, simulation or engine document: motors, stages,
    /// recovery, launch and propellant, none of which any solid is built
    /// from.
    NoSolid,
    /// Anything else: a missing include, a parameter, a file that does not
    /// load, or a path into no component the model has. What the export
    /// would hold is then unknown.
    Everything,
}

/// Top-level documents no solid is built from.
const NO_SOLID: [&str; 3] = ["configs", "sims", "engines"];

/// The ways a component id is written in a diagnostic's path: as is, with
/// its dots as `/` (a field's ref path made a pointer), and either of
/// these with JSON-pointer escapes.
fn pointer_forms(id: &str) -> [String; 4] {
    let escaped = id.replace('~', "~0").replace('/', "~1");
    [
        id.to_string(),
        id.replace('.', "/"),
        escaped.replace('.', "/"),
        escaped,
    ]
}

/// What `d` reaches ([`Reach`]).
fn reach<'a>(model: &'a EvaluatedModel, d: &rw_model::Diagnostic) -> Reach<'a> {
    if let Some(path) = d.path.as_deref() {
        if let Some(rest) = path.strip_prefix("/c/") {
            let ids: Vec<&str> = model
                .components
                .iter()
                .map(|c| c.id.as_str())
                .filter(|id| {
                    pointer_forms(id).iter().any(|form| {
                        rest == form
                            || rest
                                .strip_prefix(form.as_str())
                                .is_some_and(|tail| tail.starts_with('/'))
                    })
                })
                .collect();
            return if ids.is_empty() {
                Reach::Everything
            } else {
                Reach::Components(ids)
            };
        }
        let top = path.trim_start_matches('/').split('/').next();
        return if top.is_some_and(|t| NO_SOLID.contains(&t)) {
            Reach::NoSolid
        } else {
            Reach::Everything
        };
    }
    // A diagnostic with no path: a file that does not load, by its kind.
    match d.file.as_deref().and_then(rw_model::source::doc_kind) {
        Some(DocKind::Config | DocKind::Sim | DocKind::Engine) => Reach::NoSolid,
        _ => Reach::Everything,
    }
}

/// True for a fin set whose source gives it a tab: its tab cuts a slot in
/// the part it is mounted on (when slots are on). A tab whose value is in
/// error still counts, so the error refuses the part it would slot.
fn tabbed(shape: &EvalShape) -> bool {
    match shape {
        EvalShape::TrapezoidalFinSet { fins, .. }
        | EvalShape::EllipticalFinSet { fins, .. }
        | EvalShape::FreeformFinSet { fins, .. } => fins.tab.is_some(),
        _ => false,
    }
}

/// Every component the solids of `ids` are built from:
/// - each one, its cut children and theirs (subtracted from it), and, when
///   `slots`, the tabbed fin sets mounted on it (their tabs cut its slots);
/// - for each of those, what places it and sizes it: its containment
///   parents (a host's radius seats a fin, a parent's bore sizes a ring),
///   and the component its `attach.to` names, each of these again with its
///   own parents and target, transitively.
fn depends_on<'a>(model: &'a EvaluatedModel, ids: &[&str], slots: bool) -> BTreeSet<&'a str> {
    let find = |id: &str| model.components.iter().find(|c| c.id == id);
    // The component `attach.to` names: `mount` for `mount.fore`.
    let target = |c: &'a rw_model::EvalComponent| -> Option<&'a str> {
        let to = c.attach.as_ref()?.to.as_str();
        let id = to.rsplit_once('.').map_or(to, |(id, _)| id);
        find(id).or_else(|| find(to)).map(|t| t.id.as_str())
    };
    let mut deps: BTreeSet<&'a str> = BTreeSet::new();
    let mut built: BTreeSet<&'a str> = BTreeSet::new();
    let mut placed: BTreeSet<&'a str> = BTreeSet::new();
    let mut todo_built: Vec<&'a str> = ids
        .iter()
        .filter_map(|id| find(id))
        .map(|c| c.id.as_str())
        .collect();
    let mut todo_placed: Vec<&'a str> = Vec::new();
    while let Some(id) = todo_built.pop() {
        if !built.insert(id) {
            continue;
        }
        deps.insert(id);
        todo_placed.push(id);
        for c in &model.components {
            if c.parent.as_deref() == Some(id) && (c.cut || slots && tabbed(&c.shape)) {
                todo_built.push(c.id.as_str());
            }
        }
    }
    while let Some(id) = todo_placed.pop() {
        if !placed.insert(id) {
            continue;
        }
        deps.insert(id);
        let Some(c) = find(id) else { continue };
        if let Some(p) = c.parent.as_deref().and_then(find) {
            todo_placed.push(p.id.as_str());
        }
        if let Some(t) = target(c) {
            todo_placed.push(t);
        }
    }
    deps
}

/// What an export holds, for the model check ([`refuse_model_errors`]).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Scope<'a> {
    /// The whole rocket as solids: every component, those it would skip
    /// included.
    Rocket,
    /// These components and everything they are built from
    /// ([`depends_on`]); `slots` when tab slots are cut.
    Parts { ids: &'a [&'a str], slots: bool },
    /// The same in one file where each solid has a name made from its id.
    Assembly { ids: &'a [&'a str], slots: bool },
    /// A whole-rocket export that is not solids (`ork`, `rasp`, `glb`) or a
    /// run's `csv`: only an error that names no component refuses it; one
    /// inside a component keeps the value the evaluator put in its place.
    Project,
}

/// Refuses an export, its dry run and its preview when the model's
/// evaluation has an error in what it holds. The evaluator puts a
/// stand-in in place of a value it could not read (a zero bore for
/// `id = "38 kg"`, a zero offset for `"134 kg"`), so the part would be one
/// the model never meant. An error that names no component (a missing
/// include, a parameter, a source file that does not load) refuses every
/// export; one on a component refuses when the export holds it
/// ([`Scope`]); one in a configuration, simulation or engine refuses no
/// export, as no solid is built from them. An id that is none changes no
/// solid, and [`Scope::Assembly`] alone names solids by it; what it would do to
/// a file's name is asked where the files are named. Warnings never refuse.
/// The error carries the model's own diagnostics.
pub(crate) fn refuse_model_errors(
    model: &EvaluatedModel,
    scope: Scope<'_>,
) -> Result<(), ApiError> {
    let deps = match scope {
        Scope::Parts { ids, slots } | Scope::Assembly { ids, slots } => {
            Some(depends_on(model, ids, slots))
        }
        Scope::Rocket | Scope::Project => None,
    };
    let mut found: Vec<&rw_model::Diagnostic> = Vec::new();
    let mut named: Vec<String> = Vec::new();
    for d in &model.diagnostics {
        let of_names = d.code == rw_model::diag::E_ID;
        if d.severity != Severity::Error || (of_names && !matches!(scope, Scope::Assembly { .. })) {
            continue;
        }
        let what: Vec<String> = match reach(model, d) {
            Reach::NoSolid => continue,
            Reach::Components(ids) => {
                let held: Vec<&str> = match (&scope, &deps) {
                    (Scope::Project, _) => continue,
                    (_, Some(deps)) => ids.into_iter().filter(|id| deps.contains(id)).collect(),
                    (_, None) => ids,
                };
                if held.is_empty() {
                    continue;
                }
                held.into_iter().map(str::to_string).collect()
            }
            Reach::Everything => vec![
                d.path
                    .clone()
                    .or_else(|| d.file.clone())
                    .unwrap_or_else(|| "the project".to_string()),
            ],
        };
        found.push(d);
        for w in what {
            let w = format!("`{w}`");
            if !named.contains(&w) {
                named.push(w);
            }
        }
    }
    let Some(first) = found.first() else {
        return Ok(());
    };
    let mut e = with_hint(
        err(
            ApiErrorCode::InvalidInput,
            format!(
                "the model has an error in {}, which this export is built from ({}: {}); nothing written",
                named.join(", "),
                first.code,
                first.message
            ),
        ),
        "fix the model first (design_check lists every error), then export again",
    );
    e.diagnostics = found.into_iter().cloned().collect();
    Err(e)
}

/// How many instances the one component of a solid has, when more than
/// one; `None` for a merge.
fn instance_count(model: &EvaluatedModel, ids: &[String]) -> Option<u32> {
    let [id] = ids else { return None };
    let n = model
        .components
        .iter()
        .find(|c| &c.id == id)?
        .instances
        .len();
    u32::try_from(n).ok().filter(|&n| n > 1)
}

/// Refuses a write the person did not approve: when the call
/// carries the `approval` of a dry run, the model, the file names and the
/// resolved options ([`options_digest`]) must still be the ones it
/// reported. `names` are the bare names this export writes.
pub(crate) fn check_approved(
    i: &ExportFileIn,
    model_hash: &str,
    names: &[String],
    digest: &str,
) -> Result<(), ApiError> {
    let Some(approved) = &i.approved else {
        return Ok(());
    };
    let hint = "preview the export again (dry_run) and approve what it reports";
    if approved.model_hash != model_hash {
        return Err(with_hint(
            err(
                ApiErrorCode::Conflict,
                "the model changed after this export was approved; nothing written",
            ),
            hint,
        ));
    }
    if approved.files != names {
        return Err(with_hint(
            err(
                ApiErrorCode::Conflict,
                format!(
                    "this export writes {}, but the approved one wrote {}; nothing written",
                    names.join(", "),
                    approved.files.join(", ")
                ),
            ),
            hint,
        ));
    }
    if approved.options_digest != digest {
        return Err(with_hint(
            err(
                ApiErrorCode::Conflict,
                "this export's options are not the approved ones (format, parts, placement, tolerance, slots or another option changed); nothing written",
            ),
            hint,
        ));
    }
    Ok(())
}

/// What an export reports as its `approval`: the model it read, the bare
/// names of the files it wrote, or would write, and the digest of its
/// resolved options.
pub(crate) fn approval(model_hash: &str, names: Vec<String>, digest: String) -> ExportApproval {
    ExportApproval {
        model_hash: model_hash.to_string(),
        files: names,
        options_digest: digest,
    }
}

/// The options an export resolved, as it reports them.
fn options_used(o: &rw_solid::ExportOptions) -> ExportOptionsUsed {
    ExportOptionsUsed {
        placement: match o.placement {
            Placement::Print => ExportPlacement::Print,
            Placement::Design => ExportPlacement::Design,
        },
        tolerance_mm: o.tolerance_mm,
        tab_slots: o.tab_slots,
        slot_clearance_mm: o.slot_clearance_mm,
        instances: match o.instances {
            Instances::One => ExportInstances::One,
            Instances::All => ExportInstances::All,
        },
        merge: o.merge,
        include_children: o.include_children,
        min_wall_mm: o.min_wall_mm,
        bed_mm: o.bed_mm,
        assembly: false,
    }
}

/// The digest an approval binds the write to: the format, the parts
/// asked for, the configuration and run the export read, and every option
/// as the export resolved it (defaults filled in). Where the files go
/// (`path`, `allow_outside`) is not in it: the person picks that after the
/// dry run.
pub(crate) fn options_digest(
    i: &ExportFileIn,
    config: Option<&str>,
    run: Option<&str>,
    options: Option<&ExportOptionsUsed>,
) -> String {
    let v = serde_json::json!({
        "format": i.format.name(),
        "components": i.components,
        "config": config,
        "run": run,
        "options": options,
    });
    sha256_hex(v.to_string().as_bytes())
}

/// Runs `work` for one solid. A panic inside it (the mesh kernel is a
/// third-party crate) becomes an error instead of unwinding through the
/// session (R4.6), and any error is named after the solid's first component,
/// except the one that already names the two parts it is about.
pub(crate) fn guarded<T>(
    solid: &PlannedSolid,
    work: impl FnOnce() -> Result<T, SolidError>,
) -> Result<T, ApiError> {
    let result = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let detail = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_string()))
            .unwrap_or_else(|| "no message".into());
        Err(SolidError::new(
            SolidErrorKind::KernelPanic,
            format!("the geometry kernel stopped unexpectedly ({detail})"),
        ))
    });
    result.map_err(|mut e| {
        if e.component.is_none() && e.kind != SolidErrorKind::NoSharedVolume {
            e.component = solid.component_ids.first().cloned();
        }
        api_error(&e)
    })
}

/// A reported length or volume: six decimals, and never `-0`.
pub(crate) fn six(v: f64) -> f64 {
    let r = (v * 1.0e6).round() / 1.0e6;
    if r == 0.0 { 0.0 } else { r }
}

fn internal(message: &str) -> ApiError {
    err(
        ApiErrorCode::Internal,
        format!("{message}; nothing was written"),
    )
}

/// The 3MF object name of `solid` (R5.2): its components' names and the
/// solid's own name, which carries the id (`Fins (fins-2)`).
fn object_name(model: &EvaluatedModel, solid: &PlannedSolid) -> String {
    let names: Vec<&str> = solid
        .component_ids
        .iter()
        .map(|id| {
            model
                .components
                .iter()
                .find(|c| &c.id == id)
                .map_or(id.as_str(), |c| c.name.as_str())
        })
        .collect();
    format!("{} ({})", names.join(" + "), solid.name)
}

/// The bytes of one 3MF file: the model XML of its objects, at their
/// build-item offsets, zipped with fixed entry times (R5.2). The title is
/// the project's name and the file's stem.
fn threemf_bytes(
    model: &EvaluatedModel,
    file_name: &str,
    objects: &[(&PlannedSolid, &MeshSolid, [f64; 3])],
) -> Result<Vec<u8>, ApiError> {
    let names: Vec<String> = objects
        .iter()
        .map(|(solid, _, _)| object_name(model, solid))
        .collect();
    let listed: Vec<rw_solid::write::threemf::ThreeMfObject<'_>> = objects
        .iter()
        .zip(&names)
        .map(
            |((_, mesh, offset), name)| rw_solid::write::threemf::ThreeMfObject {
                name,
                solid: mesh,
                offset_mm: *offset,
                colors: &[],
            },
        )
        .collect();
    let Some(&(first, _, _)) = objects.first() else {
        return Err(internal("a 3MF file holds at least one solid"));
    };
    // A check that fails names the object; the first solid names the file.
    let xml = guarded(first, || threemf_xml(&model.name, file_name, &listed))?;
    threemf_zip(file_name, &xml)
}

/// The model XML of a 3MF file of the project `project`.
pub(crate) fn threemf_xml(
    project: &str,
    file_name: &str,
    listed: &[rw_solid::write::threemf::ThreeMfObject<'_>],
) -> Result<String, SolidError> {
    let stem = file_name.strip_suffix(".3mf").unwrap_or(file_name);
    let title = format!("{project}: {stem}");
    let application = format!("RocketWright {}", env!("CARGO_PKG_VERSION"));
    let meta = rw_solid::write::threemf::ThreeMfMeta {
        title: &title,
        application: &application,
    };
    Ok(rw_solid::write::threemf_model(listed, &meta)?.text)
}

/// The 3MF file around its model XML.
pub(crate) fn threemf_zip(file_name: &str, xml: &str) -> Result<Vec<u8>, ApiError> {
    crate::container::write_entries(&rw_solid::write::threemf::package_parts(xml))
        .map_err(|e| internal(&format!("could not assemble {file_name}: {e}")))
}

/// Evaluates and checks every solid of `plan` and produces the bytes of
/// every file. Nothing is written. `model` names the project and the
/// components in a 3MF file; `writable` is the build's format list for the
/// report.
///
/// A merged solid (R2.3) is also checked for parts that touch without
/// sharing volume, an error naming the two. Then every solid's evaluation
/// is written back into the plan ([`ExportPlan::settle`]): its part and
/// shell counts, which a cut that splits a part or seals a hole inside it
/// changes, and in `print` placement a part a cut pulled off the bed moved
/// back onto it. Every file, STEP's included, is made from the settled
/// plan and meshes.
pub(crate) fn compute(
    model: &EvaluatedModel,
    plan: &mut ExportPlan,
    format: ExportFormat,
    writable: Vec<ExportFormat>,
) -> Result<Computed, ApiError> {
    if !writes_parts(format) {
        return Err(not_available_yet(&format!("{} export", format.name())));
    }
    // Every solid is evaluated and checked before any file is encoded: the
    // mesh backend returns a closed, measured solid or an error.
    let merged = plan.options.merge;
    let tolerance_mm = plan.options.tolerance_mm;
    let mut meshes: Vec<MeshSolid> = Vec::with_capacity(plan.solids.len());
    for solid in &mut plan.solids {
        let opts = MeshOptions {
            tolerance_mm,
            segments: solid.segments,
        };
        // A merge's chosen construction was evaluated when the plan chose it.
        let evaluated = solid.take_evaluated(&opts);
        let mesh = guarded(solid, || {
            #[cfg(test)]
            tests::kernel_hook(&solid.name);
            let placed = solid.placed();
            let mesh = match evaluated {
                Some(mesh) => mesh,
                None => rw_solid::mesh::evaluate(&placed, &opts)?,
            };
            if merged {
                rw_solid::fuse::check_merged(&placed, &mesh, &opts)?;
            }
            Ok(mesh)
        })?;
        meshes.push(mesh);
    }
    plan.settle(&mut meshes).map_err(|e| api_error(&e))?;
    let plan = &*plan;

    let mut triangles: Vec<Option<u64>> = vec![None; plan.solids.len()];
    // A STEP file's solid is the exact one: its box, volume and faces.
    let mut exact: Vec<Option<step_dispatch::StepPart>> = vec![None; plan.solids.len()];
    // An outline file's frame is the drawing's: its box, from the origin.
    let mut drawn: Vec<Option<[f64; 2]>> = vec![None; plan.solids.len()];
    let mut offsets = vec![[0.0_f64; 3]; plan.solids.len()];
    let mut last_step = step_dispatch::LastBuilt::default();
    let mut files = Vec::with_capacity(plan.files.len());
    let mut listed = Vec::with_capacity(plan.files.len());
    for file in &plan.files {
        let mut held: Vec<&PlannedSolid> = Vec::with_capacity(file.solids.len());
        for (slot, &index) in file.solids.iter().enumerate() {
            let Some(solid) = plan.solids.get(index) else {
                return Err(internal("the export plan names a solid it does not hold"));
            };
            if let Some(offset) = file.offsets_mm.get(slot) {
                offsets[index] = *offset;
            }
            held.push(solid);
        }
        let mut entities = Vec::new();
        let bytes = match format {
            ExportFormat::Dxf | ExportFormat::Svg => {
                // One flat outline per file (R5.3, R5.4, R7.2), the plan's.
                let (&[solid], &[index]) = (&held[..], &file.solids[..]) else {
                    return Err(internal("a DXF or SVG file holds exactly one solid"));
                };
                let Some(region) = &solid.outline else {
                    return Err(internal(&format!(
                        "`{}` has no flat outline in the export plan",
                        solid.name
                    )));
                };
                let written = guarded(solid, || {
                    if format == ExportFormat::Dxf {
                        rw_solid::write::dxf(region, tolerance_mm)
                    } else {
                        rw_solid::write::svg(region, tolerance_mm)
                    }
                })?;
                let (lo, hi) = region.bbox();
                drawn[index] = Some([hi[0] - lo[0], hi[1] - lo[1]]);
                entities = written
                    .entities
                    .into_iter()
                    .map(|e| ExportEntityCount {
                        layer: e.layer,
                        kind: e.kind,
                        count: e.count,
                    })
                    .collect();
                written.text.into_bytes()
            }
            ExportFormat::Stl => {
                // One solid per STL file for parts (R7.2); the whole rocket
                // is every solid in one file (R7.5). Each solid goes through
                // the one writer and its check on its own; a file of several
                // keeps the first header, named after the file, and the
                // triangles of each in turn under one count.
                let several = held.len() > 1;
                let stem = file.name.strip_suffix(".stl").unwrap_or(&file.name);
                let mut records: Vec<u8> = Vec::new();
                let mut header: Option<Vec<u8>> = None;
                let mut count: u32 = 0;
                for (solid, &index) in held.iter().zip(&file.solids) {
                    let name = if several { stem } else { solid.name.as_str() };
                    let written = guarded(solid, || rw_solid::write::stl(&meshes[index], name))?;
                    triangles[index] = Some(u64::from(written.triangles));
                    count = count.checked_add(written.triangles).ok_or_else(|| {
                        internal("the rocket has more triangles than an STL file holds")
                    })?;
                    let (head, body) = written.bytes.split_at(STL_HEAD);
                    header.get_or_insert_with(|| head[..rw_solid::write::stl::HEADER_LEN].to_vec());
                    records.extend_from_slice(body);
                }
                let Some(mut bytes) = header else {
                    return Err(internal("an STL file holds at least one solid"));
                };
                bytes.extend_from_slice(&count.to_le_bytes());
                bytes.extend_from_slice(&records);
                bytes
            }
            ExportFormat::Step => {
                // One solid per STEP file (R9.1, R7.2); a merge whose parts
                // do not touch is still one planned solid.
                let (&[solid], &[index]) = (&held[..], &file.solids[..]) else {
                    return Err(internal("a STEP file holds exactly one solid"));
                };
                let product = object_name(model, solid);
                let names = step_dispatch::StepNames {
                    file: &file.name,
                    product: &product,
                };
                let mut part = guarded(solid, || {
                    step_dispatch::step_part(
                        solid,
                        &meshes[index],
                        tolerance_mm,
                        names,
                        &mut last_step,
                    )
                })?;
                let bytes = std::mem::take(&mut part.bytes);
                exact[index] = Some(part);
                bytes
            }
            ExportFormat::ThreeMf => {
                // One object per solid, one build item each (R5.2, R7.2).
                let objects: Vec<_> = held
                    .iter()
                    .zip(&file.solids)
                    .map(|(solid, &index)| (*solid, &meshes[index], offsets[index]))
                    .collect();
                let bytes = threemf_bytes(model, &file.name, &objects)?;
                for &index in &file.solids {
                    triangles[index] = Some(meshes[index].triangles.len() as u64);
                }
                bytes
            }
            _ => return Err(not_available_yet(&format!("{} export", format.name()))),
        };
        let mut component_ids: Vec<String> = Vec::new();
        for id in held.iter().flat_map(|s| &s.component_ids) {
            if !component_ids.contains(id) {
                component_ids.push(id.clone());
            }
        }
        listed.push(ExportedFile {
            path: file.name.clone(),
            bytes: bytes.len() as u64,
            sha256: sha256_hex(&bytes),
            component_ids,
            solids: held.iter().map(|s| s.name.clone()).collect(),
            entities,
        });
        files.push(FileBytes {
            name: file.name.clone(),
            bytes,
        });
    }

    let solids = plan
        .solids
        .iter()
        .zip(&meshes)
        .enumerate()
        .map(|(k, (solid, mesh))| {
            let at = |p: [f64; 3]| [0, 1, 2].map(|a| six(p[a] + offsets[k][a]));
            // A DXF or SVG file is flat: its frame is the drawing's, from
            // the lower-left corner, with no depth. The volume stays the
            // part's, from its solid.
            let (size_mm, min_mm, max_mm) = match (drawn[k], &exact[k]) {
                (Some([w, h]), _) => {
                    let size = [six(w), six(h), 0.0];
                    (size, [0.0; 3], size)
                }
                // A STEP file's frame is the placed tree's; its box is the
                // exact solid's.
                (None, Some(e)) => (
                    [0, 1, 2].map(|a| six(e.max_mm[a] - e.min_mm[a])),
                    at(e.min_mm),
                    at(e.max_mm),
                ),
                (None, None) => (
                    mesh.bbox.size().map(six),
                    at(mesh.bbox.min),
                    at(mesh.bbox.max),
                ),
            };
            ExportedSolid {
                name: solid.name.clone(),
                component_ids: solid.component_ids.clone(),
                instance: solid.instance,
                instance_count: instance_count(model, &solid.component_ids).filter(|_| !merged),
                size_mm,
                min_mm,
                max_mm,
                // The exact solid's volume for STEP (R9.6); the mesh's
                // stays beside it in `exact` for the mismatch warning.
                volume_mm3: six(exact[k].as_ref().map_or(mesh.volume, |e| e.volume_mm3)),
                parts: mesh.parts,
                triangles: triangles[k],
                cuts: solid.cuts,
                tab_slots: solid.tab_slots,
                // R9.7: faces, and faces per surface type, for STEP only.
                faces: exact[k].as_ref().map(|e| e.faces),
                faces_by_surface: exact[k]
                    .as_ref()
                    .map(|e| e.faces_by_surface.clone())
                    .unwrap_or_default(),
            }
        })
        .collect::<Vec<ExportedSolid>>();

    // Warnings (R6.2), once every solid is checked; they never block the
    // export (R6.4). Sizes are the file frame's, as reported.
    let facts: Vec<rw_solid::diag::SolidFacts> = solids
        .iter()
        .zip(&plan.solids)
        .map(|(s, settled)| rw_solid::diag::SolidFacts {
            size_mm: s.size_mm,
            parts: s.parts,
            // The evaluated mesh's count (`ExportPlan::settle`).
            shells: settled.expect.shells,
        })
        .collect();
    let warned = part_format(format).map_or_else(Default::default, |f| {
        rw_solid::diag::export_warnings(model, plan, &facts, f)
    });
    let mut diagnostics = plan.diagnostics.clone();
    diagnostics.extend(warned.diagnostics);
    // RW-W305 last, in the plan's solid order: a STEP volume past R3.4's
    // bound of the mesh's (R9.6); a gross one already failed the export.
    diagnostics.extend(
        exact
            .iter()
            .flatten()
            .filter_map(|e| e.volume_warning.clone()),
    );
    let mut approximated = plan.approximated.clone();
    approximated.extend(warned.approximated);

    let out = ExportOut {
        skipped: plan.skipped.iter().map(|s| s.id.clone()).collect(),
        approximated,
        files: listed,
        solids,
        diagnostics,
        skipped_reasons: plan
            .skipped
            .iter()
            .map(|s| ExportSkipped {
                id: s.id.clone(),
                reason: s.reason.clone(),
            })
            .collect(),
        options: Some(options_used(&plan.options)),
        formats: plan
            .formats
            .iter()
            .map(|f| {
                // The plan knows the selection and the STEP backend; this
                // build's writers are known here.
                let format = api_format(f.format);
                let wired = writes_parts(format) || format == ExportFormat::Step;
                ExportFormatAvailability {
                    format,
                    writable: f.writable && wired,
                    reason: f.reason.clone().or_else(|| {
                        (!wired).then(|| format!("{} export is not available yet", format.name()))
                    }),
                }
            })
            .collect(),
        writable_formats: writable,
        ..ExportOut::default()
    };
    Ok(Computed { out, files })
}

fn absolute(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

/// Where a write to `path` (relative to `root`, or absolute) lands on disk:
/// its folder as the disk resolves it, every `..` taken and every link of
/// an existing folder followed, then the file's own name. A folder that
/// does not exist yet is taken as written, as the write creates it (a `..`
/// after it climbs back out of it). `None` when the path names no file (it
/// ends in `..`).
///
/// Every check of a destination (inside the project, the project's own
/// files, two names that are one file) runs on this path, so `x/../rocket.rw.toml`
/// and a link into the project are the files they reach.
fn landing(root: &Path, path: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let abs = absolute(root, path);
    let Some(Component::Normal(name)) = abs.components().next_back() else {
        return None;
    };
    let mut at = PathBuf::new();
    for c in abs.parent()?.components() {
        match c {
            Component::Prefix(_) | Component::RootDir => at.push(c.as_os_str()),
            Component::CurDir => {}
            // `at` is already resolved, so its parent is the disk's.
            Component::ParentDir => {
                at.pop();
            }
            Component::Normal(n) => {
                at.push(n);
                if let Ok(real) = at.canonicalize() {
                    at = real;
                }
            }
        }
    }
    at.push(name);
    Some(at)
}

/// `abs` with its `.` and `..` taken by name alone, for display.
fn lexical(abs: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// True when `name` is one plain file name: not empty, not `.` or `..`,
/// and no separator or control character. A file name made from a
/// component id must be one, or the file would land outside its folder.
fn plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| c == '/' || c == '\\' || c == ':' || c.is_control())
}

/// Refuses a plan whose file names are not plain file names: a component
/// id from a hand-edited source (`[c."../x"]`) names its files, and a write
/// would leave the folder it was given. Runs on every plan, so a dry run
/// and a preview refuse it too.
fn plain_file_names(plan: &ExportPlan) -> Result<(), ApiError> {
    for file in &plan.files {
        if plain_file_name(&file.name) {
            continue;
        }
        let id = file
            .solids
            .first()
            .and_then(|&k| plan.solids.get(k))
            .and_then(|s| s.component_ids.first())
            .map_or(file.name.as_str(), String::as_str);
        return Err(with_hint(
            err(
                ApiErrorCode::InvalidInput,
                format!(
                    "the component id `{id}` cannot name a file: `{}` is not one plain file name; nothing written",
                    file.name.escape_debug()
                ),
            ),
            "give the component an id of lowercase letters, digits and `_` (e.g. `ring_fwd`), then export again",
        ));
    }
    Ok(())
}

/// Where each of `names` goes for a call that gave `path`.
///
/// - No path (a dry run): the bare names, and no folder is checked (R7.1).
/// - A folder, one that exists or a path ending in `/`: each file by its
///   own name inside it, for parts and the whole rocket alike, so a dry run
///   and the write name the same file.
/// - Otherwise the path is the one file. Several files then are an error:
///   the number of solids, not the path, decides the layout (R7.2).
///
/// Every target is checked where it lands on disk ([`landing`]): inside the
/// project unless `allow_outside`, and never one of the project's own
/// files ([`protected`]). [`deliver`] judges each again right before it
/// writes.
pub(crate) fn targets(
    root: &Path,
    path: Option<&str>,
    names: &[String],
    allow_outside: bool,
) -> Result<Vec<Target>, ApiError> {
    let Some(given) = path else {
        return Ok(names
            .iter()
            .map(|n| Target {
                abs: None,
                shown: n.clone(),
                what: n.clone(),
                again: None,
            })
            .collect());
    };
    let as_given = Path::new(given);
    let folder = given.ends_with('/')
        || given.ends_with(std::path::MAIN_SEPARATOR)
        || absolute(root, as_given).is_dir();
    if !folder && names.len() > 1 {
        return Err(with_hint(
            err(
                ApiErrorCode::InvalidInput,
                format!(
                    "`{given}` is one file, but this export writes {} ({}); nothing written",
                    names.len(),
                    names.join(", ")
                ),
            ),
            "pass a folder: one that exists, or a path ending in `/` (e.g. exports/); or export as 3mf, one file with an object per solid",
        ));
    }
    names
        .iter()
        .map(|name| {
            let (path, what) = if folder {
                if !plain_file_name(name) {
                    return Err(internal(&format!(
                        "`{}` is not one plain file name",
                        name.escape_debug()
                    )));
                }
                let p = as_given.join(name);
                let what = p.display().to_string();
                (p, what)
            } else {
                (as_given.to_path_buf(), given.to_string())
            };
            let (abs, shown) = judge(root, &path, &what, allow_outside)?;
            let anchor = abs
                .parent()
                .into_iter()
                .flat_map(Path::ancestors)
                .find_map(|a| dir_id(a).map(|id| (a.to_path_buf(), id)));
            Ok(Target {
                abs: Some(abs),
                shown,
                what,
                again: Some(Again {
                    root: root.to_path_buf(),
                    path,
                    allow_outside,
                    anchor,
                }),
            })
        })
        .collect::<Result<Vec<Target>, ApiError>>()
        .and_then(one_file_each)
}

/// Where a write to `path` lands ([`landing`]) and the path the result
/// shows, once it is judged: inside the project unless `allow_outside`,
/// and never one of the project's own files ([`protected`]). `what` is the
/// path as the caller wrote it.
fn judge(
    root: &Path,
    path: &Path,
    what: &str,
    allow_outside: bool,
) -> Result<(PathBuf, String), ApiError> {
    let real_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let Some(abs) = landing(root, path) else {
        return Err(with_hint(
            err(
                ApiErrorCode::InvalidInput,
                format!("`{what}` names a folder, not a file; nothing written"),
            ),
            "pass a file path (e.g. exports/rocket.glb) or a folder ending in `/`",
        ));
    };
    let inside = abs.starts_with(&real_root) && abs != real_root;
    if !inside && !allow_outside {
        return Err(with_hint(
            err(
                ApiErrorCode::InvalidInput,
                format!("`{what}` is outside the project; nothing written"),
            ),
            "export inside the project (e.g. exports/rocket.glb); to save it anywhere else, use File > Export parts… (parts) or File > Export (ork, rasp, glb, stl, csv) in the app",
        ));
    }
    // A link at the file itself is replaced by the write, not
    // followed; it is still refused when it points at a file no
    // export may replace, which is what the person would expect.
    let linked = abs
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
        .then(|| abs.canonicalize().ok())
        .flatten();
    let why = protected(&real_root, &abs)
        .or_else(|| linked.as_deref().and_then(|l| protected(&real_root, l)));
    if let Some(why) = why {
        return Err(with_hint(
            err(
                ApiErrorCode::InvalidInput,
                format!("`{what}` is {why}; nothing written"),
            ),
            "export into a folder of its own, e.g. exports/",
        ));
    }
    usable(&real_root, &abs, what)?;
    let shown = if inside {
        layout::rel_path(&real_root, &abs).unwrap_or_else(|| abs.display().to_string())
    } else {
        // Outside the project: the path as written, its `..` taken.
        lexical(&absolute(root, path)).display().to_string()
    };
    Ok((abs, shown))
}

/// Refuses a destination the write could not use, so that a dry run that
/// names a path answers as its write would: a file where the path needs a
/// folder, a folder at the file's own name, and a folder that cannot be
/// written in. `abs` is where the write lands ([`landing`]); `what` is the
/// path as the caller wrote it.
fn usable(real_root: &Path, abs: &Path, what: &str) -> Result<(), ApiError> {
    let name = |p: &Path| layout::rel_path(real_root, p).unwrap_or_else(|| p.display().to_string());
    if abs.symlink_metadata().is_ok_and(|m| m.file_type().is_dir()) {
        return Err(with_hint(
            err(
                ApiErrorCode::InvalidInput,
                format!("`{what}` is a folder, so the file cannot be saved there; nothing written"),
            ),
            format!(
                "remove or rename the folder `{}`, or export to another folder",
                name(abs)
            ),
        ));
    }
    // The nearest part of the path that exists must be a folder; the
    // write makes the rest.
    let Some(nearest) = abs
        .parent()
        .into_iter()
        .flat_map(Path::ancestors)
        .find(|a| a.exists())
    else {
        return Ok(());
    };
    if !nearest.is_dir() {
        let f = name(nearest);
        return Err(with_hint(
            err(
                ApiErrorCode::InvalidInput,
                format!("`{what}` cannot be saved: `{f}` is a file, not a folder; nothing written"),
            ),
            format!("export to a folder (e.g. exports/), or move the file `{f}` out of the way"),
        ));
    }
    if !writable_dir(nearest) {
        let f = name(nearest);
        return Err(with_hint(
            err(
                ApiErrorCode::InvalidInput,
                format!(
                    "`{f}` cannot be written in (permission denied), so `{what}` cannot be saved; nothing written"
                ),
            ),
            format!(
                "export to a folder you can write in (e.g. exports/), or allow writing in `{f}`"
            ),
        ));
    }
    Ok(())
}

/// True when this process may create and rename files in the folder `dir`.
fn writable_dir(dir: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: `c` is a valid NUL-terminated path for the call's duration.
        unsafe { libc::access(c.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        true
    }
}

/// The identity of the folder `dir` (device and inode), when it exists.
fn dir_id(dir: &Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(dir)
            .ok()
            .filter(std::fs::Metadata::is_dir)
            .map(|m| (m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        None
    }
}

/// Judges `target` again, right before its write ([`judge`]): the
/// destination must be the one it was planned as. A folder on the way
/// replaced (by a link, or by another folder) while the export was built
/// is a conflict, and nothing more is written.
fn judge_again(target: &Target) -> Result<(), ApiError> {
    let Some(a) = &target.again else {
        return Ok(());
    };
    let now = landing(&a.root, &a.path);
    let moved = target.abs != now
        || a.anchor
            .as_ref()
            .is_some_and(|(dir, before)| dir_id(dir) != Some(*before));
    if moved {
        return Err(with_hint(
            err(
                ApiErrorCode::Conflict,
                format!(
                    "`{}` no longer lands where it did when this export was planned (a folder on the way changed); nothing written there",
                    target.what
                ),
            ),
            "export again: it judges the destination as it is now",
        ));
    }
    judge(&a.root, &a.path, &target.what, a.allow_outside).map(|_| ())
}

/// Why `abs` is never an export's destination, if it is not: the
/// project's sources and manifest (the model would be replaced by a mesh),
/// its library, its session state under `.rw/` (the lock, the history), a
/// repository's `.git/`, and the other files RocketWright writes in a
/// project: the `.gitignore` `rw init` writes and the runs under `runs/`
/// that `rw sim` keeps. `root` and `abs` are resolved paths
/// ([`landing`]), so the folders of `abs` that exist carry the letter case
/// the disk gives them. Every comparison errs towards protecting: names
/// are compared without case, as a disk that ignores case (macOS by
/// default) resolves them, and a top folder keeps sources out
/// (`layout::is_output_dir`) only under its exact name, with no other
/// folder of that name in another case beside it. A path outside the
/// project is checked for `.rw/` and `.git/` only.
fn protected(root: &Path, abs: &Path) -> Option<&'static str> {
    let exact = layout::rel_path(root, abs);
    let rel = exact.as_deref().map(str::to_lowercase);
    let segments: Vec<String> = match &rel {
        Some(rel) => rel.split('/').map(String::from).collect(),
        None => abs
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect(),
    };
    if segments.iter().any(|s| s == ".rw") {
        return Some("in .rw/, the project's session state");
    }
    if segments.iter().any(|s| s == ".git") {
        return Some("in .git/, a repository's own files");
    }
    let (rel, exact) = (rel?, exact?);
    if rel == layout::MANIFEST || rel == layout::MANIFEST_JSON {
        return Some("the project's manifest");
    }
    if segments.first().is_some_and(|s| s == "lib") {
        return Some("in lib/, the project's library");
    }
    if rel == ".gitignore" {
        return Some("the project's .gitignore");
    }
    if segments.first().is_some_and(|s| s == crate::runs::RUNS_DIR) {
        return Some("in runs/, where simulation runs are kept");
    }
    let top = exact.split('/').next().unwrap_or_default();
    let output_top = exact.contains('/') && layout::is_output_dir(top) && !case_twin(root, top);
    if layout::may_be_source(&exact, output_top) {
        return Some("a project source file");
    }
    None
}

/// True when `dir` holds an entry whose name is `name` in another letter
/// case: a disk that ignores case may resolve `name` to it.
fn case_twin(dir: &Path, name: &str) -> bool {
    let folded = name.to_lowercase();
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n != name && n.to_lowercase() == folded
        })
    })
}

/// Refuses targets that are one file on disk: the same path once
/// links are followed, the same existing file, or two names in one folder
/// that differ only in case (one file on a disk that ignores case). Each
/// would replace the other and lose a part. These are rules; the write
/// also asks the disk itself ([`one_on_disk`]).
fn one_file_each(list: Vec<Target>) -> Result<Vec<Target>, ApiError> {
    #[cfg(unix)]
    let inode = |p: &Path| {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()))
    };
    #[cfg(not(unix))]
    let inode = |_: &Path| None::<(u64, u64)>;
    let folded = |p: &Path| {
        let dir = p
            .parent()
            .map(|d| d.canonicalize().unwrap_or_else(|_| d.to_path_buf()));
        let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase());
        (dir, name)
    };
    for (k, a) in list.iter().enumerate() {
        let Some(pa) = &a.abs else { continue };
        for b in &list[k + 1..] {
            let Some(pb) = &b.abs else { continue };
            if pa != pb && folded(pa) == folded(pb) {
                return Err(one_name(a, b));
            }
            if pa == pb || inode(pa).is_some_and(|x| inode(pb) == Some(x)) {
                return Err(one_file(a, b));
            }
        }
    }
    Ok(list)
}

/// The error for two targets that are one file on disk.
fn one_file(a: &Target, b: &Target) -> ApiError {
    with_hint(
        err(
            ApiErrorCode::InvalidInput,
            format!(
                "`{}` and `{}` are one file on this disk, so one part would replace the other; nothing written",
                a.what, b.what
            ),
        ),
        "remove the link or the file with the clashing name, or export to an empty folder",
    )
}

/// The error for two names the disk takes for one: they differ only in
/// letter case or Unicode form, as two component ids may.
fn one_name(a: &Target, b: &Target) -> ApiError {
    with_hint(
        err(
            ApiErrorCode::InvalidInput,
            format!(
                "`{}` and `{}` are one file on this disk, so one part would replace the other; nothing written",
                a.what, b.what
            ),
        ),
        "give one of the two components an id that differs in more than letter case or accents (e.g. `ring_aft`), or export them one at a time",
    )
}

/// How many probe names [`one_on_disk`] tries for one target before it
/// compares the name by rule instead.
const PROBE_TRIES: u32 = 8;

/// The `n`th probe name for the file name `name`: hidden, temporary (the
/// watcher and discovery skip it), and this process's own.
fn probe_name(name: &str, n: u32) -> String {
    format!(".{name}.rw-tmp-{}-probe{n}", std::process::id())
}

/// `name` as a disk that ignores Unicode form and letter case compares it.
fn folded_name(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    name.nfd()
        .collect::<String>()
        .to_lowercase()
        .nfc()
        .collect()
}

/// Refuses, before the first write, two targets the disk itself takes for
/// one file: by letter case, by Unicode form (`é` as one character or as
/// `e` and an accent), or by any rule of its own. Each name is created
/// once, as a hidden probe beside its target, and removed at once; a probe
/// the disk reports as already made by an earlier name is that name's
/// file. A probe name someone else's file holds is skipped for the next,
/// which a later name that is the same file meets in turn. A name no probe
/// could be made for is compared with the others in its folder by Unicode
/// form and letter case ([`folded_name`]), erring towards one file. The
/// folders must exist ([`make_folders`]).
fn one_on_disk(list: &[Target]) -> Result<(), ApiError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mut made: Vec<(usize, PathBuf, (u64, u64))> = Vec::new();
        let mut unprobed: Vec<usize> = Vec::new();
        let mut clash = None;
        'targets: for (k, t) in list.iter().enumerate() {
            let Some(abs) = &t.abs else { continue };
            let (Some(dir), Some(name)) = (abs.parent(), abs.file_name()) else {
                continue;
            };
            let name = name.to_string_lossy();
            let mut probed = false;
            for n in 0..PROBE_TRIES {
                let probe = dir.join(probe_name(&name, n));
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&probe)
                    .and_then(|f| f.metadata())
                {
                    Ok(m) => {
                        made.push((k, probe, (m.dev(), m.ino())));
                        probed = true;
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        let id = std::fs::symlink_metadata(&probe)
                            .ok()
                            .map(|m| (m.dev(), m.ino()));
                        if let Some((j, _, _)) = made.iter().find(|(_, _, x)| Some(*x) == id) {
                            clash = Some((*j, k));
                            break 'targets;
                        }
                    }
                    Err(_) => break,
                }
            }
            if !probed {
                unprobed.push(k);
            }
        }
        for (_, p, _) in &made {
            let _ = std::fs::remove_file(p);
        }
        if clash.is_none() {
            let key = |t: &Target| {
                let abs = t.abs.as_deref()?;
                let dir = abs.parent()?;
                let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
                Some((dir, folded_name(&abs.file_name()?.to_string_lossy())))
            };
            clash = unprobed.iter().find_map(|&k| {
                let mine = key(&list[k])?;
                (0..list.len())
                    .find(|&j| j != k && key(&list[j]).as_ref() == Some(&mine))
                    .map(|j| (j.min(k), j.max(k)))
            });
        }
        if let Some((a, b)) = clash {
            return Err(one_name(&list[a], &list[b]));
        }
    }
    #[cfg(not(unix))]
    let _ = list;
    Ok(())
}

/// Creates the folders the targets need; returns those it made, deepest
/// first, so a refusal before the first write can take them away again.
fn make_folders(list: &[Target]) -> Result<Vec<PathBuf>, ApiError> {
    let mut made: Vec<PathBuf> = Vec::new();
    for t in list {
        let Some(dir) = t.abs.as_deref().and_then(Path::parent) else {
            continue;
        };
        if dir.is_dir() {
            continue;
        }
        let missing: Vec<PathBuf> = dir
            .ancestors()
            .take_while(|a| !a.exists())
            .map(Path::to_path_buf)
            .collect();
        if let Err(e) = std::fs::create_dir_all(dir) {
            remove_folders(&made);
            return Err(err(ApiErrorCode::Io, format!("{}: {e}", t.what)));
        }
        made.extend(missing);
    }
    made.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    Ok(made)
}

/// Removes the folders [`make_folders`] made, when they are still empty.
fn remove_folders(made: &[PathBuf]) {
    for dir in made {
        let _ = std::fs::remove_dir(dir);
    }
}

/// Writes the computed files to their targets, unless `dry_run`, and returns
/// the result with its paths filled in. Before the first write every
/// target is judged again ([`judge_again`]) and the disk is asked whether
/// two of them are one file ([`one_on_disk`]); each is judged once more
/// right before its own write. Each file is written atomically; a failure
/// part-way stops and names the files already written (they are complete),
/// because several files cannot be written as one.
pub(crate) fn deliver(
    computed: Computed,
    targets: &[Target],
    dry_run: bool,
) -> Result<ExportOut, ApiError> {
    let Computed { mut out, files } = computed;
    let (Some(first), Some(first_target)) = (files.first(), targets.first()) else {
        return Err(internal("the export produced no file"));
    };
    if files.len() != targets.len() {
        return Err(internal("the export's files and paths do not match"));
    }
    if !dry_run {
        if targets.iter().any(|t| t.abs.is_none()) {
            return Err(with_hint(
                err(ApiErrorCode::InvalidInput, "export needs a path"),
                "pass path (e.g. exports/rocket.glb), or dry_run: true to compute the export without writing",
            ));
        }
        targets.iter().try_for_each(judge_again)?;
        let made = make_folders(targets)?;
        if let Err(e) = one_on_disk(targets) {
            remove_folders(&made);
            return Err(e);
        }
        let mut written: Vec<&str> = Vec::new();
        for (file, target) in files.iter().zip(targets) {
            let Some(abs) = &target.abs else { continue };
            let wrote = judge_again(target).and_then(|()| {
                fsutil::write_atomic(abs, &file.bytes)
                    .map_err(|e| err(ApiErrorCode::Io, format!("{}: {e}", target.what)))
            });
            if let Err(mut failed) = wrote {
                if written.is_empty() {
                    remove_folders(&made);
                } else {
                    failed
                        .message
                        .push_str(&format!("; already written: {}", written.join(", ")));
                    failed.hint = Some(
                        "the files already written are complete; fix the cause and export again"
                            .into(),
                    );
                }
                return Err(failed);
            }
            written.push(&target.shown);
        }
    }
    for (listed, target) in out.files.iter_mut().zip(targets) {
        listed.path.clone_from(&target.shown);
    }
    out.path.clone_from(&first_target.shown);
    out.bytes = first.bytes.len() as u64;
    out.sha256 = sha256_hex(&first.bytes);
    out.dry_run = dry_run;
    Ok(out)
}

/// A part export (or the whole rocket as STL or 3MF) planned, checked and
/// placed, with nothing built yet: [`prepare`] makes it under the session
/// lock, [`PartJob::compute`] builds every solid and file without it (a
/// STEP build can take a minute), and [`PartJob::finish`] writes.
#[derive(Debug, Clone)]
pub(crate) struct PartJob {
    model: EvaluatedModel,
    plan: ExportPlan,
    format: ExportFormat,
    targets: Vec<Target>,
    names: Vec<String>,
    digest: String,
    dry_run: bool,
    writable: Vec<ExportFormat>,
}

/// Plans, checks and places a part export, or with no `components` the
/// whole rocket as STL or 3MF (R7.5: every component with a solid, where
/// the model puts it, every instance, cuts and tab slots applied, in one
/// file, `rocket.stl` or `rocket.3mf`). `target` is the call's path (`None`
/// on a dry run that gave none), `step` whether this build has the STEP
/// backend, `writable` its format list. Nothing is built and nothing is
/// written.
pub(crate) fn prepare(
    root: &Path,
    model: &EvaluatedModel,
    i: &ExportFileIn,
    target: Option<&str>,
    step: bool,
    writable: Vec<ExportFormat>,
) -> Result<PartJob, ApiError> {
    let plan = if i.components.is_empty() {
        let request = part_request(i)?;
        // The whole rocket holds every component, and what it would skip.
        refuse_model_errors(model, Scope::Rocket)?;
        let plan = rw_solid::plan::plan_rocket(model, &request, BuildCaps { step }).map_err(|e| {
            let mut out = api_error(&e);
            if e.kind == SolidErrorKind::NotExportable && e.component.is_none() {
                out.hint = Some(
                    "add a nose cone, body tube or fin set; parachutes, streamers, shock cords and mass components have no solid".into(),
                );
            }
            out
        })?;
        plain_file_names(&plan)?;
        plan
    } else {
        plan_parts(model, i, step)?
    };
    let names: Vec<String> = plan.files.iter().map(|f| f.name.clone()).collect();
    let digest = options_digest(
        i,
        model.config.as_deref(),
        None,
        Some(&options_used(&plan.options)),
    );
    check_approved(i, &model.model_hash, &names, &digest)?;
    let targets = targets(root, target, &names, i.allow_outside)?;
    Ok(PartJob {
        model: model.clone(),
        plan,
        format: i.format,
        targets,
        names,
        digest,
        dry_run: i.dry_run,
        writable,
    })
}

impl PartJob {
    /// True when the job writes files (not a dry run).
    pub(crate) const fn writes(&self) -> bool {
        !self.dry_run
    }

    /// What identifies the job's bytes: the model, the format and the plan,
    /// whose every tree carries the tolerance and placement. Two jobs with
    /// one key compute the same files, so a dry run's answer serves the
    /// write that follows it.
    pub(crate) fn key(&self) -> String {
        let plan = serde_json::to_string(&self.plan).unwrap_or_default();
        sha256_hex(format!("{}\n{}\n{plan}", self.model.model_hash, self.format.name()).as_bytes())
    }

    /// Builds and checks every solid and produces every file's bytes
    /// ([`compute`]). Needs no session: it reads the job's own copy of the
    /// model.
    pub(crate) fn compute(&self) -> Result<Computed, ApiError> {
        let _building = Building::start();
        let mut plan = self.plan.clone();
        compute(&self.model, &mut plan, self.format, self.writable.clone())
    }

    /// Writes `computed` to the job's targets, unless it is a dry run, and
    /// reports it with its approval.
    pub(crate) fn finish(self, computed: Computed) -> Result<ExportOut, ApiError> {
        let mut out = deliver(computed, &self.targets, self.dry_run)?;
        out.approval = Some(approval(&self.model.model_hash, self.names, self.digest));
        Ok(out)
    }
}

/// How many part exports are building their solids in this process.
static BUILDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Counts one build in [`BUILDING`] while it lives.
struct Building;

impl Building {
    fn start() -> Self {
        BUILDING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self
    }
}

impl Drop for Building {
    fn drop(&mut self) {
        BUILDING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Ends the process at once with `code` when a part export is still
/// building, without the exit handlers a normal exit runs. A STEP build
/// runs in the solid kernel's C++ code on a worker thread; a normal exit
/// destroys that library's static objects under it and the process
/// crashes. Nothing is lost by leaving: a build writes only after it
/// ends, and the next session recovers the project's lock record. Call
/// it after flushing what the process must still say. Returns when no
/// build runs.
pub fn leave_if_building(code: i32) {
    if BUILDING.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        // SAFETY: `_exit` takes no pointers and never returns; skipping the
        // exit handlers is the point.
        unsafe { libc::_exit(code) }
    }
}

/// The bytes of one export kept for the next call (performance): a dry run
/// followed by the write of the same plan builds once. One entry; an export
/// larger than [`EXPORT_CACHE_MAX_BYTES`] is not kept.
#[derive(Debug, Default)]
pub(crate) struct ExportCache {
    entry: Option<(String, Computed)>,
}

/// The largest export [`ExportCache`] keeps, bytes over all its files.
pub(crate) const EXPORT_CACHE_MAX_BYTES: usize = 64 * 1024 * 1024;

impl ExportCache {
    /// The computed export for `key`, if it is the one kept.
    pub(crate) fn get(&self, key: &str) -> Option<Computed> {
        self.entry
            .as_ref()
            .filter(|(k, _)| k == key)
            .map(|(_, c)| c.clone())
    }

    /// Keeps `computed` under `key`, replacing the entry.
    pub(crate) fn put(&mut self, key: String, computed: &Computed) {
        let size: usize = computed.files.iter().map(|f| f.bytes.len()).sum();
        self.entry = (size <= EXPORT_CACHE_MAX_BYTES).then(|| (key, computed.clone()));
    }
}

#[cfg(test)]
mod delivery;
#[cfg(test)]
mod destinations;
#[cfg(test)]
mod evaluated;
#[cfg(test)]
mod guards;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
