//! The typed meridians of noses, transitions, tanks and rail buttons against
//! the display and mass geometry of the same parts, and against closed
//! forms. The kit parts are `fixtures/printable-kit`'s; the split noses are
//! `fixtures/case3`'s (a gap) and `fixtures/research-vehicle`'s (a joint of
//! no width). Lengths are SI.

mod common;

use std::f64::consts::PI;

use common::{close, comp, model};
use rw_geom::meridian::{Cavity, nose_meridian, tank_meridian, transition_meridian};
use rw_geom::mesh::meridian_polygon;
use rw_geom::sample::Refine;
use rw_geom::segments::{Contour2, Point2, Seg2};
use rw_geom::{ComponentGeometry, build, contours_supported};
use rw_model::{EndCap, EvalShape, EvalShoulder, NoseShape};
use serde_json::{Value, json};

/// Chord tolerance the export asks for by default: 0.01 mm.
const TOL: f64 = 1.0e-5;

const SHAPES: [(&str, NoseShape, f64); 9] = [
    ("conical", NoseShape::Conical, 0.0),
    ("ogive", NoseShape::Ogive, 1.0),
    ("ogive", NoseShape::Ogive, 0.6),
    ("ellipsoid", NoseShape::Ellipsoid, 0.0),
    ("parabolic", NoseShape::Parabolic, 1.0),
    ("parabolic", NoseShape::Parabolic, 0.5),
    ("power", NoseShape::Power, 0.5),
    ("power", NoseShape::Power, 0.75),
    ("haack", NoseShape::Haack, 0.0),
];

/// The contours of a part whose regions all close, with the model's
/// cavity ([`Cavity::Model`]).
fn component_contours(s: &EvalShape, tol: f64) -> Vec<Contour2> {
    rw_geom::component_contours(s, tol, Cavity::Model, 0.0).unwrap_or_else(|e| panic!("{e}"))
}

/// The same with the plain analytic offset ([`Cavity::Offset`]).
fn offset_contours(s: &EvalShape, tol: f64) -> Vec<Contour2> {
    rw_geom::component_contours(s, tol, Cavity::Offset, 0.0).unwrap_or_else(|e| panic!("{e}"))
}

fn shape(v: Value) -> EvalShape {
    serde_json::from_value(v).expect("shape")
}

fn kit_nose() -> Value {
    json!({
        "type": "nose_cone", "shape": "ogive", "shape_param": 1.0,
        "length": 0.18, "od": 0.098, "thickness": 0.0025,
        "shoulder": { "length": 0.04, "od": 0.094, "thickness": 0.0015, "capped": false }
    })
}

fn kit_boattail() -> Value {
    json!({
        "type": "transition", "shape": "conical", "shape_param": 0.0,
        "length": 0.06, "fore_od": 0.098, "aft_od": 0.06, "thickness": 0.0025
    })
}

/// `fixtures/case3`'s nose: the shell's inner radius at the base is 25.5 mm
/// and the shoulder's outer radius 24 mm.
fn case3_nose() -> Value {
    json!({
        "type": "nose_cone", "shape": "ellipsoid", "shape_param": 0.0,
        "length": 0.1, "od": 0.055, "thickness": 0.002,
        "shoulder": { "length": 0.035, "od": 0.048, "thickness": 0.002, "capped": true }
    })
}

/// `fixtures/research-vehicle`'s nose (and `templates/sample`'s): both the
/// shell's inner radius at the base and the shoulder's outer radius are
/// 26.4 mm.
fn research_nose() -> Value {
    json!({
        "type": "nose_cone", "shape": "ogive", "shape_param": 1.0,
        "length": 0.15, "od": 0.054, "thickness": 0.0006,
        "shoulder": { "length": 0.03, "od": 0.0528, "thickness": 0.0006, "capped": false }
    })
}

/// The display and mass geometry of one component placed at `x_fore`.
fn display(v: &Value, x_fore: f64) -> ComponentGeometry {
    let len = v["length"].as_f64().expect("length");
    let m = model(
        vec![comp("part", None, x_fore, x_fore + len, v.clone())],
        0.098,
    );
    build(&m).components.remove(0)
}

fn path(c: &Contour2) -> (Point2, &[Seg2]) {
    match c {
        Contour2::Path { start, segs } => (*start, segs),
        Contour2::Circle { .. } => panic!("not a path"),
    }
}

/// Start and sweep angle of an arc from `from` to `to`.
fn arc_angles(from: Point2, to: Point2, center: Point2, ccw: bool) -> (f64, f64) {
    let a0 = (from[1] - center[1]).atan2(from[0] - center[0]);
    let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
    let mut sweep = a1 - a0;
    if ccw && sweep <= 0.0 {
        sweep += 2.0 * PI;
    }
    if !ccw && sweep >= 0.0 {
        sweep -= 2.0 * PI;
    }
    (a0, sweep)
}

/// The contour as a polygon: corners, the points of sampled segments, and
/// each arc in `arc_steps` equal steps.
fn polygon(c: &Contour2, arc_steps: usize) -> Vec<Point2> {
    let (start, segs) = path(c);
    let mut p = vec![start];
    let mut at = start;
    for seg in segs {
        match seg {
            Seg2::Line { to } => p.push(*to),
            Seg2::Arc {
                to,
                center,
                radius,
                ccw,
            } => {
                let (a0, sweep) = arc_angles(at, *to, *center, *ccw);
                for k in 1..arc_steps {
                    let a = a0 + sweep * k as f64 / arc_steps as f64;
                    p.push([center[0] + radius * a.cos(), center[1] + radius * a.sin()]);
                }
                p.push(*to);
            }
            Seg2::Sampled { points, .. } => p.extend(points.iter().skip(1)),
        }
        at = *p.last().unwrap();
    }
    assert_eq!(p.pop(), Some(start), "closed");
    p
}

/// Volume swept by a counter-clockwise polygon in `(x, r)` turned once about
/// the x axis (Green's theorem on `V = 2 pi * integral of r dA`).
fn revolved_volume(p: &[Point2]) -> f64 {
    let n = p.len();
    -PI / 3.0
        * (0..n)
            .map(|i| {
                let (a, b) = (p[i], p[(i + 1) % n]);
                (b[0] - a[0]) * (a[1] * a[1] + a[1] * b[1] + b[1] * b[1])
            })
            .sum::<f64>()
}

/// Surface area swept by the polygon's edges (each a cone frustum).
fn revolved_area(p: &[Point2]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            PI * (a[1] + b[1]) * (b[0] - a[0]).hypot(b[1] - a[1])
        })
        .sum()
}

fn volume(c: &Contour2) -> f64 {
    revolved_volume(&polygon(c, 20_000))
}

fn area(c: &Contour2) -> f64 {
    revolved_area(&polygon(c, 20_000))
}

fn to_chord(p: Point2, a: Point2, b: Point2) -> f64 {
    let (ux, uy) = (b[0] - a[0], b[1] - a[1]);
    let uu = ux * ux + uy * uy;
    let s = if uu > 0.0 {
        (((p[0] - a[0]) * ux + (p[1] - a[1]) * uy) / uu).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - s * ux).hypot(p[1] - a[1] - s * uy)
}

