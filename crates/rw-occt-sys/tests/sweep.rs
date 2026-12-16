//! Every exportable part through the real kernel (feature `step`): each
//! component of every fixture and template, the merges of a body with the
//! parts mounted on it, and a spread of shaped fins, noses and transitions
//! over sizes and fit tolerances, and the shapes the first outside review
//! found wrong. Each solid is planned as the product plans it
//! (`rw_solid::plan`), evaluated by the mesh backend and settled
//! (`ExportPlan::settle`, so its expected solids and shells are the
//! evaluated mesh's, a cavity a cut seals and a part a cut splits
//! included), lowered, built, checked against those counts (R9.6),
//! measured, compared with the mesh backend's volume within R3.4's bound,
//! written as STEP and read back with the same counts, faces and volume to
//! 1e-6 relative.
//!
//! R3.4's bound is loose for a thin part: a shaped fin's loft could lose a
//! few percent to a kernel that joins its sections segment to the wrong
//! segment and still pass it. So every solid that holds a loft (a shaped
//! fin) is also held to a fine oracle, the same tree meshed at
//! `FINE_TOL_MM` with its sampled curves refined, within a bound a twisted
//! loft cannot hide in.
//!
//! A spline that misses its check points (deviation 35) fails here: every
//! producer's sampling must hold the fit rule at every tolerance a request
//! may reasonably ask, 0.005 to 0.05 mm.
//!
//! `RW_SWEEP_ONLY=<text>` runs only the cases whose name contains it;
//! `make check-step`'s second run, for determinism, takes the kit's own
//! parts only.
#![cfg(feature = "step")]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::path::{Path, PathBuf};
use std::time::Instant;

use rw_model::{
    EvalComponent, EvalFinCommon, EvalFinTab, EvalOptions, EvalShape, EvaluatedModel,
    FinCrossSection, SourceSet, eval, parse_source_with_warnings,
};
use rw_occt_sys::{Solid, StepHeader, VOLUME_EPS};
use rw_solid::brep::{BrepOp, lower};
use rw_solid::diag::{StepVolume, step_volume};
use rw_solid::fuse::check_merged;
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::tree::{Contour2, Node, Op, Seg2};
use rw_solid::{BuildCaps, PartFormat, PartRequest, PlannedSolid, SolidErrorKind, Topology, plan};
use serde_json::{Value, json};

/// Fit tolerances the spread is run at, mm: R9.3's default and either side.
const TOLERANCES: [f64; 4] = [0.005, 0.01, 0.02, 0.05];

/// What the exact box may differ from the mesh's beyond the tolerance, mm:
/// the 1e-6 mm grid of the tree and the kernel's own box.
const BOX_SLACK_MM: f64 = 1.0e-5;

/// The round trip of R9.6, as `rw-project`'s `ROUND_TRIP_REL` has it.
const ROUND_TRIP: f64 = 1e-6;

/// The fine oracle for shaped fins: the same tree, every sampled curve
/// refined by local cubic interpolation in its own parameter, meshed at
/// this tolerance, mm. Its bound is R3.4's at this tolerance plus
/// `FINE_SLACK` of the volume, far inside what a loft whose sections the
/// kernel joined segment to other segment loses (about 3%, 34 mm^3 of a
/// 1000 mm^3 fin, which hides inside R3.4's bound at the export's own
/// 0.02 and 0.05 mm once a tab is fused on).
const FINE_TOL_MM: f64 = 0.0005;

/// Points put between neighbouring samples of a sampled curve for the fine
/// oracle.
const FINE_SPLITS: usize = 8;

/// What the fine oracle allows besides its own mesh bound, relative to the
/// volume: the spline the kernel fits through alternate samples and the
/// cubic the oracle puts through four are two interpolants of one curve.
const FINE_SLACK: f64 = 1.0e-3;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn wanted(name: &str) -> bool {
    std::env::var("RW_SWEEP_ONLY").map_or(true, |only| name.contains(&only))
}

/// Every source file of a project directory, keyed by its path inside it.
fn load(dir: &Path) -> EvaluatedModel {
    fn walk(root: &Path, dir: &Path, set: &mut SourceSet) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|e| e.expect("entry").path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(root, &path, set);
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy();
            if !(name == "rocketwright.toml" || name.ends_with(".rw.toml")) {
                continue;
            }
            let key = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let text = std::fs::read_to_string(&path).expect("source");
            let (doc, _) = parse_source_with_warnings(&key, &text)
                .unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
            set.docs.insert(key, doc);
        }
    }
    let mut set = SourceSet::default();
    walk(dir, dir, &mut set);
    eval(&set, &EvalOptions::default())
}

fn kit() -> EvaluatedModel {
    load(&repo().join("fixtures/printable-kit"))
}

/// What one solid measured.
struct Report {
    volume: f64,
    mesh: f64,
    bound: f64,
    /// The fine oracle's volume and bound, when it ran.
    fine: Option<(f64, f64)>,
    faces: String,
    volume_error: f64,
    seconds: f64,
}

/// Shells per solid as the settled plan expects them, the product's rule
/// (`rw_project::step_dispatch`): the mesh's count for each of its
/// solids, which the kernel's must match solid for solid
/// (`Check::require_sound` compares them sorted). Only an unsettled plan
/// has no list; its one solid holds every shell.
fn planned_shells(expect: Topology, planned: &[u32]) -> Vec<u32> {
    if planned.is_empty() && expect.solids == 1 {
        return vec![expect.shells];
    }
    planned.to_vec()
}

