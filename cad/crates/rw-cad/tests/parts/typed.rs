//! The rocket's own components as solids, against closed forms, and in parts
//! that are cut with them.

use std::f64::consts::PI;

use rw_cad::typed::shape;
use rw_cad::{build_with, values};
use rw_part::worker::{
    ComponentShape, ComponentSolid, FaceFrame, Motion, PROGRAM_VERSION, ProgramPoint, ProgramSeg,
    STAY, ShapeBuilt, SolidOp, SolidProgram,
};

use super::*;

const XY: Motion = STAY;

fn line(to: ProgramPoint) -> ProgramSeg {
    ProgramSeg::Line { to }
}

/// The short arc about `center` from `from` to `to`.
fn arc(from: ProgramPoint, center: ProgramPoint, to: ProgramPoint) -> ProgramSeg {
    let at = |p: ProgramPoint| [p[0] - center[0], p[1] - center[1]];
    let (a, b) = (at(from), at(to));
    let radius = a[0].hypot(a[1]);
    let half = [a[0] + b[0], a[1] + b[1]];
    let k = radius / half[0].hypot(half[1]);
    ProgramSeg::Arc {
        to,
        center,
        mid: [center[0] + k * half[0], center[1] + k * half[1]],
        radius,
        ccw: a[0] * b[1] - a[1] * b[0] > 0.0,
        reversed: false,
    }
}

fn wire(frame: Motion, start: ProgramPoint, mut segs: Vec<ProgramSeg>) -> SolidOp {
    segs.push(line(start));
    SolidOp::Wire { frame, start, segs }
}

fn mark(node: &str) -> SolidOp {
    SolidOp::Mark {
        node: node.into(),
        component: None,
    }
}

fn program(ops: Vec<SolidOp>) -> SolidProgram {
    SolidProgram {
        version: PROGRAM_VERSION,
        ops,
    }
}

fn turned(id: &str, start: ProgramPoint, segs: Vec<ProgramSeg>) -> SolidProgram {
    program(vec![
        mark(id),
        wire(XY, start, segs),
        SolidOp::Face { holes: 0 },
        SolidOp::Revolve {
            origin: [0.0; 3],
            dir: [1.0, 0.0, 0.0],
        },
    ])
}

/// A tube from `x0` to `x1`.
pub fn tube(id: &str, x0: f64, x1: f64, inner: f64, outer: f64) -> SolidProgram {
    let corners = [[x1, inner], [x1, outer], [x0, outer]];
    turned(id, [x0, inner], corners.map(line).to_vec())
}

pub fn component(id: &str, program: SolidProgram, copies: &[Motion]) -> ComponentShape {
    ComponentShape {
        id: id.into(),
        solids: vec![ComponentSolid {
            name: String::new(),
            program,
            copies: copies.to_vec(),
        }],
    }
}

fn made(id: &str, p: SolidProgram) -> ShapeBuilt {
    shape(&component(id, p, &[STAY])).unwrap_or_else(|e| panic!("{e}"))
}

/// Its faces, sorted; one that nothing may refer to in brackets.
fn faces(s: &ShapeBuilt) -> Vec<String> {
    let of = |n: &&rw_part::worker::Named| n.kind == RefKind::Face;
    let said = |n: &rw_part::worker::Named| match (n.exact, n.name.split_once(" (")) {
        (true, _) => n.name.clone(),
        (false, Some((stem, _))) => format!("({stem})"),
        (false, None) => format!("({})", n.name),
    };
    let mut out: Vec<String> = s.named.iter().filter(of).map(said).collect();
    out.sort();
    out
}

#[track_caller]
fn weighs(s: &ShapeBuilt, want: f64, within: f64) {
    let v: f64 = s.bodies.iter().map(|b| b.volume).sum();
    let off = (v - want) / want;
    println!(
        "{}: {v:.6} mm3, closed form {want:.6}, off {:.2e}",
        s.bodies[0].name, off
    );
    assert!(off.abs() < within, "{v} instead of {want}");
}

