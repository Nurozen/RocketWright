//! Part export as STEP (R9): the exact solid of one planned part, built by
//! the STEP kernel (`rw-occt-sys`, feature `step`), checked, measured,
//! written and read back. Gated as `cea_dispatch.rs` is: without the
//! feature [`BACKEND`] is false, the session answers the stable error of
//! R5.6 before any work, and [`step_part`] says the same if it is reached.
//!
//! `export_parts.rs` calls [`step_part`] once per STEP file, after the mesh
//! backend has evaluated and checked the same placed tree and the plan has
//! been settled by that evaluation (`rw_solid::ExportPlan::settle`). So a
//! STEP export always has the mesh volume beside its own (R9.6), its
//! expected solid and shell counts are the mesh's, an independent
//! evaluation (a cut that splits a part or seals a hole inside it, a merge
//! whose parts do not touch; deviation 37), and its placement is the
//! mesh's, corrected for a part a cut lifted off the bed.
//!
//! The order, every step of which can fail with an error naming the
//! component (R9.6):
//!
//! 1. Lower the placed tree to a B-rep program (`rw_solid::brep::lower`, at
//!    the export's tolerance; pure Rust decides every surface).
//! 2. Build it. A failed record names its node and component.
//! 3. Check it: valid, closed, no edge on more than two faces (F14), and the
//!    evaluated mesh's solid and shell counts ([`PlannedSolid::expect`]
//!    once settled; deviations 33 and 37).
//! 4. Measure it by adaptive integration at [`rw_occt_sys::VOLUME_EPS`]
//!    (F17). The kernel's own estimate of the integration error can exceed
//!    what was asked (1.1e-8 on the kit's nose), so that estimate alone
//!    rejects nothing: the volumes that matter are compared instead, the
//!    read-back's below and the mesh's here. Against the mesh volume of the
//!    same tree (R9.6, `rw_solid::diag::step_volume`): within R3.4's bound
//!    it agrees; past it, the `RW-W305` warning naming both numbers; past
//!    it by more than [`rw_solid::diag::STEP_VOLUME_BROKEN_REL`] of the
//!    volume, an error, since a solid that lost a gross share of its volume
//!    (a fuse once kept only a fin's tab) passes every count check and is
//!    a broken file.
//! 5. Write the file with R9.1's header: the file name, the epoch as time
//!    stamp, no author or organisation, `RocketWright <version>` as the
//!    originating system, and the product named after the component and
//!    the solid (`Fins (fins)`).
//! 6. Read the bytes back: the same counts, the same faces per surface type,
//!    and the same volume to [`ROUND_TRIP_REL`].

// Without the kernel only the gate and its error are reached; the helpers
// stay compiled, and tested, in every build.
#![cfg_attr(not(feature = "step"), allow(dead_code))]

use std::collections::BTreeMap;

use rw_model::diag::Diagnostic;
use rw_solid::diag::StepVolume;
use rw_solid::{MeshSolid, PlannedSolid, SolidError, SolidErrorKind, Topology};

/// True when this build links the STEP kernel (R9.9).
pub(crate) const BACKEND: bool = rw_occt_sys::LINKED;

/// R9.6: the read-back volume against the written one, relative. Wider than
/// the spec's 1e-9: reading a file back rebuilds its curves, which moved one
/// sound solid of the sweep (an ogive transition) by 2.3e-8. A face lost or
/// bent is orders of magnitude past 1e-6, and a user's tolerance is too.
pub(crate) const ROUND_TRIP_REL: f64 = 1e-6;

/// One STEP file, computed and checked, not yet written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StepPart {
    pub bytes: Vec<u8>,
    /// Solids in the file: 1, or a merge's parts that do not touch.
    pub solids: u32,
    /// Faces over all solids (R9.7).
    pub faces: u32,
    /// Faces per surface type, lower case (`plane`, `bspline`), only the
    /// types present (R9.7).
    pub faces_by_surface: BTreeMap<String, u32>,
    /// The exact solid's volume, mm^3.
    pub volume_mm3: f64,
    /// The exact bounding box in the file's frame, mm.
    pub min_mm: [f64; 3],
    pub max_mm: [f64; 3],
    /// The mesh backend's volume for the same tree, mm^3 (R9.6).
    // Judged in `step_part`; kept for the tests.
    #[allow(dead_code)]
    pub mesh_volume_mm3: f64,
    /// R3.4's bound on the two volumes' difference: twice the tolerance
    /// times the mesh's area, mm^3.
    #[allow(dead_code)]
    pub volume_bound_mm3: f64,
    /// `RW-W305` when the two volumes differ by more than the bound but not
    /// grossly; the session reports it beside the file (R6.2, R6.4).
    pub volume_warning: Option<Diagnostic>,
}