/// Everything R9.6 asks of one solid of a settled plan
/// (`ExportPlan::settle`: its counts are the evaluated mesh's, so a cavity
/// a cut seals and a part a cut splits are expected), with `mesh` its
/// evaluation, at the tolerance it was planned with.
fn export(solid: &PlannedSolid, mesh: &MeshSolid, tol_mm: f64) -> Result<Report, String> {
    let started = Instant::now();
    let tree = solid.placed();
    let expect = solid.expect;
    let program = lower(&tree, tol_mm).map_err(|e| format!("lower: {e}"))?;
    let bytes = program.to_bytes().map_err(|e| format!("bytes: {e}"))?;
    let built = Solid::build(&bytes).map_err(|e| format!("build: {e} [{:?}]", e.kind))?;
    let check = built.check().map_err(|e| format!("check: {e}"))?;
    let shells = planned_shells(expect, &solid.shells_per_solid);
    check
        .require_sound(expect.solids, &shells)
        .map_err(|e| format!("built: {e}"))?;
    // A solid that is one sweep has the faces the lowering says it sweeps,
    // one per segment and its caps: a loft whose sections the kernel joined
    // segment to another segment has more.
    let sweeps = program
        .primitives()
        .map_err(|e| format!("primitives: {e}"))?;
    let booleans = program.ops.iter().any(|op| {
        matches!(
            op,
            BrepOp::Fuse { .. } | BrepOp::Cut { .. } | BrepOp::Common { .. }
        )
    });
    if let ([one], false) = (&sweeps[..], booleans)
        && one.surfaces.len() != check.faces as usize
    {
        return Err(format!(
            "{} faces ({}) where the lowering sweeps {}",
            check.faces,
            check.surface_text(),
            one.surfaces.len()
        ));
    }
    let m = built
        .measure(VOLUME_EPS)
        .map_err(|e| format!("measure: {e}"))?;
    // R9.3 along every curve, not only at its samples: the exact box is
    // within the tolerance of the mesh's, whose vertices are on the model.
    // A spline that strays between samples (2.9 mm past a blunt nose's tip
    // at 1 mm) moves it.
    for k in 0..3 {
        let (lo, hi) = (m.min[k] - mesh.bbox.min[k], m.max[k] - mesh.bbox.max[k]);
        if lo.abs().max(hi.abs()) > tol_mm + BOX_SLACK_MM {
            return Err(format!(
                "exact box {:?}..{:?} is past the tolerance of the mesh's {:?}..{:?}",
                m.min, m.max, mesh.bbox.min, mesh.bbox.max
            ));
        }
    }
    // R9.6, through the product's own judgement: in the test suite a
    // warning (`RW-W305`) fails as an error does. The kernel's estimate of
    // its own integration error is reported, never judged.
    let bound = 2.0 * tol_mm * mesh.area;
    match step_volume(&solid.name, None, m.volume, mesh.volume, bound) {
        StepVolume::Agrees => {}
        StepVolume::Warn(d) => return Err(format!("{}: {}", d.code, d.message)),
        StepVolume::Broken(message) => return Err(message),
    }
    let fine = if has_loft(&tree) {
        // The mesh kernel can leave a sliver at one fine tolerance that it
        // does not at another, and a loft to a sharp tip can need more rows
        // than the mesh backend allows at the finest; the oracle then takes
        // the next one, never coarser than half the export's tolerance.
        let refined_tree = refined(&tree);
        let mut oracle = Err(String::new());
        let ladder = [1.0, 1.5, 2.0, 3.0, 4.0]
            .map(|k| k * FINE_TOL_MM)
            .into_iter()
            .filter(|t| *t <= 0.5 * tol_mm);
        for fine_tol in ladder {
            let options = MeshOptions {
                tolerance_mm: fine_tol,
                segments: solid.segments,
            };
            oracle = evaluate(&refined_tree, &options)
                .map(|o| (o, fine_tol))
                .map_err(|e| format!("fine mesh: {e}"));
            if oracle.is_ok() {
                break;
            }
        }
        let (oracle, fine_tol) = oracle?;
        let bound = 2.0 * fine_tol * oracle.area + FINE_SLACK * oracle.volume;
        if (m.volume - oracle.volume).abs() > bound {
            return Err(format!(
                "volume {} against the fine oracle's {} (bound {bound})",
                m.volume, oracle.volume
            ));
        }
        Some((oracle.volume, bound))
    } else {
        None
    };
    let header = StepHeader {
        name: &solid.name,
        product: &solid.name,
        ..StepHeader::default()
    };
    let step = built
        .write_step(&header)
        .map_err(|e| format!("write: {e}"))?;
    let back = Solid::read_step(&step).map_err(|e| format!("read: {e}"))?;
    let back_check = back.check().map_err(|e| format!("check read: {e}"))?;
    back_check
        .require_sound(expect.solids, &shells)
        .map_err(|e| format!("read back: {e}"))?;
    if back_check.surfaces != check.surfaces {
        return Err(format!(
            "faces {} written, {} read back",
            check.surface_text(),
            back_check.surface_text()
        ));
    }
    let back_measure = back
        .measure(VOLUME_EPS)
        .map_err(|e| format!("measure read: {e}"))?;
    let back_volume = back_measure.volume;
    let rel = ((back_volume - m.volume) / m.volume).abs();
    if rel > ROUND_TRIP {
        return Err(format!(
            "volume {back_volume} read back, {} written ({rel:.1e} relative; integration {:.1e} and {:.1e}; {})",
            m.volume,
            m.volume_error,
            back_measure.volume_error,
            check.surface_text()
        ));
    }
    Ok(Report {
        volume: m.volume,
        mesh: mesh.volume,
        bound,
        fine,
        faces: check.surface_text(),
        volume_error: m.volume_error,
        seconds: started.elapsed().as_secs_f64(),
    })
}