fn frame<'a>(s: &'a ShapeBuilt, face: &str) -> &'a FaceFrame {
    let found = s.frames.iter().find(|f| f.face == face);
    found.unwrap_or_else(|| panic!("no frame for `{face}` in {:?}", s.frames))
}

/// The volume under the arc of a tangent ogive: radius `rho` about `(l, -c)`.
fn under_arc(rho: f64, c: f64, l: f64, x0: f64, x1: f64) -> f64 {
    let f = |x: f64| {
        let u = x - l;
        let s = (rho * rho - u * u).max(0.0).sqrt();
        (rho * rho + c * c) * u - u * u * u / 3.0 - c * (u * s + rho * rho * (u / rho).asin())
    };
    PI * (f(x1) - f(x0))
}

#[test]
fn turned_components_are_exact_and_their_faces_are_named() {
    deep(|| {
        let t = made("bt", tube("bt", 0.0, 300.0, 23.0, 25.0));
        weighs(&t, PI * (625.0 - 529.0) * 300.0, 1e-8);
        assert_eq!(faces(&t), ["aft", "bore", "fore", "outer"]);
        let f = &frame(&t, "bore").frame;
        assert_eq!(
            (f.origin, f.x, f.z),
            ([0.0, 23.0, 0.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0])
        );
        let f = &frame(&t, "outer").frame;
        assert_eq!((f.origin, f.z), ([0.0, 25.0, 0.0], [0.0, 1.0, 0.0]));
        let f = &frame(&t, "fore").frame;
        assert_eq!((f.origin[0], f.z), (0.0, [-1.0, 0.0, 0.0]));
        let edges = t
            .named
            .iter()
            .filter(|n| n.kind == RefKind::Edge && n.exact);
        let mut edges: Vec<&str> = edges.map(|n| n.name.as_str()).collect();
        edges.sort_unstable();
        assert_eq!(edges, ["aft|bore", "aft|outer", "bore|fore", "fore|outer"]);

        // A wall of a thousandth, whose two sides are nearly one face.
        let t = made("thin", tube("thin", 507.0, 577.0, 12.064, 12.065));
        weighs(
            &t,
            PI * (12.065f64.powi(2) - 12.064f64.powi(2)) * 70.0,
            1e-6,
        );
        assert_eq!(faces(&t), ["aft", "bore", "fore", "outer"]);

        // A tangent ogive 150 long on a radius of 25, its wall 2 thick, with a
        // shoulder of radius 23 and 20 long.
        let (l, r) = (150.0, 25.0);
        let rho: f64 = (r * r + l * l) / (2.0 * r);
        let c = rho - r;
        let (ri, centre, xw) = (rho - 2.0, [l, -c], l - 2.0);
        let tip = l - (ri * ri - c * c).sqrt();
        let rw = (ri * ri - 4.0).sqrt() - c;
        let segs = vec![
            arc([tip, 0.0], centre, [xw, rw]),
            line([xw, 21.0]),
            line([l + 20.0, 21.0]),
            line([l + 20.0, 23.0]),
            line([l, 23.0]),
            line([l, r]),
            arc([l, r], centre, [0.0, 0.0]),
        ];
        let n = made("nose", turned("nose", [tip, 0.0], segs));
        let want = under_arc(rho, c, l, 0.0, l) + PI * 529.0 * 20.0
            - under_arc(ri, c, l, tip, xw)
            - PI * 441.0 * (l + 20.0 - xw);
        assert!((want - 36092.5712).abs() < 1e-3, "{want}");
        weighs(&n, want, 1e-7);
        let named = [
            "aft",
            "aft bore",
            "aft shoulder",
            "aft step",
            "fore web",
            "inner",
            "outer",
        ];
        assert_eq!(faces(&n), named);

        // A transition from 50 to 70 mm, 80 long, wall 2, with a shoulder on
        // either side.
        let shape = [
            [2.0, 21.0],
            [2.0, 23.25],
            [78.0, 32.75],
            [78.0, 31.0],
            [100.0, 31.0],
            [100.0, 33.0],
            [80.0, 33.0],
            [80.0, 35.0],
            [0.0, 25.0],
            [0.0, 23.0],
            [-20.0, 23.0],
        ];
        let t = made(
            "cone",
            turned("cone", [-20.0, 21.0], shape.map(line).to_vec()),
        );
        let cone = |a: f64, b: f64, h: f64| PI * h * (a * a + a * b + b * b) / 3.0;
        let want = cone(25.0, 35.0, 80.0) + PI * 20.0 * (529.0 + 1089.0)
            - PI * 22.0 * (441.0 + 961.0)
            - cone(23.25, 32.75, 76.0);
        weighs(&t, want, 1e-8);
        let mut named = vec!["aft", "bore", "shoulder", "step", "web"];
        named.retain(|n| *n != "aft");
        let mut all = vec![
            "aft".to_owned(),
            "fore".into(),
            "inner".into(),
            "outer".into(),
        ];
        for n in named {
            all.extend([format!("aft {n}"), format!("fore {n}")]);
        }
        all.sort();
        assert_eq!(faces(&t), all);
    });
}

