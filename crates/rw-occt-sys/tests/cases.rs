//! The ten reference solids of the STEP bar (feature `step`), built through
//! the shim from the printable kit's dimensions: six kit parts and three
//! stress cases plus the boattail. Each must be one valid, closed solid with
//! the reference volume, size and faces per surface type, write the same
//! STEP bytes twice, and read back as the same solid.
//!
//! `RW_STEP_CASES_OUT=<dir>` also writes `<dir>/<case>.step`, for an outside
//! STEP reader to judge. Every number here is a constant of this file.
#![cfg(feature = "step")]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::f64::consts::{PI, TAU};
use std::path::PathBuf;
use std::time::Instant;

use rw_occt_sys::{Census, Op, Profile, Result, Shape, StepOptions, XY, XZ, Z_AXIS};

// ---------------------------------------------------------------- the kit, mm

/// Body tube: outer radius, inner radius, length.
const RO: f64 = 49.0;
const RI: f64 = 47.0;
const BODY_LEN: f64 = 240.0;

/// Trapezoidal fin with a through-the-wall tab.
const FIN_ROOT: f64 = 100.0;
const FIN_TIP: f64 = 40.0;
const FIN_SPAN: f64 = 80.0;
const FIN_SWEEP: f64 = 50.0;
const FIN_T: f64 = 3.0;
const TAB_LEN: f64 = 60.0;
const TAB_H: f64 = 4.0;
const TAB_OFF: f64 = 20.0;
/// Station of the fin's root leading edge, from the tube's fore end.
const FIN_ROOT_LE: f64 = 130.0;
/// How far a fin's root runs into the tube wall in the merged solid.
const FUSE: f64 = 1.0;

/// Centering ring: outer radius, bore radius, thickness, and three vent
/// holes of radius 9 on a circle of radius 33, the first at 90 degrees.
const RING_RO: f64 = 47.0;
const RING_RI: f64 = 19.0;
const RING_T: f64 = 6.0;
const VENT_R: f64 = 9.0;
const VENT_CIRCLE_R: f64 = 33.0;
const VENTS: usize = 3;
const VENT_START_DEG: f64 = 90.0;

/// Tangent-ogive nose shell with a shoulder.
const NOSE_LEN: f64 = 180.0;
const NOSE_R: f64 = 49.0;
const NOSE_WALL: f64 = 2.5;
const SHOULDER_LEN: f64 = 40.0;
const SHOULDER_RO: f64 = 47.0;
const SHOULDER_WALL: f64 = 1.5;

/// Airfoil fin: thickness, and the NACA four-digit thickness polynomial.
const AIRFOIL_T: f64 = 6.0;
const NACA: [f64; 5] = [0.2969, -0.1260, -0.3516, 0.2843, -0.1015];

/// Conical boattail shell: length, fore and aft outer radius, radial wall.
const BOAT_LEN: f64 = 60.0;
const BOAT_FORE_R: f64 = 49.0;
const BOAT_AFT_R: f64 = 30.0;
const BOAT_WALL: f64 = 2.5;

/// Rail button spool: flange and neck radius, height, flange height, depth
/// sunk into the wall, station from the fore end, roll angle.
const BUTTON_R: f64 = 5.5;
const BUTTON_NECK_R: f64 = 3.0;
const BUTTON_H: f64 = 10.0;
const BUTTON_FLANGE: f64 = 2.5;
const BUTTON_SINK: f64 = 1.0;
const BUTTON_STATION: f64 = 200.0;
const BUTTON_ROLL_DEG: f64 = 60.0;

/// The time stamp every case writes, so two runs give the same bytes.
const TIMESTAMP: &str = "2026-01-01T00:00:00";

// ---------------------------------------------------------------- references

/// What a case must measure.
struct Reference {
    name: &'static str,
    /// Closed-form volume, mm^3.
    volume: f64,
    /// Allowed relative error against `volume`.
    volume_rel: f64,
    /// Bounding box in print placement.
    size: [f64; 3],
    /// Faces per surface type, as text. The bar asks for the reference
    /// file's types and no more faces of any type; this kernel version makes
    /// exactly the reference's, and the test holds it to that.
    faces: &'static str,
    /// Edges shared by more than two faces: 1 where a hole is tangent to
    /// the bore (F14), 0 everywhere else.
    nonmanifold_edges: u32,
    build: fn() -> Result<Shape>,
}

