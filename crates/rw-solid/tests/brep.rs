//! B-rep lowering (`rw_solid::brep`): each rule of the mapping from a solid
//! tree to a program, the byte format, and program snapshots.
//!
//! - `tests/brep/all_ops.brep` is the byte fixture: a program that uses every
//!   record and segment kind, lowered from the tree [`all_ops_tree`] builds.
//!   It fixes the format the native walker reads. `all_ops.json` is the same
//!   program as text.
//! - `tests/brep/<name>.json` is a program snapshot: one operation per line.
//!   `tree_*` are lowered from the committed trees of `tests/trees/`, `kit_*`
//!   from the printable kit through the producers.
//!
//! To accept a change, or to add a snapshot: `RW_BLESS=1 cargo test -p
//! rw-solid --test brep`, then read the diff. A changed `all_ops.brep`
//! means the byte format changed: raise `BREP_VERSION` and tell whoever owns
//! the walker in `rw-occt-sys`.
//!
//! Every test name starts with `brep_`, so `cargo test -p rw-solid brep`
//! runs them all.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

#[path = "support/case.rs"]
#[allow(dead_code)]
mod case;

use std::collections::BTreeMap;
use std::path::PathBuf;

use rw_geom::sample::sample_adaptive;
use rw_model::{
    EvalComponent, EvalOptions, EvaluatedModel, SourceSet, eval, parse_source_with_warnings,
};
use rw_solid::brep::{
    BREP_MAGIC, BREP_VERSION, BrepOp, BrepProgram, BrepSeg, Primitive, Surface, code, lower,
};
use rw_solid::fuse::merge;
use rw_solid::produce::cut::cut_children;
use rw_solid::produce::revolved::section;
use rw_solid::produce::slot::tab_slots;
use rw_solid::produce::{ProduceCtx, produce};
use rw_solid::tree::{
    Contour2, IDENTITY, LoftSection, Mat34, Node, Op, Point2, Region2, Seg2, compose, contour_mm,
    quarter_turns_y, rot_z, translation,
};
use rw_solid::{BuildCaps, PartRequest, SolidErrorKind, plan};

const TOL: f64 = 0.01;

// ---------------------------------------------------------------- helpers

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture(name: &str) -> PathBuf {
    crate_dir().join("tests/brep").join(name)
}

fn blessing() -> bool {
    std::env::var("RW_BLESS").ok().as_deref() == Some("1")
}

/// Lowers a tree and holds the program to what every lowered program must
/// be: runnable, and the same program after a trip through its bytes.
fn lowered(node: &Node) -> BrepProgram {
    let program = lower(node, TOL).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(program.version, BREP_VERSION);
    program.check().unwrap_or_else(|e| panic!("{e}"));
    let bytes = program.to_bytes().unwrap();
    assert_eq!(BrepProgram::from_bytes(&bytes).unwrap(), program);
    assert!(
        matches!(program.ops.first(), Some(BrepOp::Mark { .. })),
        "a program starts with a mark"
    );
    assert_tip_first(&program);
    program
}

/// The operations of a program without its marks.
fn unmarked(program: &BrepProgram) -> Vec<&BrepOp> {
    program
        .ops
        .iter()
        .filter(|op| !matches!(op, BrepOp::Mark { .. }))
        .collect()
}

fn names(program: &BrepProgram) -> Vec<&'static str> {
    program
        .ops
        .iter()
        .map(|op| match op {
            BrepOp::Mark { .. } => "mark",
            BrepOp::Wire { .. } => "wire",
            BrepOp::CircleWire { .. } => "circle",
            BrepOp::Face { .. } => "face",
            BrepOp::Revolve { .. } => "revolve",
            BrepOp::Prism { .. } => "prism",
            BrepOp::Loft { .. } => "loft",
            BrepOp::Transform { .. } => "transform",
            BrepOp::Fuse { .. } => "fuse",
            BrepOp::Cut { .. } => "cut",
            BrepOp::Common { .. } => "common",
            BrepOp::Unify => "unify",
        })
        .collect()
}

/// How many faces of each surface the program's sweeps make.
fn census(program: &BrepProgram) -> BTreeMap<Surface, usize> {
    let mut out = BTreeMap::new();
    for p in program.primitives().unwrap() {
        for s in p.surfaces {
            *out.entry(s).or_insert(0) += 1;
        }
    }
    out
}

fn counts(pairs: &[(Surface, usize)]) -> BTreeMap<Surface, usize> {
    pairs.iter().copied().collect()
}

fn seg_end(seg: &BrepSeg) -> Point2 {
    match seg {
        BrepSeg::Line { to } | BrepSeg::Arc { to, .. } => *to,
        BrepSeg::Spline { fit, reversed, .. } => {
            if *reversed {
                fit[0]
            } else {
                fit[fit.len() - 1]
            }
        }
    }
}

/// R9.4 on a whole program: in every wire that is revolved, a curve with
/// exactly one end on the axis starts there, and no other curve is
/// reversed. Wires that are not revolved hold no reversed curve at all.
fn assert_tip_first(program: &BrepProgram) {
    let revolved: Vec<usize> = program
        .ops
        .iter()
        .enumerate()
        .filter(|(_, op)| matches!(op, BrepOp::Revolve { .. }))
        // A lowered revolve is its wire, a face and the revolve.
        .map(|(at, _)| at - 2)
        .collect();
    for (at, op) in program.ops.iter().enumerate() {
        let BrepOp::Wire { start, segs, .. } = op else {
            continue;
        };
        let mut from = *start;
        for seg in segs {
            let to = seg_end(seg);
            let reversed = match seg {
                BrepSeg::Line { .. } => false,
                BrepSeg::Arc { reversed, .. } | BrepSeg::Spline { reversed, .. } => *reversed,
            };
            let curved = !matches!(seg, BrepSeg::Line { .. });
            let want = curved && revolved.contains(&at) && to[1] == 0.0 && from[1] != 0.0;
            assert_eq!(reversed, want, "op {at}: {from:?} to {to:?}");
            from = to;
        }
        assert_eq!(from, *start, "op {at} is not closed");
    }
}

/// A program as text, one operation per line, so a diff reads by operation.
fn program_text(program: &BrepProgram) -> String {
    let mut out = format!("{{\"version\":{},\"ops\":[\n", program.version);
    for (i, op) in program.ops.iter().enumerate() {
        out.push_str("  ");
        out.push_str(&serde_json::to_string(op).unwrap());
        out.push_str(if i + 1 < program.ops.len() {
            ",\n"
        } else {
            "\n"
        });
    }
    out.push_str("]}\n");
    out
}

/// Holds `program` to the snapshot `tests/brep/<name>.json`, or writes it
/// under `RW_BLESS=1`. The comparison is of text: every number is written in
/// its shortest form that reads back exactly, so equal text is an equal
/// program. (The workspace's JSON reader may be one unit in the last place
/// off on a long decimal, so nothing here reads a snapshot back; exact
/// values are read from bytes.)
fn snapshot(name: &str, program: &BrepProgram) {
    let path = fixture(&format!("{name}.json"));
    let text = program_text(program);
    if blessing() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &text).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}; run RW_BLESS=1 cargo test -p rw-solid --test brep to write it",
            path.display()
        )
    });
    assert!(
        committed == text,
        "the lowered program of {name} is not tests/brep/{name}.json. If the change is meant, \
         run RW_BLESS=1 cargo test -p rw-solid --test brep and read the diff.\n--- lowered\n{text}"
    );
}

fn node(id: &str, source: Option<&str>, op: Op) -> Node {
    Node::new(id, source, op)
}

fn line(to: Point2) -> Seg2 {
    Seg2::Line { to }
}

fn path(start: Point2, segs: Vec<Seg2>) -> Contour2 {
    Contour2::Path { start, segs }
}

fn polygon(points: &[Point2]) -> Contour2 {
    let mut segs: Vec<Seg2> = points[1..].iter().map(|p| line(*p)).collect();
    segs.push(line(points[0]));
    path(points[0], segs)
}

fn revolve(id: &str, profile: Contour2) -> Node {
    node(id, Some(id), Op::Revolve { profile })
}

fn extrude(id: &str, outer: Contour2, holes: Vec<Contour2>, height: f64) -> Node {
    node(
        id,
        Some(id),
        Op::Extrude {
            region: Region2 { outer, holes },
            height,
        },
    )
}

fn circle(center: Point2, r: f64) -> Contour2 {
    Contour2::Circle { center, r }
}

fn disc(id: &str, center: Point2, r: f64, height: f64) -> Node {
    extrude(id, circle(center, r), vec![], height)
}