#[test]
fn a_ring_keeps_the_names_of_its_holes() {
    deep(|| {
        // 45.9 / 19 mm and 4 thick, with three holes of 3 mm on a radius of 16.
        let mut ops = tube("ring", 0.0, 4.0, 9.5, 22.95).ops;
        for k in 1..=3 {
            let hole = turned(
                "",
                [-1.0, 0.0],
                [[5.0, 0.0], [5.0, 1.5], [-1.0, 1.5]].map(line).to_vec(),
            );
            ops.push(mark(&format!("ring/cut/vents-{k}/vents")));
            ops.extend(hole.ops.into_iter().skip(1));
            let (sin, cos) = (f64::from(k) * 2.0 * PI / 3.0).sin_cos();
            ops.push(mark(&format!("ring/cut/vents-{k}")));
            ops.push(SolidOp::Transform {
                m: [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 16.0 * cos],
                    [0.0, 0.0, 1.0, 16.0 * sin],
                ],
            });
        }
        ops.extend([mark("ring/cut"), SolidOp::Cut { cutters: 3 }]);
        let r = made("ring", program(ops));
        weighs(
            &r,
            PI * 4.0 * (22.95f64.powi(2) - 9.5f64.powi(2) - 3.0 * 2.25),
            1e-8,
        );
        let holes = [1, 2, 3].map(|k| format!("cut/vents-{k}/bore"));
        let mut want: Vec<String> = ["aft", "bore", "fore", "outer"].map(str::to_owned).to_vec();
        want.extend(holes);
        want.sort();
        assert_eq!(faces(&r), want);
    });
}

/// A frame whose u runs along the chord and v through the thickness, `y` up
/// the span and `x` aft of the root's leading edge.
fn section(x: f64, y: f64) -> Motion {
    [
        [1.0, 0.0, 0.0, x],
        [0.0, 0.0, -1.0, y],
        [0.0, 1.0, 0.0, 0.0],
    ]
}

