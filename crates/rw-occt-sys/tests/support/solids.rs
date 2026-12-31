//! The ten reference solids of the STEP bar and what each must measure: six kit
//! parts, three stress cases and the boattail, each a solid tree. `cases.rs`
//! runs them with OpenCascade; `rw-project` takes this file by its path to hold
//! the CAD kernel to the same ones. Every number here is a constant of this
//! file, and it needs `rw-solid` only.
#![allow(dead_code)]

use rw_solid::tree::{Contour2, LoftSection, Mat34, Node, Op, Point2, Region2, Seg2, snap_mm};

// ---------------------------------------------------------------- the kit, mm

/// Body tube: outer radius, inner radius, length.
const RO: f64 = 49.0;
const RI: f64 = 47.0;
const BODY_LEN: f64 = 240.0;

/// Trapezoidal fin with a through-the-wall tab.
pub const FIN_ROOT: f64 = 100.0;
pub const FIN_TIP: f64 = 40.0;
pub const FIN_SPAN: f64 = 80.0;
const FIN_SWEEP: f64 = 50.0;
pub const FIN_T: f64 = 3.0;
pub const TAB_LEN: f64 = 60.0;
pub const TAB_H: f64 = 4.0;
const TAB_OFF: f64 = 20.0;
/// Station of the fin's root leading edge, from the tube's fore end.
const FIN_ROOT_LE: f64 = 130.0;
/// How far a fin's root runs into the tube wall in the merged solid.
const FUSE: f64 = 1.0;

/// Centering ring: outer radius, bore radius, thickness, and three vent
/// holes of radius 9 on a circle of radius 33, the first at 90 degrees.
pub const RING_RO: f64 = 47.0;
pub const RING_RI: f64 = 19.0;
pub const RING_T: f64 = 6.0;
pub const VENT_R: f64 = 9.0;
const VENT_CIRCLE_R: f64 = 33.0;
pub const VENTS: usize = 3;
const VENT_START_DEG: f64 = 90.0;

/// Tangent-ogive nose shell with a shoulder.
const NOSE_LEN: f64 = 180.0;
const NOSE_R: f64 = 49.0;
const NOSE_WALL: f64 = 2.5;
const SHOULDER_LEN: f64 = 40.0;
const SHOULDER_RO: f64 = 47.0;
const SHOULDER_WALL: f64 = 1.5;

/// Airfoil fin: thickness, the NACA four-digit thickness polynomial, and
/// the samples per side (the lowering fits a spline through every other
/// one and checks it against the rest).
pub const AIRFOIL_T: f64 = 6.0;
pub const NACA: [f64; 5] = [0.2969, -0.1260, -0.3516, 0.2843, -0.1015];
const AIRFOIL_SAMPLES: usize = 65;

/// Conical boattail shell: length, fore and aft outer radius, radial wall.
pub const BOAT_LEN: f64 = 60.0;
pub const BOAT_FORE_R: f64 = 49.0;
pub const BOAT_AFT_R: f64 = 30.0;
pub const BOAT_WALL: f64 = 2.5;

/// Rail button spool: flange and neck radius, height, flange height, depth
/// sunk into the wall, station from the fore end, roll angle.
const BUTTON_R: f64 = 5.5;
const BUTTON_NECK_R: f64 = 3.0;
const BUTTON_H: f64 = 10.0;
const BUTTON_FLANGE: f64 = 2.5;
const BUTTON_SINK: f64 = 1.0;
const BUTTON_STATION: f64 = 200.0;
const BUTTON_ROLL_DEG: f64 = 60.0;

/// The lowering's fit tolerance, mm (R9.3's default).
pub const TOL: f64 = 0.01;

// ---------------------------------------------------------------- references

/// What a case must measure.
pub struct Reference {
    pub name: &'static str,
    /// Closed-form volume, mm^3.
    pub volume: f64,
    /// Allowed relative error against `volume`.
    pub volume_rel: f64,
    /// Bounding box in print placement.
    pub size: [f64; 3],
    /// Faces per surface type, as text. The bar asks for the reference
    /// file's types and no more faces of any type; this kernel version makes
    /// exactly the reference's, and the test holds it to that.
    pub faces: &'static str,
    /// Edges shared by more than two faces: 1 where a hole is tangent to
    /// the bore (F14), 0 everywhere else.
    pub nonmanifold_edges: u32,
    pub build: fn() -> Node,
}