/// Distance from `p` to the contour's boundary: exact for lines and arcs,
/// to the polyline through the points of a sampled segment.
fn boundary_distance(c: &Contour2, p: Point2) -> f64 {
    let (start, segs) = path(c);
    let mut at = start;
    let mut best = f64::MAX;
    for seg in segs {
        let d = match seg {
            Seg2::Line { to } => to_chord(p, at, *to),
            Seg2::Arc {
                to,
                center,
                radius,
                ccw,
            } => {
                let (a0, sweep) = arc_angles(at, *to, *center, *ccw);
                let mut turn = (p[1] - center[1]).atan2(p[0] - center[0]) - a0;
                if *ccw && turn < 0.0 {
                    turn += 2.0 * PI;
                }
                if !ccw && turn > 0.0 {
                    turn -= 2.0 * PI;
                }
                if turn.abs() <= sweep.abs() {
                    ((p[0] - center[0]).hypot(p[1] - center[1]) - radius).abs()
                } else {
                    to_chord(p, at, at).min(to_chord(p, *to, *to))
                }
            }
            Seg2::Sampled { points, .. } => points
                .windows(2)
                .map(|w| to_chord(p, w[0], w[1]))
                .fold(f64::MAX, f64::min),
        };
        best = best.min(d);
        at = seg.end().unwrap();
    }
    best
}

fn kinds(c: &Contour2) -> String {
    path(c)
        .1
        .iter()
        .map(|s| match s {
            Seg2::Line { .. } => 'L',
            Seg2::Arc { .. } => 'A',
            Seg2::Sampled { .. } => 'S',
        })
        .collect()
}

/// Every contour is a valid closed path, counter-clockwise, on or above the
/// axis.
fn check_all(contours: &[Contour2], what: &str) {
    for c in contours {
        assert_eq!(c.validate(1.0e-9), Ok(()), "{what}");
        let p = polygon(c, 64);
        assert!(revolved_volume(&p) > 0.0, "{what}: counter-clockwise");
        assert!(p.iter().all(|q| q[1] >= 0.0), "{what}: under the axis");
    }
}

fn nose(shape: &str, param: f64, thickness: f64, shoulder: Value) -> Value {
    json!({
        "type": "nose_cone", "shape": shape, "shape_param": param,
        "length": 0.18, "od": 0.098, "thickness": thickness, "shoulder": shoulder
    })
}

fn transition(shape: &str, param: f64, fore_od: f64, aft_od: f64, shoulders: bool) -> Value {
    let mut v = json!({
        "type": "transition", "shape": shape, "shape_param": param,
        "length": 0.06, "fore_od": fore_od, "aft_od": aft_od, "thickness": 0.0025
    });
    if shoulders {
        v["fore_shoulder"] =
            json!({ "length": 0.03, "od": fore_od - 0.004, "thickness": 0.002, "capped": false });
        v["aft_shoulder"] =
            json!({ "length": 0.02, "od": aft_od - 0.004, "thickness": 0.002, "capped": true });
    }
    v
}

/// The typed meridian with every curve sampled at the display's stations.
fn at_display_stations(v: &Value) -> Vec<Contour2> {
    let fixed = Refine::Count(40);
    match shape(v.clone()) {
        EvalShape::NoseCone {
            shape,
            shape_param,
            length,
            od,
            thickness,
            shoulder,
        } => nose_meridian(
            shape,
            shape_param,
            length,
            od,
            thickness,
            shoulder.as_ref(),
            fixed,
            Cavity::Model,
            0.0,
        )
        .expect("closes"),
        EvalShape::Transition {
            shape,
            shape_param,
            length,
            fore_od,
            aft_od,
            thickness,
            fore_shoulder,
            aft_shoulder,
        } => transition_meridian(
            shape,
            shape_param,
            length,
            fore_od,
            aft_od,
            thickness,
            fore_shoulder.as_ref(),
            aft_shoulder.as_ref(),
            fixed,
            Cavity::Model,
            0.0,
        )
        .expect("closes"),
        EvalShape::Tank {
            length,
            od,
            wall,
            end_cap,
            ..
        } => tank_meridian(length, od, wall, end_cap, fixed).expect("closes"),
        other => panic!("{other:?}"),
    }
}

fn tank(end_cap: &str, length: f64, wall: f64) -> Value {
    json!({
        "type": "tank", "length": length, "od": 0.1, "wall": wall, "end_cap": end_cap,
        "volume": 0.0, "propellant_mass": 0.0
    })
}

#[test]
fn typed_outer_wall_matches_meridian_polygon() {
    // Sampled at the display's 40 segments, the typed outer wall passes
    // through every vertex of the display's outer wall to 1e-9 m: the same
    // stations, the same radii (deterministic math against the platform's),
    // the same steps to the shoulders.
    let mut parts: Vec<(String, Value)> = Vec::new();
    for (name, _, param) in SHAPES {
        let sh = json!({ "length": 0.04, "od": 0.094, "thickness": 0.0015, "capped": false });
        parts.push((
            format!("{name} {param} nose"),
            nose(name, param, 0.0025, sh),
        ));
        parts.push((
            format!("{name} {param} solid nose"),
            nose(name, param, 0.0, Value::Null),
        ));
        for (fore, aft) in [(0.098, 0.06), (0.06, 0.098)] {
            parts.push((
                format!("{name} {param} transition {fore} to {aft}"),
                transition(name, param, fore, aft, true),
            ));
        }
    }
    parts.push((
        "blunt power nose".into(),
        nose("power", 0.0, 0.0025, Value::Null),
    ));
    parts.push(("kit nose".into(), kit_nose()));
    parts.push(("kit boattail".into(), kit_boattail()));
    parts.push(("case3 nose".into(), case3_nose()));
    parts.push(("research nose".into(), research_nose()));
    for cap in ["flat", "hemispherical", "ellipsoidal"] {
        parts.push((format!("{cap} tank"), tank(cap, 0.5, 0.005)));
        parts.push((format!("short {cap} tank"), tank(cap, 0.08, 0.005)));
    }
    let mut checked = 0;
    for (what, v) in &parts {
        let x_fore = 0.25;
        let g = display(v, x_fore);
        let poly = meridian_polygon(&g.outer, &g.inner);
        // The polygon begins with the outer wall, fore to aft.
        assert_eq!(
            poly[..g.outer.len().min(poly.len())],
            g.outer[..g.outer.len().min(poly.len())]
        );
        let typed = at_display_stations(v);
        assert!(!typed.is_empty(), "{what}");
        check_all(&typed, what);
        for q in &g.outer {
            let p = [q.x - x_fore, q.r];
            let d = typed
                .iter()
                .map(|c| boundary_distance(c, p))
                .fold(f64::MAX, f64::min);
            assert!(
                d <= 1.0e-9,
                "{what}: display vertex {p:?} is {d} m off the typed wall"
            );
            checked += 1;
        }
        // And the wall refined to a tolerance stays within it of the
        // display's vertices, which are on the true curve.
        let refined = component_contours(&shape(v.clone()), TOL);
        check_all(&refined, what);
        for q in &g.outer {
            let p = [q.x - x_fore, q.r];
            let d = refined
                .iter()
                .map(|c| boundary_distance(c, p))
                .fold(f64::MAX, f64::min);
            assert!(
                d <= 0.5 * TOL,
                "{what}: display vertex {p:?} is {d} m off at {TOL}"
            );
        }
    }
    assert!(checked > 1500, "{checked} vertices compared");
}

