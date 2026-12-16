//! Every exportable part through the real kernel (feature `step`): each
//! component of every fixture and template, the merges of a body with the
//! parts mounted on it, and a spread of shaped fins, noses and transitions
//! over sizes and fit tolerances. Each solid is planned as the product plans
//! it (`rw_solid::plan`), lowered, built, checked against the plan's
//! expected counts (R9.6), measured, compared with the mesh backend's volume
//! within R3.4's bound, written as STEP and read back with the same counts,
//! faces and volume to 1e-9 relative.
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
use rw_solid::fuse::expect_after;
use rw_solid::mesh::{MeshOptions, evaluate};
use rw_solid::tree::{Contour2, Node, Op, Seg2};
use rw_solid::{BuildCaps, PartFormat, PartRequest, PlannedSolid, Topology, plan};
use serde_json::{Value, json};

/// Fit tolerances the spread is run at, mm: R9.3's default and either side.
const TOLERANCES: [f64; 4] = [0.005, 0.01, 0.02, 0.05];

/// The round trip of R9.6.
const ROUND_TRIP: f64 = 1e-9;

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

/// Shells per solid as the plan expects them.
fn shells_per_solid(expect: Topology) -> Vec<u32> {
    if expect.solids == 1 {
        vec![expect.shells]
    } else {
        vec![1; expect.solids as usize]
    }
}

/// Everything R9.6 asks of one planned solid, at the tolerance it was
/// planned with.
fn export(solid: &PlannedSolid, tol_mm: f64, merged: bool) -> Result<Report, String> {
    let started = Instant::now();
    let tree = solid.placed();
    let opts = MeshOptions {
        tolerance_mm: tol_mm,
        segments: solid.segments,
    };
    let mesh = evaluate(&tree, &opts).map_err(|e| format!("mesh: {e}"))?;
    let expect = if merged {
        expect_after(solid.expect, mesh.parts)
    } else {
        solid.expect
    };
    let shells = shells_per_solid(expect);
    let program = lower(&tree, tol_mm).map_err(|e| format!("lower: {e}"))?;
    let bytes = program.to_bytes().map_err(|e| format!("bytes: {e}"))?;
    let built = Solid::build(&bytes).map_err(|e| format!("build: {e} [{:?}]", e.kind))?;
    let check = built.check().map_err(|e| format!("check: {e}"))?;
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
        // does not at another; the oracle then takes the next one.
        let refined_tree = refined(&tree);
        let mut oracle = Err(String::new());
        for fine_tol in [FINE_TOL_MM, 1.5 * FINE_TOL_MM, 2.0 * FINE_TOL_MM] {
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
    let back_volume = back
        .measure(VOLUME_EPS)
        .map_err(|e| format!("measure read: {e}"))?
        .volume;
    let rel = ((back_volume - m.volume) / m.volume).abs();
    if rel > ROUND_TRIP {
        return Err(format!(
            "volume {back_volume} read back, {} written ({rel:.1e} relative)",
            m.volume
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
    /// The largest share of its bound the fine oracle's difference took.
    fine_worst: f64,
}

impl Tally {
    /// Plans `ids` from `model` as one STEP export and runs every solid.
    fn ids(&mut self, case: &str, model: &EvaluatedModel, ids: &[&str], merge: bool, tol_mm: f64) {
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
        let planned = match plan(model, &request, BuildCaps { step: true }) {
            Ok(p) => p,
            Err(e) => {
                self.failed.push(format!("{case}: plan: {e}"));
                return;
            }
        };
        for solid in &planned.solids {
            self.run += 1;
            let what = format!("{case} {} at {tol_mm} mm", solid.name);
            match export(solid, tol_mm, merge) {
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
            "{what}: {} solids, {} failed, worst fine-oracle difference {:.0}% of its bound",
            self.run,
            self.failed.len(),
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