/// The exact volume against the mesh's (R9.6): `Ok` with the warning, if
/// any; a gross difference is a failed check naming the solid's first
/// component.
fn judge_volume(
    solid: &PlannedSolid,
    step_mm3: f64,
    mesh: &MeshSolid,
    bound_mm3: f64,
) -> Result<Option<Diagnostic>, SolidError> {
    let component = solid.component_ids.first();
    match rw_solid::diag::step_volume(
        &solid.name,
        component.map(String::as_str),
        step_mm3,
        mesh.volume,
        bound_mm3,
    ) {
        StepVolume::Agrees => Ok(None),
        StepVolume::Warn(d) => Ok(Some(d)),
        StepVolume::Broken(message) => {
            let mut e = SolidError::new(SolidErrorKind::CheckFailed, message);
            e.component = component.cloned();
            Err(e)
        }
    }
}

/// The names R9.1 puts in a STEP file.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StepNames<'a> {
    /// The file's own name (`fins.step`): `FILE_NAME.name`.
    pub file: &'a str,
    /// The product's id and name: the component's name and the solid's.
    pub product: &'a str,
}

/// R9.1's originating system.
fn originating_system() -> String {
    format!("RocketWright {}", env!("CARGO_PKG_VERSION"))
}

/// Shells per solid as the settled plan expects them (deviation 33): the
/// mesh's total. One solid has every shell; several (a part a cut goes
/// through, a merge of parts that do not touch) have one each plus the
/// sealed cavities, which the count holds in total only: the kernel's own
/// split is taken when it has the right total and gives every solid at
/// least its outer shell.
fn shells_per_solid(expect: Topology, found: &[u32]) -> Vec<u32> {
    let n = expect.solids as usize;
    if n == 1 {
        return vec![expect.shells];
    }
    if found.len() == n
        && found.iter().all(|&s| s >= 1)
        && found.iter().sum::<u32>() == expect.shells
    {
        return found.to_vec();
    }
    let mut each = vec![1; n];
    if let Some(first) = each.first_mut() {
        *first += expect.shells.saturating_sub(expect.solids);
    }
    each
}

/// The faces per surface type as `ExportOut` lists them: the kernel's type
/// names in lower case, types with no face left out.
fn census(names: &[&str], counts: &[u32]) -> BTreeMap<String, u32> {
    names
        .iter()
        .zip(counts)
        .filter(|(_, n)| **n > 0)
        .map(|(name, n)| (name.to_ascii_lowercase(), *n))
        .collect()
}