/// The same closed contour drawn the other way round from the same start.
fn turned(contour: &Contour2) -> Contour2 {
    let Contour2::Path { start, segs } = contour else {
        return contour.clone();
    };
    let mut from = vec![*start];
    for seg in segs {
        from.push(seg.end().unwrap());
    }
    let back = segs
        .iter()
        .enumerate()
        .rev()
        .map(|(k, seg)| match seg {
            Seg2::Line { .. } => line(from[k]),
            Seg2::Arc {
                center,
                radius,
                ccw,
                ..
            } => Seg2::Arc {
                to: from[k],
                center: *center,
                radius: *radius,
                ccw: !ccw,
            },
            Seg2::Sampled {
                points,
                params,
                max_dev,
            } => Seg2::Sampled {
                points: points.iter().rev().copied().collect(),
                params: params.iter().rev().map(|t| -t + 0.0).collect(),
                max_dev: *max_dev,
            },
        })
        .collect();
    path(*start, back)
}

/// A solid tangent ogive, 180 mm long and 49 mm in radius, drawn
/// counter-clockwise: along the axis, up the base, and back over the arc to
/// the tip. The arc is the kit nose's outer curve.
fn ogive_profile() -> Contour2 {
    let (length, radius) = (180.0, 49.0);
    let rho = (radius * radius + length * length) / (2.0 * radius);
    path(
        [0.0, 0.0],
        vec![
            line([length, 0.0]),
            line([length, radius]),
            Seg2::Arc {
                to: [0.0, 0.0],
                center: [length, radius - rho],
                radius: rho,
                ccw: true,
            },
        ],
    )
}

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

fn component<'a>(model: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    model.components.iter().find(|c| c.id == id).expect(id)
}

fn ctx(model: &EvaluatedModel) -> ProduceCtx<'_> {
    ProduceCtx {
        model,
        tolerance_mm: TOL,
    }
}

