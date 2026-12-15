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
//!    A merged solid is also checked for parts that only touch, and its
//!    connected-part count becomes the plan's expected solid count.
//! 4. [`deliver`] writes, and only now: every byte exists before the first
//!    write, a dry run stops short of it, and a write that fails part-way
//!    says which files are already on disk.
//!
//! The whole-rocket exports (`ork`, `rasp`, `glb`, `stl` with no ids, `csv`)
//! make their bytes in `session/interop_cmd.rs` and share steps 2 and 4.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use rw_api::{
    ApiError, ApiErrorCode, ExportFileIn, ExportFormat, ExportFormatAvailability, ExportInstances,
    ExportOptionsUsed, ExportOut, ExportPlacement, ExportSkipped, ExportedFile, ExportedSolid,
};
use rw_model::EvaluatedModel;
use rw_solid::{
    BuildCaps, ExportPlan, Instances, MeshOptions, MeshSolid, PartFormat, PartRequest, Placement,
    PlannedSolid, SolidError, SolidErrorKind,
};
use rw_units::QLength;

use crate::fsutil;
use crate::layout::{self, sha256_hex};

/// The stable answer to a STEP export from a build without the backend
/// (R5.6). Surfaces match on this text.
pub(crate) const STEP_UNAVAILABLE: &str = "this build cannot write STEP";

/// True when this build writes parts in `format`. A part format joins here
/// when its writer is wired in; until then it answers "not available yet".
/// STEP is decided by the backend instead ([`STEP_UNAVAILABLE`]).
pub(crate) const fn writes_parts(format: ExportFormat) -> bool {
    matches!(format, ExportFormat::Stl | ExportFormat::ThreeMf)
}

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
        "parts export as stl or 3mf; the whole rocket exports as ork, glb or stl",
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
        | SolidErrorKind::Unsupported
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
    rw_solid::plan(model, &request, BuildCaps { step }).map_err(|e| {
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
        out
    })
}

/// Runs `work` for one solid. A panic inside it (the mesh kernel is a
/// third-party crate) becomes an error instead of unwinding through the
/// session (R4.6), and any error is named after the solid's first component,
/// except the one that already names the two parts it is about.
fn guarded<T>(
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
fn six(v: f64) -> f64 {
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
/// A merged solid (R2.3) gets two things here that only its evaluation can
/// give: the check for parts that touch without sharing volume, which is an
/// error naming the two; and its expected solid count, written back into
/// the plan, since parts of a merge that do not touch stay separate and the
/// export still succeeds.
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
        if merged {
            solid.expect = rw_solid::fuse::expect_after(solid.expect, mesh.parts);
        }
        meshes.push(mesh);
    }
    let plan = &*plan;

    let mut triangles: Vec<Option<u64>> = vec![None; plan.solids.len()];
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
        let bytes = match format {
            ExportFormat::Stl => {
                // One solid per STL file (R7.2); the plan lays them out so.
                let (&[solid], &[index]) = (&held[..], &file.solids[..]) else {
                    return Err(internal("an STL file holds exactly one solid"));
                };
                let written = guarded(solid, || rw_solid::write::stl(&meshes[index], &solid.name))?;
                triangles[index] = Some(u64::from(written.triangles));
                written.bytes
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
            entities: Vec::new(),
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
            ExportedSolid {
                name: solid.name.clone(),
                component_ids: solid.component_ids.clone(),
                instance: solid.instance,
                size_mm: mesh.bbox.size().map(six),
                min_mm: at(mesh.bbox.min),
                max_mm: at(mesh.bbox.max),
                volume_mm3: six(mesh.volume),
                parts: mesh.parts,
                triangles: triangles[k],
                cuts: solid.cuts,
                tab_slots: solid.tab_slots,
                faces: None,
                faces_by_surface: Default::default(),
            }
        })
        .collect();

    let o = &plan.options;
    let out = ExportOut {
        skipped: plan.skipped.iter().map(|s| s.id.clone()).collect(),
        approximated: plan.approximated.clone(),
        files: listed,
        solids,
        diagnostics: plan.diagnostics.clone(),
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
            Ok(Target {
                abs: Some(abs),
                shown,
                what,
            })
        })
        .collect()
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
    let targets = targets(root, target, &names, i.allow_outside, true)?;
    let computed = compute(model, &mut plan, i.format, writable)?;
    deliver(computed, &targets, i.dry_run)
}

#[cfg(test)]
mod tests;
