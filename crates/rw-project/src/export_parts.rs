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

fn optional_length(q: Option<&QLength>, what: &str) -> Result<Option<f64>, ApiError> {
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
            "export a component that has a solid of its own (see model_get)",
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
            "export them without merge, as one part each; a merge joins parts that overlap or are parent and child",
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
pub(crate) fn plan_parts(
    model: &EvaluatedModel,
    i: &ExportFileIn,
    step: bool,
) -> Result<ExportPlan, ApiError> {
    let request = part_request(i)?;
    rw_solid::plan(model, &request, BuildCaps { step })
        .map_err(|e| {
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
            // A part that is not flat, or a merge, asked of an outline format:
            // name the kinds that are flat (R5.5).
            if e.kind == SolidErrorKind::WrongFormat && is_outline(i.format) {
                out.hint = Some(flat_kinds_hint());
            }
            out
        })
        .and_then(|plan| refuse_model_errors(model, &plan).map(|()| plan))
}

/// The component a diagnostic's path points into: `ring_aft` for
/// `/c/ring_aft/id`.
fn component_of(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/c/")?;
    Some(rest.split('/').next().unwrap_or(rest)).filter(|id| !id.is_empty())
}

/// True for a fin set that may carry a tab, which cuts a slot in its parent.
const fn fin_set(shape: &EvalShape) -> bool {
    matches!(
        shape,
        EvalShape::TrapezoidalFinSet { .. }
            | EvalShape::EllipticalFinSet { .. }
            | EvalShape::FreeformFinSet { .. }
    )
}

/// Every component the solids of `ids` are built from: each one, its
/// ancestors (they place it, and a host's radius seats a fin), its cut
/// children and theirs (subtracted from it), and the fin sets mounted on
/// it (their tabs cut its slots).
fn depends_on<'a>(model: &'a EvaluatedModel, ids: &[&'a str]) -> BTreeSet<&'a str> {
    let parent = |id: &str| {
        model
            .components
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.parent.as_deref())
    };
    let mut deps = BTreeSet::new();
    let mut expanded = BTreeSet::new();
    let mut todo: Vec<&'a str> = ids.to_vec();
    while let Some(id) = todo.pop() {
        if !expanded.insert(id) {
            continue;
        }
        deps.insert(id);
        // A parent chain longer than the model has components is a loop.
        let mut at = parent(id);
        for _ in 0..model.components.len() {
            let Some(p) = at else { break };
            deps.insert(p);
            at = parent(p);
        }
        for c in &model.components {
            if c.parent.as_deref() != Some(id) {
                continue;
            }
            if c.cut {
                todo.push(c.id.as_str());
            } else if fin_set(&c.shape) {
                deps.insert(c.id.as_str());
            }
        }
    }
    deps
}

/// Refuses an export, its dry run and its preview when the model's
/// evaluation has an error on a component the solids are built from
/// ([`depends_on`]). The evaluator puts a stand-in in place of a value it
/// could not read (a zero bore for `id = "38 kg"`), so the part would be
/// one the model never meant. Warnings never refuse, and an error on a
/// component the solids do not depend on does not either. The error
/// carries the model's own diagnostics.
pub(crate) fn refuse_model_errors(
    model: &EvaluatedModel,
    plan: &ExportPlan,
) -> Result<(), ApiError> {
    let ids: Vec<&str> = plan
        .solids
        .iter()
        .flat_map(|s| s.component_ids.iter().map(String::as_str))
        .collect();
    let deps = depends_on(model, &ids);
    let found: Vec<&rw_model::Diagnostic> = model
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .filter(|d| {
            d.path
                .as_deref()
                .and_then(component_of)
                .is_some_and(|id| deps.contains(id))
        })
        .collect();
    let Some(first) = found.first() else {
        return Ok(());
    };
    let mut named: Vec<&str> = Vec::new();
    for d in &found {
        if let Some(id) = d.path.as_deref().and_then(component_of)
            && !named.contains(&id)
        {
            named.push(id);
        }
    }
    let list: Vec<String> = named.iter().map(|id| format!("`{id}`")).collect();
    let mut e = with_hint(
        err(
            ApiErrorCode::InvalidInput,
            format!(
                "the model has an error in {}, which this export is built from ({}: {}); nothing written",
                list.join(", "),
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

/// Refuses a write the person did not approve (A3): when the call carries
/// the `approval` of a dry run, the model and the file names must still be
/// the ones it reported. `names` are the bare names this export writes.
pub(crate) fn check_approved(
    i: &ExportFileIn,
    model_hash: &str,
    names: &[String],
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
    Ok(())
}

/// What an export reports as its `approval`: the model it read and the bare
/// names of the files it wrote, or would write.
pub(crate) fn approval(model_hash: &str, names: Vec<String>) -> ExportApproval {
    ExportApproval {
        model_hash: model_hash.to_string(),
        files: names,
    }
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
            },
        )
        .collect();
    let stem = file_name.strip_suffix(".3mf").unwrap_or(file_name);
    let title = format!("{}: {stem}", model.name);
    let application = format!("RocketWright {}", env!("CARGO_PKG_VERSION"));
    let meta = rw_solid::write::threemf::ThreeMfMeta {
        title: &title,
        application: &application,
    };
    let Some(&(first, _, _)) = objects.first() else {
        return Err(internal("a 3MF file holds at least one solid"));
    };
    // A check that fails names the object; the first solid names the file.
    let xml = guarded(first, || rw_solid::write::threemf_model(&listed, &meta))?;
    crate::container::write_entries(&rw_solid::write::threemf::package_parts(&xml.text))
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
        let mesh = guarded(solid, || {
            #[cfg(test)]
            tests::kernel_hook(&solid.name);
            let placed = solid.placed();
            let mesh = rw_solid::mesh::evaluate(&placed, &opts)?;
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
                let (lo, hi) = rw_solid::tree::contour_box(&region.outer);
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
                    step_dispatch::step_part(solid, &meshes[index], tolerance_mm, names)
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
                instance_count: instance_count(model, &solid.component_ids),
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

    let o = &plan.options;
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
        options: Some(ExportOptionsUsed {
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
        }),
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

/// Where each of `names` goes for a call that gave `path`.
///
/// - No path (a dry run): the bare names, and no folder is checked (R7.1).
/// - A part export (`parts`) to a folder, one that exists or a path ending
///   in `/`: each file by its own name inside it.
/// - Otherwise the path is the one file. Several files then are an error:
///   the number of solids, not the path, decides the layout (R7.2).
///
/// Every target must land inside the project unless `allow_outside`.
pub(crate) fn targets(
    root: &Path,
    path: Option<&str>,
    names: &[String],
    allow_outside: bool,
    parts: bool,
) -> Result<Vec<Target>, ApiError> {
    let Some(given) = path else {
        return Ok(names
            .iter()
            .map(|n| Target {
                abs: None,
                shown: n.clone(),
                what: n.clone(),
            })
            .collect());
    };
    let as_given = Path::new(given);
    let folder = parts
        && (given.ends_with('/')
            || given.ends_with(std::path::MAIN_SEPARATOR)
            || absolute(root, as_given).is_dir());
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
                let p = as_given.join(name);
                let what = p.display().to_string();
                (p, what)
            } else {
                (as_given.to_path_buf(), given.to_string())
            };
            let abs = match layout::resolve_inside(root, &path) {
                Some(abs) => abs,
                None if allow_outside => absolute(root, &path),
                None => {
                    return Err(with_hint(
                        err(
                            ApiErrorCode::InvalidInput,
                            format!("`{what}` is outside the project; nothing written"),
                        ),
                        "export inside the project (e.g. exports/rocket.glb); to save it anywhere else, use File > Export in the app",
                    ));
                }
            };
            let shown = layout::rel_path(root, &abs).unwrap_or_else(|| abs.display().to_string());
            if let Some(why) = protected(root, &abs) {
                return Err(with_hint(
                    err(
                        ApiErrorCode::InvalidInput,
                        format!("`{what}` is {why}; nothing written"),
                    ),
                    "export into a folder of its own, e.g. exports/",
                ));
            }
            Ok(Target {
                abs: Some(abs),
                shown,
                what,
            })
        })
        .collect::<Result<Vec<Target>, ApiError>>()
        .and_then(one_file_each)
}

/// Why `abs` is never an export's destination, if it is not (A7): the
/// project's sources and manifest (the model would be replaced by a mesh),
/// its library, its session state under `.rw/` (the lock, the history), and
/// a repository's `.git/`. Names are compared without case, as a disk that
/// ignores case (macOS by default) resolves them; a path outside the
/// project is checked for `.rw/` and `.git/` only.
fn protected(root: &Path, abs: &Path) -> Option<&'static str> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let rel = layout::rel_path(&root, abs).map(|r| r.to_lowercase());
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
    let rel = rel?;
    if rel == layout::MANIFEST || rel == layout::MANIFEST_JSON {
        return Some("the project's manifest");
    }
    if segments.first().is_some_and(|s| s == "lib") {
        return Some("in lib/, the project's library");
    }
    if layout::is_source(&rel) {
        return Some("a project source file");
    }
    None
}

/// Refuses targets that are one file on disk (A6): the same path once
/// links are followed, the same existing file, or two names in one folder
/// that differ only in case (one file on a disk that ignores case). Each
/// would replace the other and lose a part.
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
            let same = pa == pb
                || folded(pa) == folded(pb)
                || inode(pa).is_some_and(|x| inode(pb) == Some(x));
            if same {
                return Err(with_hint(
                    err(
                        ApiErrorCode::InvalidInput,
                        format!(
                            "`{}` and `{}` are one file on this disk, so one part would replace the other; nothing written",
                            a.what, b.what
                        ),
                    ),
                    "remove the link or the file with the clashing name, or export to an empty folder",
                ));
            }
        }
    }
    Ok(list)
}