/// Collects what failed, so one run shows every case.
#[derive(Default)]
struct Tally {
    run: usize,
    failed: Vec<String>,
    /// Whether a section the model cannot give at all is a typed refusal
    /// rather than a failure: the plan's wall bound (a wall the model's
    /// cavity cannot hold at this tolerance) and a section whose wall folds
    /// over itself, both refused by the plan in every format.
    typed_refusals: bool,
    refused: Vec<String>,
    /// The largest share of its bound the fine oracle's difference took.
    fine_worst: f64,
}

impl Tally {
    /// Plans `ids` from `model` as one STEP export and runs every solid.
    fn ids(&mut self, case: &str, model: &EvaluatedModel, ids: &[&str], merge: bool, tol_mm: f64) {
        self.ids_with(case, model, ids, merge, tol_mm, None);
    }

    /// As [`Self::ids`], and every solid's faces must include one of the
    /// surface type `face` (`Sphere`, ...).
    fn ids_with(
        &mut self,
        case: &str,
        model: &EvaluatedModel,
        ids: &[&str],
        merge: bool,
        tol_mm: f64,
        face: Option<&str>,
    ) {
        if !wanted(case) {
            return;
        }
        let request = PartRequest {
            components: ids.iter().map(|s| s.to_string()).collect(),
            format: PartFormat::Step,
            merge,
            tolerance: Some(tol_mm / 1000.0),
            ..PartRequest::default()
        };
        let mut planned = match plan(model, &request, BuildCaps { step: true }) {
            Ok(p) => p,
            Err(e) => {
                let typed = (e.kind == SolidErrorKind::CheckFailed
                    && e.message
                        .contains("cannot be built as the model describes it"))
                    || (e.kind == SolidErrorKind::Unsupported
                        && e.message.contains("crosses itself"));
                if self.typed_refusals && typed {
                    eprintln!("{case} at {tol_mm} mm: refused by the plan: {e}");
                    self.refused
                        .push(format!("{case} at {tol_mm} mm: plan: {e}"));
                } else {
                    self.failed.push(format!("{case}: plan: {e}"));
                }
                return;
            }
        };
        // Evaluated and settled as the product does before it writes.
        let mut meshes = Vec::with_capacity(planned.solids.len());
        for solid in &planned.solids {
            let opts = MeshOptions {
                tolerance_mm: tol_mm,
                segments: solid.segments,
            };
            let placed = solid.placed();
            let mesh = evaluate(&placed, &opts).and_then(|mesh| {
                if merge {
                    check_merged(&placed, &mesh, &opts)?;
                }
                Ok(mesh)
            });
            match mesh {
                Ok(mesh) => meshes.push(mesh),
                Err(e) => {
                    self.run += 1;
                    self.failed
                        .push(format!("{case} {} at {tol_mm} mm: mesh: {e}", solid.name));
                    return;
                }
            }
        }
        if let Err(e) = planned.settle(&mut meshes) {
            self.failed.push(format!("{case}: settle: {e}"));
            return;
        }
        for (solid, mesh) in planned.solids.iter().zip(&meshes) {
            self.run += 1;
            let what = format!("{case} {} at {tol_mm} mm", solid.name);
            match export(solid, mesh, tol_mm) {
                Ok(r) if face.is_some_and(|f| !r.faces.contains(&format!("{f}:"))) => {
                    let f = face.unwrap_or_default();
                    eprintln!("{what}: FAILED no {f} face in {}", r.faces);
                    self.failed
                        .push(format!("{what}: no {f} face in {}", r.faces));
                }
                Ok(r) => {
                    let fine = r.fine.map_or(String::new(), |(v, b)| {
                        let share = (r.volume - v).abs() / b;
                        self.fine_worst = self.fine_worst.max(share);
                        format!(
                            " ({:+.2e} from the fine oracle, bound {b:.2e})",
                            r.volume - v
                        )
                    });
                    eprintln!(
                        "{what}: {:.6} mm^3 ({:+.2e} from the mesh, bound {:.2e}){fine}, integration {:.1e}, {}, {:.2} s",
                        r.volume,
                        r.volume - r.mesh,
                        r.bound,
                        r.volume_error,
                        r.faces,
                        r.seconds
                    );
                }
                Err(e) => {
                    eprintln!("{what}: FAILED {e}");
                    self.failed.push(format!("{what}: {e}"));
                }
            }
        }
    }

    fn finish(self, what: &str) {
        eprintln!(
            "{what}: {} solids, {} failed, {} refused, worst fine-oracle difference {:.0}% of its bound",
            self.run,
            self.failed.len(),
            self.refused.len(),
            100.0 * self.fine_worst
        );
        assert!(
            self.failed.is_empty(),
            "{what}: {} of {} failed:\n{}",
            self.failed.len(),
            self.run,
            self.failed.join("\n")
        );
    }
}

/// The ids of a model that export on their own: every exportable kind that
/// is not a cut.
fn exportable_ids(model: &EvaluatedModel) -> Vec<String> {
    model
        .components
        .iter()
        .filter(|c| !c.cut && rw_solid::produce::exportable(c.shape.component_type()))
        .map(|c| c.id.clone())
        .collect()
}

