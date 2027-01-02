//! `import_file` and `export_file` on a session (M2.5, M2.6). The bodies
//! live in [`crate::interop`]; this applies them through the mutation
//! pipeline (one history step per import). An export computes every byte
//! first and writes through [`crate::export_parts`], which also holds the
//! part export (`components`); a dry run writes nothing.

use std::collections::BTreeMap;
use std::path::Path;

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, ExportFileIn, ExportFormat, ExportInstances, ExportOut,
    ExportPlacement, ExportSkipped, ImportFileIn, ImportKind, ImportOut,
};

use super::{Session, err, io_err, lib_hash_map, patch_error, with_hint};
use crate::export_parts::{self, Computed, FileBytes, STEP_UNAVAILABLE, not_available_yet};
use crate::interop::{self, DirCache, Plan};
use crate::layout;
use crate::library::{Library, manifest_lib};
use crate::{fsutil, runs};

impl Session {
    fn disk_lib(&self) -> Result<BTreeMap<String, Vec<u8>>, ApiError> {
        Ok(layout::read_project(&self.root)
            .map_err(|e| io_err("reading the project", e))?
            .lib)
    }

    pub(super) fn import_file(
        &mut self,
        i: &ImportFileIn,
        ctx: &CallCtx,
    ) -> Result<ImportOut, ApiError> {
        if i.kind == ImportKind::Motor {
            return self.import_motor(Path::new(&i.path), i.dry_run, ctx);
        }
        let (abs, bytes) = interop::read_input(&self.root, &i.path)?;
        let name = abs
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| i.path.clone());
        let disk = self.disk_lib()?;
        let plan = interop::plan_ork(
            &bytes,
            &name,
            self.store.sources(),
            &disk,
            &DirCache::for_project(&self.root),
        )?;
        self.apply_plan(plan, disk, i.dry_run, ctx)
    }

    /// Applies an import plan as one mutation: library files first (not on
    /// a dry run), then the sources.
    pub(crate) fn apply_plan(
        &mut self,
        plan: Plan,
        disk: BTreeMap<String, Vec<u8>>,
        dry_run: bool,
        ctx: &CallCtx,
    ) -> Result<ImportOut, ApiError> {
        let Plan {
            target,
            lib_files,
            imported,
            diagnostics,
            title,
        } = plan;
        let (next, changes) = self.store.preview_target(target).map_err(patch_error)?;
        let writes: Vec<(String, Option<String>)> =
            changes.into_iter().map(|c| (c.path, c.text)).collect();
        let mut lib = disk;
        lib.extend(lib_files.iter().map(|(p, b)| (p.clone(), b.clone())));
        let new_library = Library::load(&lib, manifest_lib(next.sources()));
        if !dry_run {
            self.require_writable()?;
            // The commit comes after the files, and says so if there is none.
            let _ = self.copy_before_turn(ctx);
            for (p, b) in &lib_files {
                fsutil::write_atomic(&self.root.join(p), b).map_err(|e| io_err(p, e))?;
            }
        }
        let old_library = self.library.replace(new_library);
        let old_hashes = std::mem::replace(&mut self.lib_hashes, lib_hash_map(&lib));
        let tool = Some("import_file");
        let out = self.commit(next, writes, dry_run, ctx, tool, title);
        if dry_run || out.is_err() {
            self.library.replace(old_library);
            self.lib_hashes = old_hashes;
        }
        Ok(ImportOut {
            mutation: out?,
            imported,
            diagnostics,
        })
    }

    pub(super) fn export_file(&mut self, i: &ExportFileIn) -> Result<ExportOut, ApiError> {
        if i.assembly {
            return self.export_assembly(i);
        }
        if i.part.is_some() {
            return self.export_part(i);
        }
        match self.export_start(i)? {
            ExportStart::Done(out) => Ok(*out),
            ExportStart::Parts(mut ticket) => {
                let computed = ticket.compute()?;
                self.export_end(ticket, computed)
            }
        }
    }

    /// The first half of an export, under the session lock, on the project
    /// as it is on disk now ([`Session::catch_up`]): the checks,
    /// the model, and for parts (and the whole rocket as STL or 3MF) the
    /// planned, placed job with the cached bytes of the same plan, if any.
    /// Every other format is computed and written here.
    pub(crate) fn export_start(&mut self, i: &ExportFileIn) -> Result<ExportStart, ApiError> {
        // Entered from `execute`, and directly by the sidecar's shared path.
        self.catch_up();
        if i.part.is_some() || i.assembly {
            return Err(err(
                ApiErrorCode::Internal,
                "what the CAD worker writes is not exported this way",
            ));
        }
        // A read-only session writes no file; its dry runs still answer.
        if !i.dry_run {
            self.require_writable()?;
        }
        export_gate(i)?;
        let target = export_path(i)?;
        let model = self.export_model(i.config.as_deref())?;
        // Parts, and the whole rocket as STL or 3MF: planned, evaluated,
        // checked and written by the solid layer's driver (R7.5). The other
        // whole-rocket formats and runs keep the writers below.
        if !i.components.is_empty() || matches!(i.format, ExportFormat::Stl | ExportFormat::ThreeMf)
        {
            let job = export_parts::prepare(
                &self.root,
                &model,
                i,
                target,
                STEP_BACKEND,
                writable_formats(),
            )?;
            let key = job.key();
            return Ok(ExportStart::Parts(Box::new(ExportTicket {
                cached: self.export_cache.get(&key),
                seen: self.model.model_hash.clone(),
                job,
                key,
            })));
        }
        export_parts::refuse_model_errors(&model, export_parts::Scope::Project)?;
        self.export_whole(i, &model, target)
            .map(|out| ExportStart::Done(Box::new(out)))
    }

    /// The model an export or its preview is made from: the evaluated
    /// model, with the errors of the source files that do not load added
    /// to its diagnostics. Such a file is left out of the model (the whole
    /// model, when it is the rocket's), so the export must answer with its
    /// load error, not with what its absence makes of the rest
    /// ([`export_parts::refuse_model_errors`]).
    pub(crate) fn export_model(
        &self,
        config: Option<&str>,
    ) -> Result<rw_model::EvaluatedModel, ApiError> {
        let (mut model, _) = self.evaluated(config)?;
        model.diagnostics.extend(
            self.external_diags()
                .into_iter()
                .filter(|d| d.severity == rw_model::Severity::Error),
        );
        Ok(model)
    }

    /// The second half of a part export, under the session lock again: a
    /// write checks that the session may still write and that the model is
    /// the one the job was planned from (it may have changed while the
    /// solids were built without the lock), keeps the bytes for the next
    /// call of the same plan, then writes.
    pub(crate) fn export_end(
        &mut self,
        ticket: Box<ExportTicket>,
        computed: export_parts::Computed,
    ) -> Result<ExportOut, ApiError> {
        let ExportTicket { job, key, seen, .. } = *ticket;
        if job.writes() {
            self.require_writable()?;
            // An edit on disk during the build is a changed model too.
            self.catch_up();
            if self.model.model_hash != seen {
                return Err(with_hint(
                    err(
                        ApiErrorCode::Conflict,
                        "the model changed while this export was being built; nothing written",
                    ),
                    "export again: it builds the model as it is now",
                ));
            }
        }
        self.export_cache.put(key, &computed);
        job.finish(computed)
    }

    /// A whole-rocket export other than STL or 3MF (`ork`, `rasp`, `glb`)
    /// or a run's `csv`: its bytes, then where they go, then the write.
    fn export_whole(
        &mut self,
        i: &ExportFileIn,
        model: &rw_model::EvaluatedModel,
        target: Option<&str>,
    ) -> Result<ExportOut, ApiError> {
        let name = whole_rocket_name(i.format);
        let mut run_read: Option<String> = None;
        let mut skipped = Vec::new();
        let mut skipped_reasons = Vec::new();
        let mut approximated = Vec::new();
        let bytes = match i.format {
            ExportFormat::Ork => {
                let disk = self.disk_lib()?;
                let (bytes, left_out, approx) =
                    interop::ork(model, self.store.sources(), &self.library, &disk);
                skipped = left_out;
                approximated = approx;
                bytes
            }
            ExportFormat::Rasp => {
                let cfg = model
                    .config
                    .as_deref()
                    .and_then(|c| model.configs.get(c))
                    .ok_or_else(|| {
                        with_hint(
                            err(ApiErrorCode::InvalidInput, "the model has no configuration"),
                            "add a configuration with motors, or pass config",
                        )
                    })?;
                let mut curves = Vec::new();
                for m in &cfg.motors {
                    if let Some(c) = m.motor.as_deref().and_then(|r| self.library.motor(r))
                        && !curves
                            .iter()
                            .any(|x: &rw_motor::ThrustCurve| x.sha256 == c.sha256)
                    {
                        curves.push(c);
                    }
                }
                if curves.is_empty() {
                    return Err(with_hint(
                        err(
                            ApiErrorCode::InvalidInput,
                            format!("configuration `{}` has no resolved motors", cfg.id),
                        ),
                        "assign a motor (motor_search), or pass another config",
                    ));
                }
                interop::rasp(&curves).into_bytes()
            }
            ExportFormat::Glb => {
                // Their nodes are there and empty: the page draws them itself.
                let parts = (model.components.iter())
                    .filter(|c| matches!(c.shape, rw_model::EvalShape::Part(_)));
                skipped_reasons.extend(parts.map(|c| {
                    ExportSkipped {
                        id: c.id.clone(),
                        reason: "A custom part is not in a GLB; a STEP file has the whole rocket \
                             with them (`rw export step <path> --assembly`)."
                            .to_owned(),
                    }
                }));
                skipped.extend(skipped_reasons.iter().map(|s| s.id.clone()));
                rw_geom::mesh_glb(&rw_geom::build(model), &rw_geom::MeshOptions::default())
            }
            ExportFormat::Csv => {
                let r = i.run.as_deref().ok_or_else(|| {
                    with_hint(
                        err(ApiErrorCode::InvalidInput, "csv export needs a run"),
                        "pass run: <run-id> or a sim id (its latest run); see run_list",
                    )
                })?;
                let m = self.runs.find(r).ok_or_else(|| {
                    with_hint(
                        err(ApiErrorCode::NotFound, format!("no run `{r}`")),
                        "see run_list",
                    )
                })?;
                let p = self.runs.dir(&m.sim, &m.run_id).join(runs::SERIES_FILE);
                run_read = Some(m.run_id.clone());
                std::fs::read(&p).map_err(|e| io_err(runs::SERIES_FILE, e))?
            }
            // The whole rocket as STL or 3MF went to the solid layer above;
            // the other part formats with no components: `export_gate`
            // refuses them first.
            ExportFormat::Stl
            | ExportFormat::ThreeMf
            | ExportFormat::Step
            | ExportFormat::Dxf
            | ExportFormat::Svg => {
                return Err(not_available_yet(&format!("{} export", i.format.name())));
            }
        };
        // The approval binds the run the export read, not the ref it was
        // given (a sim's latest run changes).
        let digest =
            export_parts::options_digest(i, model.config.as_deref(), run_read.as_deref(), None);
        export_parts::check_approved(i, &model.model_hash, std::slice::from_ref(&name), &digest)?;
        // Compute, then write. A dry run with no path names the file it would
        // write and checks no folder (R7.1); with a path it still must land
        // inside the project, and a folder takes the file inside it, as a
        // part export's does.
        let targets = export_parts::targets(
            &self.root,
            target,
            std::slice::from_ref(&name),
            i.allow_outside,
        )?;
        let computed = Computed {
            out: ExportOut {
                skipped,
                skipped_reasons,
                approximated,
                writable_formats: if i.dry_run {
                    writable_formats()
                } else {
                    Vec::new()
                },
                ..ExportOut::default()
            },
            files: vec![FileBytes {
                name: name.clone(),
                bytes,
            }],
        };
        let mut out = export_parts::deliver(computed, &targets, i.dry_run)?;
        out.approval = Some(export_parts::approval(
            &model.model_hash,
            vec![name],
            digest,
        ));
        Ok(out)
    }
}