/// The STEP file of `solid`, whose placed tree `mesh` is the mesh backend's
/// evaluation of, at `tolerance_mm` (the export's fit tolerance). Nothing is
/// written. Every failure is a [`SolidError`] naming the node and component
/// when the kernel knows them; the caller names the solid's first component
/// otherwise.
#[cfg(feature = "step")]
pub(crate) fn step_part(
    solid: &PlannedSolid,
    mesh: &MeshSolid,
    tolerance_mm: f64,
    names: StepNames<'_>,
) -> Result<StepPart, SolidError> {
    use rw_occt_sys::{SURFACE_TYPES, Solid, StepHeader, VOLUME_EPS};

    let program = rw_solid::brep::lower(&solid.placed(), tolerance_mm)?;
    let bytes = program.to_bytes()?;
    let built =
        Solid::build(&bytes).map_err(|e| kernel_error("could not build the exact solid", e))?;
    let check = built
        .check()
        .map_err(|e| kernel_error("could not check the exact solid", e))?;
    let expect = solid.expect;
    let shells = shells_per_solid(expect, &check.shells_per_solid);
    check
        .require_sound(expect.solids, &shells)
        .map_err(|e| kernel_error("the exact solid failed its check", e))?;
    let measured = built
        .measure(VOLUME_EPS)
        .map_err(|e| kernel_error("could not measure the exact solid", e))?;
    if !(measured.volume.is_finite() && measured.volume > 0.0) {
        return Err(SolidError::new(
            SolidErrorKind::Brep,
            format!(
                "the exact solid measures {} mm^3, not a positive volume",
                measured.volume
            ),
        ));
    }
    let volume_bound_mm3 = 2.0 * tolerance_mm * mesh.area;
    #[cfg(test)]
    let judged = tests::volume_hook(measured.volume, volume_bound_mm3);
    #[cfg(not(test))]
    let judged = measured.volume;
    let volume_warning = judge_volume(solid, judged, mesh, volume_bound_mm3)?;

    let system = originating_system();
    let header = StepHeader {
        name: names.file,
        product: names.product,
        originating_system: &system,
        ..StepHeader::default()
    };
    let step = built
        .write_step(&header)
        .map_err(|e| kernel_error("could not write the STEP file", e))?;
    drop(built);

    let back = Solid::read_step(&step)
        .map_err(|e| kernel_error("the STEP file it wrote does not read back", e))?;
    let again = back
        .check()
        .map_err(|e| kernel_error("could not check the STEP file it wrote", e))?;
    again
        .require_sound(expect.solids, &shells)
        .map_err(|e| kernel_error("the STEP file it wrote reads back unsound", e))?;
    if again.surfaces != check.surfaces {
        return Err(SolidError::new(
            SolidErrorKind::Brep,
            format!(
                "the STEP file reads back with faces {}, not the {} written",
                again.surface_text(),
                check.surface_text()
            ),
        ));
    }
    let back_volume = back
        .measure(VOLUME_EPS)
        .map_err(|e| kernel_error("could not measure the STEP file it wrote", e))?
        .volume;
    let rel = ((back_volume - measured.volume) / measured.volume).abs();
    // A NaN fails too.
    if rel.is_nan() || rel > ROUND_TRIP_REL {
        return Err(SolidError::new(
            SolidErrorKind::Brep,
            format!(
                "the STEP file reads back as {back_volume} mm^3, not the {} mm^3 written ({rel:.1e} relative, limit {ROUND_TRIP_REL:e})",
                measured.volume
            ),
        ));
    }

    Ok(StepPart {
        bytes: step,
        solids: check.solids,
        faces: check.faces,
        faces_by_surface: census(&SURFACE_TYPES, &check.surfaces),
        volume_mm3: measured.volume,
        min_mm: measured.min,
        max_mm: measured.max,
        mesh_volume_mm3: mesh.volume,
        volume_bound_mm3,
        volume_warning,
    })
}

/// Without the backend: the stable error of R5.6. The session refuses STEP
/// before planning, so this is reached only if that gate moves.
#[cfg(not(feature = "step"))]
pub(crate) fn step_part(
    _solid: &PlannedSolid,
    _mesh: &MeshSolid,
    _tolerance_mm: f64,
    _names: StepNames<'_>,
) -> Result<StepPart, SolidError> {
    Err(SolidError::new(
        SolidErrorKind::StepUnavailable,
        crate::export_parts::STEP_UNAVAILABLE,
    ))
}