#[test]
fn every_component_of_every_fixture_and_template_writes_and_reads_back() {
    let mut tally = Tally::default();
    for root in ["fixtures", "templates"] {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(repo().join(root))
            .expect(root)
            .map(|e| e.expect("entry").path())
            .filter(|p| p.join("rocket.rw.toml").is_file())
            .collect();
        dirs.sort();
        for dir in dirs {
            let name = format!("{root}/{}", dir.file_name().unwrap().to_string_lossy());
            let model = load(&dir);
            for id in exportable_ids(&model) {
                let case = format!("{name} {id}");
                // A part with no volume (a tube with no wall) is refused by
                // the plan for every format; that is not STEP's to judge.
                let probe = PartRequest {
                    components: vec![id.clone()],
                    format: PartFormat::Stl,
                    ..PartRequest::default()
                };
                if let Err(e) = plan(&model, &probe, BuildCaps { step: true }) {
                    if wanted(&case) {
                        eprintln!("{case}: not exportable: {e}");
                    }
                    continue;
                }
                tally.ids(&case, &model, &[&id], false, 0.01);
            }
        }
    }
    tally.finish("fixtures and templates");
}

/// R9.6 on the product's own merges of a body with what is mounted on it:
/// a rail button and a launch lug revolve about their own axes, so their
/// seams meet the tube wherever the lowering puts them.
#[test]
fn body_merged_with_button_or_lug_reads_back_to_its_volume() {
    let mut tally = Tally::default();
    // Round the body: on the tube's own seam, off it, and either side.
    for roll_deg in [0.0, 30.0, 45.0, 60.0, 90.0, 180.0, 270.0, 333.0] {
        let mut model = kit();
        for c in &mut model.components {
            if c.id == "button" || c.id == "lug" {
                c.roll = f64::to_radians(roll_deg);
            }
        }
        for ids in [["body", "button"], ["body", "lug"]] {
            tally.ids(
                &format!("merge {}+{} roll {roll_deg}", ids[0], ids[1]),
                &model,
                &ids,
                true,
                0.01,
            );
        }
    }
    let model = kit();
    for tol in TOLERANCES {
        for ids in [
            ["body", "button"],
            ["body", "lug"],
            ["button", "body"],
            ["lug", "body"],
        ] {
            tally.ids(
                &format!("merge {}+{}", ids[0], ids[1]),
                &model,
                &ids,
                true,
                tol,
            );
        }
        tally.ids("button alone", &model, &["button"], false, tol);
        tally.ids("lug alone", &model, &["lug"], false, tol);
    }
    tally.finish("merges");
}

// ---------------------------------------------------------------- fine oracle

/// Whether the tree holds a loft: a shaped fin, which the fine oracle
/// checks.
fn has_loft(node: &Node) -> bool {
    match &node.op {
        Op::Loft { .. } => true,
        Op::Revolve { .. } | Op::Extrude { .. } | Op::Mesh { .. } => false,
        Op::Transform { child, .. } => has_loft(child),
        Op::Union(parts) | Op::Intersection(parts) => parts.iter().any(has_loft),
        Op::Difference { base, cutters } => has_loft(base) || cutters.iter().any(has_loft),
    }
}

/// The tree with every sampled curve refined: `FINE_SPLITS` points between
/// each pair of samples, on the cubic through the four samples nearest in
/// parameter (three or two on a short curve), at parameters between theirs.
/// Every section of a loft shares its parameters, so the refined sections
/// still share theirs and the ruled surface between them is the same one.
fn refined(node: &Node) -> Node {
    let mut node = node.clone();
    refine_node(&mut node);
    node
}

fn refine_node(node: &mut Node) {
    match &mut node.op {
        Op::Revolve { profile } => refine_contour(profile),
        Op::Extrude { region, .. } => {
            refine_contour(&mut region.outer);
            region.holes.iter_mut().for_each(refine_contour);
        }
        Op::Loft { sections } => sections
            .iter_mut()
            .for_each(|s| refine_contour(&mut s.contour)),
        Op::Mesh { .. } => {}
        Op::Transform { child, .. } => refine_node(child),
        Op::Union(parts) | Op::Intersection(parts) => parts.iter_mut().for_each(refine_node),
        Op::Difference { base, cutters } => {
            refine_node(base);
            cutters.iter_mut().for_each(refine_node);
        }
    }
}

fn refine_contour(contour: &mut Contour2) {
    let Contour2::Path { segs, .. } = contour else {
        return;
    };
    for seg in segs {
        let Seg2::Sampled {
            points,
            params,
            max_dev,
        } = seg
        else {
            continue;
        };
        let n = points.len();
        let mut fine_points = Vec::with_capacity((n - 1) * FINE_SPLITS + n);
        let mut fine_params = Vec::with_capacity(fine_points.capacity());
        for i in 0..n - 1 {
            fine_points.push(points[i]);
            fine_params.push(params[i]);
            // The four samples about this interval, fewer near an end.
            let lo = i.saturating_sub(1).min(n.saturating_sub(4));
            let hi = (lo + 4).min(n);
            for k in 1..=FINE_SPLITS {
                let t =
                    params[i] + (params[i + 1] - params[i]) * k as f64 / (FINE_SPLITS + 1) as f64;
                let mut p = [0.0; 2];
                for j in lo..hi {
                    let mut w = 1.0;
                    for m in lo..hi {
                        if m != j {
                            w *= (t - params[m]) / (params[j] - params[m]);
                        }
                    }
                    p[0] += w * points[j][0];
                    p[1] += w * points[j][1];
                }
                fine_points.push(p);
                fine_params.push(t);
            }
        }
        fine_points.push(points[n - 1]);
        fine_params.push(params[n - 1]);
        *points = fine_points;
        *params = fine_params;
        *max_dev = FINE_TOL_MM;
    }
}