/// How an export call goes on after [`Session::export_start`].
#[derive(Debug)]
pub(crate) enum ExportStart {
    /// Answered: a whole-rocket or run export, written (or not, on a dry
    /// run) already.
    Done(Box<ExportOut>),
    /// A part export to build ([`ExportTicket`]).
    Parts(Box<ExportTicket>),
}

/// A part export planned under the session lock, to build without it and
/// finish under it again ([`Session::export_end`]).
#[derive(Debug)]
pub(crate) struct ExportTicket {
    pub(crate) job: export_parts::PartJob,
    /// The job's cache key ([`export_parts::PartJob::key`]).
    pub(crate) key: String,
    /// The session's model hash when the job was planned.
    pub(crate) seen: String,
    /// The bytes of the same plan, kept from the last export.
    pub(crate) cached: Option<export_parts::Computed>,
}

impl ExportTicket {
    /// Builds the export's bytes, or takes the kept ones; needs no session.
    pub(crate) fn compute(&mut self) -> Result<export_parts::Computed, ApiError> {
        match self.cached.take() {
            Some(c) => Ok(c),
            None => self.job.compute(),
        }
    }
}

/// `export_file` on a shared session (the sidecar): planned under the
/// session lock, built without it, and written under it again, so a long
/// build (STEP) does not hold every other call. The write re-checks the
/// model under the lock ([`Session::export_end`]): one writer, and nothing
/// written from a model that changed meanwhile. A custom part is built by the
/// CAD worker, and its export runs with [`super::execute_shared`].
pub fn export_file_shared(
    s: &super::SharedSession,
    i: &ExportFileIn,
) -> Result<ExportOut, ApiError> {
    let lock = || s.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let start = lock().export_start(i)?;
    let mut ticket = match start {
        ExportStart::Done(out) => return Ok(*out),
        ExportStart::Parts(t) => t,
    };
    let computed = ticket.compute()?;
    lock().export_end(ticket, computed)
}

