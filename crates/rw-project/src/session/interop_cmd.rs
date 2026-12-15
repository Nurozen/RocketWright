//! `import_file` and `export_file` on a session (M2.5, M2.6). The bodies
//! live in [`crate::interop`]; this applies them through the mutation
//! pipeline (one history step per import) and writes exports.

use std::collections::BTreeMap;
use std::path::Path;

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, ExportFileIn, ExportFormat, ExportOut, ImportFileIn,
    ImportKind, ImportOut,
};

use super::{Session, err, io_err, lib_hash_map, patch_error, with_hint};
use crate::interop::{self, DirCache, Plan};
use crate::layout::{self, sha256_hex};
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
            for (p, b) in &lib_files {
                fsutil::write_atomic(&self.root.join(p), b).map_err(|e| io_err(p, e))?;
            }
        }
        let old_library = std::mem::replace(&mut self.library, new_library);
        let old_hashes = std::mem::replace(&mut self.lib_hashes, lib_hash_map(&lib));
        let tool = Some("import_file");
        let out = self.commit(next, writes, dry_run, ctx, tool, title);
        if dry_run || out.is_err() {
            self.library = old_library;
            self.lib_hashes = old_hashes;
        }
        Ok(ImportOut {
            mutation: out?,
            imported,
            diagnostics,
        })
    }

    pub(super) fn export_file(&mut self, i: &ExportFileIn) -> Result<ExportOut, ApiError> {
        export_gate(i)?;
        let target = export_path(i)?;
        let (model, _) = self.evaluated(i.config.as_deref())?;
        let mut skipped = Vec::new();
        let mut approximated = Vec::new();
        let bytes = match i.format {
            ExportFormat::Ork => {
                let disk = self.disk_lib()?;
                let (bytes, left_out, approx) =
                    interop::ork(&model, self.store.sources(), &self.library, &disk);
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
                rw_geom::mesh_glb(&rw_geom::build(&model), &rw_geom::MeshOptions::default())
            }
            ExportFormat::Stl => interop::stl(&rw_geom::build(&model), 64),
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
                std::fs::read(&p).map_err(|e| io_err(runs::SERIES_FILE, e))?
            }
            // `export_gate` answers these first; no writer is behind them yet.
            ExportFormat::ThreeMf | ExportFormat::Step | ExportFormat::Dxf | ExportFormat::Svg => {
                return Err(not_available_yet(&format!("{} export", i.format.name())));
            }
        };
        // A dry run with no path names the file it would write and checks no
        // folder (R7.1); with a path it still must land inside the project.
        let Some(target) = target else {
            return Ok(ExportOut {
                path: whole_rocket_name(i.format),
                bytes: bytes.len() as u64,
                sha256: sha256_hex(&bytes),
                skipped,
                approximated,
                dry_run: true,
                writable_formats: writable_formats(),
                ..ExportOut::default()
            });
        };
        let path = Path::new(target);
        let abs = match layout::resolve_inside(&self.root, path) {
            Some(abs) => abs,
            None if i.allow_outside => {
                if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    self.root.join(path)
                }
            }
            None => {
                return Err(with_hint(
                    err(
                        ApiErrorCode::InvalidInput,
                        format!("`{target}` is outside the project; nothing written"),
                    ),
                    "export inside the project (e.g. exports/rocket.glb); to save it anywhere else, use File > Export in the app",
                ));
            }
        };
        if !i.dry_run {
            fsutil::write_atomic(&abs, &bytes).map_err(|e| io_err(target, e))?;
        }
        let shown = layout::rel_path(&self.root, &abs).unwrap_or_else(|| abs.display().to_string());
        Ok(ExportOut {
            path: shown,
            bytes: bytes.len() as u64,
            sha256: sha256_hex(&bytes),
            skipped,
            approximated,
            dry_run: i.dry_run,
            writable_formats: if i.dry_run {
                writable_formats()
            } else {
                Vec::new()
            },
            ..ExportOut::default()
        })
    }
}

/// True when the STEP backend is linked into this build. It is not, until the
/// STEP lane lands it behind a cargo feature; this is then the one place that
/// learns of it.
const STEP_BACKEND: bool = false;

/// The stable answer to a STEP export from a build without the backend
/// (R5.6). Surfaces match on this text.
pub(crate) const STEP_UNAVAILABLE: &str = "this build cannot write STEP";

/// The formats this build can write, in contract order (R6.1): the
/// whole-rocket formats today; part formats join as their writers land, and
/// `step` only in a build with the backend.
fn writable_formats() -> Vec<ExportFormat> {
    ExportFormat::ALL
        .into_iter()
        .filter(|f| match f {
            ExportFormat::Step => STEP_BACKEND,
            other => other.holds_whole_rocket(),
        })
        .collect()
}

/// Refuses what this build cannot export yet, before any work (R5.6, R2.1,
/// R6.3). What passes is a whole-rocket or run export, which behaves as it
/// did before parts could be exported.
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
    if matches!(i.format, ExportFormat::Dxf | ExportFormat::Svg) {
        return Err(not_available_yet(&format!("{name} export")));
    }
    if i.components.is_empty() {
        return match (i.format, options.first()) {
            // The whole rocket as STL is today's export, untouched (R2.1).
            (ExportFormat::Stl, None) => Ok(()),
            (ExportFormat::Stl, Some(option)) => Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    format!("`{option}` needs `components`: it applies to exported parts"),
                ),
                "pass components: [<id>, ...] (see model_get), or drop the option to export the whole rocket",
            )),
            _ => Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    format!(
                        "{name} export needs `components`: it holds parts, not the whole rocket"
                    ),
                ),
                "pass components: [<id>, ...] (see model_get); the whole rocket exports as stl or glb",
            )),
        };
    }
    Err(not_available_yet("component export"))
}

fn not_available_yet(what: &str) -> ApiError {
    with_hint(
        err(
            ApiErrorCode::NotImplemented,
            format!("{what} is not available yet"),
        ),
        "the whole rocket exports as ork, glb or stl",
    )
}

/// The path a call writes to: `None` only on a dry run that gave none. A
/// real write with no path is an error.
fn export_path(i: &ExportFileIn) -> Result<Option<&str>, ApiError> {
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