/// Volume of a case built from lines and arcs, against its closed form.
pub const EXACT: f64 = 1e-6;
/// The airfoil fin's volume, against the closed form: the sides are splines
/// through samples now, no longer exact.
pub const SPLINE: f64 = 1e-4;
/// Size, mm; the airfoil's thickness is held to `SIZE_AIRFOIL_Z`.
pub const SIZE: f64 = 1e-3;
pub const SIZE_AIRFOIL_Z: f64 = 0.02;

pub const CASES: [Reference; 10] = [
    Reference {
        name: "body-with-tab-slots",
        volume: 143684.4135,
        volume_rel: EXACT,
        size: [98.0, 98.0, 240.0],
        faces: "Plane:14, Cylinder:2",
        nonmanifold_edges: 0,
        build: body_with_tab_slots,
    },
    Reference {
        name: "fin-with-tab",
        volume: 17520.0,
        volume_rel: EXACT,
        size: [100.0, 84.0, 3.0],
        faces: "Plane:10",
        nonmanifold_edges: 0,
        build: fin_with_tab,
    },
    Reference {
        name: "ring-with-vent-holes",
        volume: 30253.5373,
        volume_rel: EXACT,
        size: [94.0, 94.0, 6.0],
        faces: "Plane:2, Cylinder:5",
        nonmanifold_edges: 0,
        build: ring_with_vent_holes,
    },
    Reference {
        name: "fin-can-merged",
        volume: 196247.169,
        volume_rel: EXACT,
        size: [194.7990, 224.9346, 240.0],
        faces: "Plane:44, Cylinder:2",
        nonmanifold_edges: 0,
        build: fin_can_merged,
    },
    Reference {
        name: "nose",
        volume: 110002.4109,
        volume_rel: EXACT,
        size: [98.0, 98.0, 220.0],
        faces: "Plane:3, Cylinder:2, Revolution:2",
        nonmanifold_edges: 0,
        build: nose,
    },
    Reference {
        name: "fin-airfoil",
        volume: 23018.8,
        volume_rel: SPLINE,
        size: [100.0, 80.0, 6.0017],
        faces: "Plane:3, BSpline:2",
        nonmanifold_edges: 0,
        build: fin_airfoil,
    },
    Reference {
        name: "boattail",
        volume: 36049.7757,
        volume_rel: EXACT,
        size: [98.0, 98.0, 60.0],
        faces: "Plane:2, Cone:2",
        nonmanifold_edges: 0,
        build: boattail,
    },
    Reference {
        name: "ring-tangent-hole",
        volume: 33910.3511,
        volume_rel: EXACT,
        size: [94.0, 94.0, 6.0],
        faces: "Plane:2, Cylinder:4",
        nonmanifold_edges: 1,
        build: ring_tangent_hole,
    },
    Reference {
        name: "tube-flush-cut",
        volume: 144564.2259,
        volume_rel: EXACT,
        size: [98.0, 98.0, 240.0],
        faces: "Plane:5, Cylinder:2",
        nonmanifold_edges: 0,
        build: tube_flush_cut,
    },
    Reference {
        name: "button-on-tube",
        volume: 145388.4722,
        volume_rel: EXACT,
        size: [98.0, 102.8455, 240.0],
        faces: "Plane:5, Cylinder:5",
        nonmanifold_edges: 0,
        build: button_on_tube,
    },
];

// ---------------------------------------------------------------- trees

fn node(id: &str, op: Op) -> Node {
    Node::new(id, Some(id), op)
}

fn circle(center: Point2, r: f64) -> Contour2 {
    Contour2::Circle { center, r }
}

fn polygon(points: &[Point2]) -> Contour2 {
    let mut segs: Vec<Seg2> = points[1..].iter().map(|&to| Seg2::Line { to }).collect();
    segs.push(Seg2::Line { to: points[0] });
    Contour2::Path {
        start: points[0],
        segs,
    }
}