/// Writes the computed files to their targets, unless `dry_run`, and returns
/// the result with its paths filled in. Each file is written atomically; a
/// failure part-way stops and names the files already written (they are
/// complete), because several files cannot be written as one.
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
        let mut written: Vec<&str> = Vec::new();
        for (file, target) in files.iter().zip(targets) {
            let Some(abs) = &target.abs else {
                return Err(with_hint(
                    err(ApiErrorCode::InvalidInput, "export needs a path"),
                    "pass path (e.g. exports/rocket.glb), or dry_run: true to compute the export without writing",
                ));
            };
            if let Err(e) = fsutil::write_atomic(abs, &file.bytes) {
                let mut failed = err(ApiErrorCode::Io, format!("{}: {e}", target.what));
                if !written.is_empty() {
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

/// The whole rocket as closed solids (R7.5), start to finish: every
/// component with a solid, where the model puts it, every instance, cuts
/// and tab slots applied ([`rw_solid::plan::plan_rocket`]); then the part
/// export's own targets, compute and delivery. One file: `rocket.stl`, every
/// solid's triangles under one header, or `rocket.3mf`, one object per
/// solid. A path that is a folder takes that name inside it.
pub(crate) fn export_rocket(
    root: &Path,
    model: &EvaluatedModel,
    i: &ExportFileIn,
    target: Option<&str>,
    step: bool,
    writable: Vec<ExportFormat>,
) -> Result<ExportOut, ApiError> {
    let request = part_request(i)?;
    let mut plan = rw_solid::plan::plan_rocket(model, &request, BuildCaps { step }).map_err(|e| {
        let mut out = api_error(&e);
        if e.kind == SolidErrorKind::NotExportable && e.component.is_none() {
            out.hint = Some(
                "add a nose cone, body tube or fin set; parachutes, streamers, shock cords and mass components have no solid".into(),
            );
        }
        out
    })?;
    refuse_model_errors(model, &plan)?;
    let names: Vec<String> = plan.files.iter().map(|f| f.name.clone()).collect();
    check_approved(i, &model.model_hash, &names)?;
    let targets = targets(root, target, &names, i.allow_outside, true)?;
    let computed = compute(model, &mut plan, i.format, writable)?;
    let mut out = deliver(computed, &targets, i.dry_run)?;
    out.approval = Some(approval(&model.model_hash, names));
    Ok(out)
}

/// A part export, start to finish: plan, place the files, compute, write.
/// `target` is the call's path (`None` on a dry run that gave none), `step`
/// whether this build has the STEP backend, `writable` its format list.
pub(crate) fn export(
    root: &Path,
    model: &EvaluatedModel,
    i: &ExportFileIn,
    target: Option<&str>,
    step: bool,
    writable: Vec<ExportFormat>,
) -> Result<ExportOut, ApiError> {
    let mut plan = plan_parts(model, i, step)?;
    let names: Vec<String> = plan.files.iter().map(|f| f.name.clone()).collect();
    check_approved(i, &model.model_hash, &names)?;
    let targets = targets(root, target, &names, i.allow_outside, true)?;
    let computed = compute(model, &mut plan, i.format, writable)?;
    let mut out = deliver(computed, &targets, i.dry_run)?;
    out.approval = Some(approval(&model.model_hash, names));
    Ok(out)
}

#[cfg(test)]
mod delivery;
#[cfg(test)]
mod evaluated;
#[cfg(test)]
mod tests;
