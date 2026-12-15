//! The shim's failure paths (feature `step`, R9.6): every failure is a
//! typed error naming the record and the marked node, never an abort, and
//! the kernel keeps working afterwards.
//!
//! The first eleven are the spike's failure probes, carried over to
//! programs: the three exception kinds, a common of disjoint solids, a fuse
//! of disjoint solids, a bow-tie outline, an open outline, a profile across
//! its axis, a face whose holes touch, an arc through three points on a
//! line, and (in place of the spike's oversized fillet, which the program
//! has no record for) a spline that misses its check points. Then the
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

/// The spline rule (plan step 6.2, deviation 35): a fit that strays from a
/// check point by more than the tolerance is a typed error naming the node.
#[test]
fn probe_11_spline_that_misses_its_check_points_is_an_error() {
    let curve = |x: f64| [x, 1.0 + 0.25 * x * x];
    let spline = |check_dy: f64| BrepSeg::Spline {
        fit: [2.0, 1.0, 0.0].map(curve).to_vec(),
        params: vec![0.0, 0.5, 1.0],
        check: [1.5, 0.5]
            .map(|x| {
                let [x, y] = curve(x);
                [x, y + check_dy]
            })
            .to_vec(),
        tol: 0.01,
        reversed: false,
    };
    let program = |check_dy: f64| {
        vec![
            mark("blade"),
            BrepOp::Wire {
                frame: IDENTITY,
                start: [0., 0.],
                segs: vec![
                    BrepSeg::Line { to: [2., 0.] },
                    BrepSeg::Line { to: curve(2.0) },
                    spline(check_dy),
                    BrepSeg::Line { to: [0., 0.] },
                ],
            },
            BrepOp::Face { holes: 0 },
            BrepOp::Prism { dir: [0., 0., 1.] },
        ]
    };
    // A parabola through three points is the parabola: the check points
    // are on it, and its area is exact.
    let solid = build(program(0.0)).expect("an exact fit builds");
    let v = solid.measure(VOLUME_EPS).expect("volume").volume;
    let area = 2.0 + 0.25 * 8.0 / 3.0;
    assert!((v - area).abs() < 1e-9, "volume {v} against {area}");
    // Within the tolerance still builds; past it is refused.
    build(program(0.009)).expect("within the tolerance");
    let message = refused(
        "spline off its check points",
        program(0.02),
        ErrorKind::SplineFit,
        1,
        "blade",
    );
    assert!(message.contains("over the 0.01 mm tolerance"), "{message}");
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
    version[4] = 2;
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