/// The one body of a kit component in the body frame as its producer builds
/// it, before cuts, slots and placement.
fn produced(model: &EvaluatedModel, id: &str) -> Node {
    let ctx = ctx(model);
    let part = produce(&ctx, component(model, id)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(part.bodies.len(), 1, "{id}");
    part.body_at(0, 0).expect(id)
}

/// A kit component's typed meridian, revolved: the section a shell producer
/// builds (`rw_solid::produce::revolved::section`, which chooses the cavity
/// form), without the rest of the producer.
fn meridian(model: &EvaluatedModel, id: &str) -> Node {
    let contours = section(component(model, id), TOL).expect("closes");
    assert_eq!(contours.len(), 1, "{id} is one connected region");
    revolve(id, contour_mm(&contours[0]))
}

// ---------------------------------------------------------------- revolve

#[test]
fn brep_revolved_line_gives_plane_cylinder_or_cone() {
    // Along the axis, up a flat end, a constant radius, a taper, a smaller
    // constant radius, and down the other flat end.
    let profile = polygon(&[
        [0.0, 0.0],
        [30.0, 0.0],
        [30.0, 10.0],
        [20.0, 10.0],
        [5.0, 4.0],
        [0.0, 4.0],
    ]);
    let program = lowered(&revolve("plug", profile));
    assert_eq!(names(&program), ["mark", "wire", "face", "revolve"]);
    // Every edge is still a line: nothing was sampled.
    let BrepOp::Wire { frame, start, segs } = &program.ops[1] else {
        panic!("{:?}", program.ops[1]);
    };
    assert_eq!((*frame, *start), (IDENTITY, [0.0, 0.0]));
    assert_eq!(segs.len(), 6);
    assert!(segs.iter().all(|s| matches!(s, BrepSeg::Line { .. })));
    assert_eq!(program.ops[2], BrepOp::Face { holes: 0 });
    // The tree's revolve is about +X through the origin.
    assert_eq!(
        program.ops[3],
        BrepOp::Revolve {
            origin: [0.0; 3],
            dir: [1.0, 0.0, 0.0]
        }
    );
    // The edge on the axis sweeps nothing.
    use Surface::{Cone, Cylinder, Plane};
    assert_eq!(
        program.primitives().unwrap(),
        [Primitive {
            op: 3,
            node: Some("plug".into()),
            surfaces: vec![Plane, Cylinder, Cone, Cylinder, Plane],
        }]
    );
}

#[test]
fn brep_revolved_arc_that_ends_on_the_axis_is_built_tip_to_base() {
    let program = lowered(&revolve("nose", ogive_profile()));
    let BrepOp::Wire { segs, .. } = &program.ops[1] else {
        panic!("{:?}", program.ops[1]);
    };
    // The wire still runs counter-clockwise, base to tip over the arc; the
    // arc's own curve is flagged to be built from the tip (R9.4).
    let BrepSeg::Arc {
        to,
        center,
        mid,
        radius,
        ccw,
        reversed,
    } = &segs[2]
    else {
        panic!("{:?}", segs[2]);
    };
    assert_eq!(*to, [0.0, 0.0]);
    assert!(*ccw && *reversed);
    // The middle point is on the circle, between the ends and above the axis.
    let off = ((mid[0] - center[0]).powi(2) + (mid[1] - center[1]).powi(2)).sqrt() - radius;
    assert!(off.abs() < 1e-9, "{off}");
    assert!(mid[0] > 0.0 && mid[0] < 180.0 && mid[1] > 0.0 && mid[1] < 49.0);
    // An ogive's circle crosses the axis: a surface of revolution of the arc.
    assert_eq!(
        census(&program),
        counts(&[(Surface::Plane, 1), (Surface::Revolution, 1)])
    );
}

#[test]
fn brep_an_arc_that_starts_on_the_axis_or_has_both_ends_on_it_is_not_reversed() {
    // A bullet with a ball at each end: the fore ball's arc is reached from
    // the base (reversed), the aft ball's arc leaves the axis (not).
    let r = 6.0;
    let quarter = |to: Point2, center: Point2| Seg2::Arc {
        to,
        center,
        radius: r,
        ccw: true,
    };
    let bullet = path(
        [0.0, 0.0],
        vec![
            line([40.0, 0.0]),
            quarter([34.0, r], [34.0, 0.0]),
            line([6.0, r]),
            quarter([0.0, 0.0], [6.0, 0.0]),
        ],
    );
    let program = lowered(&revolve("bullet", bullet));
    let BrepOp::Wire { segs, .. } = &program.ops[1] else {
        panic!("{:?}", program.ops[1]);
    };
    let reversed: Vec<bool> = segs
        .iter()
        .filter_map(|s| match s {
            BrepSeg::Arc { reversed, .. } => Some(*reversed),
            _ => None,
        })
        .collect();
    assert_eq!(reversed, [false, true]);
    // Both centres are on the axis: spheres.
    assert_eq!(
        census(&program),
        counts(&[(Surface::Sphere, 2), (Surface::Cylinder, 1)])
    );

    // A ball: one arc from the axis to the axis. Neither end is "the base".
    let ball = path(
        [-r, 0.0],
        vec![
            line([r, 0.0]),
            Seg2::Arc {
                to: [-r, 0.0],
                center: [0.0, 0.0],
                radius: r,
                ccw: true,
            },
        ],
    );
    let program = lowered(&revolve("ball", ball));
    let BrepOp::Wire { segs, .. } = &program.ops[1] else {
        panic!("{:?}", program.ops[1]);
    };
    assert!(matches!(
        segs[1],
        BrepSeg::Arc {
            reversed: false,
            ..
        }
    ));
    assert_eq!(census(&program), counts(&[(Surface::Sphere, 1)]));
}

#[test]
fn brep_a_clockwise_contour_lowers_to_the_same_program() {
    // Contours arrive counter-clockwise, but nothing relies on it.
    let ccw = lowered(&revolve("nose", ogive_profile()));
    let cw = lowered(&revolve("nose", turned(&ogive_profile())));
    assert_eq!(cw, ccw);

    let plate = polygon(&[[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]]);
    let hole = polygon(&[[5.0, 3.0], [9.0, 3.0], [9.0, 7.0], [5.0, 7.0]]);
    let a = lowered(&extrude("plate", plate.clone(), vec![hole.clone()], 3.0));
    let b = lowered(&extrude("plate", turned(&plate), vec![turned(&hole)], 3.0));
    assert_eq!(a, b);
    // Outer wire and hole both run counter-clockwise; the face turns holes.
    for at in [1, 2] {
        let BrepOp::Wire { start, segs, .. } = &a.ops[at] else {
            panic!("{:?}", a.ops[at]);
        };
        let mut area2 = 0.0;
        let mut from = *start;
        for seg in segs {
            let to = seg_end(seg);
            area2 += from[0] * to[1] - from[1] * to[0];
            from = to;
        }
        assert!(area2 > 0.0, "op {at}");
    }
}

#[test]
fn brep_revolved_sampled_curve_lowers_to_fit_points_check_points_and_tolerance() {
    let text =
        std::fs::read_to_string(crate_dir().join("tests/trees/revolve_sampled.json")).unwrap();
    let case: case::Case = serde_json::from_str(&text).unwrap();
    let Op::Revolve {
        profile: Contour2::Path { segs, .. },
    } = &case.tree.op
    else {
        panic!("{:?}", case.tree.op);
    };
    let Some(Seg2::Sampled {
        points, max_dev, ..
    }) = segs.iter().find(|s| matches!(s, Seg2::Sampled { .. }))
    else {
        panic!("no sampled segment");
    };
    let program = lower(&case.tree, 0.02).unwrap();
    program.check().unwrap();
    let BrepOp::Wire { segs, .. } = &program.ops[1] else {
        panic!("{:?}", program.ops[1]);
    };
    let splines: Vec<&BrepSeg> = segs
        .iter()
        .filter(|s| matches!(s, BrepSeg::Spline { .. }))
        .collect();
    assert_eq!(splines.len(), 1, "one sampled segment is one spline");
    let BrepSeg::Spline {
        fit,
        params: fit_params,
        check,
        check_params,
        tol,
        dev,
        reversed,
    } = splines[0]
    else {
        unreachable!()
    };
    // The fit tolerance is the one asked for, and the samples' own
    // deviation goes with them.
    assert_eq!(*tol, 0.02);
    assert_eq!(dev, max_dev);
    // Alternate samples are fit points, with the first and the last; the
    // samples between are check points. Every sample is one or the other.
    let last = points.len() - 1;
    let is_fit = |i: usize| i.is_multiple_of(2) || i == last;
    assert_eq!(fit.len(), (0..=last).filter(|i| is_fit(*i)).count());
    assert_eq!(fit.len() + check.len(), points.len());
    assert_eq!(fit_params.len(), fit.len());
    assert!(fit_params.windows(2).all(|w| w[0] < w[1]));
    // The curve starts at the nose tip, which is on the axis (R9.4), and
    // each fit point takes its chord-length parameter over all the samples
    // (a revolve's curve runs at its own pace, which near a pointed tip is
    // not the producer's), up to the sign a turned curve takes.
    assert_eq!(fit[0], [0.0, 0.0]);
    // In steps of the 1e-6 mm grid, as the lowering takes them.
    let grid = |v: f64| (v * 1.0e6).round();
    let mut run = vec![0.0_f64];
    for w in points.windows(2) {
        let (dx, dy) = (grid(w[1][0]) - grid(w[0][0]), grid(w[1][1]) - grid(w[0][1]));
        let d = (dx * dx + dy * dy).sqrt();
        run.push(run[run.len() - 1] + d);
    }
    let total = run[last];
    let source: Vec<(Point2, f64)> = (0..=last)
        .filter(|i| is_fit(*i))
        .map(|i| (points[i], (run[i] / total * 1.0e12).round() / 1.0e12))
        .collect();
    let lowered_pairs: Vec<(Point2, f64)> = fit
        .iter()
        .copied()
        .zip(fit_params.iter().copied())
        .collect();
    let same_way = points[0] == [0.0, 0.0];
    if same_way {
        assert_eq!(lowered_pairs, source);
    } else {
        let turned: Vec<(Point2, f64)> = source.iter().rev().map(|(p, t)| (*p, -t + 0.0)).collect();
        assert_eq!(lowered_pairs, turned);
    }
    // Each check point is a sample with its own chord-length parameter, so
    // fit and check points together are every sample, in one order.
    assert_eq!(check_params.len(), check.len());
    for (p, t) in check.iter().zip(check_params) {
        let i = points.iter().position(|q| q == p).expect("a sample");
        assert!(!is_fit(i));
        let want = (run[i] / total * 1.0e12).round() / 1.0e12;
        assert_eq!(*t, if same_way { want } else { -want + 0.0 });
    }
    // The wire runs counter-clockwise, so it reaches the tip at the end of
    // the spline, and the spline is flagged as built against the wire.
    assert!(*reversed);
    assert_eq!(seg_end(splines[0]), [0.0, 0.0]);
    assert!(census(&program).contains_key(&Surface::Revolution));
    assert_tip_first(&program);
}

#[test]
fn brep_a_short_sampled_segment_is_fitted_through_all_its_samples() {
    let hump = |ys: &[f64]| {
        let n = ys.len() - 1;
        let points: Vec<Point2> = ys
            .iter()
            .enumerate()
            .map(|(i, y)| [10.0 - 10.0 * i as f64 / n as f64, 5.0 + *y])
            .collect();
        let params = (0..=n).map(|i| i as f64).collect();
        path(
            [0.0, 0.0],
            vec![
                line([10.0, 0.0]),
                line([10.0, 5.0]),
                Seg2::Sampled {
                    points,
                    params,
                    max_dev: 0.001,
                },
                line([0.0, 0.0]),
            ],
        )
    };
    let spline = |ys: &[f64]| {
        let program = lowered(&extrude("hump", hump(ys), vec![], 2.0));
        let BrepOp::Wire { segs, .. } = &program.ops[1] else {
            panic!("{:?}", program.ops[1]);
        };
        match &segs[2] {
            BrepSeg::Spline { fit, check, .. } => (fit.len(), check.len()),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(spline(&[0.0, 0.0]), (2, 0));
    assert_eq!(spline(&[0.0, 1.0, 1.2, 0.0]), (4, 0));
    assert_eq!(spline(&[0.0, 1.0, 1.4, 1.0, 0.0]), (3, 2));
    assert_eq!(spline(&[0.0, 1.0, 1.4, 1.3, 1.0, 0.0]), (4, 2));
}

#[test]
fn brep_a_profile_below_its_axis_is_refused() {
    let below = polygon(&[[0.0, -1.0], [10.0, -1.0], [10.0, 5.0], [0.0, 5.0]]);
    let e = lower(&revolve("tube", below), TOL).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::InvalidTree);
    assert_eq!(e.node.as_deref(), Some("tube"));
    assert_eq!(e.component.as_deref(), Some("tube"));
}

// ---------------------------------------------------------------- extrude

#[test]
fn brep_extruded_full_circle_gives_a_cylinder() {
    let ring = extrude(
        "ring",
        circle([0.0, 0.0], 47.0),
        vec![circle([0.0, 0.0], 19.0)],
        6.0,
    );
    let program = lowered(&ring);
    assert_eq!(
        names(&program),
        ["mark", "circle", "circle", "face", "prism"]
    );
    assert_eq!(
        program.ops[1],
        BrepOp::CircleWire {
            frame: IDENTITY,
            center: [0.0, 0.0],
            r: 47.0
        }
    );
    assert_eq!(program.ops[3], BrepOp::Face { holes: 1 });
    // The tree's extrude is along +Z by its height.
    assert_eq!(
        program.ops[4],
        BrepOp::Prism {
            dir: [0.0, 0.0, 6.0]
        }
    );
    // Outer wall, bore, and the two flat ends.
    use Surface::{Cylinder, Plane};
    assert_eq!(
        program.primitives().unwrap()[0].surfaces,
        [Cylinder, Cylinder, Plane, Plane]
    );
}

#[test]
fn brep_extrude_keeps_lines_arcs_and_samples_as_plane_cylinder_and_spline() {
    // A plate with a round notch in its top edge and a sampled bottom edge.
    let outline = path(
        [0.0, 0.0],
        vec![
            Seg2::Sampled {
                points: vec![
                    [0.0, 0.0],
                    [5.0, -0.4],
                    [10.0, -0.6],
                    [15.0, -0.4],
                    [20.0, 0.0],
                ],
                params: vec![0.0, 0.25, 0.5, 0.75, 1.0],
                max_dev: 0.002,
            },
            line([20.0, 10.0]),
            line([14.0, 10.0]),
            Seg2::Arc {
                to: [6.0, 10.0],
                center: [10.0, 10.0],
                radius: 4.0,
                ccw: false,
            },
            line([0.0, 10.0]),
            line([0.0, 0.0]),
        ],
    );
    let program = lowered(&extrude("plate", outline, vec![], 3.0));
    let BrepOp::Wire { segs, .. } = &program.ops[1] else {
        panic!("{:?}", program.ops[1]);
    };
    // The notch dips into the plate: its middle is the lowest point.
    let BrepSeg::Arc {
        mid, ccw, reversed, ..
    } = &segs[3]
    else {
        panic!("{:?}", segs[3]);
    };
    assert_eq!((*mid, *ccw, *reversed), ([10.0, 6.0], false, false));
    let BrepSeg::Spline {
        fit,
        params,
        check,
        check_params,
        tol,
        dev,
        reversed,
    } = &segs[0]
    else {
        panic!("{:?}", segs[0]);
    };
    assert_eq!(fit, &[[0.0, 0.0], [10.0, -0.6], [20.0, 0.0]]);
    assert_eq!(params, &[0.0, 0.5, 1.0]);
    assert_eq!(check, &[[5.0, -0.4], [15.0, -0.4]]);
    // Chord-length parameters over all five samples.
    assert_eq!(check_params, &[0.250298805208, 0.749701194792]);
    assert_eq!((*tol, *dev, *reversed), (TOL, 0.002, false));
    use Surface::{Cylinder, Extrusion, Plane};
    assert_eq!(
        program.primitives().unwrap()[0].surfaces,
        [
            Extrusion, Plane, Plane, Cylinder, Plane, Plane, Plane, Plane
        ]
    );
}

#[test]
fn brep_an_extrude_without_height_is_refused() {
    for height in [0.0, -2.0, f64::NAN] {
        let e = lower(&disc("pad", [0.0, 0.0], 3.0, height), TOL).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree, "{height}");
        assert_eq!(e.node.as_deref(), Some("pad"));
    }
}

// ---------------------------------------------------------------- loft

/// A fin section with a blunt trailing edge: a line up the trailing edge,
/// then the upper side back to the leading edge and the lower side out
/// again, both sampled at the same nine parameters whatever the chord.
fn section_contour(x0: f64, chord: f64, thickness: f64) -> Contour2 {
    let n = 8;
    let edge = 0.1 * thickness;
    let half = |xi: f64| thickness * xi.sqrt() * (1.0 - xi) + edge * xi;
    let params: Vec<f64> = (0..=n).map(|i| i as f64 / n as f64).collect();
    let upper: Vec<Point2> = params
        .iter()
        .map(|s| [x0 + chord * (1.0 - s), half(1.0 - s)])
        .collect();
    let lower: Vec<Point2> = params.iter().map(|s| [x0 + chord * s, -half(*s)]).collect();
    let sampled = |points: Vec<Point2>| Seg2::Sampled {
        points,
        params: params.clone(),
        max_dev: 0.001,
    };
    path(
        [x0 + chord, -edge],
        vec![line([x0 + chord, edge]), sampled(upper), sampled(lower)],
    )
}

/// The plane at span `y`: `u` along +X (the chord), `v` along +Z.
fn span_frame(y: f64) -> Mat34 {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, -1.0, y],
        [0.0, 1.0, 0.0, 0.0],
    ]
}