#[test]
fn fins_are_exact_and_say_where_they_are_flat() {
    deep(|| {
        // Root 100, tip 40, span 100, sweep 40, 3 thick, a tab 40 by 10.
        let outline = [
            [30.0, 0.0],
            [30.0, -10.0],
            [70.0, -10.0],
            [70.0, 0.0],
            [100.0, 0.0],
            [80.0, 100.0],
            [40.0, 100.0],
        ];
        let plate = program(vec![
            mark("fins/plate"),
            wire(XY, [0.0, 0.0], outline.map(line).to_vec()),
            SolidOp::Face { holes: 0 },
            SolidOp::Prism {
                dir: [0.0, 0.0, 3.0],
            },
            mark("fins"),
            SolidOp::Transform {
                m: [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, -1.5],
                ],
            },
        ]);
        let p = made("fins", plate.clone());
        weighs(&p, 3.0 * (7000.0 + 400.0), 1e-9);
        assert_eq!(
            faces(&p)[7..],
            ["flat_a", "flat_b", "tip"],
            "{:?}",
            faces(&p)
        );
        assert_eq!(faces(&p)[..7], ["(outline)"; 7]);
        let f = &frame(&p, "flat_a").frame;
        assert_eq!(
            (f.origin[2], f.z, f.x),
            (1.5, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0])
        );

        // Three of them about the body.
        let about = |deg: f64| -> Motion {
            let (s, c) = deg.to_radians().sin_cos();
            [
                [1.0, 0.0, 0.0, 200.0],
                [0.0, c, -s, 25.0 * c],
                [0.0, s, c, 25.0 * s],
            ]
        };
        let three = component("fins", plate, &[0.0, 120.0, 240.0].map(about));
        let all = shape(&three).unwrap();
        weighs(&all, 9.0 * 7400.0, 1e-9);
        assert_eq!(all.bodies.len(), 3);
        assert_eq!(all.bodies[2].name, "fins.3");
        let f = &frame(&all, "flat_a.2").frame;
        assert!(
            (f.z[1] + 0.75f64.sqrt()).abs() < 1e-12 && (f.z[2] + 0.5).abs() < 1e-12,
            "{f:?}"
        );
        assert!(faces(&all).contains(&"tip.3".to_owned()));
    });
}

/// The sampled NACA section of thickness `t` and chord `c`, as two splines and
/// the blunt trailing edge, counter-clockwise from the leading edge.
fn airfoil(c: f64, t: f64) -> Vec<ProgramSeg> {
    let half = |s: f64| {
        let q = 0.2969 * s.sqrt() - 0.126 * s - 0.3516 * s * s + 0.2843 * s.powi(3)
            - 0.1015 * s.powi(4);
        5.0 * t * q
    };
    let n = 64;
    let side = |sign: f64, back: bool| {
        // Closer together where it is rounder.
        let s = |i: i32| (f64::from(i) / f64::from(n)).powi(2);
        let mut all: Vec<(f64, ProgramPoint)> = (0..=n)
            .map(|i| {
                let i = if back { n - i } else { i };
                (0.0, [c * s(i), sign * half(s(i))])
            })
            .collect();
        for (i, p) in all.iter_mut().enumerate() {
            p.0 = i as f64 / f64::from(n);
        }
        let (fit, check): (Vec<_>, Vec<_>) =
            (all.into_iter().enumerate()).partition(|(i, _)| i % 2 == 0);
        let points = |v: &[(usize, (f64, ProgramPoint))]| v.iter().map(|p| p.1.1).collect();
        let params = |v: &[(usize, (f64, ProgramPoint))]| v.iter().map(|p| p.1.0).collect();
        ProgramSeg::Spline {
            fit: points(&fit),
            params: params(&fit),
            check: points(&check),
            check_params: params(&check),
            tol: 0.01,
            dev: 0.004,
            reversed: false,
        }
    };
    vec![side(-1.0, false), line([c, half(1.0)]), side(1.0, true)]
}