#[test]
fn typed_cavity_within_r3_4() {
    // R3.4: the exported volume is within 2 x tolerance x surface area of
    // the model's. Both cavities are the wall's offset held at its radius
    // where it stops short of an end plane; the model's offsets a polyline
    // of the wall, so the two differ a little on a curved wall.
    let measure = |what: &str, v: &Value| -> (f64, f64, f64) {
        let contours = component_contours(&shape(v.clone()), TOL);
        check_all(&contours, what);
        let typed: f64 = contours.iter().map(volume).sum();
        let surface: f64 = contours.iter().map(area).sum();
        let model = display(v, 0.0).volume;
        let bound = 2.0 * TOL * surface;
        println!(
            "{what}: typed {:.4} mm^3, model {:.4} mm^3, difference {:+.4} mm^3, bound {:.2} mm^3",
            typed * 1.0e9,
            model * 1.0e9,
            (typed - model) * 1.0e9,
            bound * 1.0e9
        );
        assert!(
            (typed - model).abs() <= bound,
            "{what}: {typed} vs {model}, bound {bound}"
        );
        (typed * 1.0e9, model * 1.0e9, bound * 1.0e9)
    };

    // The kit nose against its closed form (the gold part's): the ogive
    // between two concentric arcs plus the shoulder tube, 110,002.41 mm^3.
    let (typed, model_mm3, _) = measure("kit nose", &kit_nose());
    let (r, l, t) = (49.0_f64, 180.0_f64, 2.5_f64);
    let rho = (r * r + l * l) / (2.0 * r);
    let a = rho - r;
    let ogive = |p: f64, h: f64| {
        PI * ((p * p + a * a) * h
            - h.powi(3) / 3.0
            - a * (h * (p * p - h * h).sqrt() + p * p * (h / p).asin()))
    };
    let rho_i = rho - t;
    let l_i = (rho_i * rho_i - a * a).sqrt();
    let closed = ogive(rho, l) - ogive(rho_i, l_i) + PI * (47.0 * 47.0 - 45.5 * 45.5) * 40.0;
    assert!((closed - 110_002.410_9).abs() < 1.0e-3, "{closed}");
    assert!(
        (typed - closed).abs() < 1.0e-3,
        "kit nose: {typed} vs {closed}"
    );
    // The model's own cavity (a polyline offset) is within a few mm^3.
    assert!(
        (typed - model_mm3).abs() < 5.0,
        "kit nose: {typed} vs {model_mm3}"
    );

    // The kit boattail: a frustum less the model's cavity, which is the
    // frustum 2.5 mm inside it along the normal (2.5 sqrt(60^2 + 19^2) / 60
    // = 2.6224 mm across the axis) up to where the wall's aft end moved
    // along the normal lies, 2.5 x 19 / h = 0.755 mm before the aft plane,
    // and that radius held over the last 0.755 mm.
    let (typed, model_mm3, _) = measure("kit boattail", &kit_boattail());
    let frustum = |r0: f64, r1: f64, h: f64| PI * h / 3.0 * (r0 * r0 + r0 * r1 + r1 * r1);
    let h = (60.0_f64 * 60.0 + 19.0 * 19.0).sqrt();
    let drop = 2.5 * h / 60.0;
    let (short, r_end) = (2.5 * 19.0 / h, 30.0 - 2.5 * 60.0 / h);
    let closed = frustum(49.0, 30.0, 60.0)
        - frustum(49.0 - drop, r_end, 60.0 - short)
        - PI * r_end * r_end * short;
    assert!(
        (typed - closed).abs() < 1.0e-6,
        "kit boattail: {typed} vs {closed}"
    );
    assert!(
        (typed - model_mm3).abs() < 1.0e-3,
        "kit boattail: {typed} vs the model's {model_mm3}"
    );

    // The split noses, summed over their parts.
    measure("case3 nose", &case3_nose());
    measure("research nose", &research_nose());

    // Every shape as a hollow nose with the kit's shoulder, and as a solid.
    for (name, _, param) in SHAPES {
        let sh = json!({ "length": 0.04, "od": 0.094, "thickness": 0.0015, "capped": false });
        measure(
            &format!("{name} {param} shell"),
            &nose(name, param, 0.0025, sh),
        );
        measure(
            &format!("{name} {param} solid"),
            &nose(name, param, 0.0, Value::Null),
        );
    }
    // Tanks keep the model's own cavity.
    for cap in ["flat", "hemispherical", "ellipsoidal"] {
        measure(&format!("{cap} tank"), &tank(cap, 0.5, 0.005));
    }
}

#[test]
fn ogive_is_one_arc() {
    let contours = component_contours(&shape(kit_nose()), TOL);
    assert_eq!(contours.len(), 1, "one connected region");
    let c = &contours[0];
    assert_eq!(c.validate(1.0e-12), Ok(()));
    // Tip, axis, inner arc, inner step, shoulder bore, shoulder aft face,
    // shoulder wall, base step, outer arc: 3 planes, 2 cylinders and 2
    // surfaces of revolution when turned about the axis (the gold part's
    // faces), and the axis segment that turns to nothing.
    assert_eq!(kinds(c), "LALLLLLA");
    let (start, segs) = path(c);
    assert_eq!(start, [0.0, 0.0], "starts at the tip");
    let ends: Vec<Point2> = segs.iter().map(|s| s.end().unwrap()).collect();
    let (r, l) = (0.049_f64, 0.18_f64);
    let rho = (r * r + l * l) / (2.0 * r);
    let l_i = ((rho - 0.0025).powi(2) - (rho - r).powi(2)).sqrt();
    let want = [
        [l - l_i, 0.0],
        [l, 0.0465],
        [l, 0.0455],
        [l + 0.04, 0.0455],
        [l + 0.04, 0.047],
        [l, 0.047],
        [l, 0.049],
        [0.0, 0.0],
    ];
    for (got, want) in ends.iter().zip(want) {
        assert!(
            (got[0] - want[0]).abs() < 1.0e-12 && (got[1] - want[1]).abs() < 1.0e-12,
            "{got:?} vs {want:?}"
        );
    }
    // Stated dimensions are exact where they are stated.
    assert_eq!(ends[2], [0.18, 0.047 - 0.0015]);
    assert_eq!(ends[3], [0.18 + 0.04, 0.047 - 0.0015]);
    assert_eq!(ends[4], [0.18 + 0.04, 0.047]);
    assert_eq!(ends[5], [0.18, 0.047]);
    assert_eq!(ends[6], [0.18, 0.049]);
    // The outer wall: one arc of the tangent ogive's circle, radius
    // (R^2 + L^2) / (2 R) = 355.112 mm, centred in the base plane.
    let Seg2::Arc {
        to,
        center,
        radius,
        ccw,
    } = &segs[7]
    else {
        panic!("the outer wall is not an arc");
    };
    assert_eq!(*to, [0.0, 0.0]);
    assert!((radius - rho).abs() < 1.0e-15 && (radius - 0.355_112_244_898).abs() < 1.0e-12);
    assert_eq!(center[0], 0.18);
    assert!((center[1] + (rho - r)).abs() < 1.0e-15);
    // Base to tip over the top of the circle.
    assert!(*ccw);
    // A secant ogive is one arc too, centred aft of the base.
    let secant = component_contours(&shape(nose("ogive", 0.6, 0.0, Value::Null)), TOL);
    assert_eq!(kinds(&secant[0]), "LLA");
    let Seg2::Arc { center, .. } = &path(&secant[0]).1[2] else {
        panic!("not an arc");
    };
    assert!((center[0] - 0.18 / 0.6).abs() < 1.0e-15);
    // And nothing is sampled: the tolerance does not change the answer.
    assert_eq!(component_contours(&shape(kit_nose()), 1.0e-3), contours);
}