/// The region swept from z = 0 to `height`.
fn extrude(id: &str, outer: Contour2, holes: Vec<Contour2>, height: f64) -> Node {
    node(
        id,
        Op::Extrude {
            region: Region2 { outer, holes },
            height,
        },
    )
}

/// An `[x, r]` profile revolved about +X.
fn revolve(id: &str, profile: Contour2) -> Node {
    node(id, Op::Revolve { profile })
}

pub fn translate(n: Node, d: [f64; 3]) -> Node {
    n.moved([[1., 0., 0., d[0]], [0., 1., 0., d[1]], [0., 0., 1., d[2]]])
}

fn rot_z(n: Node, deg: f64) -> Node {
    n.moved(rw_solid::tree::rot_z(deg.to_radians()))
}

/// Turns the +X axis of a revolve onto +Z: (x, y, z) to (-z, y, x).
const X_TO_Z: Mat34 = [[0., 0., -1., 0.], [0., 1., 0., 0.], [1., 0., 0., 0.]];

fn difference(id: &str, base: Node, cutters: Vec<Node>) -> Node {
    node(
        id,
        Op::Difference {
            base: Box::new(base),
            cutters,
        },
    )
}

fn union(id: &str, parts: Vec<Node>) -> Node {
    node(id, Op::Union(parts))
}

/// Aft end down: a station x from the fore end sits at z = length - x.
fn z_of(station: f64) -> f64 {
    BODY_LEN - station
}

/// A tube along +Z as an extruded annulus.
fn tube(id: &str, ro: f64, ri: f64, h: f64) -> Node {
    extrude(id, circle([0., 0.], ro), vec![circle([0., 0.], ri)], h)
}

/// A solid cylinder along +Z from `z0`, as an extruded disc.
fn disc_prism(id: &str, r: f64, h: f64, center: Point2, z0: f64) -> Node {
    translate(extrude(id, circle(center, r), vec![], h), [0., 0., z0])
}

/// The box between two corners, as an extruded rectangle.
fn boxed(id: &str, a: [f64; 3], b: [f64; 3]) -> Node {
    let rect = polygon(&[[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]]);
    translate(extrude(id, rect, vec![], b[2] - a[2]), [0., 0., a[2]])
}

/// Fin outline as (chord from the root leading edge, span from the root).
/// `root_drop` lowers the root edge on both sides of the tab.
fn fin_outline(root_drop: f64) -> Vec<Point2> {
    let mut pts = vec![[0.0, 0.0]];
    if root_drop > 0.0 {
        pts.push([0.0, -root_drop]);
    }
    let low = if root_drop > 0.0 { -root_drop } else { 0.0 };
    pts.extend([
        [TAB_OFF, low],
        [TAB_OFF, -TAB_H],
        [TAB_OFF + TAB_LEN, -TAB_H],
        [TAB_OFF + TAB_LEN, low],
    ]);
    if root_drop > 0.0 {
        pts.push([FIN_ROOT, -root_drop]);
    }
    pts.extend([
        [FIN_ROOT, 0.0],
        [FIN_SWEEP + FIN_TIP, FIN_SPAN],
        [FIN_SWEEP, FIN_SPAN],
    ]);
    pts
}

// ---------------------------------------------------------------- the cases

fn body_tube() -> Node {
    tube("body", RO, RI, BODY_LEN)
}

/// The tube with three slots through its wall, one per fin tab.
fn body_with_tab_slots() -> Node {
    let z0 = z_of(FIN_ROOT_LE + TAB_OFF + TAB_LEN);
    let slots = (0..3)
        .map(|k| {
            let cutter = boxed(
                &format!("slot-{k}"),
                [RO - TAB_H, -FIN_T / 2.0, z0],
                [RO + 1.0, FIN_T / 2.0, z0 + TAB_LEN],
            );
            rot_z(cutter, 120.0 * f64::from(k))
        })
        .collect();
    difference("body-with-tab-slots", body_tube(), slots)
}

/// One square-section fin and its tab as one solid, lying flat.
fn fin_with_tab() -> Node {
    extrude("fin", polygon(&fin_outline(0.0)), vec![], FIN_T)
}

fn ring_blank() -> Node {
    tube("ring", RING_RO, RING_RI, RING_T)
}