// ---------------------------------------------------------------- fins

const FIN: &str = "fins_airfoil";

fn common(section: FinCrossSection, thickness: f64, tab: Option<[f64; 3]>) -> EvalFinCommon {
    EvalFinCommon {
        count: 3,
        thickness,
        cross_section: section,
        cant: 0.0,
        fillet_radius: 0.0,
        tab: tab.map(|[height, length, offset]| EvalFinTab {
            height,
            length,
            offset,
        }),
    }
}

/// The planforms of the spread at scale `s` (1 is the kit's 100 mm root and
/// 80 mm span), metres.
fn planforms(s: f64, fins: &EvalFinCommon) -> Vec<(&'static str, EvalShape)> {
    let fins = || fins.clone();
    let free = |points: &[[f64; 2]]| EvalShape::FreeformFinSet {
        fins: fins(),
        points: points.iter().map(|p| [p[0] * s, p[1] * s]).collect(),
    };
    vec![
        (
            "trapezoid",
            EvalShape::TrapezoidalFinSet {
                fins: fins(),
                root_chord: 0.1 * s,
                tip_chord: 0.04 * s,
                span: 0.08 * s,
                sweep: 0.05 * s,
            },
        ),
        (
            "delta",
            EvalShape::TrapezoidalFinSet {
                fins: fins(),
                root_chord: 0.1 * s,
                tip_chord: 0.0,
                span: 0.08 * s,
                sweep: 0.06 * s,
            },
        ),
        (
            // The chord falls below the thickness near the tip.
            "narrow-tip",
            EvalShape::TrapezoidalFinSet {
                fins: fins(),
                root_chord: 0.04 * s,
                tip_chord: 0.002 * s,
                span: 0.06 * s,
                sweep: 0.03 * s,
            },
        ),
        (
            "elliptical",
            EvalShape::EllipticalFinSet {
                fins: fins(),
                root_chord: 0.1 * s,
                span: 0.08 * s,
            },
        ),
        (
            "freeform",
            free(&[
                [0.0, 0.0],
                [0.03, 0.06],
                [0.07, 0.08],
                [0.09, 0.03],
                [0.1, 0.0],
            ]),
        ),
        (
            "notched",
            free(&[
                [0.0, 0.0],
                [0.0, 0.1],
                [0.05, 0.1],
                [0.05, 0.05],
                [0.15, 0.05],
                [0.15, 0.1],
                [0.2, 0.1],
                [0.2, 0.0],
            ]),
        ),
        (
            "stepped",
            free(&[
                [0.0, 0.0],
                [0.0, 0.04],
                [0.08, 0.04],
                [0.08, 0.08],
                [0.15, 0.08],
                [0.15, 0.04],
                [0.1, 0.04],
                [0.1, 0.0],
            ]),
        ),
    ]
}

fn fin_spread(sections: &[FinCrossSection], what: &str) {
    let base = kit();
    let mut tally = Tally::default();
    for section in sections {
        for (scale, thickness) in [(0.3, 0.002), (1.0, 0.003), (1.0, 0.006), (2.5, 0.006)] {
            // No tab; a tab from 30 to 60 mm at scale 1, whose fore end is
            // under the narrow tip's leading edge (inside every root but
            // the narrow tip's 40 mm, which it overhangs aft: the wedge fin
            // that once left a triangle of no area); and tabs that overhang
            // the root's leading edge, its trailing edge (all but the
            // notched planform's 200 mm root) and both, which the model
            // accepts. The overhanging tabs run at the default tolerance
            // only.
            for (tab, tols) in [
                (None, &TOLERANCES[..]),
                (Some([0.004, 0.03 * scale, 0.03 * scale]), &TOLERANCES[..]),
                (
                    Some([0.004, 0.03 * scale, -0.005 * scale]),
                    &TOLERANCES[1..2],
                ),
                (Some([0.004, 0.1 * scale, 0.033 * scale]), &TOLERANCES[1..2]),
                (
                    Some([0.004, 0.25 * scale, -0.005 * scale]),
                    &TOLERANCES[1..2],
                ),
            ] {
                let fins = common(*section, thickness, tab);
                for (planform, shape) in planforms(scale, &fins) {
                    let mut model = base.clone();
                    model
                        .components
                        .iter_mut()
                        .find(|c| c.id == FIN)
                        .expect(FIN)
                        .shape = shape;
                    for &tol in tols {
                        let case = format!(
                            "{section:?} {planform} x{scale} t{} {} ",
                            thickness * 1000.0,
                            tab.map_or("no-tab".to_string(), |[_, length, offset]| format!(
                                "tab {}+{}",
                                offset * 1000.0,
                                length * 1000.0
                            ))
                        );
                        tally.ids(&case, &model, &[FIN], false, tol);
                    }
                }
            }
        }
    }
    tally.finish(what);
}

#[test]
fn square_fins_write_and_read_back() {
    fin_spread(&[FinCrossSection::Square], "square fins");
}

#[test]
fn rounded_fins_write_and_read_back() {
    fin_spread(&[FinCrossSection::Rounded], "rounded fins");
}

#[test]
fn airfoil_fins_write_and_read_back() {
    fin_spread(&[FinCrossSection::Airfoil], "airfoil fins");
}