fn shaped_fin(sections: &[(f64, f64, f64)]) -> Node {
    node(
        "fin",
        Some("fins"),
        Op::Loft {
            sections: sections
                .iter()
                .map(|(y, x0, chord)| LoftSection {
                    frame: span_frame(*y),
                    contour: section_contour(*x0, *chord, 6.0 * chord / 100.0),
                })
                .collect(),
        },
    )
}

#[test]
fn brep_loft_stations_share_parameters_and_lower_to_a_ruled_loft() {
    let program = lowered(&shaped_fin(&[(0.0, 0.0, 100.0), (80.0, 50.0, 40.0)]));
    assert_eq!(names(&program), ["mark", "wire", "wire", "loft"]);
    assert_eq!(program.ops[3], BrepOp::Loft { sections: 2 });
    let wire = |at: usize| match &program.ops[at] {
        BrepOp::Wire { frame, segs, .. } => (*frame, segs),
        other => panic!("{other:?}"),
    };
    let (root_frame, root) = wire(1);
    let (tip_frame, tip) = wire(2);
    // Each section keeps its own plane.
    assert_eq!((root_frame, tip_frame), (span_frame(0.0), span_frame(80.0)));
    assert_eq!(root.len(), 3);
    // Segment k of the root faces segment k of the tip, and their splines
    // have the same parameters and the same split into fit and check points.
    for (a, b) in root.iter().zip(tip) {
        match (a, b) {
            (BrepSeg::Line { .. }, BrepSeg::Line { .. }) => {}
            (
                BrepSeg::Spline {
                    fit: fa,
                    params: pa,
                    check: ca,
                    check_params: qa,
                    tol: ta,
                    reversed: ra,
                    ..
                },
                BrepSeg::Spline {
                    fit: fb,
                    params: pb,
                    check: cb,
                    check_params: qb,
                    tol: tb,
                    reversed: rb,
                    ..
                },
            ) => {
                assert_eq!(pa, pb);
                assert_eq!(qa, qb, "the sections share their check parameters too");
                assert_eq!((fa.len(), ca.len()), (5, 4));
                assert_eq!((fb.len(), cb.len()), (5, 4));
                assert_eq!((*ta, *tb), (TOL, TOL));
                // Nothing is revolved, so nothing is reversed.
                assert!(!ra && !rb);
            }
            other => panic!("{other:?}"),
        }
    }
    // The trailing edge is a plane, each side one ruled spline face, and the
    // root and tip are capped: the reference airfoil fin's Plane:3 and two
    // spline faces.
    use Surface::{Plane, Ruled};
    assert_eq!(
        program.primitives().unwrap()[0].surfaces,
        [Plane, Ruled, Ruled, Plane, Plane]
    );
}

#[test]
fn brep_loft_through_three_stations_is_ruled_span_by_span() {
    let program = lowered(&shaped_fin(&[
        (0.0, 0.0, 100.0),
        (40.0, 20.0, 80.0),
        (80.0, 50.0, 40.0),
    ]));
    assert_eq!(names(&program), ["mark", "wire", "wire", "wire", "loft"]);
    assert_eq!(program.ops[4], BrepOp::Loft { sections: 3 });
    // Two spans of three faces each, and two caps.
    assert_eq!(program.primitives().unwrap()[0].surfaces.len(), 8);
}

#[test]
fn brep_loft_sections_drawn_clockwise_are_turned_together() {
    let stations = [(0.0, 0.0, 100.0), (80.0, 50.0, 40.0)];
    let ccw = shaped_fin(&stations);
    let Op::Loft { sections } = &ccw.op else {
        unreachable!()
    };
    let cw = node(
        "fin",
        Some("fins"),
        Op::Loft {
            sections: sections
                .iter()
                .map(|s| LoftSection {
                    frame: s.frame,
                    contour: turned(&s.contour),
                })
                .collect(),
        },
    );
    assert_eq!(lowered(&cw), lowered(&ccw));

    // One section turned and the other not: segment k no longer faces
    // segment k, so the loft is refused.
    let mixed = node(
        "fin",
        Some("fins"),
        Op::Loft {
            sections: vec![
                sections[0].clone(),
                LoftSection {
                    frame: sections[1].frame,
                    contour: turned(&sections[1].contour),
                },
            ],
        },
    );
    let e = lower(&mixed, TOL).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::InvalidTree);
    assert_eq!(e.node.as_deref(), Some("fin"));
}

#[test]
fn brep_a_loft_whose_stations_do_not_match_is_refused() {
    let good = shaped_fin(&[(0.0, 0.0, 100.0), (80.0, 50.0, 40.0)]);
    let Op::Loft { sections } = &good.op else {
        unreachable!()
    };
    let refuse = |sections: Vec<LoftSection>| {
        let e = lower(&node("fin", Some("fins"), Op::Loft { sections }), TOL).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree, "{e}");
        assert_eq!(e.component.as_deref(), Some("fins"));
    };
    // One station.
    refuse(vec![sections[0].clone()]);
    // Another segment list.
    let square = LoftSection {
        frame: span_frame(80.0),
        contour: polygon(&[[50.0, -1.0], [90.0, -1.0], [90.0, 1.0], [50.0, 1.0]]),
    };
    refuse(vec![sections[0].clone(), square]);
    // The same segments, other sample parameters.
    let mut other = sections[1].clone();
    if let Contour2::Path { segs, .. } = &mut other.contour
        && let Seg2::Sampled { params, .. } = &mut segs[1]
    {
        params[3] += 0.01;
    }
    refuse(vec![sections[0].clone(), other]);
    // A frame that is not rigid.
    let mut scaled = sections[1].clone();
    scaled.frame[0][0] = 2.0;
    refuse(vec![sections[0].clone(), scaled]);
}

// ---------------------------------------------------------------- booleans

fn tube(id: &str, x0: f64, x1: f64, ro: f64, ri: f64) -> Node {
    revolve(id, polygon(&[[x0, ri], [x1, ri], [x1, ro], [x0, ro]]))
}

#[test]
fn brep_union_lowers_to_fuse_followed_by_unify() {
    let joined = node(
        "can",
        Some("body"),
        Op::Union(vec![
            tube("body", 0.0, 240.0, 49.0, 47.0),
            tube("ring", 100.0, 106.0, 47.5, 19.0),
            tube("mount", 90.0, 200.0, 19.5, 18.0),
        ]),
    );
    let program = lowered(&joined);
    assert_eq!(
        names(&program),
        [
            "mark", "wire", "face", "revolve", "mark", "wire", "face", "revolve", "mark", "wire",
            "face", "revolve", "mark", "fuse", "unify"
        ]
    );
    // One fuse of all three, then the merge of faces on one surface, so the
    // face count does not depend on the order of the parts (R9.3).
    let n = program.ops.len();
    assert_eq!(program.ops[n - 2], BrepOp::Fuse { operands: 3 });
    assert_eq!(program.ops[n - 1], BrepOp::Unify);
    // A union inside a union merges its own faces too.
    let nested = node(
        "all",
        None,
        Op::Union(vec![joined, tube("coupler", 230.0, 260.0, 47.0, 45.0)]),
    );
    let ops = lowered(&nested);
    let tail: Vec<&str> = names(&ops).into_iter().rev().take(8).rev().collect();
    assert_eq!(
        tail,
        [
            "unify", "mark", "wire", "face", "revolve", "mark", "fuse", "unify"
        ]
    );
}

