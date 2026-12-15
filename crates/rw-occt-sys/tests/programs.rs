//! Programs the lowering really writes, run by the shim (feature `step`):
//! `rw-solid`'s committed program snapshots (`tests/brep/*.json`), its byte
//! fixture, and kit parts lowered here from the printable kit through the
//! producers. Each must build one sound solid (R9.6) whose volume agrees
//! with its closed form, and read back from STEP as the same solid.
#![cfg(feature = "step")]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::f64::consts::PI;
use std::path::PathBuf;

use rw_model::{EvalOptions, EvaluatedModel, SourceSet, eval, parse_source_with_warnings};
use rw_occt_sys::{Check, ErrorKind, Solid, StepHeader, VOLUME_EPS};
use rw_solid::brep::{BrepProgram, lower};
use rw_solid::mesh::{MeshOptions, evaluate};
use rw_solid::produce::{ProduceCtx, produce};
use rw_solid::tree::{Contour2, Node, Op, Seg2};

const TOL: f64 = 0.01;

/// Volume of a part of lines and arcs against its closed form.
const EXACT: f64 = 1e-6;

fn brep_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rw-solid/tests/brep")
}

fn snapshot(name: &str) -> BrepProgram {
    let path = brep_dir().join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn rel(got: f64, want: f64) -> f64 {
    ((got - want) / want).abs()
}

/// Builds a program, holds it to R9.6 (one sound solid, read back from STEP
/// with the same counts and volume to 1e-9) and returns its check and
/// volume.
fn run(name: &str, program: &BrepProgram) -> (Check, f64) {
    let bytes = program.to_bytes().unwrap_or_else(|e| panic!("{name}: {e}"));
    let solid = Solid::build(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
    let check = solid.check().expect("check");
    check
        .require_sound(1, &[1])
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let volume = solid.measure(VOLUME_EPS).expect("volume").volume;
    let header = StepHeader {
        name,
        product: name,
        ..StepHeader::default()
    };
    let step = solid.write_step(&header).expect("STEP");
    let back = Solid::read_step(&step).expect("read back");
    let back_check = back.check().expect("check after reading");
    back_check
        .require_sound(1, &[1])
        .unwrap_or_else(|e| panic!("{name} read back: {e}"));
    assert_eq!(back_check.surfaces, check.surfaces, "{name}: read back");
    let back_volume = back.measure(VOLUME_EPS).expect("volume").volume;
    assert!(
        rel(back_volume, volume) <= 1e-9,
        "{name}: {back_volume} read back, {volume} written"
    );
    eprintln!("{name}: volume {volume:.4}, faces {}", check.surface_text());
    (check, volume)
}

fn assert_volume(name: &str, got: f64, want: f64, limit: f64) {
    assert!(
        rel(got, want) <= limit,
        "{name}: volume {got} against {want} ({:e} relative)",
        rel(got, want)
    );
}

/// The volume a profile of lines and arcs sweeps about +X, by the
/// divergence theorem: pi times the absolute value of the integral of r^2
/// dx round the closed profile, each piece in closed form.
fn revolved_volume(profile: &Contour2) -> f64 {
    let Contour2::Path { start, segs } = profile else {
        panic!("a circle profile");
    };
    let mut at = *start;
    let mut integral = 0.0;
    for seg in segs {
        match seg {
            Seg2::Line { to } => {
                // r linear in x: (x1 - x0) (r0^2 + r0 r1 + r1^2) / 3.
                let (r0, r1) = (at[1], to[1]);
                integral += (to[0] - at[0]) * (r0 * r0 + r0 * r1 + r1 * r1) / 3.0;
                at = *to;
            }
            Seg2::Arc {
                to,
                center,
                radius,
                ccw,
            } => {
                // x = cx + R cos t, r = cy + R sin t: the integral of r^2 dx
                // is -R times that of (cy + R sin t)^2 sin t dt.
                let (cx, cy, rr) = (center[0], center[1], *radius);
                let t0 = (at[1] - cy).atan2(at[0] - cx);
                let mut t1 = (to[1] - cy).atan2(to[0] - cx);
                if *ccw && t1 < t0 {
                    t1 += 2.0 * PI;
                }
                if !*ccw && t1 > t0 {
                    t1 -= 2.0 * PI;
                }
                let f = |t: f64| {
                    let c = t.cos();
                    // cy^2 sin + 2 cy R sin^2 + R^2 sin^3, integrated.
                    -cy * cy * c
                        + 2.0 * cy * rr * (t / 2.0 - (2.0 * t).sin() / 4.0)
                        + rr * rr * (-c + c * c * c / 3.0)
                };
                integral += -rr * (f(t1) - f(t0));
                at = *to;
            }
            Seg2::Sampled { .. } => panic!("a sampled profile has no closed form here"),
        }
    }
    PI * integral.abs()
}

// ---------------------------------------------------------------- snapshots

/// The B5 parts and plain tubes of the kit, as `rw-solid` lowered them.
/// The reference volumes and faces are the ten cases' (`tests/cases.rs`),
/// in the body frame.
#[test]
fn kit_snapshots_build_sound_solids_of_the_closed_form_volume() {
    let tube = |ro: f64, ri: f64, h: f64| PI * (ro * ro - ri * ri) * h;
    let parts: [(&str, f64, &str); 7] = [
        (
            "kit_body_tube",
            tube(49.0, 47.0, 240.0),
            "Plane:2, Cylinder:2",
        ),
        ("kit_ring_fwd", tube(47.0, 19.0, 6.0), "Plane:2, Cylinder:2"),
        ("kit_coupler", tube(47.0, 45.0, 30.0), "Plane:2, Cylinder:2"),
        ("kit_fin", 17520.0, "Plane:10"),
        ("kit_body_with_slots", 143684.4135, "Plane:14, Cylinder:2"),
        ("kit_ring_with_vents", 30253.5373, "Plane:2, Cylinder:5"),
        ("kit_fin_can_merged", 196247.169, "Plane:44, Cylinder:2"),
    ];
    for (name, want, faces) in parts {
        let (check, volume) = run(name, &snapshot(name));
        assert_volume(name, volume, want, EXACT);
        assert_eq!(check.surface_text(), faces, "{name}");
    }
}

/// Committed trees whose lowered spline misses one of its check points by
/// more than the fit tolerance, so the walker refuses them (`SplineFit`).
/// The fit through every other sample (deviation 35) is not always within
/// 0.01 mm of the samples between; the lowering must fit closer before
/// these can export as STEP. Each must keep failing exactly so until it is
/// fixed, and then come off this list.
const KNOWN_FIT_FAILURES: &[&str] = &["loft_rounded_tab_fin"];

/// Every snapshot of a committed tree (`rw-solid/tests/trees/`), against
/// the mesh backend's volume for the same tree: a mesh only approximates a
/// curved surface, so the bound is the mesh's, not the kernel's.
#[test]
fn tree_snapshots_build_sound_solids_that_agree_with_the_mesh() {
    let trees = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rw-solid/tests/trees");
    let mut names: Vec<String> = std::fs::read_dir(&trees)
        .expect("trees")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| p.file_stem().expect("stem").to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert!(names.len() >= 8, "{names:?}");
    let mut fit_failures = Vec::new();
    for name in names {
        let text = std::fs::read_to_string(trees.join(format!("{name}.json"))).expect("tree");
        let case: serde_json::Value = serde_json::from_str(&text).expect("json");
        let tree: Node = serde_json::from_value(case["tree"].clone()).expect("tree");
        let options: MeshOptions =
            serde_json::from_value(case["options"].clone()).expect("options");
        let program = snapshot(&format!("tree_{name}"));
        assert_eq!(
            lower(&tree, TOL).expect("lower"),
            program,
            "{name}: the snapshot is stale"
        );
        let bytes = program.to_bytes().expect("bytes");
        if let Err(e) = Solid::build(&bytes) {
            assert_eq!(e.kind, ErrorKind::SplineFit, "{name}: {e}");
            eprintln!("{name}: {e}");
            fit_failures.push(name);
            continue;
        }
        let (_, volume) = run(&name, &program);
        let mesh = evaluate(&tree, &options).expect("mesh").volume;
        eprintln!(
            "{name}: mesh {mesh:.4} ({:.1e} relative)",
            rel(mesh, volume)
        );
        assert_volume(&name, mesh, volume, 5e-3);
    }
    assert_eq!(fit_failures, KNOWN_FIT_FAILURES);
}

/// `rw-solid`'s byte fixture uses every record and segment kind. Its one
/// spline (node `tail`) is fitted through three of five samples, and a
/// parabola through those three misses the other two by more than the fit
/// tolerance, so the walker refuses it, as the format says it must. If the
/// fixture is reblessed with a curve that fits, it must build soundly.
#[test]
fn byte_fixture_builds_or_fails_only_on_its_spline_fit() {
    let bytes = std::fs::read(brep_dir().join("all_ops.brep")).expect("fixture");
    match Solid::build(&bytes) {
        Ok(solid) => {
            let check = solid.check().expect("check");
            check.require_sound(1, &[1]).expect("sound");
            eprintln!("all_ops builds: {}", check.surface_text());
        }
        Err(e) => {
            assert_eq!(e.kind, ErrorKind::SplineFit, "{e}");
            assert_eq!(e.node.as_deref(), Some("tail"), "{e}");
            eprintln!("all_ops: {e}");
        }
    }
}

// ---------------------------------------------------------------- the kit

fn kit() -> EvaluatedModel {
    let text = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/printable-kit/rocket.rw.toml"
    ));
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("kit source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    eval(&set, &EvalOptions::default())
}

/// The first body of a kit component as its producer builds it, in the
/// body frame.
fn produced(model: &EvaluatedModel, id: &str) -> Node {
    let ctx = ProduceCtx {
        model,
        tolerance_mm: TOL,
    };
    let c = model
        .components
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("{id}"));
    let part = produce(&ctx, c).unwrap_or_else(|e| panic!("{id}: {e}"));
    assert_eq!(part.bodies.len(), 1, "{id}: one body");
    part.body_at(0, 0).unwrap_or_else(|| panic!("{id}: a body"))
}