#[test]
fn ogive_cavity_is_concentric_arc() {
    let contours = component_contours(&shape(kit_nose()), TOL);
    let segs = path(&contours[0]).1;
    let (
        Seg2::Arc {
            to: inner_to,
            center: inner_c,
            radius: inner_r,
            ccw: inner_ccw,
        },
        Seg2::Arc {
            center: outer_c,
            radius: outer_r,
            ..
        },
    ) = (&segs[1], &segs[7])
    else {
        panic!("inner and outer walls are not arcs");
    };
    // The same centre, the radius smaller by the wall: 2.5 mm along every
    // normal, never a polyline offset.
    assert_eq!(inner_c, outer_c);
    assert_eq!(*inner_r, outer_r - 0.0025);
    assert!(!inner_ccw, "tip to base over the top of the circle");
    // It meets the base plane at 49 - 2.5 = 46.5 mm and the axis 4.984 mm
    // behind the tip, where the gold part's inner arc does.
    assert!((inner_to[0] - 0.18).abs() < 1.0e-15 && (inner_to[1] - 0.0465).abs() < 1.0e-12);
    let tip = segs[0].end().unwrap();
    assert_eq!(tip[1], 0.0);
    assert!((tip[0] - 0.004_983_7).abs() < 1.0e-7, "{tip:?}");
    let on = |p: Point2| ((p[0] - inner_c[0]).hypot(p[1] - inner_c[1]) - inner_r).abs();
    assert!(on(tip) < 1.0e-12 && on(*inner_to) < 1.0e-12);
    // An ogive transition that narrows aft: its cavity is one concentric arc
    // from the fore plane to where the wall's aft end drawn in lies, then,
    // as the model holds it, that radius to the aft plane.
    let v = transition("ogive", 1.0, 0.098, 0.06, false);
    let c = &component_contours(&shape(v), TOL)[0];
    assert_eq!(kinds(c), "ALLAL");
    let segs = path(c).1;
    let (
        Seg2::Arc {
            center: c0,
            radius: r0,
            ..
        },
        Seg2::Arc {
            center: c1,
            radius: r1,
            ..
        },
    ) = (&segs[0], &segs[3])
    else {
        panic!("not arcs");
    };
    assert_eq!(c0, c1);
    assert!((r1 - r0 - 0.0025).abs() < 1.0e-15);
    assert_eq!(path(c).0[0], 0.0);
    let held = segs[0].end().unwrap();
    assert!(held[0] < 0.06);
    assert_eq!(segs[1].end().unwrap(), [0.06, held[1]]);
}

#[test]
fn kit_boattail_offset_is_four_lines() {
    // Plan deviation 34, the form the export takes for the kit boattail:
    // two cones and two planes when turned about the axis, the cavity one
    // line from end plane to end plane.
    let contours = offset_contours(&shape(kit_boattail()), TOL);
    assert_eq!(contours.len(), 1);
    let c = &contours[0];
    assert_eq!(kinds(c), "LLLL");
    let drop = 0.0025 * (0.06_f64 * 0.06 + 0.019 * 0.019).sqrt() / 0.06;
    let (start, segs) = path(c);
    let mut corners = vec![start];
    corners.extend(segs.iter().map(|s| s.end().unwrap()));
    let want = [
        [0.0, 0.049 - drop],
        [0.06, 0.03 - drop],
        [0.06, 0.03],
        [0.0, 0.049],
        [0.0, 0.049 - drop],
    ];
    for (got, want) in corners.iter().zip(want) {
        assert!(
            (got[0] - want[0]).abs() < 1.0e-15 && (got[1] - want[1]).abs() < 1.0e-15,
            "{got:?} vs {want:?}"
        );
    }
    assert_eq!(corners[2], [0.06, 0.03]);
    assert_eq!(corners[3], [0.0, 0.049]);
    // The model holds the cavity's radius over the last 0.755 mm of the aft
    // end, so the offset part is larger by that sliver (about 15.6 mm^3),
    // inside R3.4's bound even at the finest tolerance (0.001 mm).
    let typed = volume(c) * 1.0e9;
    let model = display(&kit_boattail(), 0.0).volume * 1.0e9;
    let sliver = typed - model;
    assert!(sliver > 14.0 && sliver < 17.0, "sliver {sliver} mm^3");
    assert!(
        sliver < 2.0 * 0.001 * area(c) * 1.0e6,
        "sliver {sliver} mm^3"
    );
    // The same part widening aft is its mirror image.
    let widening = json!({
        "type": "transition", "shape": "conical", "shape_param": 0.0,
        "length": 0.06, "fore_od": 0.06, "aft_od": 0.098, "thickness": 0.0025
    });
    let w = &offset_contours(&shape(widening), TOL)[0];
    assert_eq!(kinds(w), "LLLL");
    assert!(close(volume(w), volume(c), 1.0e-12));
    // An ogive transition that narrows aft: one concentric arc from end
    // plane to end plane.
    let v = transition("ogive", 1.0, 0.098, 0.06, false);
    let c = &offset_contours(&shape(v), TOL)[0];
    assert_eq!(kinds(c), "ALAL");
}

#[test]
fn kit_boattail_is_five_lines() {
    // Two cones, the short bore the model holds at the aft end, and two
    // planes when turned about the axis.
    let contours = component_contours(&shape(kit_boattail()), TOL);
    assert_eq!(contours.len(), 1);
    let c = &contours[0];
    assert_eq!(kinds(c), "LLLLL");
    let h = (0.06_f64 * 0.06 + 0.019 * 0.019).sqrt();
    let drop = 0.0025 * h / 0.06;
    // The model's cavity: the parallel line to where the wall's aft end
    // moved along the normal lies, then that radius held to the aft plane.
    let aft = [0.06 - 0.0025 * 0.019 / h, 0.03 - 0.0025 * 0.06 / h];
    let (start, segs) = path(c);
    let mut corners = vec![start];
    corners.extend(segs.iter().map(|s| s.end().unwrap()));
    let want = [
        [0.0, 0.049 - drop],
        aft,
        [0.06, aft[1]],
        [0.06, 0.03],
        [0.0, 0.049],
        [0.0, 0.049 - drop],
    ];
    for (got, want) in corners.iter().zip(want) {
        assert!(
            (got[0] - want[0]).abs() < 1.0e-15 && (got[1] - want[1]).abs() < 1.0e-15,
            "{got:?} vs {want:?}"
        );
    }
    assert_eq!(corners[3], [0.06, 0.03]);
    assert_eq!(corners[4], [0.0, 0.049]);
    // The same part widening aft is its mirror image.
    let widening = json!({
        "type": "transition", "shape": "conical", "shape_param": 0.0,
        "length": 0.06, "fore_od": 0.06, "aft_od": 0.098, "thickness": 0.0025
    });
    let w = &component_contours(&shape(widening), TOL)[0];
    assert_eq!(kinds(w), "LLLLL");
    assert!(close(volume(w), volume(c), 1.0e-12));
}

#[test]
fn pinched_nose_splits_in_two() {
    // The shell's inner edge and the shoulder's outer edge are the same
    // 26.4 mm circle: a joint of no width, so two regions, fore to aft.
    let contours = component_contours(&shape(research_nose()), TOL);
    assert_eq!(contours.len(), 2);
    check_all(&contours, "research nose");
    assert_eq!(
        kinds(&contours[0]),
        "LALA",
        "the shell: axis, inner arc, base, outer arc"
    );
    assert_eq!(kinds(&contours[1]), "LLLL", "the shoulder tube");
    let shell = path(&contours[0]).1;
    let base_inner = shell[1].end().unwrap();
    assert!((base_inner[0] - 0.15).abs() < 1.0e-15);
    assert!((base_inner[1] - 0.0264).abs() < 1.0e-12, "{base_inner:?}");
    assert_eq!(shell[2].end().unwrap(), [0.15, 0.027]);
    let mut tube = vec![path(&contours[1]).0];
    tube.extend(path(&contours[1]).1.iter().map(|s| s.end().unwrap()));
    assert_eq!(
        tube,
        vec![
            [0.15, 0.0264 - 0.0006],
            [0.15 + 0.03, 0.0264 - 0.0006],
            [0.15 + 0.03, 0.0264],
            [0.15, 0.0264],
            [0.15, 0.0264 - 0.0006],
        ]
    );
    // The two touch at one point of the section and share no length of it.
    assert!((tube[3][1] - base_inner[1]).abs() < 1.0e-12);
    // A shoulder a hair wider overlaps the wall and makes one region.
    let mut wider = research_nose();
    wider["shoulder"]["od"] = json!(0.0528 + 4.0e-9);
    assert_eq!(component_contours(&shape(wider), TOL).len(), 1);
    // The parts sum to the model's volume.
    let typed: f64 = contours.iter().map(volume).sum();
    let model = display(&research_nose(), 0.0).volume;
    assert!((typed - model).abs() <= 2.0 * TOL * contours.iter().map(area).sum::<f64>());
}