/// The ring with its vent holes, each cut by a cylinder that runs 1 mm past
/// both faces.
fn ring_with_vent_holes() -> Node {
    let vents = (0..VENTS)
        .map(|k| {
            let a = (VENT_START_DEG + 360.0 / VENTS as f64 * k as f64).to_radians();
            let center = [
                snap_mm(VENT_CIRCLE_R * a.cos()),
                snap_mm(VENT_CIRCLE_R * a.sin()),
            ];
            disc_prism(&format!("vent-{k}"), VENT_R, RING_T + 2.0, center, -1.0)
        })
        .collect();
    difference("ring-with-vent-holes", ring_blank(), vents)
}

/// A fin standing on the tube: chord along -Z (leading edge up), span along
/// +X, thickness along Y.
fn fin_on_tube(k: u32) -> Node {
    // The outline's plane: u is the span along +X, v the chord along -Z,
    // and the extrusion runs along +Y.
    let pts: Vec<Point2> = fin_outline(FUSE)
        .iter()
        .map(|&[chord, span]| [span, chord])
        .collect();
    let fin = extrude(&format!("fin-{k}"), polygon(&pts), vec![], FIN_T).moved([
        [1., 0., 0., RO],
        [0., 0., 1., -FIN_T / 2.0],
        [0., -1., 0., z_of(FIN_ROOT_LE)],
    ]);
    rot_z(fin, 120.0 * f64::from(k))
}

/// The tube and three fins through its wall as one solid.
fn fin_can_merged() -> Node {
    let mut parts = vec![body_tube()];
    parts.extend((0..3).map(fin_on_tube));
    union("fin-can-merged", parts)
}

/// The ogive shell: both arcs share a centre in the base plane, so the wall
/// is 2.5 mm measured normal to the surface. The lowering builds the outer
/// arc, which ends on the axis, from the tip (R9.4, F11). The shoulder tube
/// is then fused on.
fn nose() -> Node {
    let (r, l) = (NOSE_R, NOSE_LEN);
    let rho = (r * r + l * l) / (2.0 * r);
    let a = rho - r;
    let rho_i = rho - NOSE_WALL;
    let l_i = (rho_i * rho_i - a * a).sqrt();
    let zb = SHOULDER_LEN;
    // `[x, r]`: x along the axis (up the nose), r the radius.
    let center = [zb, r - rho];
    let (base_o, tip_o) = ([zb, r], [zb + l, 0.0]);
    let (base_i, tip_i) = ([zb, r - NOSE_WALL], [zb + l_i, 0.0]);
    let profile = Contour2::Path {
        start: base_o,
        segs: vec![
            Seg2::Arc {
                to: tip_o,
                center,
                radius: rho,
                ccw: false,
            },
            Seg2::Line { to: tip_i },
            Seg2::Arc {
                to: base_i,
                center,
                radius: rho_i,
                ccw: true,
            },
            Seg2::Line { to: base_o },
        ],
    };
    let shell = revolve("ogive", profile).moved(X_TO_Z);
    let shoulder = tube(
        "shoulder",
        SHOULDER_RO,
        SHOULDER_RO - SHOULDER_WALL,
        SHOULDER_LEN,
    );
    union("nose", vec![shell, shoulder])
}

/// The NACA half-thickness at `u`, where x = u^2 along the chord: a
/// polynomial in u.
fn half_thickness(u: f64) -> f64 {
    let [a0, a1, a2, a3, a4] = NACA;
    5.0 * AIRFOIL_T * (a0 * u + a1 * u.powi(2) + a2 * u.powi(4) + a3 * u.powi(6) + a4 * u.powi(8))
}