/// True when the STEP backend is linked into this build (feature `step`).
const STEP_BACKEND: bool = export_parts::STEP_BACKEND;

/// The formats this build can write, in contract order (R6.1): the
/// whole-rocket formats and the part formats whose writers are wired in
/// (`stl` and `3mf` hold either), and `step` only in a build with the
/// backend.
fn writable_formats() -> Vec<ExportFormat> {
    ExportFormat::ALL
        .into_iter()
        .filter(|f| match f {
            ExportFormat::Step => STEP_BACKEND,
            other => other.holds_whole_rocket() || export_parts::writes_parts(*other),
        })
        .collect()
}

/// Refuses what this build cannot export yet, before any work (R5.6, R2.1,
/// R6.3). What passes is a whole-rocket or run export, or a part export in
/// a format whose writer is wired in. The whole rocket as STL or 3MF
/// (R7.5) takes the options that act on every solid (`tolerance`,
/// `tab_slots`, `slot_clearance`, `min_wall`) and refuses those that choose
/// or place parts: it is always every component, every instance, in
/// `design` placement, unmerged, so `merge`, `include_children`,
/// `instances: one`, `placement: print` and `bed` (the too-big warning is
/// for print placement) need `components`.
fn export_gate(i: &ExportFileIn) -> Result<(), ApiError> {
    let name = i.format.name();
    // One stable error for STEP, whatever else the call asks for.
    if i.format == ExportFormat::Step && !STEP_BACKEND {
        return Err(with_hint(
            err(ApiErrorCode::InvalidInput, STEP_UNAVAILABLE),
            "export stl or 3mf instead; STEP needs a RocketWright build with the STEP backend",
        ));
    }
    let options = i.part_options();
    if !i.format.holds_parts() {
        return match options.first() {
            None => Ok(()),
            Some(option) => Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    format!("`{option}` does not apply to {name}, which holds the whole rocket"),
                ),
                "parts export as stl, 3mf, step, dxf or svg",
            )),
        };
    }
    if i.components.is_empty() {
        return match i.format {
            ExportFormat::Stl | ExportFormat::ThreeMf => match parts_only(i).first() {
                None => Ok(()),
                Some(option) => Err(with_hint(
                    err(
                        ApiErrorCode::InvalidInput,
                        format!("`{option}` needs `components`: it applies to exported parts"),
                    ),
                    "pass components: [<id>, ...] (see model_get), or drop the option: the whole rocket is every component, every instance, where the model puts it",
                )),
            },
            _ => Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    format!(
                        "{name} export needs `components`: it holds parts, not the whole rocket"
                    ),
                ),
                if matches!(i.format, ExportFormat::Dxf | ExportFormat::Svg) {
                    "pass components: [<id>, ...], one flat part each (a fin set, centering ring, bulkhead or engine block; see model_get)"
                } else {
                    "pass components: [<id>, ...] (see model_get); the whole rocket exports as stl, 3mf or glb"
                },
            )),
        };
    }
    if export_parts::writes_parts(i.format) {
        Ok(())
    } else {
        Err(not_available_yet(&format!("{name} export")))
    }
}

