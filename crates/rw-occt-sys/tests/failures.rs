//! The shim's failure paths (feature `step`, R9.6): every failure is a
//! typed error naming the record and the marked node, never an abort, and
//! the kernel keeps working afterwards.
//!
//! The first eleven are the spike's failure probes, carried over to
//! programs: the three exception kinds, a common of disjoint solids, a fuse
//! of disjoint solids, a bow-tie outline, an open outline, a profile across
//! its axis, a face whose holes touch, an arc through three points on a
//! line, and (in place of the spike's oversized fillet, which the program
//! has no record for) a spline that cannot be fitted within its tolerance
//! even through every sample. Then the
//! program format's own refusals, unreadable STEP and a bad volume request.
//!
//! The programs are written as `rw_solid::brep` operations, not lowered
//! from trees, so the walker meets bytes the lowering would never write.
#![cfg(feature = "step")]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use rw_occt_sys::{ErrorKind, Solid, VOLUME_EPS};
use rw_solid::brep::{BREP_VERSION, BrepOp, BrepProgram, BrepSeg};
use rw_solid::tree::{IDENTITY, Mat34, Point2};

fn mark(node: &str) -> BrepOp {
    BrepOp::Mark {
        node: node.to_string(),
        component: Some(format!("{node}-component")),
    }
}

fn lines(frame: Mat34, points: &[Point2]) -> BrepOp {
    let mut segs: Vec<BrepSeg> = points[1..].iter().map(|&to| BrepSeg::Line { to }).collect();
    segs.push(BrepSeg::Line { to: points[0] });
    BrepOp::Wire {
        frame,
        start: points[0],
        segs,
    }
}

fn circle(center: Point2, r: f64) -> BrepOp {
    BrepOp::CircleWire {
        frame: IDENTITY,
        center,
        r,
    }
}

/// A box from `a` to `b`, as an extruded rectangle.
fn boxed(node: &str, a: [f64; 3], b: [f64; 3]) -> Vec<BrepOp> {
    let frame = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., a[2]]];
    vec![
        mark(node),
        lines(
            frame,
            &[[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]],
        ),
        BrepOp::Face { holes: 0 },
        BrepOp::Prism {
            dir: [0., 0., b[2] - a[2]],
        },
    ]
}

fn bytes(ops: Vec<BrepOp>) -> Vec<u8> {
    BrepProgram {
        version: BREP_VERSION,
        ops,
    }
    .to_bytes()
    .expect("bytes")
}

fn build(ops: Vec<BrepOp>) -> rw_occt_sys::Result<Solid> {
    Solid::build(&bytes(ops))
}

/// Builds and expects the failure `kind`, at `record`, naming `node`.
fn refused(what: &str, ops: Vec<BrepOp>, kind: ErrorKind, record: u32, node: &str) -> String {
    let e = build(ops)
        .err()
        .unwrap_or_else(|| panic!("{what}: built, but should have failed"));
    assert_eq!(e.kind, kind, "{what}: {e}");
    assert_eq!(e.record, Some(record), "{what}: {e}");
    assert_eq!(e.node.as_deref(), Some(node), "{what}: {e}");
    assert_eq!(
        e.component.as_deref(),
        Some(format!("{node}-component").as_str()),
        "{what}: {e}"
    );
    assert!(!e.message.is_empty());
    eprintln!("{what}: {e}");
    e.message
}

fn still_works() {
    let solid = build(boxed("after", [0., 0., 0.], [1., 2., 3.])).expect("the kernel still works");
    let v = solid.measure(VOLUME_EPS).expect("volume").volume;
    assert!((v - 6.0).abs() < 1e-9, "volume {v}");
}

#[test]
fn probe_01_03_exceptions_stop_at_the_shim() {
    for kind in 0..3 {
        let e = rw_occt_sys::test_throw(kind).expect_err("the shim threw");
        assert!(!e.message.is_empty(), "kind {kind}: no message");
        if kind < 2 {
            assert!(e.message.contains("deliberate"), "kind {kind}: {e}");
        }
    }
    still_works();
}

#[test]
fn probe_04_common_of_disjoint_solids_is_an_error() {
    let mut ops = boxed("a", [0., 0., 0.], [1., 1., 1.]);
    ops.extend(boxed("b", [5., 5., 5.], [6., 6., 6.]));
    ops.extend([mark("both"), BrepOp::Common { operands: 2 }]);
    let message = refused("common", ops, ErrorKind::Geometry, 9, "both");
    assert!(message.contains("share no volume"), "{message}");
    still_works();
}