#[test]
fn wedge_fins_write_and_read_back() {
    fin_spread(&[FinCrossSection::Wedge], "wedge fins");
}

// ---------------------------------------------------------------- noses

/// A model that holds one component of the given evaluated shape (SI).
fn single(id: &str, x_fore: f64, shape: Value) -> EvaluatedModel {
    let length = shape["length"].as_f64().expect("length");
    let component: EvalComponent = serde_json::from_value(json!({
        "id": id, "name": id, "parent": null, "children": [],
        "containment": "axial", "aero": true, "cut": false,
        "x_fore": x_fore, "x_aft": x_fore + length, "radial": 0.0, "roll": 0.0,
        "instances": [{ "index": 0, "offset": [0.0, 0.0, 0.0], "roll": 0.0 }],
        "anchors": [],
        "shape": shape
    }))
    .expect("component");
    let mut model = kit();
    model.components = vec![component];
    model
}

/// Every nose shape the model has, with the parameters that change its
/// form: the straight members, blunt and sharp tips, and the series' ends.
const SHAPES: [(&str, f64); 14] = [
    ("conical", 0.0),
    ("ogive", 1.0),
    ("ogive", 0.5),
    ("ellipsoid", 0.0),
    ("parabolic", 0.0),
    ("parabolic", 0.5),
    ("parabolic", 0.75),
    ("parabolic", 1.0),
    ("power", 0.25),
    ("power", 0.5),
    ("power", 0.75),
    ("power", 1.0),
    ("haack", 0.0),
    ("haack", 1.0 / 3.0),
];

#[test]
fn every_nose_shape_writes_and_reads_back() {
    let mut tally = Tally::default();
    // (length, outer diameter, wall, shoulder outer diameter) in metres.
    let sizes = [
        (0.06, 0.024, 0.0008, 0.0228),
        (0.18, 0.098, 0.0025, 0.094),
        (0.5, 0.15, 0.003, 0.15 - 0.006),
    ];
    for (shape, param) in SHAPES {
        for (len, od, wall, shoulder_od) in sizes {
            for thickness in [0.0, wall] {
                let shoulder = json!({ "length": len / 4.0, "od": shoulder_od, "thickness": wall, "capped": false });
                let model = single(
                    "n",
                    0.0,
                    json!({
                        "type": "nose_cone", "shape": shape, "shape_param": param,
                        "length": len, "od": od, "thickness": thickness, "shoulder": shoulder
                    }),
                );
                for tol in TOLERANCES {
                    let case = format!(
                        "nose {shape} {param:.3} {}x{} wall {}",
                        len * 1000.0,
                        od * 1000.0,
                        thickness * 1000.0
                    );
                    tally.ids(&case, &model, &["n"], false, tol);
                }
            }
        }
    }
    tally.finish("noses");
}

#[test]
fn every_transition_shape_writes_and_reads_back() {
    let mut tally = Tally::default();
    for (shape, param) in SHAPES {
        // Widening and narrowing aft, hollow and solid.
        for (fore_od, aft_od) in [(0.05, 0.09), (0.098, 0.06)] {
            for thickness in [0.0, 0.0025] {
                let model = single(
                    "t",
                    0.2,
                    json!({
                        "type": "transition", "shape": shape, "shape_param": param,
                        "length": 0.08, "fore_od": fore_od, "aft_od": aft_od,
                        "thickness": thickness
                    }),
                );
                for tol in TOLERANCES {
                    let case = format!(
                        "transition {shape} {param:.3} {}-{} wall {}",
                        fore_od * 1000.0,
                        aft_od * 1000.0,
                        thickness * 1000.0
                    );
                    tally.ids(&case, &model, &["t"], false, tol);
                }
            }
        }
    }
    tally.finish("transitions");
}

/// Every member of every shape family, at the parameters that bend it
/// most: blunt power series (0.05 is nearly a flat disc with a rounded
/// rim), every parabola and Haack curve, short and long ogives.
const SHAPE_PARAMS: [(&str, f64); 20] = [
    ("conical", 0.0),
    ("ellipsoid", 0.0),
    ("ogive", 0.1),
    ("ogive", 0.5),
    ("ogive", 1.0),
    ("parabolic", 0.0),
    ("parabolic", 0.25),
    ("parabolic", 0.5),
    ("parabolic", 0.75),
    ("parabolic", 1.0),
    ("power", 0.05),
    ("power", 0.1),
    ("power", 0.2),
    ("power", 0.3),
    ("power", 0.5),
    ("power", 0.75),
    ("power", 1.0),
    ("haack", 0.0),
    ("haack", 1.0 / 3.0),
    ("haack", 2.0 / 3.0),
];

/// The tolerances a request may ask, mm, from the finest the panel allows
/// to the coarsest.
const WIDE_TOLERANCES: [f64; 6] = [0.001, 0.01, 0.1, 0.3, 0.5, 1.0];