#[test]
fn gapped_nose_splits_in_two() {
    // `fixtures/case3`: the shell ends at 25.5 mm inside and the shoulder is
    // 24 mm outside, so 1.5 mm of nothing lies between them.
    let contours = component_contours(&shape(case3_nose()), TOL);
    assert_eq!(contours.len(), 2);
    check_all(&contours, "case3 nose");
    assert_eq!(
        kinds(&contours[0]),
        "LSLS",
        "the shell: axis, inner wall, base, outer wall"
    );
    assert_eq!(kinds(&contours[1]), "LLLLLL", "the capped shoulder");
    let shell = path(&contours[0]).1;
    let base_inner = shell[1].end().unwrap();
    assert_eq!(base_inner[0], 0.1);
    assert!((base_inner[1] - 0.0255).abs() < 1.0e-9, "{base_inner:?}");
    assert_eq!(shell[2].end().unwrap(), [0.1, 0.0275]);
    let mut cup = vec![path(&contours[1]).0];
    cup.extend(path(&contours[1]).1.iter().map(|s| s.end().unwrap()));
    assert_eq!(
        cup,
        vec![
            [0.1, 0.024 - 0.002],
            [0.1 + 0.035 - 0.002, 0.024 - 0.002],
            [0.1 + 0.035 - 0.002, 0.0],
            [0.1 + 0.035, 0.0],
            [0.1 + 0.035, 0.024],
            [0.1, 0.024],
            [0.1, 0.024 - 0.002],
        ]
    );
    // The shell's sampled walls hold the tolerance they were asked for.
    for seg in shell {
        if let Seg2::Sampled {
            points,
            params,
            max_dev,
        } = seg
        {
            assert!(*max_dev <= 0.5 * TOL, "{max_dev}");
            assert!(points.len() > 20 && points.len() == params.len());
        }
    }
}

#[test]
fn sampled_walls_lie_on_the_curve_and_follow_the_tolerance() {
    for (name, kind, param) in SHAPES {
        let v = nose(name, param, 0.0, Value::Null);
        let mut counts = Vec::new();
        for tol in [1.0e-4, 1.0e-5, 1.0e-6] {
            let contours = component_contours(&shape(v.clone()), tol);
            assert_eq!(contours.len(), 1, "{name}");
            let wall = path(&contours[0]).1.last().unwrap();
            let Seg2::Sampled {
                points, max_dev, ..
            } = wall
            else {
                assert!(
                    matches!(kind, NoseShape::Conical | NoseShape::Ogive),
                    "{name}: only the cone and the ogive are typed exactly"
                );
                continue;
            };
            assert!(*max_dev <= 0.5 * tol, "{name} at {tol}: {max_dev}");
            // Inscribed: every sample is the display's own radius there.
            for p in points {
                let r = rw_geom::nose::shape_radius(kind, param, 0.18, 0.049, p[0]);
                assert!((p[1] - r).abs() < 1.0e-12, "{name} at {p:?}: {r}");
            }
            // Base to tip, both stated exactly.
            assert_eq!(points[0], [0.18, 0.049]);
            assert_eq!(*points.last().unwrap(), [0.0, 0.0]);
            counts.push(points.len());
        }
        if let [coarse, _, fine] = counts[..] {
            assert!(fine > 3 * coarse, "{name}: {counts:?}");
        }
    }
}

#[test]
fn sampled_cavity_is_the_wall_thickness_inside() {
    // Every point of a sampled cavity wall is the wall thickness from the
    // outer wall, along a normal: the nearest outer point is that far away.
    let t = 0.0025;
    for (name, kind, param) in SHAPES {
        if matches!(kind, NoseShape::Conical | NoseShape::Ogive) {
            continue;
        }
        let contours = component_contours(&shape(nose(name, param, t, Value::Null)), TOL);
        assert_eq!(contours.len(), 1, "{name}");
        let c = &contours[0];
        assert_eq!(kinds(c), "LSLS", "{name} {param}");
        let (start, segs) = path(c);
        assert_eq!(start, [0.0, 0.0]);
        let Seg2::Sampled { points, .. } = &segs[1] else {
            panic!("{name}: the cavity is not sampled");
        };
        // A dense outer wall to measure against.
        let outer: Vec<Point2> = (0..=20_000)
            .map(|k| {
                let u = f64::from(k) / 20_000.0;
                let x = 0.18 * u * u;
                [x, rw_geom::nose::shape_radius(kind, param, 0.18, 0.049, x)]
            })
            .collect();
        assert_eq!(points[0][1], 0.0, "{name}: the cavity starts on the axis");
        assert_eq!(
            points.last().unwrap()[0],
            0.18,
            "{name}: and ends in the base plane"
        );
        for p in &points[1..points.len() - 1] {
            let d = outer
                .windows(2)
                .map(|w| to_chord(*p, w[0], w[1]))
                .fold(f64::MAX, f64::min);
            assert!((d - t).abs() < 2.0e-7, "{name} {param} at {p:?}: wall {d}");
        }
        // The cavity's tip is at least the wall thickness behind the tip.
        assert!(points[0][0] >= t - 1.0e-9, "{name}: {:?}", points[0]);
    }
}

#[test]
fn nose_and_shoulder_arrangements() {
    let sh = |od: f64, thickness: f64, capped: bool| json!({ "length": 0.04, "od": od, "thickness": thickness, "capped": capped });
    // Solid nose, no shoulder: axis and wall.
    let c = component_contours(&shape(nose("conical", 0.0, 0.0, Value::Null)), TOL);
    assert_eq!(kinds(&c[0]), "LLL");
    assert!(close(
        volume(&c[0]),
        PI * 0.049 * 0.049 * 0.18 / 3.0,
        1.0e-12
    ));
    // Solid nose on a solid shoulder: the two stretches of axis are one line.
    let c = component_contours(
        &shape(nose("conical", 0.0, 0.0, sh(0.094, 0.0, false))),
        TOL,
    );
    assert_eq!(c.len(), 1);
    assert_eq!(kinds(&c[0]), "LLLLL");
    assert_eq!(path(&c[0]).1[0].end().unwrap(), [0.22, 0.0]);
    // Hollow nose on a solid shoulder: a sealed cavity, still one contour,
    // which leaves the axis for the cavity and comes back to it.
    let c = component_contours(
        &shape(nose("conical", 0.0, 0.0025, sh(0.094, 0.0, false))),
        TOL,
    );
    assert_eq!(c.len(), 1);
    assert_eq!(kinds(&c[0]), "LLLLLLLL");
    let on_axis = polygon(&c[0], 8).iter().filter(|p| p[1] == 0.0).count();
    assert_eq!(on_axis, 4, "tip, cavity tip, cavity floor, shoulder end");
    // Capped shoulder: the cavity is closed by the cap.
    let c = component_contours(
        &shape(nose("ogive", 1.0, 0.0025, sh(0.094, 0.0015, true))),
        TOL,
    );
    assert_eq!(c.len(), 1);
    assert_eq!(kinds(&c[0]), "LALLLLLLLA");
    // A shoulder wider than the nose steps outwards.
    let c = component_contours(
        &shape(nose("ogive", 1.0, 0.0025, sh(0.1, 0.0015, false))),
        TOL,
    );
    assert_eq!(c.len(), 1);
    check_all(&c, "wide shoulder");
    // Every arrangement gives the model's volume.
    for (what, v) in [
        (
            "solid on solid",
            nose("haack", 0.0, 0.0, sh(0.094, 0.0, false)),
        ),
        (
            "hollow on solid",
            nose("haack", 0.0, 0.0025, sh(0.094, 0.0, false)),
        ),
        (
            "hollow on capped",
            nose("ellipsoid", 0.0, 0.0025, sh(0.094, 0.0015, true)),
        ),
        (
            "hollow on wide",
            nose("parabolic", 1.0, 0.0025, sh(0.1, 0.0015, false)),
        ),
        (
            "thick wall",
            nose("ogive", 1.0, 0.02, sh(0.094, 0.0015, false)),
        ),
    ] {
        let contours = component_contours(&shape(v.clone()), TOL);
        check_all(&contours, what);
        let typed: f64 = contours.iter().map(volume).sum();
        let bound = 2.0 * TOL * contours.iter().map(area).sum::<f64>();
        let model = display(&v, 0.0).volume;
        assert!(
            (typed - model).abs() <= bound,
            "{what}: {typed} vs {model}, bound {bound}"
        );
    }
    // A wall thicker than the nose leaves no cavity: the solid nose.
    let solid = component_contours(&shape(nose("ogive", 1.0, 0.0, Value::Null)), TOL);
    let filled = component_contours(&shape(nose("ogive", 1.0, 0.06, Value::Null)), TOL);
    assert_eq!(filled, solid);
}