#[test]
fn brep_difference_lowers_to_cut() {
    let cut = node(
        "ring",
        Some("ring"),
        Op::Difference {
            base: Box::new(tube("ring/blank", 0.0, 6.0, 47.0, 19.0)),
            cutters: vec![
                disc("ring/vent-1", [33.0, 0.0], 9.0, 8.0),
                disc("ring/vent-2", [-33.0, 0.0], 9.0, 8.0),
            ],
        },
    );
    let program = lowered(&cut);
    // Base first, then the cutters in the tree's order, then one cut by all
    // of them. No unify: that follows a union.
    assert_eq!(
        names(&program),
        [
            "mark", "wire", "face", "revolve", "mark", "circle", "face", "prism", "mark", "circle",
            "face", "prism", "mark", "cut"
        ]
    );
    assert_eq!(program.ops.last(), Some(&BrepOp::Cut { cutters: 2 }));
    assert_eq!(
        program.ops[12],
        BrepOp::Mark {
            node: "ring".into(),
            component: Some("ring".into())
        }
    );
}

#[test]
fn brep_intersection_lowers_to_common() {
    let lens = node(
        "lens",
        None,
        Op::Intersection(vec![
            disc("a", [0.0, 0.0], 5.0, 4.0),
            disc("b", [6.0, 0.0], 5.0, 4.0),
            disc("c", [3.0, 4.0], 5.0, 4.0),
        ]),
    );
    let program = lowered(&lens);
    assert_eq!(program.ops.last(), Some(&BrepOp::Common { operands: 3 }));
    assert_eq!(
        unmarked(&program)
            .iter()
            .filter(|op| matches!(op, BrepOp::Prism { .. }))
            .count(),
        3
    );
    assert!(!program.ops.contains(&BrepOp::Unify));
}

#[test]
fn brep_a_boolean_of_one_part_lowers_to_that_part() {
    let part = || disc("pad", [0.0, 0.0], 5.0, 4.0);
    let alone = lowered(&part());
    for op in [
        Op::Union(vec![part()]),
        Op::Intersection(vec![part()]),
        Op::Difference {
            base: Box::new(part()),
            cutters: vec![],
        },
    ] {
        assert_eq!(lowered(&node("wrapped", None, op)), alone);
    }
}

#[test]
fn brep_an_empty_boolean_is_refused() {
    for op in [Op::Union(vec![]), Op::Intersection(vec![])] {
        let e = lower(&node("nothing", Some("body"), op), TOL).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree);
        assert_eq!(e.node.as_deref(), Some("nothing"));
    }
}

// ---------------------------------------------------------------- transform

#[test]
fn brep_transform_lowers_to_a_rigid_transform_after_its_child() {
    let m = compose(&translation([8.0, -5.0, 2.5]), &rot_z(0.3));
    let placed = disc("pad", [0.0, 0.0], 5.0, 4.0).moved(m);
    let program = lowered(&placed);
    assert_eq!(
        names(&program),
        ["mark", "circle", "face", "prism", "mark", "transform"]
    );
    // The matrix is the tree's, bit for bit.
    assert_eq!(program.ops[5], BrepOp::Transform { m });
    assert_eq!(
        program.ops[4],
        BrepOp::Mark {
            node: "pad/placed".into(),
            component: Some("pad".into())
        }
    );
}

#[test]
fn brep_a_transform_that_is_not_rigid_is_refused() {
    let mut scale = IDENTITY;
    scale[1][1] = 2.0;
    let mut mirror = IDENTITY;
    mirror[2][2] = -1.0;
    for m in [scale, mirror] {
        let e = lower(&disc("pad", [0.0, 0.0], 5.0, 4.0).moved(m), TOL).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree);
        assert_eq!(e.node.as_deref(), Some("pad/placed"));
    }
}

// ---------------------------------------------------------------- refusals

#[test]
fn brep_mesh_nodes_are_refused_with_a_typed_error() {
    let mesh = || {
        node(
            "scan",
            Some("imported"),
            Op::Mesh {
                positions: vec![
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 1.0],
                ],
                triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]],
            },
        )
    };
    let e = lower(&mesh(), TOL).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::Unsupported);
    assert_eq!(e.node.as_deref(), Some("scan"));
    assert_eq!(e.component.as_deref(), Some("imported"));
    // Anywhere in the tree, and the error still names the mesh node.
    let deep = node(
        "part",
        Some("body"),
        Op::Difference {
            base: Box::new(tube("body", 0.0, 10.0, 5.0, 4.0)),
            cutters: vec![mesh().moved(translation([1.0, 0.0, 0.0]))],
        },
    );
    let e = lower(&deep, TOL).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::Unsupported);
    assert_eq!(e.node.as_deref(), Some("scan"));
    assert_eq!(e.component.as_deref(), Some("imported"));
}

#[test]
fn brep_a_tolerance_that_is_not_positive_is_refused() {
    for tol in [0.0, -0.01, f64::NAN, f64::INFINITY] {
        let e = lower(&disc("pad", [0.0, 0.0], 5.0, 4.0), tol).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest, "{tol}");
    }
}

#[test]
fn brep_an_open_contour_is_refused_with_the_node_named() {
    let open = path(
        [0.0, 0.0],
        vec![line([10.0, 0.0]), line([10.0, 5.0]), line([0.0, 5.0])],
    );
    let e = lower(&extrude("plate", open, vec![], 2.0), TOL).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::InvalidTree);
    assert_eq!(e.node.as_deref(), Some("plate"));
    // A contour that encloses nothing.
    let flat = path([0.0, 0.0], vec![line([10.0, 0.0]), line([0.0, 0.0])]);
    let e = lower(&extrude("plate", flat, vec![], 2.0), TOL).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::InvalidTree);
}

// ---------------------------------------------------------------- marks

#[test]
fn brep_marks_name_each_node_before_its_own_operations() {
    let part = node(
        "body",
        Some("body"),
        Op::Difference {
            base: Box::new(tube("body/tube", 0.0, 240.0, 49.0, 47.0)),
            cutters: vec![node(
                "body/slot/fins-1",
                Some("fins"),
                Op::Extrude {
                    region: Region2 {
                        outer: polygon(&[[150.0, -1.5], [210.0, -1.5], [210.0, 1.5], [150.0, 1.5]]),
                        holes: vec![],
                    },
                    height: 60.0,
                },
            )],
        },
    );
    let program = lowered(&part);
    let at = |name: &str| names(&program).iter().position(|n| *n == name).unwrap();
    // A failure in the revolve is the tube's, in the prism the slot's, and
    // in the cut the body's, though the slot's operations come just before.
    assert_eq!(
        program.blame(at("revolve")),
        (Some("body/tube"), Some("body/tube"))
    );
    assert_eq!(
        program.blame(at("prism")),
        (Some("body/slot/fins-1"), Some("fins"))
    );
    assert_eq!(program.blame(at("cut")), (Some("body"), Some("body")));
    // Past the end is the last mark; a program with no mark names nothing.
    assert_eq!(program.blame(usize::MAX).0, Some("body"));
    let bare = BrepProgram {
        version: BREP_VERSION,
        ops: vec![BrepOp::Unify],
    };
    assert_eq!(bare.blame(0), (None, None));
    // The error a shim failure becomes.
    let e = program.error_at(at("prism"), "the prism failed");
    assert_eq!(e.kind, SolidErrorKind::Brep);
    assert_eq!(
        e.to_string(),
        "fins (node body/slot/fins-1): the prism failed"
    );
}

// ---------------------------------------------------------------- check

#[test]
fn brep_check_refuses_programs_a_walker_cannot_run() {
    let good = lowered(&disc("pad", [0.0, 0.0], 5.0, 4.0));
    let broken = |edit: &dyn Fn(&mut BrepProgram)| {
        let mut p = good.clone();
        edit(&mut p);
        let e = p.check().unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::Brep, "{e}");
        assert!(p.primitives().is_err());
        e
    };
    // Another version.
    broken(&|p| p.version = BREP_VERSION + 1);
    // A sweep with no face under it, named by its mark.
    let e = broken(&|p| {
        p.ops.remove(2);
    });
    assert_eq!(e.node.as_deref(), Some("pad"));
    // More than one thing left, or nothing.
    broken(&|p| p.ops.extend(p.ops.clone()));
    broken(&|p| p.ops.truncate(1));
    // A fuse of one, a cut by none.
    broken(&|p| p.ops.push(BrepOp::Fuse { operands: 1 }));
    broken(&|p| p.ops.push(BrepOp::Cut { cutters: 0 }));
    // A wire that does not close, and a spline with a parameter missing.
    let wire = |segs: Vec<BrepSeg>| BrepOp::Wire {
        frame: IDENTITY,
        start: [0.0, 0.0],
        segs,
    };
    broken(&|p| {
        p.ops[1] = wire(vec![
            BrepSeg::Line { to: [4.0, 0.0] },
            BrepSeg::Line { to: [4.0, 4.0] },
        ]);
    });
    broken(&|p| {
        p.ops[1] = wire(vec![
            BrepSeg::Line { to: [4.0, 0.0] },
            BrepSeg::Spline {
                fit: vec![[4.0, 0.0], [2.0, 3.0], [0.0, 0.0]],
                params: vec![0.0, 1.0],
                check: vec![],
                check_params: vec![],
                tol: TOL,
                dev: 0.0,
                reversed: false,
            },
        ]);
    });
}