/// Every spline holds the tolerance along its whole length (each solid's
/// exact box against its mesh's, in [`export`]), refined where it strayed
/// and never refused for a valid curve, for every shape and parameter,
/// hollow and solid, at every tolerance from 0.001 to 1 mm. Noses short and blunt (20 by 50 mm,
/// power 0.1) and long (150 mm), transitions widening and narrowing.
/// The one refusals are a section the model cannot give, both from the plan
/// and so in every format: the wall bound, and a hollow section whose inside
/// folds over a bend tighter than the wall; each is printed.
#[test]
fn every_shape_param_holds_the_tolerance_from_0_001_to_1_mm() {
    let mut tally = Tally {
        typed_refusals: true,
        ..Tally::default()
    };
    for (shape, param) in SHAPE_PARAMS {
        // (length, outer diameter) in metres; hollow with a 2 mm wall.
        for (len, od) in [(0.02, 0.05), (0.15, 0.05)] {
            for thickness in [0.0, 0.002] {
                let model = single(
                    "n",
                    0.0,
                    json!({
                        "type": "nose_cone", "shape": shape, "shape_param": param,
                        "length": len, "od": od, "thickness": thickness
                    }),
                );
                for tol in WIDE_TOLERANCES {
                    let case = format!(
                        "wide nose {shape} {param:.3} {}x{} wall {}",
                        len * 1000.0,
                        od * 1000.0,
                        thickness * 1000.0
                    );
                    tally.ids(&case, &model, &["n"], false, tol);
                }
            }
        }
        for (fore_od, aft_od) in [(0.05, 0.07), (0.07, 0.05)] {
            for thickness in [0.0, 0.002] {
                let model = single(
                    "t",
                    0.2,
                    json!({
                        "type": "transition", "shape": shape, "shape_param": param,
                        "length": 0.08, "fore_od": fore_od, "aft_od": aft_od,
                        "thickness": thickness
                    }),
                );
                for tol in WIDE_TOLERANCES {
                    let case = format!(
                        "wide transition {shape} {param:.3} {}-{} wall {}",
                        fore_od * 1000.0,
                        aft_od * 1000.0,
                        thickness * 1000.0
                    );
                    tally.ids(&case, &model, &["t"], false, tol);
                }
            }
        }
    }
    tally.finish("every shape parameter, 0.001 to 1 mm");
}

// ---------------------------------------------------------------- outside review 1

