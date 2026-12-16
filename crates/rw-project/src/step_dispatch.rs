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
//! 6. Read the bytes back, with none of the reader's repairs that change
//!    geometry or topology (`Solid::read_step`), so the check sees the file
//!    as written and not a healed copy: the same counts, the same faces per
//!    surface type, and the same volume to [`ROUND_TRIP_REL`].
//!
//! A solid whose program, tolerance and expected counts are those of the
//! last one built in the same export ([`LastBuilt`]: the instances of a fin
//! set, laid on the bed one per file) skips steps 2 to 4 and 6: it is
//! written again under its own names, and its volume judged against its own
//! mesh.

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

/// Shells per solid as the settled plan expects them (deviation 33):
/// the mesh's own count for each of its connected solids (one each plus the
/// sealed cavities inside it), which the kernel's solids must match one for
/// one, in any order ([`rw_occt_sys::Check::require_sound`] compares them
/// sorted). Only a plan that was never settled has no list; its one solid
/// holds every shell.
fn planned_shells(expect: Topology, planned: &[u32]) -> Vec<u32> {
    if planned.is_empty() && expect.solids == 1 {
        return vec![expect.shells];
    }
    planned.to_vec()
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

/// The last exact solid [`step_part`] built in one export, checked,
/// measured and read back once: the instances of a fin set laid on the bed
/// one per file are the same placed tree, so the same program, and each
/// after the first is only written again under its own names. Keyed by the
/// program's bytes, the tolerance and the counts the plan expects, so
/// anything else builds afresh. The export's `compute` owns it and drops it
/// when it returns, on the thread that built the solid: the kernel's handle
/// never outlives the export or reaches another thread. Bytes kept between
/// exports are the session's (`ExportCache`), never a kernel solid.
#[derive(Default)]
pub(crate) struct LastBuilt {
    #[cfg(feature = "step")]
    built: Option<Built>,
}

#[cfg(feature = "step")]
struct Built {
    program: Vec<u8>,
    tolerance_bits: u64,
    expect: Topology,
    shells: Vec<u32>,
    solid: rw_occt_sys::Solid,
    check: rw_occt_sys::Check,
    measured: rw_occt_sys::Measure,
}

/// The STEP file of `solid`, whose placed tree `mesh` is the mesh backend's
/// evaluation of, at `tolerance_mm` (the export's fit tolerance). Nothing is
/// written. Every failure is a [`SolidError`] naming the node and component
/// when the kernel knows them; the caller names the solid's first component
/// otherwise. A solid the same as the one in `last` (see [`LastBuilt`]) is
/// not built, checked or read back again: its file differs only in its
/// names.
///
/// A merge (R2.3) has several constructions of one solid
/// ([`PlannedSolid::constructions`]), and the mesh was made from the one the
/// mesh formats chose (`tree`). They are tried in order, and the first that
/// passes every step is written; one that is not the mesh's must also
/// agree with the mesh's volume within R3.4's bound, so the two files of a
/// merge are never further apart than that. When none passes, the error
/// is that of the mesh's own construction.
#[cfg(feature = "step")]
pub(crate) fn step_part(
    solid: &PlannedSolid,
    mesh: &MeshSolid,
    tolerance_mm: f64,
    names: StepNames<'_>,
    last: &mut LastBuilt,
) -> Result<StepPart, SolidError> {
    if solid.constructions.len() < 2 {
        return step_tree(solid, &solid.tree, mesh, tolerance_mm, names, last, false);
    }
    let mut own: Option<SolidError> = None;
    for tree in &solid.constructions {
        let theirs = *tree != solid.tree;
        match step_tree(solid, tree, mesh, tolerance_mm, names, last, theirs) {
            Ok(part) => return Ok(part),
            Err(e) if !theirs => own = Some(e),
            Err(_) => {}
        }
    }
    Err(own.unwrap_or_else(|| {
        SolidError::new(
            SolidErrorKind::Brep,
            "no construction of the merged solid passed the exact solid's checks",
        )
    }))
}

/// [`step_part`] for one tree of `solid` in the body frame (its `tree` or
/// one of its constructions), moved into the file's frame by its
/// placement. `strict`: the mesh is another construction's, so the exact
/// volume must agree with it within R3.4's bound, not merely stay short of
/// a gross difference.
#[cfg(feature = "step")]
fn step_tree(
    solid: &PlannedSolid,
    tree: &rw_solid::Node,
    mesh: &MeshSolid,
    tolerance_mm: f64,
    names: StepNames<'_>,
    last: &mut LastBuilt,
    strict: bool,
) -> Result<StepPart, SolidError> {
    use rw_occt_sys::{SURFACE_TYPES, Solid, StepHeader, VOLUME_EPS};

    let program = rw_solid::brep::lower(&tree.clone().moved(solid.place), tolerance_mm)?;
    let bytes = program.to_bytes()?;
    let expect = solid.expect;
    let shells = planned_shells(expect, &solid.shells_per_solid);
    let same = |b: &Built| {
        b.program == bytes
            && b.tolerance_bits == tolerance_mm.to_bits()
            && b.expect == expect
            && b.shells == shells
    };
    #[cfg(test)]
    let same = |b: &Built| same(b) && tests::reuse_allowed();
    let prior = last.built.take().filter(|b| same(b));
    let fresh = prior.is_none();
    let built = match prior {
        Some(built) => built,
        None => {
            #[cfg(test)]
            tests::count_build();
            let built = Solid::build(&bytes)
                .map_err(|e| kernel_error("could not build the exact solid", e))?;
            let check = built
                .check()
                .map_err(|e| kernel_error("could not check the exact solid", e))?;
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
            Built {
                program: bytes,
                tolerance_bits: tolerance_mm.to_bits(),
                expect,
                shells,
                solid: built,
                check,
                measured,
            }
        }
    };
    let (check, measured) = (&built.check, built.measured);
    let volume_bound_mm3 = 2.0 * tolerance_mm * mesh.area;
    #[cfg(test)]
    let judged = tests::volume_hook(measured.volume, volume_bound_mm3);
    #[cfg(not(test))]
    let judged = measured.volume;
    let volume_warning = judge_volume(solid, judged, mesh, volume_bound_mm3)?;
    if strict && let Some(warning) = &volume_warning {
        let mut e = SolidError::new(SolidErrorKind::CheckFailed, warning.message.clone());
        e.component = solid.component_ids.first().cloned();
        return Err(e);
    }

    let system = originating_system();
    let header = StepHeader {
        name: names.file,
        product: names.product,
        originating_system: &system,
        ..StepHeader::default()
    };
    let step = built
        .solid
        .write_step(&header)
        .map_err(|e| kernel_error("could not write the STEP file", e))?;

    if fresh {
        let back = Solid::read_step(&step)
            .map_err(|e| kernel_error("the STEP file it wrote does not read back", e))?;
        let again = back
            .check()
            .map_err(|e| kernel_error("could not check the STEP file it wrote", e))?;
        again
            .require_sound(expect.solids, &built.shells)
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
    }

    let part = StepPart {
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
    };
    // Kept only once it passed everything, read-back included.
    last.built = Some(built);
    Ok(part)
}

/// Without the backend: the stable error of R5.6. The session refuses STEP
/// before planning, so this is reached only if that gate moves.
#[cfg(not(feature = "step"))]
pub(crate) fn step_part(
    _solid: &PlannedSolid,
    _mesh: &MeshSolid,
    _tolerance_mm: f64,
    _names: StepNames<'_>,
    _last: &mut LastBuilt,
) -> Result<StepPart, SolidError> {
    Err(SolidError::new(
        SolidErrorKind::StepUnavailable,
        crate::export_parts::STEP_UNAVAILABLE,
    ))
}

/// What a spline that cannot hold the tolerance is told to do: true for
/// every such part, since its mesh was built and checked before STEP was
/// tried, and another tolerance is another set of samples.
pub(crate) const SPLINE_FIT_ADVICE: &str = "this curve cannot be written as an exact spline \
     within the tolerance, so nothing was written; export the part as STL or 3MF, \
     or try another tolerance, which samples the curve afresh";

/// A kernel failure as the solid layer's error: an unsound solid is a failed
/// check (as R4.8 is for meshes); a spline that strays from its curve even
/// through every sample (the walker's ceiling) is a shape this format has
/// no answer for at this tolerance, the caller's to change; anything else a
/// B-rep failure. The node and component are the kernel's, from the
/// program's marks.
#[cfg(feature = "step")]
fn kernel_error(what: &str, e: rw_occt_sys::Error) -> SolidError {
    let kind = match e.kind {
        rw_occt_sys::ErrorKind::Unsound => SolidErrorKind::CheckFailed,
        rw_occt_sys::ErrorKind::SplineFit => SolidErrorKind::Unsupported,
        _ => SolidErrorKind::Brep,
    };
    let mut message = format!("{what}: {}", e.message);
    if let Some(record) = e.record {
        message.push_str(&format!(" (program record {record})"));
    }
    if kind == SolidErrorKind::Unsupported {
        message.push_str("; ");
        message.push_str(SPLINE_FIT_ADVICE);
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
        /// How many exact solids [`step_part`] built on this thread.
        static BUILDS: Cell<usize> = const { Cell::new(0) };
        /// Whether [`step_part`] may write the last solid again.
        static REUSE: Cell<bool> = const { Cell::new(true) };
    }

    pub(super) fn reuse_allowed() -> bool {
        REUSE.with(Cell::get)
    }

    /// Called where [`step_part`] builds a solid afresh.
    pub(super) fn count_build() {
        BUILDS.with(|b| b.set(b.get() + 1));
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
    fn an_unsettled_solid_holds_every_shell() {
        let expect = Topology {
            solids: 1,
            shells: 2,
        };
        assert_eq!(planned_shells(expect, &[]), [2]);
        assert_eq!(planned_shells(expect, &[2]), [2]);
    }

    /// The guard holds each solid's shells to the mesh's, not only the
    /// total. The plan's list is sorted, the kernel's in its own order.
    #[cfg(feature = "step")]
    #[test]
    fn each_solid_has_the_shells_the_mesh_gave_it() {
        let expect = Topology {
            solids: 2,
            shells: 4,
        };
        let shells = planned_shells(expect, &[1, 3]);
        let check = |found: Vec<u32>| rw_occt_sys::Check {
            valid: true,
            closed: true,
            solids: 2,
            shells: found.iter().sum(),
            shells_per_solid: found,
            faces: 12,
            edges: 18,
            free_edges: 0,
            nonmanifold_edges: 0,
            surfaces: [0; rw_occt_sys::SURFACE_TYPES.len()],
        };
        check(vec![3, 1])
            .require_sound(expect.solids, &shells)
            .expect("the same split, in the kernel's order");
        let e = check(vec![2, 2])
            .require_sound(expect.solids, &shells)
            .expect_err("the same total, split otherwise");
        assert_eq!(e.kind, rw_occt_sys::ErrorKind::Unsound);
        assert!(e.message.contains("[2, 2] where [1, 3]"), "{}", e.message);
        let e = kernel_error("the exact solid failed its check", e);
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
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

    /// The three instances of a fin set, each its own file laid on the bed,
    /// are one solid built, checked and read back once. The files differ
    /// only in their names, and each is the bytes a fresh build writes.
    #[cfg(feature = "step")]
    #[test]
    fn identical_instances_are_built_once() {
        use rw_api::{
            CallCtx, Command, ExportFileIn, ExportFormat, ExportInstances, Origin, Response,
        };
        let ctx = CallCtx {
            origin: Origin::Cli,
            thread: None,
            tool_call: None,
            label: None,
        };
        // Each in a fresh session, whose export cache is empty.
        let export = |tag: &str| {
            let (d, mut s) = kit_session(tag);
            let i = ExportFileIn {
                format: ExportFormat::Step,
                components: vec!["fins".to_string()],
                instances: Some(ExportInstances::All),
                path: Some("set/".to_string()),
                ..ExportFileIn::default()
            };
            let before = BUILDS.with(Cell::get);
            match s.execute(&Command::ExportFile(i), &ctx) {
                Ok(Response::ExportFile(o)) => assert_eq!(o.files.len(), 3, "{o:?}"),
                other => panic!("{other:?}"),
            }
            let files: Vec<Vec<u8>> = (1..=3)
                .map(|n| {
                    std::fs::read(d.path().join(format!("set/fins-{n}.step"))).expect("written")
                })
                .collect();
            (BUILDS.with(Cell::get) - before, files)
        };
        let (builds, set) = export("step-instances");
        assert_eq!(builds, 1, "one build for three instances");
        let first = String::from_utf8(set[0].clone()).expect("text");
        for n in [2, 3] {
            let text = String::from_utf8(set[n - 1].clone()).expect("text");
            assert!(text.contains(&format!("fins-{n}")), "names fins-{n}");
            assert_eq!(
                text.replace(&format!("fins-{n}"), "fins-1"),
                first,
                "fins-{n}"
            );
        }
        // The solid is not kept past its export: the same set exported
        // again in another session builds once more.
        let (builds, again) = export("step-instances-again");
        assert_eq!(builds, 1, "a kernel solid outlived its export");
        assert!(again == set);
        // Every instance built afresh writes the same bytes.
        REUSE.with(|r| r.set(false));
        let (builds, fresh) = export("step-instances-fresh");
        REUSE.with(|r| r.set(true));
        assert_eq!(builds, 3);
        assert!(fresh == set, "the instances built afresh differ");
    }

    /// A fresh session on a project of one rocket file, `rocket`, with the
    /// kit's project file.
    #[cfg(feature = "step")]
    fn project_session(tag: &str, rocket: &str) -> (crate::testutil::TempDir, crate::Session) {
        let d = crate::testutil::TempDir::new(tag);
        let kit =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/printable-kit");
        std::fs::copy(
            kit.join("rocketwright.toml"),
            d.path().join("rocketwright.toml"),
        )
        .unwrap();
        std::fs::write(d.path().join("rocket.rw.toml"), rocket).unwrap();
        std::fs::create_dir_all(d.path().join("configs")).unwrap();
        std::fs::copy(
            kit.join("configs/default.rw.toml"),
            d.path().join("configs/default.rw.toml"),
        )
        .unwrap();
        let s = crate::Session::open(d.path(), crate::SessionOptions::writer()).unwrap();
        (d, s)
    }

    /// A dry run of one component in design placement, as `format`, at
    /// `tolerance` (text with its unit).
    #[cfg(feature = "step")]
    fn design_dry_run(
        s: &mut crate::Session,
        id: &str,
        format: rw_api::ExportFormat,
        tolerance: &str,
    ) -> Result<rw_api::ExportOut, rw_api::ApiError> {
        use rw_api::{CallCtx, Command, ExportFileIn, ExportPlacement, Origin, Response};
        let ctx = CallCtx {
            origin: Origin::Cli,
            thread: None,
            tool_call: None,
            label: None,
        };
        let i = ExportFileIn {
            format,
            components: vec![id.to_string()],
            placement: Some(ExportPlacement::Design),
            tolerance: Some(rw_units::QLength::text(tolerance)),
            dry_run: true,
            ..ExportFileIn::default()
        };
        match s.execute(&Command::ExportFile(i), &ctx) {
            Ok(Response::ExportFile(o)) => Ok(o),
            Err(e) => Err(e),
            other => panic!("{other:?}"),
        }
    }

    /// A spline fitted through too few samples can stray between them (2.9
    /// mm past a blunt power nose's tip at a 1 mm tolerance) or miss a check
    /// point. Each of these parts writes, and its exact box is within the
    /// tolerance of its mesh's, at every tolerance asked.
    #[cfg(feature = "step")]
    #[test]
    fn blunt_power_curves_hold_the_tolerance_along_their_length() {
        use rw_api::ExportFormat;
        let rocket = r#"
[c.nose]
type = "nose_cone"
name = "Nose"
shape = "power"
shape_param = 0.1
length = "20 mm"
od = "50 mm"

[c.tr]
type = "transition"
name = "Transition"
attach = { to = "nose.base" }
shape = "power"
shape_param = 0.3
length = "80 mm"
fore_od = "50 mm"
aft_od = "70 mm"
thickness = "2 mm"
"#;
        let hollow = r#"
[c.hollow]
type = "nose_cone"
name = "Hollow nose"
shape = "power"
shape_param = 0.1
length = "40 mm"
od = "70 mm"
thickness = "2 mm"
"#;
        let (_d, mut solid) = project_session("step-blunt", rocket);
        let (_e, mut shell) = project_session("step-blunt-shell", hollow);
        let cases = [
            ("nose", "1 mm"),
            ("nose", "0.01 mm"),
            ("tr", "0.01 mm"),
            ("tr", "0.5 mm"),
            ("hollow", "0.01 mm"),
            ("hollow", "0.1 mm"),
            ("hollow", "0.5 mm"),
        ];
        for (id, tol) in cases {
            let s = if id == "hollow" {
                &mut shell
            } else {
                &mut solid
            };
            let tol_mm: f64 = tol.trim_end_matches(" mm").parse().unwrap();
            let step = design_dry_run(s, id, ExportFormat::Step, tol)
                .unwrap_or_else(|e| panic!("{id} at {tol}: {e:?}"));
            let stl = design_dry_run(s, id, ExportFormat::Stl, tol)
                .unwrap_or_else(|e| panic!("{id} at {tol} as STL: {e:?}"));
            let (a, b) = (&step.solids[0], &stl.solids[0]);
            for k in 0..3 {
                for (exact, mesh) in [(a.min_mm[k], b.min_mm[k]), (a.max_mm[k], b.max_mm[k])] {
                    assert!(
                        (exact - mesh).abs() <= tol_mm + 1e-6,
                        "{id} at {tol}: STEP box {:?}..{:?} against the mesh's {:?}..{:?}",
                        a.min_mm,
                        a.max_mm,
                        b.min_mm,
                        b.max_mm
                    );
                }
            }
        }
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