// ---------------------------------------------------------------- bytes

/// Bytes put together by hand, field by field, as the format's description
/// lists them: a second encoder, so the description and the code cannot
/// drift apart together.
#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn u32(mut self, v: u32) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn f64s(mut self, values: &[f64]) -> Self {
        for v in values {
            self.0.extend_from_slice(&v.to_le_bytes());
        }
        self
    }
    fn str(mut self, s: &str) -> Self {
        self = self.u32(s.len() as u32);
        self.0.extend_from_slice(s.as_bytes());
        self
    }
    fn mat(self, m: &Mat34) -> Self {
        let cells: Vec<f64> = m.iter().flatten().copied().collect();
        self.f64s(&cells)
    }
    /// A record: its code, the size of its payload, the payload.
    fn record(self, code: u32, payload: Bytes) -> Self {
        let mut out = self.u32(code).u32(payload.0.len() as u32);
        out.0.extend_from_slice(&payload.0);
        out
    }
    fn header(records: u32) -> Self {
        let mut out = Bytes(b"RWBP".to_vec());
        out = out.u32(2).u32(records);
        out
    }
}

#[test]
fn brep_bytes_follow_the_documented_layout() {
    assert_eq!(BREP_MAGIC, *b"RWBP");
    assert_eq!(BREP_VERSION, 2);
    let frame = translation([1.0, 2.0, 3.0]);
    let program = BrepProgram {
        version: BREP_VERSION,
        ops: vec![
            BrepOp::Mark {
                node: "body/tube".into(),
                component: Some("body".into()),
            },
            BrepOp::Mark {
                node: "tmp".into(),
                component: None,
            },
            BrepOp::Wire {
                frame,
                start: [0.0, 0.0],
                segs: vec![
                    BrepSeg::Line { to: [4.0, 0.0] },
                    BrepSeg::Arc {
                        to: [0.0, 4.0],
                        center: [0.0, 0.0],
                        mid: [2.5, 3.5],
                        radius: 4.0,
                        ccw: true,
                        reversed: true,
                    },
                    BrepSeg::Spline {
                        fit: vec![[0.0, 0.0], [-1.0, 2.0], [0.0, 4.0]],
                        params: vec![-1.0, -0.5, 0.0],
                        check: vec![[-0.75, 1.0]],
                        check_params: vec![-0.75],
                        tol: 0.01,
                        dev: 0.002,
                        reversed: true,
                    },
                ],
            },
            BrepOp::CircleWire {
                frame,
                center: [1.0, 1.5],
                r: 0.25,
            },
            BrepOp::Face { holes: 1 },
            BrepOp::Revolve {
                origin: [0.0, 0.0, 0.0],
                dir: [1.0, 0.0, 0.0],
            },
            BrepOp::Prism {
                dir: [0.0, 0.0, 6.0],
            },
            BrepOp::Loft { sections: 2 },
            BrepOp::Transform { m: frame },
            BrepOp::Fuse { operands: 3 },
            BrepOp::Cut { cutters: 2 },
            BrepOp::Common { operands: 2 },
            BrepOp::Unify,
        ],
    };
    let by_hand = Bytes::header(13)
        // 1 mark: node, has_component, component.
        .record(1, Bytes::default().str("body/tube").u32(1).str("body"))
        .record(1, Bytes::default().str("tmp").u32(0))
        // 2 wire: frame, start, segment count, segments.
        .record(
            2,
            Bytes::default()
                .mat(&frame)
                .f64s(&[0.0, 0.0])
                .u32(3)
                // 1 line: to.
                .u32(1)
                .f64s(&[4.0, 0.0])
                // 2 arc: flags (1 ccw | 2 reversed), to, center, mid, radius.
                .u32(2)
                .u32(3)
                .f64s(&[0.0, 4.0, 0.0, 0.0, 2.5, 3.5, 4.0])
                // 3 spline: flags (1 reversed), nf, nc, tol, dev, fit,
                // params, check, check params.
                .u32(3)
                .u32(1)
                .u32(3)
                .u32(1)
                .f64s(&[0.01, 0.002])
                .f64s(&[0.0, 0.0, -1.0, 2.0, 0.0, 4.0])
                .f64s(&[-1.0, -0.5, 0.0])
                .f64s(&[-0.75, 1.0])
                .f64s(&[-0.75]),
        )
        // 3 circle: frame, center, r.
        .record(3, Bytes::default().mat(&frame).f64s(&[1.0, 1.5, 0.25]))
        .record(4, Bytes::default().u32(1))
        .record(5, Bytes::default().f64s(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0]))
        .record(6, Bytes::default().f64s(&[0.0, 0.0, 6.0]))
        .record(7, Bytes::default().u32(2))
        .record(8, Bytes::default().mat(&frame))
        .record(9, Bytes::default().u32(3))
        .record(10, Bytes::default().u32(2))
        .record(11, Bytes::default().u32(2))
        .record(12, Bytes::default());
    let bytes = program.to_bytes().unwrap();
    assert_eq!(bytes, by_hand.0);
    assert_eq!(BrepProgram::from_bytes(&bytes).unwrap(), program);

    // The start of the file and its smallest record, byte by byte.
    let unify = BrepProgram {
        version: BREP_VERSION,
        ops: vec![BrepOp::Unify],
    };
    assert_eq!(
        unify.to_bytes().unwrap(),
        [
            0x52, 0x57, 0x42, 0x50, // "RWBP"
            2, 0, 0, 0, // version 2
            1, 0, 0, 0, // one record
            12, 0, 0, 0, // unify
            0, 0, 0, 0, // no payload
        ]
    );
    // A matrix is row by row, each row `r0 r1 r2 t`: the shift is every
    // fourth number. A real is IEEE 754 binary64, least significant byte
    // first: 1.0 is 00 00 00 00 00 00 f0 3f.
    let moved = BrepProgram {
        version: BREP_VERSION,
        ops: vec![BrepOp::Transform { m: frame }],
    }
    .to_bytes()
    .unwrap();
    assert_eq!(moved.len(), 12 + 8 + 96);
    let cell = |k: usize| f64::from_le_bytes(moved[20 + 8 * k..28 + 8 * k].try_into().unwrap());
    assert_eq!([cell(3), cell(7), cell(11)], [1.0, 2.0, 3.0]);
    assert_eq!(moved[20..28], [0, 0, 0, 0, 0, 0, 0xf0, 0x3f]);
    // The codes the walker switches on.
    assert_eq!(
        [
            code::MARK,
            code::WIRE,
            code::CIRCLE,
            code::FACE,
            code::REVOLVE,
            code::PRISM,
            code::LOFT,
            code::TRANSFORM,
            code::FUSE,
            code::CUT,
            code::COMMON,
            code::UNIFY
        ],
        [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
    );
    assert_eq!([code::SEG_LINE, code::SEG_ARC, code::SEG_SPLINE], [1, 2, 3]);
    assert_eq!(
        [code::ARC_CCW, code::ARC_REVERSED, code::SPLINE_REVERSED],
        [1, 2, 1]
    );
}