/// The part options a whole-rocket export refuses (R7.5): those that
/// choose or place parts. `instances: all` and `placement: design` are what
/// the whole rocket is anyway, and pass.
fn parts_only(i: &ExportFileIn) -> Vec<&'static str> {
    let set = [
        ("include_children", i.include_children),
        ("merge", i.merge),
        ("instances", i.instances == Some(ExportInstances::One)),
        ("placement", i.placement == Some(ExportPlacement::Print)),
        ("bed", i.bed.is_some()),
    ];
    set.into_iter()
        .filter(|(_, on)| *on)
        .map(|(n, _)| n)
        .collect()
}

/// The path a call writes to: `None` only on a dry run that gave none. A
/// real write with no path is an error.
pub(super) fn export_path(i: &ExportFileIn) -> Result<Option<&str>, ApiError> {
    match i.path.as_deref() {
        Some(p) if !p.is_empty() => Ok(Some(p)),
        _ if i.dry_run => Ok(None),
        _ => Err(with_hint(
            err(ApiErrorCode::InvalidInput, "export needs a path"),
            "pass path (e.g. exports/rocket.glb), or dry_run: true to compute the export without writing",
        )),
    }
}

/// The bare file name a whole-rocket or run export reports on a dry run
/// with no path.
fn whole_rocket_name(format: ExportFormat) -> String {
    match format {
        ExportFormat::Rasp => "motors.eng".into(),
        ExportFormat::Csv => "flight.csv".into(),
        other => format!("rocket.{}", other.name()),
    }
}