/// Volume of a case built from lines and arcs, against its closed form.
const EXACT: f64 = 1e-6;
/// The airfoil fin's volume, against the reference file's.
const SPLINE: f64 = 1e-4;
/// Size, mm; the airfoil's thickness is held to `SIZE_AIRFOIL_Z`.
const SIZE: f64 = 1e-3;
const SIZE_AIRFOIL_Z: f64 = 0.02;
/// Volume after a write and a read, against the volume before.
const ROUND_TRIP: f64 = 1e-9;

const CASES: [Reference; 10] = [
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

// ---------------------------------------------------------------- helpers

/// Aft end down: a station x from the fore end sits at z = length - x.
fn z_of(station: f64) -> f64 {
    BODY_LEN - station
}

/// The XY plane lifted to height `z`.
fn xy_at(z: f64) -> [f64; 9] {
    [0., 0., z, 1., 0., 0., 0., 1., 0.]
}

/// A tube along +Z as an extruded annulus.
fn tube(ro: f64, ri: f64, h: f64) -> Result<Shape> {
    let mut p = Profile::new(&XY)?;
    p.circle([0., 0.], ro)?;
    p.new_loop()?;
    p.circle([0., 0.], ri)?;
    p.extrude(h)
}

/// A solid cylinder along +Z from `z0`, as an extruded disc.
fn disc_prism(r: f64, h: f64, center: [f64; 2], z0: f64) -> Result<Shape> {
    let mut p = Profile::new(&xy_at(z0))?;
    p.circle(center, r)?;
    p.extrude(h)
}

/// The box between two corners, as an extruded rectangle.
fn boxed(a: [f64; 3], b: [f64; 3]) -> Result<Shape> {
    let mut p = Profile::new(&xy_at(a[2]))?;
    p.polygon(&[[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]])?;
    p.extrude(b[2] - a[2])
}

fn rot_z(shape: &Shape, deg: f64) -> Result<Shape> {
    shape.rotate_z(deg.to_radians())
}

/// Print placement: resting on z = 0, bounding box centred on the XY origin.
/// The offset is snapped to 1e-7 mm, which keeps the last-digit noise of the
/// bounding box out of the file.
fn place(shape: Shape) -> Result<Shape> {
    let b = shape.props(0.0)?;
    let snap = |v: f64| (v * 1e7).round() / 1e7;
    let off = [
        snap(-(b.min[0] + b.max[0]) / 2.0),
        snap(-(b.min[1] + b.max[1]) / 2.0),
        snap(-b.min[2]),
    ];
    if off.iter().all(|v| v.abs() < 1e-7) {
        return Ok(shape);
    }
    shape.translate(off)
}

/// Fin outline as (chord from the root leading edge, span from the root).
/// `root_drop` lowers the root edge on both sides of the tab.
fn fin_outline(root_drop: f64) -> Vec<[f64; 2]> {
    let mut pts = vec![[0.0, 0.0]];
    if root_drop > 0.0 {
        pts.push([0.0, -root_drop]);
    }
    pts.extend([
        [TAB_OFF, -root_drop],
        [TAB_OFF, -TAB_H],
        [TAB_OFF + TAB_LEN, -TAB_H],
        [TAB_OFF + TAB_LEN, -root_drop],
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

fn body_tube() -> Result<Shape> {
    tube(RO, RI, BODY_LEN)
}

/// The tube with three slots through its wall, one per fin tab.
fn body_with_tab_slots() -> Result<Shape> {
    let z0 = z_of(FIN_ROOT_LE + TAB_OFF + TAB_LEN);
    let cutter = boxed(
        [RO - TAB_H, -FIN_T / 2.0, z0],
        [RO + 1.0, FIN_T / 2.0, z0 + TAB_LEN],
    )?;
    let mut s = body_tube()?;
    for k in 0..3 {
        s = s.boolean(Op::Difference, &[&rot_z(&cutter, 120.0 * f64::from(k))?])?;
    }
    Ok(s)
}

/// One square-section fin and its tab as one solid, lying flat.
fn fin_with_tab() -> Result<Shape> {
    let mut p = Profile::new(&XY)?;
    p.polygon(&fin_outline(0.0))?;
    p.extrude(FIN_T)
}

fn ring_blank() -> Result<Shape> {
    tube(RING_RO, RING_RI, RING_T)
}

/// The ring with its vent holes, each cut by a cylinder that runs 1 mm past
/// both faces.
fn ring_with_vent_holes() -> Result<Shape> {
    let mut s = ring_blank()?;
    for k in 0..VENTS {
        let a = (VENT_START_DEG + 360.0 / VENTS as f64 * k as f64).to_radians();
        let center = [VENT_CIRCLE_R * a.cos(), VENT_CIRCLE_R * a.sin()];
        s = s.boolean(
            Op::Difference,
            &[&disc_prism(VENT_R, RING_T + 2.0, center, -1.0)?],
        )?;
    }
    Ok(s)
}

/// A fin standing on the tube: chord along -Z (leading edge up), span along
/// +X, thickness along Y.
fn fin_on_tube(root_drop: f64) -> Result<Shape> {
    let z_le = z_of(FIN_ROOT_LE);
    // u is the span and v the chord, so the sketch's normal is +Y.
    let mut p = Profile::new(&[RO, -FIN_T / 2.0, z_le, 1., 0., 0., 0., 0., -1.])?;
    let pts: Vec<[f64; 2]> = fin_outline(root_drop)
        .iter()
        .map(|&[chord, span]| [span, chord])
        .collect();
    p.polygon(&pts)?;
    p.extrude(FIN_T)
}

/// The tube and three fins through its wall as one solid.
fn fin_can_merged() -> Result<Shape> {
    let fin = fin_on_tube(FUSE)?;
    let mut s = body_tube()?;
    for k in 0..3 {
        s = s.boolean(Op::Union, &[&rot_z(&fin, 120.0 * f64::from(k))?])?;
    }
    Ok(s)
}

/// The ogive shell: both arcs share a centre in the base plane, so the wall
/// is 2.5 mm measured normal to the surface. Each arc is drawn from the tip
/// to the base (R9.4, F11). The shoulder tube is then fused on.
fn nose() -> Result<Shape> {
    let (r, l) = (NOSE_R, NOSE_LEN);
    let rho = (r * r + l * l) / (2.0 * r);
    let a = rho - r;
    let rho_i = rho - NOSE_WALL;
    let l_i = (rho_i * rho_i - a * a).sqrt();
    let zb = SHOULDER_LEN;
    let on_arc = |radius: f64, ang: f64| [r - rho + radius * ang.cos(), zb + radius * ang.sin()];
    let (ang_o, ang_i) = (l.atan2(a), l_i.atan2(a));
    let (base_o, tip_o) = ([r, zb], [0.0, zb + l]);
    let (base_i, tip_i) = ([r - NOSE_WALL, zb], [0.0, zb + l_i]);

    let mut p = Profile::new(&XZ)?;
    p.arc(tip_o, on_arc(rho, ang_o / 2.0), base_o)?;
    p.line(tip_o, tip_i)?;
    p.arc(tip_i, on_arc(rho_i, ang_i / 2.0), base_i)?;
    p.line(base_i, base_o)?;
    let shell = p.revolve(&Z_AXIS, TAU)?;
    let shoulder = tube(SHOULDER_RO, SHOULDER_RO - SHOULDER_WALL, SHOULDER_LEN)?;
    shell.boolean(Op::Union, &[&shoulder])
}

fn binomial(n: usize, k: usize) -> f64 {
    (0..k).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
}

/// An airfoil section in the plane y = `y`: upper curve, trailing-edge flat,
/// lower curve. With x = x_le + chord u^2 the half-thickness
/// 5 T (a0 u + a1 u^2 + a2 u^4 + a3 u^6 + a4 u^8) is a polynomial of degree 8
/// in u, so each side is an exact Bezier curve of degree 8.
fn airfoil_section(x_le: f64, chord: f64, y: f64) -> Result<Profile> {
    const N: usize = 8;
    let t = AIRFOIL_T;
    let [a0, a1, a2, a3, a4] = NACA;
    // Power-basis coefficients in u, then the Bernstein basis.
    let px = [x_le, 0.0, chord, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let pz = [
        0.0,
        5.0 * t * a0,
        5.0 * t * a1,
        0.0,
        5.0 * t * a2,
        0.0,
        5.0 * t * a3,
        0.0,
        5.0 * t * a4,
    ];
    let bernstein = |power: &[f64; N + 1]| -> Vec<f64> {
        (0..=N)
            .map(|j| {
                (0..=j)
                    .map(|i| binomial(j, i) / binomial(N, i) * power[i])
                    .sum()
            })
            .collect()
    };
    let (bx, bz) = (bernstein(&px), bernstein(&pz));
    let side = |sign: f64| -> Vec<[f64; 2]> { (0..=N).map(|j| [bx[j], sign * bz[j]]).collect() };
    let (upper, lower) = (side(1.0), side(-1.0));

    let mut p = Profile::new(&[0., y, 0., 1., 0., 0., 0., 0., 1.])?;
    p.bezier(&upper)?;
    p.line(upper[N], lower[N])?;
    p.bezier(&lower)?;
    Ok(p)
}

/// The airfoil fin: a ruled loft from the root section to the tip section.
fn fin_airfoil() -> Result<Shape> {
    let root = airfoil_section(0.0, FIN_ROOT, 0.0)?;
    let tip = airfoil_section(FIN_SWEEP, FIN_TIP, FIN_SPAN)?;
    Shape::loft(&[&root, &tip], true)
}

/// The boattail: a parallelogram revolved, standing on its larger end.
fn boattail() -> Result<Shape> {
    let (r1, r2, w, h) = (BOAT_FORE_R, BOAT_AFT_R, BOAT_WALL, BOAT_LEN);
    let mut p = Profile::new(&XZ)?;
    p.polygon(&[[r1, 0.0], [r2, h], [r2 - w, h], [r1 - w, 0.0]])?;
    p.revolve(&Z_AXIS, TAU)
}

/// Stress: a 14 mm hole centred 26 mm out, exactly tangent to the bore.
fn ring_tangent_hole() -> Result<Shape> {
    let hole = disc_prism(7.0, RING_T + 2.0, [26.0, 0.0], -1.0)?;
    ring_blank()?.boolean(Op::Difference, &[&hole])
}

/// Stress: a notch whose top face is coplanar with the tube's end face.
fn tube_flush_cut() -> Result<Shape> {
    let notch = boxed([40.0, -5.0, BODY_LEN - 10.0], [55.0, 5.0, BODY_LEN])?;
    body_tube()?.boolean(Op::Difference, &[&notch])
}

/// Stress: a rail button spool standing on the tube, sunk 1 mm into the
/// wall, as one solid.
fn button_on_tube() -> Result<Shape> {
    let z = z_of(BUTTON_STATION);
    let (ro, rn) = (BUTTON_R, BUTTON_NECK_R);
    let x0 = RO - BUTTON_SINK;
    let x1 = RO + BUTTON_FLANGE;
    let x2 = RO + BUTTON_H - BUTTON_FLANGE;
    let x3 = RO + BUTTON_H;
    let mut p = Profile::new(&XZ)?;
    p.polygon(&[
        [x0, z],
        [x3, z],
        [x3, z + ro],
        [x2, z + ro],
        [x2, z + rn],
        [x1, z + rn],
        [x1, z + ro],
        [x0, z + ro],
    ])?;
    let spool = p.revolve(&[0., 0., z, 1., 0., 0.], TAU)?;
    body_tube()?.boolean(Op::Union, &[&rot_z(&spool, BUTTON_ROLL_DEG)?])
}

// ---------------------------------------------------------------- checks

fn rel(got: f64, want: f64) -> f64 {
    ((got - want) / want).abs()
}

fn assert_one_closed_solid(what: &str, c: &Census, nonmanifold_edges: u32) {
    assert!(c.valid, "{what}: the kernel calls the shape invalid");
    assert_eq!(c.solids, 1, "{what}: solids");
    assert_eq!(c.shells, 1, "{what}: shells");
    assert!(c.closed, "{what}: the shell has a free boundary");
    assert_eq!(c.free_edges, 0, "{what}: free edges");
    assert_eq!(
        c.nonmanifold_edges, nonmanifold_edges,
        "{what}: edges shared by more than two faces"
    );
}

fn run(name: &str) {
    let case = CASES
        .iter()
        .find(|c| c.name == name)
        .expect("a case of that name");
    let started = Instant::now();
    let shape = (case.build)().and_then(place).expect("the case builds");
    let built_s = started.elapsed().as_secs_f64();

    let census = shape.census().expect("census");
    assert_one_closed_solid(name, &census, case.nonmanifold_edges);

    let got = census.surface_text();
    assert_eq!(got, case.faces, "{name}: faces per surface type");

    let props = shape.props(1e-9).expect("volume");
    assert!(
        rel(props.volume, case.volume) <= case.volume_rel,
        "{name}: volume {} against {} ({:e} relative, limit {:e})",
        props.volume,
        case.volume,
        rel(props.volume, case.volume),
        case.volume_rel
    );
    let size = props.size();
    for axis in 0..3 {
        let limit = if name == "fin-airfoil" && axis == 2 {
            SIZE_AIRFOIL_Z
        } else {
            SIZE
        };
        assert!(
            (size[axis] - case.size[axis]).abs() <= limit,
            "{name}: size {size:?} against {:?}",
            case.size
        );
    }
    assert!(
        props.min[2].abs() <= 1e-6,
        "{name}: rests on z = {}",
        props.min[2]
    );

    let options = StepOptions {
        name,
        product_name: name,
        timestamp: TIMESTAMP,
        ..StepOptions::default()
    };
    let bytes = shape.write_step(&options).expect("STEP bytes");
    let again = shape.write_step(&options).expect("STEP bytes again");
    assert!(bytes == again, "{name}: two writes differ");
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.starts_with("ISO-10303-21;"), "{name}: not a STEP file");
    assert!(
        text.contains("AUTOMOTIVE_DESIGN"),
        "{name}: not written as AP214"
    );
    assert!(
        text.contains(&format!("PRODUCT('{name}','{name}'")),
        "{name}: the product does not carry the case's name"
    );
    assert!(text.contains(TIMESTAMP), "{name}: time stamp not written");

    // The file must read back as the same solid (R9.6).
    let back = Shape::read_step(&bytes).expect("the file reads back");
    let back_census = back.census().expect("census after reading");
    assert_one_closed_solid(
        &format!("{name} read back"),
        &back_census,
        case.nonmanifold_edges,
    );
    let back_volume = back.props(1e-9).expect("volume after reading").volume;
    assert!(
        rel(back_volume, props.volume) <= ROUND_TRIP,
        "{name}: volume {back_volume} after reading, {} before ({:e} relative)",
        props.volume,
        rel(back_volume, props.volume)
    );

    if let Some(dir) = std::env::var_os("RW_STEP_CASES_OUT").filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("create RW_STEP_CASES_OUT");
        std::fs::write(dir.join(format!("{name}.step")), &bytes).expect("write the STEP file");
    }
    eprintln!(
        "case {name}: built in {built_s:.3} s, all checks in {:.3} s, volume {:.4} ({:.1e} relative, {:.1e} after reading back), faces {got}, {} bytes",
        started.elapsed().as_secs_f64(),
        props.volume,
        rel(props.volume, case.volume),
        rel(back_volume, props.volume),
        bytes.len()
    );
}

#[test]
fn body_with_tab_slots_case() {
    run("body-with-tab-slots");
}

#[test]
fn fin_with_tab_case() {
    run("fin-with-tab");
}

#[test]
fn ring_with_vent_holes_case() {
    run("ring-with-vent-holes");
}

#[test]
fn fin_can_merged_case() {
    run("fin-can-merged");
}

#[test]
fn nose_case() {
    run("nose");
}

#[test]
fn fin_airfoil_case() {
    run("fin-airfoil");
}

#[test]
fn boattail_case() {
    run("boattail");
}

#[test]
fn ring_tangent_hole_case() {
    run("ring-tangent-hole");
}

#[test]
fn tube_flush_cut_case() {
    run("tube-flush-cut");
}

#[test]
fn button_on_tube_case() {
    run("button-on-tube");
}

/// The closed forms behind four of the reference volumes, so the constants
/// above are not taken on trust alone. The references are rounded to four
/// decimals, hence the tolerance.
#[test]
fn reference_volumes_follow_from_the_dimensions() {
    const ROUNDED: f64 = 1e-8;
    let reference = |name: &str| CASES.iter().find(|c| c.name == name).expect("case").volume;
    let fin = ((FIN_ROOT + FIN_TIP) / 2.0 * FIN_SPAN + TAB_LEN * TAB_H) * FIN_T;
    assert!(rel(fin, reference("fin-with-tab")) < ROUNDED);
    let ring = PI * (RING_RO.powi(2) - RING_RI.powi(2) - VENTS as f64 * VENT_R.powi(2)) * RING_T;
    assert!(rel(ring, reference("ring-with-vent-holes")) < ROUNDED);
    let frustum = |r1: f64, r2: f64, h: f64| PI * h / 3.0 * (r1 * r1 + r1 * r2 + r2 * r2);
    let boat = frustum(BOAT_FORE_R, BOAT_AFT_R, BOAT_LEN)
        - frustum(BOAT_FORE_R - BOAT_WALL, BOAT_AFT_R - BOAT_WALL, BOAT_LEN);
    assert!(rel(boat, reference("boattail")) < ROUNDED);
    let [a0, a1, a2, a3, a4] = NACA;
    let k = a0 * 2.0 / 3.0 + a1 / 2.0 + a2 / 3.0 + a3 / 4.0 + a4 / 5.0;
    let airfoil = 10.0 * AIRFOIL_T * k * (FIN_ROOT + FIN_TIP) / 2.0 * FIN_SPAN;
    assert!(rel(airfoil, reference("fin-airfoil")) < ROUNDED);
}

/// R9.6: a C++ exception of any kind becomes an error value, and the kernel
/// keeps working afterwards.
#[test]
fn exceptions_stop_at_the_shim() {
    for kind in 0..3 {
        let err = rw_occt_sys::test_throw(kind).expect_err("the shim threw");
        assert!(!err.0.is_empty(), "kind {kind}: no message");
    }
    assert!(
        rw_occt_sys::test_throw(0)
            .expect_err("threw")
            .0
            .contains("deliberate")
    );

    // Failures of real operations: an arc through three points on a line, a
    // loop that does not close, and a file that is not STEP.
    let mut p = Profile::new(&XY).expect("profile");
    assert!(p.arc([0., 0.], [1., 0.], [2., 0.]).is_err());
    let mut open = Profile::new(&XY).expect("profile");
    open.line([0., 0.], [10., 0.]).expect("line");
    open.line([10., 0.], [10., 10.]).expect("line");
    assert!(open.extrude(1.0).is_err());
    assert!(Shape::read_step(b"not a STEP file").is_err());

    let census = tube(10.0, 8.0, 5.0)
        .and_then(|s| s.census())
        .expect("still works");
    assert!(census.valid && census.closed);
}

#[test]
fn links_the_pinned_kernel() {
    const { assert!(rw_occt_sys::LINKED) };
    let version = rw_occt_sys::occt_version();
    assert!(
        version.split('.').count() >= 3 && version.starts_with(|c: char| c.is_ascii_digit()),
        "version `{version}`"
    );
    eprintln!("OpenCascade {version}");
}