#[test]
fn probe_05_fuse_of_disjoint_solids_is_two_solids() {
    let mut ops = boxed("a", [0., 0., 0.], [1., 1., 1.]);
    ops.extend(boxed("b", [5., 5., 5.], [6., 6., 6.]));
    ops.extend([BrepOp::Fuse { operands: 2 }, BrepOp::Unify]);
    let solid = build(ops).expect("a fuse of disjoint solids builds");
    let check = solid.check().expect("check");
    assert_eq!(check.solids, 2);
    assert_eq!(check.shells_per_solid, [1, 1]);
    let e = check
        .require_sound(1, &[1])
        .expect_err("one solid was expected");
    assert_eq!(e.kind, ErrorKind::Unsound);
    assert!(e.message.contains("2 solids where 1"), "{e}");
    // A merge of loose parts expects as many solids as it has parts.
    check
        .require_sound(2, &[1, 1])
        .expect("two solids expected");
    let v = solid.measure(VOLUME_EPS).expect("volume").volume;
    assert!((v - 2.0).abs() < 1e-9, "volume {v}");
}

#[test]
fn probe_06_bow_tie_outline_is_an_error() {
    let ops = vec![
        mark("bow"),
        lines(IDENTITY, &[[0., 0.], [2., 2.], [2., 0.], [0., 2.]]),
        BrepOp::Face { holes: 0 },
        BrepOp::Prism { dir: [0., 0., 1.] },
    ];
    refused("bow tie", ops, ErrorKind::Geometry, 2, "bow");
    still_works();
}

#[test]
fn probe_07_open_outline_is_refused_before_building() {
    let ops = vec![
        mark("open"),
        BrepOp::Wire {
            frame: IDENTITY,
            start: [0., 0.],
            segs: vec![
                BrepSeg::Line { to: [1., 0.] },
                BrepSeg::Line { to: [0., 1.] },
            ],
        },
        BrepOp::Face { holes: 0 },
        BrepOp::Prism { dir: [0., 0., 1.] },
    ];
    let message = refused("open wire", ops, ErrorKind::Program, 1, "open");
    assert!(
        message.contains("does not end where it started"),
        "{message}"
    );
}

#[test]
fn probe_08_profile_across_its_axis_is_an_error() {
    let ops = vec![
        mark("across"),
        lines(IDENTITY, &[[0., -1.], [4., -1.], [4., 1.], [0., 1.]]),
        BrepOp::Face { holes: 0 },
        BrepOp::Revolve {
            origin: [0., 0., 0.],
            dir: [1., 0., 0.],
        },
    ];
    let message = refused("across the axis", ops, ErrorKind::Geometry, 3, "across");
    assert!(message.contains("crosses the axis"), "{message}");
    still_works();
}

/// A ring whose vent hole touches the bore: one face, three wires, two of
/// them tangent. The face is refused, or, if the kernel takes it, the solid
/// fails R9.6's check (F14).
#[test]
fn probe_09_face_whose_holes_touch_is_refused() {
    let ops = vec![
        mark("touch"),
        circle([0., 0.], 47.0),
        circle([0., 0.], 19.0),
        circle([26., 0.], 7.0),
        BrepOp::Face { holes: 2 },
        BrepOp::Prism { dir: [0., 0., 6.] },
    ];
    match build(ops) {
        Err(e) => {
            assert_eq!(e.kind, ErrorKind::Geometry, "{e}");
            assert_eq!(e.node.as_deref(), Some("touch"));
            eprintln!("touching holes: {e}");
        }
        Ok(solid) => {
            let check = solid.check().expect("check");
            let e = check
                .require_sound(1, &[1])
                .expect_err("a solid whose holes touch is not sound");
            eprintln!("touching holes: built, then refused: {e}");
        }
    }
    still_works();
}

#[test]
fn probe_10_arc_through_three_points_on_a_line_is_an_error() {
    let ops = vec![
        mark("flat-arc"),
        BrepOp::Wire {
            frame: IDENTITY,
            start: [0., 0.],
            segs: vec![
                BrepSeg::Arc {
                    to: [2., 0.],
                    center: [1., -1e6],
                    mid: [1., 0.],
                    radius: 1e6,
                    ccw: true,
                    reversed: false,
                },
                BrepSeg::Line { to: [2., 1.] },
                BrepSeg::Line { to: [0., 0.] },
            ],
        },
        BrepOp::Face { holes: 0 },
        BrepOp::Prism { dir: [0., 0., 1.] },
    ];
    let message = refused("flat arc", ops, ErrorKind::Geometry, 1, "flat-arc");
    assert!(message.contains("segment 0"), "{message}");
    still_works();
}