#[test]
fn transitions_in_both_directions() {
    for (name, _, param) in SHAPES {
        for shoulders in [false, true] {
            let narrowing = transition(name, param, 0.098, 0.06, shoulders);
            let mut widening = transition(name, param, 0.06, 0.098, shoulders);
            if shoulders {
                // The mirror image carries each shoulder to the other end.
                widening["fore_shoulder"] = narrowing["aft_shoulder"].clone();
                widening["aft_shoulder"] = narrowing["fore_shoulder"].clone();
            }
            let what = format!("{name} {param} shoulders {shoulders}");
            let (a, b) = (
                component_contours(&shape(narrowing.clone()), TOL),
                component_contours(&shape(widening.clone()), TOL),
            );
            // Mirror images: the same regions, and each the model's volume.
            assert_eq!(a.len(), b.len(), "{what}");
            check_all(&a, &what);
            check_all(&b, &what);
            let typed: f64 = a.iter().map(volume).sum();
            let mirrored: f64 = b.iter().map(volume).sum();
            for (v, contours, got) in [(&narrowing, &a, typed), (&widening, &b, mirrored)] {
                let model = display(v, 0.0).volume;
                let bound = 2.0 * TOL * contours.iter().map(area).sum::<f64>();
                assert!((got - model).abs() <= bound, "{what}: {got} vs {model}");
            }
            // The same volume both ways, but where the wall turns tighter
            // than its thickness at a blunt narrow end: the model walks its
            // offset fore to aft either way, which is not a mirror there.
            if !matches!(name, "power" | "haack" | "ellipsoid") {
                assert!(close(typed, mirrored, 1.0e-9), "{what}");
            }
            if !shoulders {
                assert_eq!(a.len(), 1, "{what}");
            }
            // Fore end of the shaped length at x = 0; a fore shoulder before it.
            let xs: Vec<f64> = a.iter().flat_map(|c| polygon(c, 8)).map(|p| p[0]).collect();
            let (x0, x1) = xs
                .iter()
                .fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(*x), hi.max(*x)));
            let (want0, want1) = if shoulders {
                (-0.03, 0.06 + 0.02)
            } else {
                (0.0, 0.06)
            };
            assert!(
                (x0 - want0).abs() < 1.0e-15 && (x1 - want1).abs() < 1.0e-15,
                "{what}"
            );
            // Close to the model's volume. The model holds the cavity's
            // radius where the offset stops short of an end plane and drops
            // offset points that run backwards; the typed cavity carries the
            // offset on. The difference stays a small part of the wall.
            let model = display(&narrowing, 0.0).volume;
            let surface: f64 = a.iter().map(area).sum();
            println!(
                "{what}: {} region(s), typed {:.2} mm^3, model {:.2} mm^3, difference {:+.2} mm^3, R3.4 bound {:.2} mm^3",
                a.len(),
                typed * 1.0e9,
                model * 1.0e9,
                (typed - model) * 1.0e9,
                2.0 * TOL * surface * 1.0e9
            );
            assert!(
                (typed - model).abs() < 0.02 * model,
                "{what}: {typed} vs {model}"
            );
        }
    }
}

#[test]
fn tanks_keep_the_model_cavity() {
    // Flat ends: two nested cylinders.
    let c = component_contours(&shape(tank("flat", 0.5, 0.005)), TOL);
    assert_eq!(c.len(), 1);
    assert_eq!(kinds(&c[0]), "LLLLLLLL");
    let v = PI * 0.05 * 0.05 * 0.5 - PI * 0.045 * 0.045 * 0.49;
    assert!(close(volume(&c[0]), v, 1.0e-12));
    // Hemispherical heads: arcs, the cavity's concentric with the wall's.
    let c = component_contours(&shape(tank("hemispherical", 0.5, 0.005)), TOL);
    assert_eq!(kinds(&c[0]), "LALALALA");
    let v_out = 4.0 / 3.0 * PI * 0.05_f64.powi(3) + PI * 0.05 * 0.05 * 0.4;
    let v_in = 4.0 / 3.0 * PI * 0.045_f64.powi(3) + PI * 0.045 * 0.045 * 0.4;
    assert!(close(volume(&c[0]), v_out - v_in, 1.0e-8));
    let segs = path(&c[0]).1;
    let (
        Seg2::Arc {
            center: inner,
            radius: ri,
            ..
        },
        Seg2::Arc {
            center: outer,
            radius: ro,
            ..
        },
    ) = (&segs[1], &segs[7])
    else {
        panic!("not arcs");
    };
    assert_eq!(inner, outer);
    assert_eq!((*ri, *ro), (0.05 - 0.005, 0.05));
    // Ellipsoidal heads are sampled; a solid tank has no cavity.
    let c = component_contours(&shape(tank("ellipsoidal", 0.5, 0.005)), TOL);
    assert_eq!(kinds(&c[0]), "LSLSLSLS");
    let c = component_contours(&shape(tank("ellipsoidal", 0.5, 0.0)), TOL);
    assert_eq!(kinds(&c[0]), "LSLS");
    // A tank shorter than its heads are high: two half-ellipsoids.
    let c = component_contours(&shape(tank("hemispherical", 0.08, 0.005)), TOL);
    assert_eq!(kinds(&c[0]), "LSSLSS");
    for (cap, length, wall) in [
        ("flat", 0.5, 0.005),
        ("hemispherical", 0.5, 0.005),
        ("ellipsoidal", 0.5, 0.005),
        ("hemispherical", 0.08, 0.005),
        ("ellipsoidal", 0.5, 0.0),
        ("flat", 0.5, 0.06),
    ] {
        let v = tank(cap, length, wall);
        let contours = component_contours(&shape(v.clone()), TOL);
        check_all(&contours, cap);
        let typed: f64 = contours.iter().map(volume).sum();
        let bound = 2.0 * TOL * contours.iter().map(area).sum::<f64>();
        let model = display(&v, 0.0).volume;
        assert!(
            (typed - model).abs() <= bound,
            "{cap} {length} {wall}: {typed} vs {model}"
        );
    }
}