#[test]
fn brep_from_bytes_refuses_what_a_walker_refuses() {
    let good = lowered(&revolve("nose", ogive_profile()))
        .to_bytes()
        .unwrap();
    let refused = |bytes: &[u8]| {
        let e = BrepProgram::from_bytes(bytes).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::Brep, "{e}");
    };
    // Nothing, another magic, another version.
    refused(&[]);
    let mut other = good.clone();
    other[0] = b'X';
    refused(&other);
    let mut other = good.clone();
    other[4] = 1;
    refused(&other);
    // Cut short anywhere.
    for len in 0..good.len() {
        refused(&good[..len]);
    }
    // Bytes after the last record.
    let mut long = good.clone();
    long.push(0);
    refused(&long);
    // More records than there are.
    let mut count = good.clone();
    count[8] += 1;
    refused(&count);
    // An unknown record code, and a known one with the wrong payload size.
    refused(&Bytes::header(1).record(99, Bytes::default()).0);
    refused(&Bytes::header(1).record(4, Bytes::default().u32(1).u32(0)).0);
    refused(&Bytes::header(1).record(12, Bytes::default().u32(0)).0);
    // An unknown segment kind, an unknown flag bit, a mark flag of 2.
    let wire = |seg: Bytes| {
        let mut payload = Bytes::default().mat(&IDENTITY).f64s(&[0.0, 0.0]).u32(1);
        payload.0.extend_from_slice(&seg.0);
        Bytes::header(1).record(2, payload).0
    };
    assert!(BrepProgram::from_bytes(&wire(Bytes::default().u32(1).f64s(&[1.0, 0.0]))).is_ok());
    refused(&wire(Bytes::default().u32(7).f64s(&[1.0, 0.0])));
    refused(&wire(
        Bytes::default()
            .u32(2)
            .u32(4)
            .f64s(&[0.0, 4.0, 0.0, 0.0, 2.5, 3.5, 4.0]),
    ));
    refused(
        &Bytes::header(1)
            .record(1, Bytes::default().str("a").u32(2))
            .0,
    );
    // A count far past the end of the input is refused before it is believed.
    refused(&wire(
        Bytes::default()
            .u32(3)
            .u32(0)
            .u32(u32::MAX)
            .u32(0)
            .f64s(&[0.01, 0.0]),
    ));
    // A spline's check points are samples strictly between its fit points,
    // in order, at no fit point's parameter; its deviation is 0 or more.
    // The bytes read; the program's check refuses them, as the walker does.
    let spline = |dev: f64, check_params: &[f64]| {
        wire(
            Bytes::default()
                .u32(3)
                .u32(0)
                .u32(3)
                .u32(check_params.len() as u32)
                .f64s(&[0.01, dev])
                .f64s(&[0.0, 0.0, 2.0, 2.0, 0.0, 0.0])
                .f64s(&[0.0, 0.5, 1.0])
                .f64s(&vec![1.0; 2 * check_params.len()])
                .f64s(check_params),
        )
    };
    let checked = |bytes: Vec<u8>| BrepProgram::from_bytes(&bytes).unwrap().check();
    // The program check wants one solid on the stack: only the wire's own
    // rules are looked at here.
    let wire_rule = |bytes: Vec<u8>| match checked(bytes) {
        Ok(()) => None,
        Err(e) => Some(e.message),
    };
    let fine = wire_rule(spline(0.002, &[0.25, 0.75])).unwrap_or_default();
    assert!(!fine.contains("spline"), "{fine}");
    for (dev, check_params) in [
        (-0.001, [0.25, 0.75]),
        (0.0, [0.75, 0.25]),
        (0.0, [0.25, 0.5]),
        (0.0, [0.0, 0.75]),
        (0.0, [0.25, 1.25]),
    ] {
        let message = wire_rule(spline(dev, &check_params)).unwrap_or_default();
        assert!(
            message.contains("spline segment 0"),
            "{dev} {check_params:?}: {message}"
        );
    }
}

// ---------------------------------------------------------------- fixture

/// A part that uses every record and segment kind, and is a real solid: a
/// nose with an arc to its tip, a tail with a spline to its tip set end for
/// end against it, a lofted fin and a notched plate with a hole joined on,
/// and a lens-shaped bore cut through.
fn all_ops_tree() -> Node {
    // Nose: 30 long, 8 in radius at its base; the arc from (10, 6) down to
    // the tip is about (11, -7).
    let nose = node(
        "nose",
        Some("nose"),
        Op::Revolve {
            profile: path(
                [0.0, 0.0],
                vec![
                    line([30.0, 0.0]),
                    line([30.0, 8.0]),
                    line([10.0, 6.0]),
                    Seg2::Arc {
                        to: [0.0, 0.0],
                        center: [11.0, -7.0],
                        radius: 170.0_f64.sqrt(),
                        ccw: true,
                    },
                ],
            ),
        },
    );
    // Tail: 12 long, its sampled curve from the base to the tip: a
    // parabolic nose, `r = 5 (2 xi - xi^2)` with `xi` the fraction of the
    // length from the tip, sampled by the producers' own sampler to half
    // the tolerance, so the fit through alternate samples holds.
    let curve = |t: f64| -> Point2 {
        let xi = 1.0 - t;
        [12.0 * xi, 5.0 * (2.0 * xi - xi * xi)]
    };
    let mut samples = sample_adaptive(curve, 0.0, 1.0, 0.5 * TOL);
    let last = samples.points.len() - 1;
    // The stated corners, exactly.
    samples.points[0] = [12.0, 5.0];
    samples.points[last] = [0.0, 0.0];
    let tail = node(
        "tail",
        None,
        Op::Revolve {
            profile: path(
                [0.0, 0.0],
                vec![line([12.0, 0.0]), line([12.0, 5.0]), samples.into_seg()],
            ),
        },
    )
    // End for end, its base 2 mm inside the nose's.
    .moved(compose(&translation([40.0, 0.0, 0.0]), &quarter_turns_y(2)));
    // Fin: half discs in the planes y = 4 and y = 14.
    let half_disc = |x0: f64, r: f64| {
        path(
            [x0, 0.0],
            vec![
                line([x0 + 2.0 * r, 0.0]),
                Seg2::Arc {
                    to: [x0, 0.0],
                    center: [x0 + r, 0.0],
                    radius: r,
                    ccw: true,
                },
            ],
        )
    };
    let fin = node(
        "fin",
        Some("fins"),
        Op::Loft {
            sections: vec![
                LoftSection {
                    frame: span_frame(4.0),
                    contour: half_disc(16.0, 3.0),
                },
                LoftSection {
                    frame: span_frame(14.0),
                    contour: half_disc(18.0, 2.0),
                },
            ],
        },
    );
    // Plate: 20 by 10 by 4, a round notch in one edge and a hole.
    let plate = node(
        "plate",
        Some("plate"),
        Op::Extrude {
            region: Region2 {
                outer: path(
                    [0.0, 0.0],
                    vec![
                        line([20.0, 0.0]),
                        line([20.0, 10.0]),
                        line([14.0, 10.0]),
                        Seg2::Arc {
                            to: [6.0, 10.0],
                            center: [10.0, 10.0],
                            radius: 4.0,
                            ccw: false,
                        },
                        line([0.0, 10.0]),
                        line([0.0, 0.0]),
                    ],
                ),
                holes: vec![circle([4.0, 4.0], 2.0)],
            },
            height: 4.0,
        },
    )
    .moved(translation([8.0, -5.0, -10.0]));
    // Bore: what two overlapping rods share, through the nose along Z.
    let bore = node(
        "bore",
        None,
        Op::Intersection(vec![
            node(
                "bore/a",
                None,
                Op::Extrude {
                    region: Region2 {
                        outer: circle([24.0, 0.0], 2.0),
                        holes: vec![],
                    },
                    height: 40.0,
                },
            ),
            node(
                "bore/b",
                None,
                Op::Extrude {
                    region: Region2 {
                        outer: circle([25.0, 0.0], 2.0),
                        holes: vec![],
                    },
                    height: 40.0,
                },
            ),
        ]),
    )
    .moved(translation([0.0, 0.0, -20.0]));
    node(
        "part",
        Some("part"),
        Op::Difference {
            base: Box::new(node(
                "part/joined",
                Some("part"),
                Op::Union(vec![nose, tail, fin, plate]),
            )),
            cutters: vec![bore],
        },
    )
}

#[test]
fn brep_byte_fixture_is_pinned() {
    let program = lowered(&all_ops_tree());
    // The fixture is only worth pinning if it covers the whole format.
    let mut seen: Vec<&str> = names(&program);
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(
        seen,
        [
            "circle",
            "common",
            "cut",
            "face",
            "fuse",
            "loft",
            "mark",
            "prism",
            "revolve",
            "transform",
            "unify",
            "wire"
        ]
    );
    let segs: Vec<&BrepSeg> = program
        .ops
        .iter()
        .filter_map(|op| match op {
            BrepOp::Wire { segs, .. } => Some(segs),
            _ => None,
        })
        .flatten()
        .collect();
    let has = |want: &dyn Fn(&BrepSeg) -> bool| segs.iter().any(|s| want(s));
    assert!(has(&|s| matches!(s, BrepSeg::Line { .. })));
    for (want_ccw, want_reversed) in [(true, true), (true, false), (false, false)] {
        assert!(has(&|s| matches!(s, BrepSeg::Arc { ccw, reversed, .. }
            if (*ccw, *reversed) == (want_ccw, want_reversed))));
    }
    assert!(has(
        &|s| matches!(s, BrepSeg::Spline { reversed: true, check, .. } if !check.is_empty())
    ));
    assert!(program.ops.iter().any(|op| matches!(
        op,
        BrepOp::Mark {
            component: None,
            ..
        }
    )));
    assert!(program.ops.iter().any(|op| matches!(
        op,
        BrepOp::Mark {
            component: Some(_),
            ..
        }
    )));
    assert!(program.ops.contains(&BrepOp::Face { holes: 1 }));
    // The tail's spline starts at its tip with the chord-length parameters
    // of a turned curve.
    assert!(has(
        &|s| matches!(s, BrepSeg::Spline { fit, params, reversed: true, .. }
        if fit[0] == [0.0, 0.0] && fit[fit.len() - 1] == [12.0, 5.0]
            && params[0] == -1.0 && params[params.len() - 1] == 0.0)
    ));

    snapshot("all_ops", &program);
    let bytes = program.to_bytes().unwrap();
    let path = fixture("all_ops.brep");
    if blessing() {
        std::fs::write(&path, &bytes).unwrap();
        return;
    }
    let committed = std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}; run RW_BLESS=1 cargo test -p rw-solid --test brep to write it",
            path.display()
        )
    });
    assert!(
        committed == bytes,
        "the bytes of the all-ops program are not tests/brep/all_ops.brep ({} bytes against {}). \
         The byte format changed: raise BREP_VERSION, rewrite the format section of src/brep.rs, \
         and tell the owner of the walker in rw-occt-sys before blessing.",
        bytes.len(),
        committed.len()
    );
    // And the committed bytes read back as the committed text.
    assert_eq!(BrepProgram::from_bytes(&committed).unwrap(), program);
    assert_eq!(
        &committed[..12],
        [0x52, 0x57, 0x42, 0x50, 2, 0, 0, 0, 38, 0, 0, 0]
    );
}