/// The spline rule (plan step 6.2, deviation 35): a fit that strays from
/// its samples is refined with them until it holds the tolerance along its
/// whole length; only a spline through every sample that still strays is a
/// typed error naming the node.
#[test]
fn probe_11_a_spline_that_misses_is_refined_up_to_its_ceiling() {
    let curve = |x: f64| [x, 1.0 + 0.25 * x * x];
    // Five samples half a unit apart: the polyline through them is 0.0156
    // from the parabola (its curvature, 0.5, times 0.5^2 / 8), so `dev`
    // 0.02 bounds it, and a tolerance of 0.05 leaves the spline 0.03.
    let spline = |check_dy: f64| BrepSeg::Spline {
        fit: [2.0, 1.0, 0.0].map(curve).to_vec(),
        params: vec![0.0, 0.5, 1.0],
        check: [1.5, 0.5]
            .map(|x| {
                let [x, y] = curve(x);
                [x, y + check_dy]
            })
            .to_vec(),
        check_params: vec![0.25, 0.75],
        tol: 0.05,
        dev: 0.02,
        reversed: false,
    };
    let program = |seg: BrepSeg, end: Point2| {
        vec![
            mark("blade"),
            BrepOp::Wire {
                frame: IDENTITY,
                start: [0., 0.],
                segs: vec![
                    BrepSeg::Line { to: [2., 0.] },
                    BrepSeg::Line { to: end },
                    seg,
                    BrepSeg::Line { to: [0., 0.] },
                ],
            },
            BrepOp::Face { holes: 0 },
            BrepOp::Prism { dir: [0., 0., 1.] },
        ]
    };
    // A parabola through three points is the parabola: the check points
    // are on it, and its area is exact.
    let solid = build(program(spline(0.0), curve(2.0))).expect("an exact fit builds");
    let v = solid.measure(VOLUME_EPS).expect("volume").volume;
    let area = 2.0 + 0.25 * 8.0 / 3.0;
    assert!((v - area).abs() < 1e-9, "volume {v} against {area}");
    // Samples past the tolerance from the fit through the others are not
    // an error: they become fit points, and the spline passes through
    // them. Their lift is in the volume.
    let lifted = build(program(spline(0.06), curve(2.0))).expect("refined to every sample");
    let v = lifted.measure(VOLUME_EPS).expect("volume").volume;
    assert!(
        v > area + 0.03,
        "the spline goes through the lifted samples: {v}"
    );

    // A corner: no cubic through its nine samples follows it, so the spline
    // is held to the chords by their middles until it does.
    let corner: Vec<Point2> = (0..=8)
        .map(|k| {
            let s = 0.25 * f64::from(k);
            if s <= 1.0 {
                [2.0 - s, 2.0]
            } else {
                [1.0, 3.0 - s]
            }
        })
        .collect();
    let corner_spline = |params: Vec<f64>, dev: f64| BrepSeg::Spline {
        fit: corner.iter().step_by(2).copied().collect(),
        params: params.iter().step_by(2).copied().collect(),
        check: corner.iter().skip(1).step_by(2).copied().collect(),
        check_params: params.iter().skip(1).step_by(2).copied().collect(),
        tol: 0.001,
        dev,
        reversed: false,
    };
    let corner_program = |seg: BrepSeg| {
        vec![
            mark("blade"),
            BrepOp::Wire {
                frame: IDENTITY,
                start: [0., 0.],
                segs: vec![
                    BrepSeg::Line { to: [2., 0.] },
                    BrepSeg::Line { to: [2., 2.] },
                    seg,
                    BrepSeg::Line { to: [0., 0.] },
                ],
            },
            BrepOp::Face { holes: 0 },
            BrepOp::Prism { dir: [0., 0., 1.] },
        ]
    };
    let even: Vec<f64> = (0..=8).map(|k| f64::from(k) / 8.0).collect();
    let solid = build(corner_program(corner_spline(even.clone(), 0.0)))
        .expect("held to its chords at the corner");
    // Within 0.001 of the polyline everywhere: the outline's area, 2.5, to
    // that tolerance times the corner's length.
    let v = solid.measure(VOLUME_EPS).expect("volume").volume;
    assert!((v - 2.5).abs() < 0.001 * 2.0, "volume {v}");

    // The ceiling a program can reach: samples further from their curve
    // than the tolerance leave the spline nothing to hold.
    let message = refused(
        "samples past the tolerance",
        corner_program(corner_spline(even.clone(), 0.002)),
        ErrorKind::SplineFit,
        1,
        "blade",
    );
    assert!(
        message.contains("leaves nothing of the 0.001 mm tolerance"),
        "{message}"
    );
    still_works();
}