#[test]
fn a_shaped_fin_is_lofted_and_a_long_one_in_pieces() {
    deep(|| {
        let area =
            |c: f64, t: f64| 10.0 * c * t * (0.2969 / 1.5 - 0.063 - 0.1172 + 0.071075 - 0.0203);
        let wire_at = |x: f64, y: f64, c: f64, t: f64| SolidOp::Wire {
            frame: section(x, y),
            start: [0.0, 0.0],
            segs: airfoil(c, t),
        };
        let straight = program(vec![
            mark("fins/loft"),
            wire_at(0.0, 0.0, 120.0, 0.08 * 120.0),
            wire_at(40.0, 100.0, 60.0, 0.08 * 60.0),
            SolidOp::Loft { sections: 2 },
        ]);
        let s = made("fins", straight);
        // The section grows with the chord: a frustum.
        let (a, b) = (area(120.0, 9.6), area(60.0, 4.8));
        weighs(&s, 100.0 * (a + b + (a * b).sqrt()) / 3.0, 5e-5);
        assert_eq!(s.bodies.len(), 1);
        assert_eq!(faces(&s)[faces(&s).len() - 2..], ["root", "tip"]);

        // An elliptical outline, 100 at the root and 80 high, 3 thick, in 101
        // sections: more than one loft takes.
        let chord = |y: f64| 100.0 * (1.0 - (y / 80.0f64).powi(2)).sqrt();
        let mut ops = vec![mark("fins/loft")];
        for i in 0..=100 {
            let y = 79.9 * (f64::from(i) / 100.0 * PI / 2.0).sin();
            let c = chord(y);
            let corners = [[c, -1.5], [c, 1.5], [0.0, 1.5]];
            ops.push(wire(
                section(50.0 - c / 2.0, y),
                [0.0, -1.5],
                corners.map(line).to_vec(),
            ));
        }
        ops.push(SolidOp::Loft { sections: 101 });
        let e = made("fins", program(ops));
        let u: f64 = 79.9 / 80.0;
        let want = 3.0 * 100.0 * 80.0 / 2.0 * (u * (1.0 - u * u).sqrt() + u.asin());
        weighs(&e, want, 3e-4);
        println!("{:?}", faces(&e));
        assert!(faces(&e).contains(&"flat_a".to_owned()));
    });
}