#[test]
fn rail_button_is_a_spool() {
    let button = |od: f64, id: f64, height: f64, base: f64, flange: f64| {
        shape(json!({
            "type": "rail_button", "od": od, "id": id, "height": height,
            "base_height": base, "flange_height": flange
        }))
    };
    let s = button(0.01, 0.006, 0.008, 0.002, 0.002);
    assert!(contours_supported(&s));
    let c = component_contours(&s, TOL);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].validate(0.0), Ok(()));
    let mut corners = vec![path(&c[0]).0];
    corners.extend(path(&c[0]).1.iter().map(|s| s.end().unwrap()));
    assert_eq!(
        corners,
        vec![
            [0.0, 0.0],
            [0.008, 0.0],
            [0.008, 0.005],
            [0.008 - 0.002, 0.005],
            [0.008 - 0.002, 0.003],
            [0.002, 0.003],
            [0.002, 0.005],
            [0.0, 0.005],
            [0.0, 0.0],
        ]
    );
    // The display's volume: two discs and the neck.
    let want = PI * (0.005 * 0.005 * 0.004 + 0.003 * 0.003 * 0.004);
    assert!(close(volume(&c[0]), want, 1.0e-12));
    let v = json!({
        "type": "rail_button", "od": 0.01, "id": 0.006, "height": 0.008,
        "base_height": 0.002, "flange_height": 0.002
    });
    let m = model(vec![comp("button", None, 0.3, 0.31, v)], 0.098);
    assert!(close(
        volume(&c[0]),
        build(&m).components[0].volume,
        1.0e-12
    ));
    // No base, no flange, or a neck as wide as the flange: fewer corners.
    assert_eq!(
        kinds(&component_contours(&button(0.01, 0.006, 0.008, 0.0, 0.002), TOL)[0]),
        "LLLLLL"
    );
    assert_eq!(
        kinds(&component_contours(&button(0.01, 0.006, 0.008, 0.002, 0.0), TOL)[0]),
        "LLLLLL"
    );
    assert_eq!(
        kinds(&component_contours(&button(0.01, 0.01, 0.008, 0.002, 0.002), TOL)[0]),
        "LLLL"
    );
    assert_eq!(
        kinds(&component_contours(&button(0.01, 0.02, 0.008, 0.002, 0.002), TOL)[0]),
        "LLLL"
    );
    // Heights are held inside the button, as the display holds them.
    assert_eq!(
        kinds(&component_contours(&button(0.01, 0.006, 0.008, 0.02, 0.02), TOL)[0]),
        "LLLL"
    );
    // A neck of no diameter joins nothing: two discs, fore to aft.
    let two = component_contours(&button(0.01, 0.0, 0.008, 0.002, 0.003), TOL);
    assert_eq!(two.len(), 2);
    assert_eq!(path(&two[0]).0, [0.0, 0.0]);
    assert_eq!(path(&two[1]).0, [0.008 - 0.003, 0.0]);
    // Nothing to make.
    for none in [
        button(0.0, 0.0, 0.008, 0.002, 0.002),
        button(0.01, 0.006, 0.0, 0.0, 0.0),
        EvalShape::RailButton {
            od: f64::NAN,
            id: 0.006,
            height: 0.008,
            base_height: 0.002,
            flange_height: 0.002,
        },
    ] {
        assert!(component_contours(&none, TOL).is_empty());
    }
}

#[test]
fn degenerate_shaped_parts_give_nothing() {
    let none = |v: Value| component_contours(&shape(v), TOL).is_empty();
    let mut v = kit_nose();
    v["length"] = json!(0.0);
    assert!(none(v));
    let mut v = kit_nose();
    v["od"] = json!(0.0);
    assert!(none(v));
    let mut v = kit_boattail();
    v["length"] = json!(-0.06);
    assert!(none(v));
    let mut v = kit_boattail();
    v["fore_od"] = json!(0.0);
    v["aft_od"] = json!(0.0);
    assert!(none(v));
    assert!(none(tank("flat", 0.0, 0.005)));
    // Values that are not finite, given directly.
    assert!(
        nose_meridian(
            NoseShape::Ogive,
            1.0,
            f64::NAN,
            0.098,
            0.0,
            None,
            Refine::Tol(TOL),
            Cavity::Model,
            0.0,
        )
        .expect("closes")
        .is_empty()
    );
    assert!(
        nose_meridian(
            NoseShape::Ogive,
            1.0,
            0.18,
            f64::INFINITY,
            0.0,
            None,
            Refine::Tol(TOL),
            Cavity::Model,
            0.0,
        )
        .expect("closes")
        .is_empty()
    );
    assert!(
        nose_meridian(
            NoseShape::Ogive,
            1.0,
            0.18,
            0.098,
            f64::NAN,
            None,
            Refine::Tol(TOL),
            Cavity::Model,
            0.0,
        )
        .expect("closes")
        .is_empty()
    );
    let bad = EvalShoulder {
        length: f64::NAN,
        od: 0.094,
        thickness: 0.0015,
        capped: false,
    };
    assert!(
        nose_meridian(
            NoseShape::Ogive,
            1.0,
            0.18,
            0.098,
            0.0,
            Some(&bad),
            Refine::Tol(TOL),
            Cavity::Model,
            0.0,
        )
        .expect("closes")
        .is_empty()
    );
    assert!(
        tank_meridian(0.5, 0.1, f64::NAN, EndCap::Flat, Refine::Tol(TOL))
            .expect("closes")
            .is_empty()
    );
    // A shape parameter that is not finite is the shape's default.
    let default = nose_meridian(
        NoseShape::Ogive,
        f64::NAN,
        0.18,
        0.098,
        0.0,
        None,
        Refine::Tol(TOL),
        Cavity::Model,
        0.0,
    )
    .expect("closes");
    assert_eq!(
        default,
        nose_meridian(
            NoseShape::Ogive,
            1.0,
            0.18,
            0.098,
            0.0,
            None,
            Refine::Tol(TOL),
            Cavity::Model,
            0.0,
        )
        .expect("closes")
    );
    // A shoulder of no length is no shoulder.
    let mut v = kit_nose();
    v["shoulder"]["length"] = json!(0.0);
    assert_eq!(kinds(&component_contours(&shape(v), TOL)[0]), "LALA");
    // A tolerance that is not a number still gives a valid part.
    check_all(
        &component_contours(&shape(case3_nose()), f64::NAN),
        "NaN tolerance",
    );
}

#[test]
fn meridians_serialize_and_are_the_same_on_every_call() {
    for v in [
        kit_nose(),
        kit_boattail(),
        case3_nose(),
        tank("ellipsoidal", 0.5, 0.005),
    ] {
        let s = shape(v);
        let contours = component_contours(&s, TOL);
        assert!(contours_supported(&s));
        // Plain data: the text form reads back as the same segments. (Its
        // numbers are compared loosely: reading a float back to the last
        // bit is the JSON library's business, not the contour's.)
        let text = serde_json::to_string(&contours).expect("json");
        let back: Vec<Contour2> = serde_json::from_str(&text).expect("back");
        assert_eq!(back.len(), contours.len());
        for (b, c) in back.iter().zip(&contours) {
            assert_eq!(kinds(b), kinds(c));
            assert!(close(volume(b), volume(c), 1.0e-12));
        }
        assert_eq!(component_contours(&s, TOL), contours);
    }
}