/// A spline in a revolved profile stays on its side of the axis between its
/// samples, not only at them (a face that crosses its axis can pass the
/// kernel's own check). Every sample here is above the axis, but a cubic
/// through them swings below it after the steep drop; the walker refines it
/// until it stays above, and the solid is the polyline's to the tolerance.
#[test]
fn a_revolved_spline_does_not_cross_its_axis_between_samples() {
    // A steep drop to just above the axis, then along it to the tip.
    let samples: Vec<Point2> = vec![
        [10.0, 10.0],
        [8.0, 10.0],
        [6.0, 10.0],
        [5.0, 5.0],
        [4.0, 0.02],
        [2.0, 0.02],
        [0.0, 0.0],
    ];
    let n = samples.len();
    let params: Vec<f64> = (0..n).map(|k| k as f64 / (n - 1) as f64).collect();
    let fit_at = [0, 2, 4, 6];
    let check_at = [1, 3, 5];
    let tol = 0.05;
    let seg = BrepSeg::Spline {
        fit: fit_at.iter().map(|&k| samples[k]).collect(),
        params: fit_at.iter().map(|&k| params[k]).collect(),
        check: check_at.iter().map(|&k| samples[k]).collect(),
        check_params: check_at.iter().map(|&k| params[k]).collect(),
        tol,
        dev: 0.0,
        reversed: false,
    };
    let ops = vec![
        mark("nose"),
        BrepOp::Wire {
            frame: IDENTITY,
            start: [0.0, 0.0],
            segs: vec![
                BrepSeg::Line { to: [10.0, 0.0] },
                BrepSeg::Line { to: [10.0, 10.0] },
                seg,
            ],
        },
        BrepOp::Face { holes: 0 },
        BrepOp::Revolve {
            origin: [0.0, 0.0, 0.0],
            dir: [1.0, 0.0, 0.0],
        },
    ];
    let solid = build(ops).expect("refined until it holds");
    solid
        .check()
        .expect("check")
        .require_sound(1, &[1])
        .expect("one sound solid");
    // The polyline revolved: a frustum per chord.
    let polyline: f64 = samples
        .windows(2)
        .map(|w| {
            let (h, a, b) = ((w[0][0] - w[1][0]).abs(), w[0][1], w[1][1]);
            std::f64::consts::PI * h * (a * a + a * b + b * b) / 3.0
        })
        .sum();
    let m = solid.measure(VOLUME_EPS).expect("measure");
    // Within the tolerance of the polyline along a profile about 26 long,
    // at radii up to 10.
    let bound = std::f64::consts::TAU * 10.0 * tol * 26.0;
    assert!(
        (m.volume - polyline).abs() < bound,
        "volume {} against the polyline's {polyline}",
        m.volume
    );
    assert!(
        m.min[0] > -tol,
        "the nose reaches x = {} past its tip",
        m.min[0]
    );
    still_works();
}

#[test]
fn programs_the_format_refuses() {
    let good = bytes(boxed("box", [0., 0., 0.], [1., 1., 1.]));
    Solid::build(&good).expect("the good program builds");
    let program_error = |what: &str, b: &[u8]| {
        let e = Solid::build(b)
            .err()
            .unwrap_or_else(|| panic!("{what}: built"));
        assert_eq!(e.kind, ErrorKind::Program, "{what}: {e}");
        eprintln!("{what}: {e}");
    };
    let mut magic = good.clone();
    magic[0] = b'X';
    program_error("wrong magic", &magic);
    let mut version = good.clone();
    version[4] = u8::try_from(BREP_VERSION + 1).unwrap();
    program_error("another version", &version);
    program_error("cut short", &good[..good.len() - 1]);
    let mut trailing = good.clone();
    trailing.push(0);
    program_error("bytes after the last record", &trailing);
    program_error("empty", &[]);
    // An unknown record code: the first record's code is at byte 12.
    let mut code = good.clone();
    code[12] = 99;
    program_error("unknown record", &code);
    program_error(
        "a face with no wire",
        &bytes(vec![mark("x"), BrepOp::Face { holes: 0 }]),
    );
    let mut two = boxed("a", [0., 0., 0.], [1., 1., 1.]);
    two.extend(boxed("b", [0., 0., 0.], [1., 1., 1.]));
    program_error("two solids left on the stack", &bytes(two));
    let not_rigid = vec![
        mark("x"),
        lines(
            [[2., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
            &[[0., 0.], [1., 0.], [0., 1.]],
        ),
        BrepOp::Face { holes: 0 },
        BrepOp::Prism { dir: [0., 0., 1.] },
    ];
    program_error("a frame that is not rigid", &bytes(not_rigid));
    still_works();
}

#[test]
fn reading_and_measuring_fail_as_values() {
    for garbage in [
        &b"not a STEP file"[..],
        b"",
        b"ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\nENDSEC;\nEND-ISO-10303-21;\n",
    ] {
        let e = Solid::read_step(garbage)
            .err()
            .expect("unreadable STEP is refused");
        assert_eq!(e.kind, ErrorKind::Read, "{e}");
    }
    let solid = build(boxed("box", [0., 0., 0.], [1., 1., 1.])).expect("box");
    for eps in [0.0, -1.0, f64::NAN] {
        let e = solid.measure(eps).expect_err("a bad tolerance");
        assert_eq!(e.kind, ErrorKind::Measure, "{e}");
    }
    still_works();
}