/// An airfoil section: the upper side from the leading edge to the trailing
/// edge, the trailing-edge flat, the lower side back. Both sides are
/// sampled at the same parameters on every section, so they lower to
/// splines of one degree and one knot vector and the loft between two
/// sections is one spline face per side.
fn airfoil_section(x_le: f64, chord: f64) -> Contour2 {
    let n = AIRFOIL_SAMPLES - 1;
    let params: Vec<f64> = (0..=n).map(|i| i as f64 / n as f64).collect();
    let at = |u: f64, sign: f64| [x_le + chord * u * u, sign * half_thickness(u)];
    let upper: Vec<Point2> = params.iter().map(|&u| at(u, 1.0)).collect();
    let lower: Vec<Point2> = params.iter().map(|&t| at(1.0 - t, -1.0)).collect();
    Contour2::Path {
        start: upper[0],
        segs: vec![
            Seg2::Sampled {
                points: upper.clone(),
                params: params.clone(),
                max_dev: 0.0,
            },
            Seg2::Line { to: lower[0] },
            Seg2::Sampled {
                points: lower,
                params,
                max_dev: 0.0,
            },
        ],
    }
}

/// The airfoil fin: a ruled loft from the root section, in the plane
/// y = 0, to the tip section at y = span. A section's (u, v) is (x, z).
fn fin_airfoil() -> Node {
    let frame = |y: f64| -> Mat34 { [[1., 0., 0., 0.], [0., 0., -1., y], [0., 1., 0., 0.]] };
    node(
        "fin-airfoil",
        Op::Loft {
            sections: vec![
                LoftSection {
                    frame: frame(0.0),
                    contour: airfoil_section(0.0, FIN_ROOT),
                },
                LoftSection {
                    frame: frame(FIN_SPAN),
                    contour: airfoil_section(FIN_SWEEP, FIN_TIP),
                },
            ],
        },
    )
}

/// The boattail: a parallelogram revolved, standing on its larger end.
fn boattail() -> Node {
    let (r1, r2, w, h) = (BOAT_FORE_R, BOAT_AFT_R, BOAT_WALL, BOAT_LEN);
    let profile = polygon(&[[0.0, r1], [h, r2], [h, r2 - w], [0.0, r1 - w]]);
    revolve("boattail", profile).moved(X_TO_Z)
}

/// Stress: a 14 mm hole centred 26 mm out, exactly tangent to the bore.
fn ring_tangent_hole() -> Node {
    let hole = disc_prism("hole", 7.0, RING_T + 2.0, [26.0, 0.0], -1.0);
    difference("ring-tangent-hole", ring_blank(), vec![hole])
}

/// Stress: a notch whose top face is coplanar with the tube's end face.
fn tube_flush_cut() -> Node {
    let notch = boxed(
        "notch",
        [40.0, -5.0, BODY_LEN - 10.0],
        [55.0, 5.0, BODY_LEN],
    );
    difference("tube-flush-cut", body_tube(), vec![notch])
}

/// Stress: a rail button spool standing on the tube, sunk 1 mm into the
/// wall, as one solid.
fn button_on_tube() -> Node {
    let (ro, rn) = (BUTTON_R, BUTTON_NECK_R);
    let x0 = RO - BUTTON_SINK;
    let x1 = RO + BUTTON_FLANGE;
    let x2 = RO + BUTTON_H - BUTTON_FLANGE;
    let x3 = RO + BUTTON_H;
    // `[x, r]` about the spool's own axis, along +X at the station's height.
    let profile = polygon(&[
        [x0, 0.0],
        [x3, 0.0],
        [x3, ro],
        [x2, ro],
        [x2, rn],
        [x1, rn],
        [x1, ro],
        [x0, ro],
    ]);
    // A quarter turn about the spool's own axis puts its revolve seam along
    // the tube (+Z), where the reference file has it. With the seam
    // tangent to the tube instead, the same solid reads back 1.2e-8 smaller
    // than written, over R9.6's 1e-9: the spool here stands on the
    // extruded tube's surface, so the kernel joins the seam circle to the
    // cylinder along a tangent line. The product never builds that: it
    // sinks a base disc into the wall (`rw_solid::fuse`), and its own
    // body+button and body+lug merges read back within 1e-9 at every roll
    // and tolerance (tests/sweep.rs).
    let spool =
        revolve("button", profile).moved([[1., 0., 0., 0.], [0., 0., -1., 0.], [0., 1., 0., 0.]]);
    let spool = translate(spool, [0., 0., z_of(BUTTON_STATION)]);
    union(
        "button-on-tube",
        vec![body_tube(), rot_z(spool, BUTTON_ROLL_DEG)],
    )
}