#[test]
fn short_ogive_ends_where_the_model_does() {
    // C1/G1: a tangent ogive 20 mm long on an 80 mm base. The circle of
    // (A.4) through the tip has rho = (L^2 + R^2) / (2 R) = 25 mm; the
    // model's radius function (A.5) runs on it to L^2 / R = 10 mm at the
    // base plane, not to 40 mm. The wall is that arc, and the region closes.
    let v = json!({
        "type": "nose_cone", "shape": "ogive", "shape_param": 1.0,
        "length": 0.02, "od": 0.08, "thickness": 0.002,
        "shoulder": { "length": 0.01, "od": 0.014, "thickness": 0.001, "capped": false }
    });
    let contours = component_contours(&shape(v.clone()), TOL);
    check_all(&contours, "short ogive");
    let g = display(&v, 0.0);
    let end = g.outer.iter().find(|p| p.x == 0.02).expect("base station");
    assert!((end.r - 0.01).abs() < 1.0e-15, "{}", end.r);
    let top = contours
        .iter()
        .flat_map(|c| polygon(c, 64))
        .filter(|p| (p[0] - 0.02).abs() < 1.0e-12)
        .map(|p| p[1])
        .fold(0.0, f64::max);
    assert!((top - 0.01).abs() < 1.0e-12, "{top}");
    // The model's volume, summed over the shell and the loose shoulder.
    let typed: f64 = contours.iter().map(volume).sum();
    let bound = 2.0 * TOL * contours.iter().map(area).sum::<f64>();
    assert!((typed - g.volume).abs() <= bound, "{typed} vs {}", g.volume);
    // The same arc on an ogive transition of G1: 98 mm to 54 mm in 20 mm.
    let v = json!({
        "type": "transition", "shape": "ogive", "shape_param": 1.0,
        "length": 0.02, "fore_od": 0.098, "aft_od": 0.054, "thickness": 0.002
    });
    let contours = component_contours(&shape(v.clone()), TOL);
    check_all(&contours, "short ogive transition");
    let typed: f64 = contours.iter().map(volume).sum();
    let bound = 2.0 * TOL * contours.iter().map(area).sum::<f64>();
    let model = display(&v, 0.0).volume;
    assert!((typed - model).abs() <= bound, "{typed} vs {model}");
}

#[test]
fn steep_transition_keeps_the_model_bore() {
    // C4: a cone from 40 mm to 100 mm in 20 mm, wall 4 mm. The model holds
    // the radius of the wall's fore end moved 4 mm along the normal,
    // 20 - 4 x 20 / h = 17.78 mm (bore 35.56 mm), up to the fore plane; the
    // export does the same, not the 12.79 mm the parallel line reaches.
    let v = json!({
        "type": "transition", "shape": "conical", "shape_param": 0.0,
        "length": 0.02, "fore_od": 0.04, "aft_od": 0.1, "thickness": 0.004
    });
    let h = (0.02_f64 * 0.02 + 0.03 * 0.03).sqrt();
    let want = 0.02 - 0.004 * 0.02 / h;
    let g = display(&v, 0.0);
    assert!((g.inner[0].r - want).abs() < 1.0e-12, "{:?}", g.inner[0]);
    let contours = component_contours(&shape(v), TOL);
    assert_eq!(contours.len(), 1);
    let (start, _) = path(&contours[0]);
    assert_eq!(start[0], 0.0);
    assert!((start[1] - want).abs() < 1.0e-15, "{start:?}");
    // And its volume is the model's (27,608 mm^3), within R3.4.
    let typed = volume(&contours[0]);
    let bound = 2.0 * TOL * area(&contours[0]);
    assert!(
        (typed - g.volume).abs() <= bound.min(1.0e-12),
        "{} vs {}",
        typed * 1.0e9,
        g.volume * 1.0e9
    );
}

#[test]
fn hemispherical_nose_is_an_arc() {
    // C12: an ellipsoid nose as long as its base radius is a quarter circle
    // (A.6 with l_n = r_1), so its wall is one arc centred on the axis at
    // the base plane, which a B-rep backend sweeps into a sphere. Its cavity
    // is the concentric arc, as the model's offset of a circle is.
    let r = 0.05;
    for t in [0.0, 0.002] {
        let v = nose("ellipsoid", 0.0, t, Value::Null);
        let mut v = v;
        v["length"] = json!(r);
        v["od"] = json!(2.0 * r);
        let contours = component_contours(&shape(v.clone()), TOL);
        assert_eq!(contours.len(), 1);
        check_all(&contours, "hemisphere");
        let arcs: Vec<(Point2, f64)> = path(&contours[0])
            .1
            .iter()
            .filter_map(|s| match s {
                Seg2::Arc { center, radius, .. } => Some((*center, *radius)),
                _ => None,
            })
            .collect();
        assert!(
            !path(&contours[0])
                .1
                .iter()
                .any(|s| matches!(s, Seg2::Sampled { .. }))
        );
        if t == 0.0 {
            assert_eq!(arcs, [([r, 0.0], r)]);
        } else {
            assert_eq!(arcs.len(), 2, "{arcs:?}");
            assert!(arcs.contains(&([r, 0.0], r)));
            assert!(arcs.contains(&([r, 0.0], r - t)));
        }
        // A half ball less the concentric one, 2/3 pi (r^3 - (r - t)^3),
        // when it is hollow.
        let inner = if t > 0.0 { (r - t).powi(3) } else { 0.0 };
        let closed = 2.0 / 3.0 * PI * (r.powi(3) - inner);
        let typed = volume(&contours[0]);
        assert!(close(typed, closed, 1.0e-9), "{typed} vs {closed}");
        let model = display(&v, 0.0).volume;
        let bound = 2.0 * TOL * area(&contours[0]);
        assert!((typed - model).abs() <= bound, "{typed} vs {model}");
    }
    // A transition whose length is its radius change: a quarter torus.
    let v = json!({
        "type": "transition", "shape": "ellipsoid", "shape_param": 0.0,
        "length": 0.02, "fore_od": 0.06, "aft_od": 0.1, "thickness": 0.002
    });
    let contours = component_contours(&shape(v), TOL);
    let outer = path(&contours[0])
        .1
        .iter()
        .find_map(|s| match s {
            Seg2::Arc { center, radius, .. } if *radius == 0.02 => Some(*center),
            _ => None,
        })
        .expect("an arc of the wall");
    assert_eq!(outer, [0.02, 0.03]);
}

#[test]
fn model_volume_twin_is_the_models() {
    // The deterministic twin of `profile.rs`'s volume, which the export
    // holds a shaped part to, gives the model's own number over every shape,
    // from a disc to a needle, solid and hollow, with and without shoulders,
    // both ways round for a transition.
    use rw_geom::meridian::model_volume;
    let shapes = [
        ("conical", 0.0),
        ("ogive", 1.0),
        ("ogive", 0.3),
        ("ellipsoid", 0.0),
        ("parabolic", 0.5),
        ("power", 0.5),
        ("haack", 1.0 / 3.0),
    ];
    let mut checked = 0;
    for (name, param) in shapes {
        for len in [0.0015, 0.015, 0.03, 0.3] {
            for t in [0.0, 0.001, 0.006] {
                let sh = json!({ "length": 0.01, "od": 0.056, "thickness": 0.002, "capped": true });
                let mut parts = vec![nose(name, param, t, sh)];
                parts[0]["length"] = json!(len);
                parts[0]["od"] = json!(0.06);
                for (fore, aft) in [(0.03, 0.06), (0.06, 0.03)] {
                    let mut v = transition(name, param, fore, aft, true);
                    v["length"] = json!(len);
                    v["thickness"] = json!(t);
                    parts.push(v);
                }
                for v in parts {
                    for x_fore in [0.0, 0.22, 1.37] {
                        let twin = model_volume(&shape(v.clone()), x_fore).expect("a shaped part");
                        let model = display(&v, x_fore).volume;
                        assert!(
                            (twin - model).abs() <= 1.0e-12 * model.abs() + 1.0e-18,
                            "{v} at {x_fore}: {twin} vs {model}"
                        );
                    }
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 7 * 4 * 3 * 3);
    assert_eq!(model_volume(&shape(tank("flat", 0.5, 0.005)), 0.0), None);
}