/// A kernel failure as the solid layer's error: an unsound solid is a failed
/// check (as R4.8 is for meshes), anything else a B-rep failure. The node
/// and component are the kernel's, from the program's marks.
#[cfg(feature = "step")]
fn kernel_error(what: &str, e: rw_occt_sys::Error) -> SolidError {
    let kind = match e.kind {
        rw_occt_sys::ErrorKind::Unsound => SolidErrorKind::CheckFailed,
        _ => SolidErrorKind::Brep,
    };
    let mut message = format!("{what}: {}", e.message);
    if let Some(record) = e.record {
        message.push_str(&format!(" (program record {record})"));
    }
    let mut out = SolidError::new(kind, message);
    out.node = e.node;
    out.component = e.component;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::Cell;

    thread_local! {
        /// What a test does to the exact volume before it is judged against
        /// the mesh's: `(scale, bounds added)`.
        static VOLUME: Cell<(f64, f64)> = const { Cell::new((1.0, 0.0)) };
    }

    /// Called where the exact volume is judged: the measured volume, as a
    /// test has bent it. The file and its read-back keep the true one.
    pub(super) fn volume_hook(volume: f64, bound: f64) -> f64 {
        let (scale, bounds) = VOLUME.with(Cell::get);
        volume * scale + bounds * bound
    }

    /// Runs `f` with the exact volume bent so, and puts it back after.
    #[cfg(feature = "step")]
    fn with_volume<T>(scale: f64, bounds: f64, f: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                VOLUME.with(|v| v.set((1.0, 0.0)));
            }
        }
        let _reset = Reset;
        VOLUME.with(|v| v.set((scale, bounds)));
        f()
    }

    #[test]
    fn one_solid_holds_every_shell() {
        let expect = Topology {
            solids: 1,
            shells: 2,
        };
        assert_eq!(shells_per_solid(expect, &[1]), [2]);
    }

    #[test]
    fn several_solids_take_the_kernels_split_when_it_adds_up() {
        let expect = Topology {
            solids: 3,
            shells: 4,
        };
        assert_eq!(shells_per_solid(expect, &[1, 2, 1]), [1, 2, 1]);
        // A split that does not add up is not believed; the check fails.
        assert_eq!(shells_per_solid(expect, &[1, 1, 1]), [2, 1, 1]);
        assert_eq!(shells_per_solid(expect, &[0, 3, 1]), [2, 1, 1]);
        assert_eq!(
            shells_per_solid(
                Topology {
                    solids: 2,
                    shells: 2
                },
                &[1]
            ),
            [1, 1]
        );
    }

    #[test]
    fn census_is_lower_case_and_leaves_out_absent_types() {
        let got = census(&["Plane", "Cylinder", "BSpline"], &[14, 0, 2]);
        assert_eq!(
            got.into_iter().collect::<Vec<_>>(),
            [("bspline".to_string(), 2), ("plane".to_string(), 14)]
        );
    }

    #[test]
    fn originating_system_names_the_version() {
        assert_eq!(
            originating_system(),
            format!("RocketWright {}", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn backend_follows_the_feature() {
        assert_eq!(BACKEND, cfg!(feature = "step"));
    }

    /// The kit, in a fresh session (dry runs write nothing).
    #[cfg(feature = "step")]
    fn kit_session(tag: &str) -> (crate::testutil::TempDir, crate::Session) {
        fn copy(from: &std::path::Path, to: &std::path::Path) {
            std::fs::create_dir_all(to).unwrap();
            for e in std::fs::read_dir(from).unwrap() {
                let e = e.unwrap();
                let dst = to.join(e.file_name());
                if e.file_type().unwrap().is_dir() {
                    copy(&e.path(), &dst);
                } else {
                    std::fs::copy(e.path(), &dst).unwrap();
                }
            }
        }
        let d = crate::testutil::TempDir::new(tag);
        let from =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/printable-kit");
        copy(&from, d.path());
        let s = crate::Session::open(d.path(), crate::SessionOptions::writer()).unwrap();
        (d, s)
    }

    #[cfg(feature = "step")]
    fn step_dry_run(s: &mut crate::Session, ids: &[&str], merge: bool) -> rw_api::ExportOut {
        match step_call(s, ids, merge) {
            Ok(o) => o,
            Err(e) => panic!("{e:?}"),
        }
    }

    #[cfg(feature = "step")]
    fn step_call(
        s: &mut crate::Session,
        ids: &[&str],
        merge: bool,
    ) -> Result<rw_api::ExportOut, rw_api::ApiError> {
        use rw_api::{CallCtx, Command, ExportFileIn, ExportFormat, Origin, Response};
        let ctx = CallCtx {
            origin: Origin::Cli,
            thread: None,
            tool_call: None,
            label: None,
        };
        let i = ExportFileIn {
            format: ExportFormat::Step,
            components: ids.iter().map(|s| s.to_string()).collect(),
            merge,
            dry_run: true,
            ..ExportFileIn::default()
        };
        match s.execute(&Command::ExportFile(i), &ctx) {
            Ok(Response::ExportFile(o)) => Ok(o),
            Err(e) => Err(e),
            other => panic!("{other:?}"),
        }
    }

    /// The codes of an export's diagnostics.
    #[cfg(feature = "step")]
    fn codes(o: &rw_api::ExportOut) -> Vec<&str> {
        o.diagnostics.iter().map(|d| d.code.as_str()).collect()
    }

    /// R9.6: the kit's parts agree with their meshes, so no `RW-W305`.
    #[cfg(feature = "step")]
    #[test]
    fn the_kit_parts_agree_with_their_meshes() {
        let (_d, mut s) = kit_session("step-agree");
        for id in ["fins", "nose", "ring_fwd"] {
            let o = step_dry_run(&mut s, &[id], false);
            assert!(!codes(&o).contains(&"RW-W305"), "{id}: {:?}", o.diagnostics);
        }
    }

    /// R9.6, R6.2: an exact volume past R3.4's bound, but not grossly, is
    /// written with `RW-W305` naming both volumes.
    #[cfg(feature = "step")]
    #[test]
    fn a_volume_past_the_bound_is_a_warning_naming_both() {
        let (_d, mut s) = kit_session("step-w305");
        let o = with_volume(1.0, 1.2, || step_dry_run(&mut s, &["ring_fwd"], false));
        let d = o
            .diagnostics
            .iter()
            .find(|d| d.code == "RW-W305")
            .unwrap_or_else(|| panic!("no RW-W305: {:?}", o.diagnostics));
        assert_eq!(d.path.as_deref(), Some("/c/ring_fwd"));
        assert!(d.message.contains("ring_fwd"), "{}", d.message);
        // Both volumes, their difference and the bound.
        assert_eq!(d.message.matches(" mm^3").count(), 4, "{}", d.message);
        assert_eq!(o.files.len(), 1, "the file is still made");
    }

    /// A fuse once kept only a fin's tab, 360 of 12,206 mm^3, and passed
    /// every count check: the mesh volume catches it, and the export fails
    /// naming the component.
    #[cfg(feature = "step")]
    #[test]
    fn a_solid_that_lost_most_of_its_volume_fails() {
        let (_d, mut s) = kit_session("step-lost");
        let e = with_volume(360.0 / 12_206.0, 0.0, || {
            step_call(&mut s, &["fins"], false)
        })
        .expect_err("a broken solid exported");
        assert_eq!(e.code, rw_api::ApiErrorCode::Internal);
        assert!(e.message.contains("`fins`"), "{}", e.message);
        assert!(
            e.message.contains("lost or gained material"),
            "{}",
            e.message
        );
        assert!(e.message.contains("nothing was written"), "{}", e.message);
        // The hook is put back: the same part exports again.
        assert!(step_call(&mut s, &["fins"], false).is_ok());
    }

    /// F13 in one process, as the sidecar runs: the kernel's process-wide
    /// counters do not leak into a second export of the same part.
    #[cfg(feature = "step")]
    #[test]
    fn two_exports_in_one_process_are_byte_identical() {
        let (_d, mut s) = kit_session("step-twice");
        let first = step_dry_run(&mut s, &["ring_fwd"], false);
        let _other = step_dry_run(&mut s, &["fins"], false);
        let second = step_dry_run(&mut s, &["ring_fwd"], false);
        assert_eq!(first.sha256, second.sha256);
        assert_eq!(first.bytes, second.bytes);
        let solid = &first.solids[0];
        assert_eq!(solid.triangles, None, "R9.7: no triangle count for STEP");
        assert!(solid.faces.unwrap() > 0);
        assert_eq!(
            solid.faces_by_surface.values().sum::<u32>(),
            solid.faces.unwrap()
        );
    }

    /// Deviation 37: three parts merged that do not touch are three solids
    /// in one file, the count the mesh evaluation found.
    #[cfg(feature = "step")]
    #[test]
    fn a_loose_merge_is_one_file_of_several_solids() {
        let (_d, mut s) = kit_session("step-loose");
        let o = step_dry_run(&mut s, &["bulkhead", "ring_fwd", "ring_aft"], true);
        assert_eq!(o.files.len(), 1);
        assert_eq!(o.solids.len(), 1);
        assert_eq!(o.solids[0].parts, 3);
    }
}