/// Every program `rw-solid` keeps as a fixture is built, and weighs what the
/// integral of its profiles says: that is checked for each sweep as it is made.
#[test]
fn the_programs_of_the_exporter_build() {
    const ALL: [(&str, &str); 17] = [
        (
            "body",
            include_str!("../../../../../crates/rw-solid/tests/brep/kit_body_tube.json"),
        ),
        (
            "body",
            include_str!("../../../../../crates/rw-solid/tests/brep/kit_body_with_slots.json"),
        ),
        (
            "coupler",
            include_str!("../../../../../crates/rw-solid/tests/brep/kit_coupler.json"),
        ),
        (
            "fins",
            include_str!("../../../../../crates/rw-solid/tests/brep/kit_fin.json"),
        ),
        (
            "body",
            include_str!("../../../../../crates/rw-solid/tests/brep/kit_fin_can_merged.json"),
        ),
        (
            "ring_fwd",
            include_str!("../../../../../crates/rw-solid/tests/brep/kit_ring_fwd.json"),
        ),
        (
            "ring_fwd",
            include_str!("../../../../../crates/rw-solid/tests/brep/kit_ring_with_vents.json"),
        ),
        (
            "a",
            include_str!(
                "../../../../../crates/rw-solid/tests/brep/tree_difference_cylinder_cutter.json"
            ),
        ),
        (
            "a",
            include_str!("../../../../../crates/rw-solid/tests/brep/tree_extrude_with_hole.json"),
        ),
        (
            "a",
            include_str!("../../../../../crates/rw-solid/tests/brep/tree_fin_can.json"),
        ),
        (
            "a",
            include_str!(
                "../../../../../crates/rw-solid/tests/brep/tree_intersection_half_cylinder.json"
            ),
        ),
        (
            "a",
            include_str!("../../../../../crates/rw-solid/tests/brep/tree_loft_airfoil_fin.json"),
        ),
        (
            "fins",
            include_str!(
                "../../../../../crates/rw-solid/tests/brep/tree_loft_notched_rounded_fin.json"
            ),
        ),
        (
            "a",
            include_str!("../../../../../crates/rw-solid/tests/brep/tree_revolve_line_arc.json"),
        ),
        (
            "a",
            include_str!("../../../../../crates/rw-solid/tests/brep/tree_revolve_sampled.json"),
        ),
        (
            "a",
            include_str!("../../../../../crates/rw-solid/tests/brep/tree_transform_placed.json"),
        ),
        (
            "a",
            include_str!("../../../../../crates/rw-solid/tests/brep/tree_union_overlapping.json"),
        ),
    ];
    // The shaped ones with many sections or a tab.
    const FINS: [(&str, &str); 3] = [
        (
            "fins",
            include_str!(
                "../../../../../crates/rw-solid/tests/brep/tree_loft_elliptical_wedge_fin.json"
            ),
        ),
        (
            "fins_airfoil",
            include_str!(
                "../../../../../crates/rw-solid/tests/brep/tree_loft_rounded_tab_fin.json"
            ),
        ),
        (
            "fins",
            include_str!(
                "../../../../../crates/rw-solid/tests/brep/tree_loft_stepped_wedge_fin.json"
            ),
        ),
    ];
    deep(|| {
        let mut wrong = Vec::new();
        for (i, (id, text)) in ALL.iter().chain(&FINS).enumerate() {
            let p: SolidProgram = serde_json::from_str(text).unwrap();
            let start = std::time::Instant::now();
            match shape(&component(id, p, &[STAY])) {
                Ok(s) => {
                    let v: f64 = s.bodies.iter().map(|b| b.volume).sum();
                    println!(
                        "{i} {id}: {v:.4} mm3, {:.1} s, {:?}",
                        start.elapsed().as_secs_f64(),
                        faces(&s)
                    );
                }
                Err(e) => wrong.push(format!("{i}: {e}")),
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    });
}

const CUT: &str = r#"
[[features]]
id = "f1"
name = "Outline"
kind = "sketch"
on = { plane = "yz" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "c1", type = "circle", center = "p1", radius = 24 },
]

[[features]]
id = "f2"
name = "Slug"
kind = "extrude"
profiles = { sketch = "f1" }
distance = "40 mm"
operation = "new_body"

[[features]]
id = "f3"
name = "Fit the tube"
kind = "boolean"
operation = "subtract"
target = { body = "f2" }
tools = [{ component = "bt" }]
"#;

fn with(text: &str, components: &[ComponentShape]) -> Built {
    let doc = parse(&format!("format = 1\nname = \"Test\"\n{text}"));
    build_with(
        &doc,
        &values::resolve(&doc, &[]).unwrap(),
        components.into(),
        &|| 0.0,
    )
}

/// Rounds the edge the bore leaves at the front, and draws the bore again behind
/// the slug from the tube's own edge.
const AFTER: &str = r#"
[[features]]
id = "f4"
name = "Break the edge"
kind = "chamfer"
edges = [{ edge = "f2:start|f3:bt/bore" }]
distance = "1 mm"

[[features]]
id = "f5"
name = "Bore again"
kind = "sketch"
on = { face = "f2:top" }
entities = [
  { id = "c1", type = "projected", from = { component = "bt", edge = "bore|fore" } },
]

[[features]]
id = "f6"
name = "Plug"
kind = "extrude"
profiles = { sketch = "f5" }
distance = "5 mm"
operation = "add"
"#;

fn tube_of(length: f64, inner: f64) -> ComponentShape {
    component("bt", tube("bt", 0.0, length, inner, 25.0), &[STAY])
}

fn exact_faces(b: &Built) -> Vec<String> {
    let all = b.names().faces.into_iter().filter(|f| f.exact);
    let mut out: Vec<String> = all.map(|f| f.name).collect();
    out.sort();
    out
}

fn volume(b: &Built) -> f64 {
    b.body_reports().unwrap().iter().map(|b| b.volume).sum()
}

#[test]
fn a_cut_by_a_tube_s_bore_keeps_its_name_when_the_tube_changes() {
    deep(|| {
        let text = format!("{CUT}{AFTER}");
        // As long as the tube is longer than the slug, the bore turns all of it
        // down; a shorter one leaves a step where it ends.
        let chamfer = |r: f64| PI * (r - 1.0 / 3.0);
        for (length, inner) in [(100.0, 23.0), (120.0, 23.0), (20.0, 23.0), (20.0, 22.5)] {
            let b = with(&text, &[tube_of(length, inner)]);
            all_ok(&b);
            let turned = f64::min(length, 40.0);
            let want =
                PI * inner * inner * (turned + 5.0) + PI * 576.0 * (40.0 - turned) - chamfer(inner);
            assert!(
                (volume(&b) - want).abs() < 1e-4,
                "{} and not {want}",
                volume(&b)
            );
            let faces = exact_faces(&b);
            assert!(faces.contains(&"f3:bt/bore".to_owned()), "{faces:?}");
            assert_eq!(
                faces.contains(&"f3:bt/aft".to_owned()),
                length < 40.0,
                "{faces:?}"
            );
        }
        let b = with(&text, &[tube_of(20.0, 23.0)]);
        let labels = b.names().faces;
        let bore = labels.iter().find(|f| f.name == "f3:bt/bore").unwrap();
        assert_eq!(
            bore.label,
            "round face of \"Fit the tube\", the bore of `bt`, diameter 46 mm"
        );
        assert_eq!(b.bodies(), ["f2"]);
    });
}

#[test]
fn what_a_part_needs_of_a_component_is_said_when_it_is_not_there() {
    deep(|| {
        let failed = |b: &Built, id: &str| match b.status(id) {
            Some(Status::Failed(e)) => e.message.clone(),
            other => panic!("{id}: {other:?}"),
        };
        let b = with(CUT, &[]);
        assert_eq!(
            failed(&b, "f3"),
            "not available for `bt`: its shape was not sent"
        );
        assert_eq!(b.bodies(), ["f2"]);

        // A shape the kernel cannot make names the component, and leaves the part.
        let open = turned(
            "bt",
            [0.0, -5.0],
            [[10.0, -5.0], [10.0, 5.0]].map(line).to_vec(),
        );
        let b = with(CUT, &[component("bt", open, &[STAY])]);
        assert!(
            failed(&b, "f3").starts_with("not available for `bt`: "),
            "{}",
            failed(&b, "f3")
        );
        assert_eq!(b.bodies(), ["f2"]);

        // An edge the component no longer has.
        let text = format!("{CUT}{AFTER}").replace("bore|fore", "aft shoulder|bore");
        let b = with(&text, &[tube_of(100.0, 23.0)]);
        let said = failed(&b, "f5");
        assert!(
            said.contains("reference lost") && said.contains("aft shoulder|bore"),
            "{said}"
        );
    });
}

/// A union with a component takes it in, and a whole set of them is one tool.
#[test]
fn components_are_joined_and_cut_as_whole_sets() {
    deep(|| {
        let join = CUT.replace("subtract", "union");
        let b = with(&join, &[tube_of(20.0, 23.0)]);
        all_ok(&b);
        let want = PI * 576.0 * 40.0 + PI * 20.0 * (625.0 - 576.0);
        assert!((volume(&b) - want).abs() < 1e-4, "{}", volume(&b));

        // Two pegs through the slug.
        let peg = turned(
            "bt",
            [0.0, 0.0],
            [[60.0, 0.0], [60.0, 2.0], [0.0, 2.0]].map(line).to_vec(),
        );
        let at = |y: f64| {
            [
                [1.0, 0.0, 0.0, -10.0],
                [0.0, 1.0, 0.0, y],
                [0.0, 0.0, 1.0, 0.0],
            ]
        };
        let b = with(CUT, &[component("bt", peg, &[at(-10.0), at(10.0)])]);
        all_ok(&b);
        let want = PI * 40.0 * (576.0 - 8.0);
        assert!((volume(&b) - want).abs() < 1e-4, "{}", volume(&b));
        let faces = exact_faces(&b);
        assert!(faces.contains(&"f3:bt/outer".to_owned()), "{faces:?}");
        assert!(faces.contains(&"f3:bt/outer.2".to_owned()), "{faces:?}");
    });
}