// ---------------------------------------------------------------- snapshots

#[test]
fn brep_snapshots_of_the_committed_trees() {
    let mut seen = 0;
    let mut entries: Vec<PathBuf> = std::fs::read_dir(crate_dir().join("tests/trees"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    entries.sort();
    for path in entries {
        let text = std::fs::read_to_string(&path).unwrap();
        let case: case::Case = serde_json::from_str(&text).unwrap();
        let program = lowered(&case.tree);
        snapshot(&format!("tree_{}", case.name), &program);
        seen += 1;
    }
    assert!(seen >= 8, "{seen} trees");
}

#[test]
fn brep_snapshot_kit_body_tube() {
    let program = lowered(&produced(&kit(), "body"));
    // Bore, two flat ends, outer wall.
    assert_eq!(
        census(&program),
        counts(&[(Surface::Plane, 2), (Surface::Cylinder, 2)])
    );
    snapshot("kit_body_tube", &program);
}

#[test]
fn brep_snapshot_kit_ring_fwd() {
    let program = lowered(&produced(&kit(), "ring_fwd"));
    assert_eq!(
        census(&program),
        counts(&[(Surface::Plane, 2), (Surface::Cylinder, 2)])
    );
    snapshot("kit_ring_fwd", &program);
}

#[test]
fn brep_snapshot_kit_coupler() {
    let program = lowered(&produced(&kit(), "coupler"));
    assert_eq!(
        census(&program),
        counts(&[(Surface::Plane, 2), (Surface::Cylinder, 2)])
    );
    snapshot("kit_coupler", &program);
}

/// B5 `fins`: the kit's fin as an export writes it, flat on the bed. The
/// reference file is `Plane:10`: eight edges of the outline with its tab,
/// and two faces.
#[test]
fn brep_snapshot_kit_fin() {
    let model = kit();
    let request = PartRequest {
        components: vec!["fins".to_string()],
        ..PartRequest::default()
    };
    let p = plan(&model, &request, BuildCaps::default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(p.solids.len(), 1);
    let program = lowered(&p.solids[0].placed());
    assert_eq!(census(&program), counts(&[(Surface::Plane, 10)]));
    assert_eq!(names(&program).last(), Some(&"transform"));
    snapshot("kit_fin", &program);
}

// The three B5 parts that need a boolean, from the cut, slot and merge
// producers called directly, in the body frame. `plan` does not reach those
// producers yet; when it does, these become snapshots of the planned, placed
// solid like `kit_fin`.

/// B5 `ring_fwd`: the forward ring with its three vent holes cut. The
/// reference file is `Plane:2, Cylinder:5`.
#[test]
fn brep_snapshot_kit_ring_with_vents() {
    let model = kit();
    let (tree, cuts) = cut_children(
        &ctx(&model),
        component(&model, "ring_fwd"),
        produced(&model, "ring_fwd"),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(cuts, 3);
    let program = lowered(&tree);
    assert_eq!(program.ops.last(), Some(&BrepOp::Cut { cutters: 3 }));
    // The ring and three cutters: every one a sweep of lines and circles.
    assert_eq!(program.primitives().unwrap().len(), 4);
    assert!(
        census(&program)
            .keys()
            .all(|s| matches!(s, Surface::Plane | Surface::Cylinder))
    );
    snapshot("kit_ring_with_vents", &program);
}

/// B5 `body`: the body tube with a slot for each fin tab. The reference
/// file is `Plane:14, Cylinder:2`.
#[test]
fn brep_snapshot_kit_body_with_slots() {
    let model = kit();
    let (tree, slots) = tab_slots(
        &ctx(&model),
        component(&model, "body"),
        produced(&model, "body"),
        0.0,
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(slots, 3);
    let program = lowered(&tree);
    assert_eq!(program.ops.last(), Some(&BrepOp::Cut { cutters: 3 }));
    assert_eq!(program.primitives().unwrap().len(), 4);
    snapshot("kit_body_with_slots", &program);
}

/// B5 `body-merged`: the body and its three fins as one solid, each fin's
/// root sunk into the wall. The reference file is `Plane:44, Cylinder:2`.
#[test]
fn brep_snapshot_kit_fin_can_merged() {
    let model = kit();
    let ids = ["body".to_string(), "fins".to_string()];
    let merged = merge(&ctx(&model), &ids, true, 0.0).unwrap_or_else(|e| panic!("{e}"));
    let program = lowered(&merged.tree);
    // The union is fused in one operation and its faces merged after.
    let n = program.ops.len();
    assert!(matches!(program.ops[n - 2], BrepOp::Fuse { operands } if operands >= 4));
    assert_eq!(program.ops[n - 1], BrepOp::Unify);
    assert!(
        census(&program)
            .keys()
            .all(|s| matches!(s, Surface::Plane | Surface::Cylinder))
    );
    snapshot("kit_fin_can_merged", &program);
}

// The kit's shaped shells, from `rw-geom`'s typed meridians. These hold the
// rules that matter for them and pin no text, since the shell producer that
// will own these trees is not built yet.

/// B5 `nose`: the reference file is `Plane:3, Cylinder:2, Revolution:2`.
#[test]
fn brep_kit_nose_meridian_lowers_to_exact_surfaces_built_tip_to_base() {
    let program = lowered(&meridian(&kit(), "nose"));
    assert_eq!(
        census(&program),
        counts(&[
            (Surface::Plane, 3),
            (Surface::Cylinder, 2),
            (Surface::Revolution, 2)
        ])
    );
    // The outer arc ends on the axis at the tip, and the contour arrives
    // counter-clockwise, so the wire reaches the tip at the arc's end: the
    // arc is flagged to be built from the tip (R9.4). `lowered` has checked
    // that no other curve is reversed.
    let BrepOp::Wire { segs, .. } = &program.ops[1] else {
        panic!("{:?}", program.ops[1]);
    };
    let to_tip: Vec<&BrepSeg> = segs
        .iter()
        .filter(|s| matches!(s, BrepSeg::Arc { reversed: true, .. }))
        .collect();
    assert!(!to_tip.is_empty(), "no arc reaches the axis");
    for arc in to_tip {
        assert_eq!(seg_end(arc)[1], 0.0);
    }
    assert!(!segs.iter().any(|s| matches!(s, BrepSeg::Spline { .. })));
}

/// B5 `boattail`: the reference file is `Plane:2, Cone:2`. Its cavity is
/// the plain offset of the outer cone (plan deviation 34), which holds the
/// model's volume within R3.4, so there is no short bore at the aft end.
#[test]
fn brep_kit_boattail_meridian_lowers_to_planes_and_cones() {
    let program = lowered(&meridian(&kit(), "boattail"));
    assert_eq!(
        census(&program),
        counts(&[(Surface::Plane, 2), (Surface::Cone, 2)])
    );
}

/// A hollow section whose inner curve folds over itself (the plain offset of
/// a 2 mm wall round a bend tighter than that: a power 0.05 transition, 50
/// to 70 mm) is never left to the kernel as an invalid face. The producers
/// refuse such a part first (`shells.rs`); the lowering still names the
/// section if one reaches it. The same section with the fold taken out
/// lowers.
#[test]
fn a_section_that_crosses_itself_is_not_lowered() {
    let profile = |inner: Vec<Point2>| {
        let n = inner.len();
        path(
            [200.0, 25.0],
            vec![
                line([202.0, 25.0]),
                Seg2::Sampled {
                    params: (0..n).map(|k| k as f64 / (n - 1) as f64).collect(),
                    points: inner,
                    max_dev: 0.01,
                },
                line([280.0, 35.0]),
                line([205.0, 33.705506]),
                line([200.0, 32.5]),
                line([200.0, 25.0]),
            ],
        )
    };
    let folded = vec![
        [202.0, 25.0],
        [202.031017, 31.639542],
        [201.855523, 31.306153],
        [201.867889, 31.220364],
        [205.172698, 31.712976],
        [280.0, 33.0],
    ];
    let e = lower(&revolve("t", profile(folded)), 0.1).expect_err("a folded section");
    assert_eq!(e.kind, SolidErrorKind::InvalidTree, "{e}");
    assert_eq!(e.node.as_deref(), Some("t"));
    assert!(e.message.contains("crosses itself near (202.0"), "{e}");
    let plain = vec![
        [202.0, 25.0],
        [202.5, 31.2],
        [205.172698, 31.712976],
        [280.0, 33.0],
    ];
    lower(&revolve("t", profile(plain)), 0.1).expect("the section without its fold");
}