/// The kit with one piece of its text replaced.
fn kit_text_with(from: &str, to: &str) -> EvaluatedModel {
    let path = repo().join("fixtures/printable-kit/rocket.rw.toml");
    let text = std::fs::read_to_string(&path).expect("kit source");
    assert!(text.contains(from), "the kit no longer holds {from:?}");
    let text = text.replacen(from, to, 1);
    let (doc, _) = parse_source_with_warnings("rocket.rw.toml", &text).expect("source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    let model = eval(&set, &EvalOptions::default());
    assert!(
        model
            .diagnostics
            .iter()
            .all(|d| !d.code.starts_with("RW-E")),
        "{:#?}",
        model.diagnostics
    );
    model
}

/// The kit with its vents replaced by `table`, one `[c.vents]` table.
fn kit_vents_as(table: &str) -> EvaluatedModel {
    let path = repo().join("fixtures/printable-kit/rocket.rw.toml");
    let text = std::fs::read_to_string(&path).expect("kit source");
    let vents =
        &text[text.find("[c.vents]").expect("vents")..text.find("[c.boattail]").expect("boattail")];
    kit_text_with(vents, table)
}

/// The shapes and parts the first outside review found wrong, each written
/// and read back: a hemispherical nose (an ellipsoid as long as its radius,
/// C12) whose STEP holds a sphere; the steep transition (C4) that takes the
/// model's held cavity; short tangent ogives, nose and transition (C1); a
/// ring a cut splits in two and one a buried cut seals a cavity in (C9,
/// C10: the counts are the evaluated mesh's); a freeform fin whose outline
/// closes on its first point and repeats one (C11); and fins on the kit's
/// conical boattail, alone and merged with it (C3).
#[test]
fn outside_review_shapes_write_and_read_back() {
    let mut tally = Tally::default();
    for (wall, shoulder) in [(0.0, false), (0.002, false), (0.002, true)] {
        let mut nose = json!({
            "type": "nose_cone", "shape": "ellipsoid", "shape_param": 0.0,
            "length": 0.05, "od": 0.1, "thickness": wall
        });
        if shoulder {
            nose["shoulder"] =
                json!({ "length": 0.02, "od": 0.097, "thickness": 0.002, "capped": false });
        }
        let model = single("n", 0.0, nose);
        for tol in [0.005, 0.01, 0.05] {
            tally.ids_with(
                &format!("hemisphere wall {} shoulder {shoulder}", wall * 1000.0),
                &model,
                &["n"],
                false,
                tol,
                Some("Sphere"),
            );
        }
    }
    let steep = single(
        "t",
        0.0,
        json!({
            "type": "transition", "shape": "conical", "shape_param": 0.0,
            "length": 0.02, "fore_od": 0.04, "aft_od": 0.1, "thickness": 0.004
        }),
    );
    let short_nose = single(
        "n",
        0.0,
        json!({
            "type": "nose_cone", "shape": "ogive", "shape_param": 1.0,
            "length": 0.02, "od": 0.08, "thickness": 0.002,
            "shoulder": { "length": 0.01, "od": 0.014, "thickness": 0.001, "capped": false }
        }),
    );
    for tol in [0.005, 0.01, 0.05] {
        tally.ids("steep transition", &steep, &["t"], false, tol);
        tally.ids("short ogive nose", &short_nose, &["n"], false, tol);
    }
    // Short ogive transitions from 98 mm to 54 mm. G1's own length, 20 mm,
    // reads back 2.3e-8 relative off, the most of any solid here.
    for len in [0.01, 0.015, 0.019, 0.02, 0.021] {
        for wall in [0.0, 0.002] {
            let model = single(
                "t",
                0.0,
                json!({
                    "type": "transition", "shape": "ogive", "shape_param": 1.0,
                    "length": len, "fore_od": 0.098, "aft_od": 0.054, "thickness": wall
                }),
            );
            for tol in [0.005, 0.05] {
                let case = format!(
                    "short ogive transition {} wall {}",
                    len * 1000.0,
                    wall * 1000.0
                );
                tally.ids(&case, &model, &["t"], false, tol);
            }
        }
    }

    // A groove as deep as the ring cuts it in two; one buried inside it
    // seals a cavity.
    let split = kit_vents_as(
        "[c.vents]\ntype = \"centering_ring\"\nname = \"Groove\"\n\
         attach = { to = \"ring_fwd.fore\", at = \"fore\" }\ncut = true\n\
         length = \"6 mm\"\nod = \"80 mm\"\nid = \"60 mm\"\n\n",
    );
    let sealed = kit_vents_as(
        "[c.vents]\ntype = \"centering_ring\"\nname = \"Void\"\n\
         attach = { to = \"ring_fwd.fore\", at = \"fore\", offset = \"2 mm\" }\ncut = true\n\
         length = \"2 mm\"\nod = \"80 mm\"\nid = \"60 mm\"\n\n",
    );
    for tol in [0.005, 0.01, 0.05] {
        tally.ids("split ring", &split, &["ring_fwd"], false, tol);
        tally.ids("sealed ring", &sealed, &["ring_fwd"], false, tol);
    }

    // A freeform outline given closed, with a repeated point.
    let mut closed = kit();
    closed
        .components
        .iter_mut()
        .find(|c| c.id == FIN)
        .expect(FIN)
        .shape = EvalShape::FreeformFinSet {
        fins: common(FinCrossSection::Square, 0.003, Some([0.004, 0.03, 0.03])),
        points: vec![
            [0.0, 0.0],
            [0.03, 0.06],
            [0.03, 0.06],
            [0.07, 0.08],
            [0.09, 0.03],
            [0.1, 0.0],
            [0.0, 0.0],
        ],
    };
    for tol in [0.005, 0.01, 0.05] {
        tally.ids("closed freeform", &closed, &[FIN], false, tol);
        tally.ids("closed freeform merged", &closed, &["body", FIN], true, tol);
    }

    // Fins with a tab on the conical boattail.
    let on_cone = kit_text_with(
        "attach = { to = \"body.fore\", at = \"root_le\", offset = \"130 mm\" }\n\
         count = 3\nroot_chord = \"100 mm\"\ntip_chord = \"40 mm\"\nspan = \"80 mm\"\n\
         sweep = \"50 mm\"\nthickness = \"3 mm\"\ncross_section = \"square\"\n\
         tab = { height = \"4 mm\", length = \"60 mm\", offset = \"20 mm\" }",
        "attach = { to = \"boattail.fore\", at = \"root_le\", offset = \"10 mm\" }\n\
         count = 3\nroot_chord = \"40 mm\"\ntip_chord = \"20 mm\"\nspan = \"40 mm\"\n\
         sweep = \"20 mm\"\nthickness = \"3 mm\"\ncross_section = \"square\"\n\
         tab = { height = \"1.5 mm\", length = \"20 mm\", offset = \"10 mm\" }",
    );
    assert_eq!(
        on_cone
            .components
            .iter()
            .find(|c| c.id == "fins")
            .and_then(|c| c.parent.as_deref()),
        Some("boattail")
    );
    for tol in [0.005, 0.01, 0.05] {
        tally.ids("fins on a cone", &on_cone, &["fins"], false, tol);
        tally.ids("boattail slotted", &on_cone, &["boattail"], false, tol);
        tally.ids(
            "boattail and fins merged",
            &on_cone,
            &["boattail", "fins"],
            true,
            tol,
        );
    }
    tally.finish("outside review shapes");
}

/// C7's finer lofts: tapered, swept and pointed planforms, whose bands the
/// mesh backend now cuts until each step holds the tolerance, through the
/// kernel at the finest tolerance and the default.
#[test]
fn finer_lofts_write_and_read_back() {
    let base = kit();
    let mut tally = Tally::default();
    let trapezoid = |fins: EvalFinCommon, [root_chord, tip_chord, span, sweep]: [f64; 4]| {
        EvalShape::TrapezoidalFinSet {
            fins,
            root_chord,
            tip_chord,
            span,
            sweep,
        }
    };
    for section in [
        FinCrossSection::Rounded,
        FinCrossSection::Airfoil,
        FinCrossSection::Wedge,
    ] {
        let fins = common(section, 0.006, None);
        let planforms = [
            ("tapered", trapezoid(fins.clone(), [0.1, 0.01, 0.09, 0.0])),
            ("swept", trapezoid(fins.clone(), [0.06, 0.03, 0.1, 0.12])),
            ("pointed", trapezoid(fins.clone(), [0.1, 0.0, 0.06, 0.05])),
            (
                "freeform-pointed",
                EvalShape::FreeformFinSet {
                    fins: fins.clone(),
                    points: vec![[0.0, 0.0], [0.08, 0.09], [0.1, 0.0]],
                },
            ),
        ];
        for (planform, shape) in planforms {
            let mut model = base.clone();
            model
                .components
                .iter_mut()
                .find(|c| c.id == FIN)
                .expect(FIN)
                .shape = shape;
            for tol in [0.005, 0.01] {
                tally.ids(
                    &format!("finer loft {section:?} {planform}"),
                    &model,
                    &[FIN],
                    false,
                    tol,
                );
            }
        }
    }
    tally.finish("finer lofts");
}