/// The revolve at the root of a produced shell.
fn profile(tree: &Node) -> &Contour2 {
    match &tree.op {
        Op::Revolve { profile } => profile,
        Op::Transform { child, .. } => profile(child),
        other => panic!("{}: not a revolve: {other:?}", tree.id),
    }
}

/// The kit nose: a tangent ogive shell and its shoulder, one revolve whose
/// outer arc ends on the axis and is built from the tip (R9.4, F11).
#[test]
fn kit_nose_lowers_to_a_sound_solid_of_its_closed_form() {
    let tree = produced(&kit(), "nose");
    let want = revolved_volume(profile(&tree));
    let (check, volume) = run("nose", &lower(&tree, TOL).expect("lower"));
    assert_volume("nose", volume, want, EXACT);
    assert_eq!(
        check.surfaces[7],
        2,
        "two ogive faces: {}",
        check.surface_text()
    );
    // Against the case built by hand from the same dimensions.
    assert_volume("nose", volume, 110002.4109, 1e-4);
}

/// The kit boattail: a conical shell, two cones and two flat ends.
#[test]
fn kit_boattail_lowers_to_a_sound_solid_of_its_closed_form() {
    let tree = produced(&kit(), "boattail");
    let want = revolved_volume(profile(&tree));
    let (check, volume) = run("boattail", &lower(&tree, TOL).expect("lower"));
    assert_volume("boattail", volume, want, EXACT);
    assert_eq!(check.surfaces[2], 2, "{}", check.surface_text());
}

/// The kit's airfoil fin: a two-station ruled loft whose sides lower to
/// splines with shared parameters, so the solid is three planes and two
/// spline faces (R9.3), and its volume is the NACA section's closed form.
/// The sides are sampled in the square root of the chord fraction, so the
/// blunt leading edge is a smooth end of each spline.
#[test]
fn kit_airfoil_fin_lowers_to_three_planes_and_two_spline_faces() {
    let tree = produced(&kit(), "fins_airfoil");
    let (check, volume) = run("fins_airfoil", &lower(&tree, TOL).expect("lower"));
    assert_eq!(check.surface_text(), "Plane:3, BSpline:2");
    // 10 t k (root + tip) / 2 span, with k the integral of the thickness
    // polynomial over the chord fraction (x = u^2).
    let [a0, a1, a2, a3, a4] = [0.2969, -0.1260, -0.3516, 0.2843, -0.1015];
    let k = a0 * 2.0 / 3.0 + a1 / 2.0 + a2 / 3.0 + a3 / 4.0 + a4 / 5.0;
    let want = 10.0 * 6.0 * k * (100.0 + 40.0) / 2.0 * 80.0;
    assert_volume("fins_airfoil", volume, want, 1e-4);
}
