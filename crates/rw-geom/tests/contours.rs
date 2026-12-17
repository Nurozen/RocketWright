//! The typed contours against the display and mass geometry of the same
//! parts: `component_contours` revolves to `build`'s volume, and `fin_outline`
//! is `build`'s planform and tab as one outline. The parts are the printable
//! kit's (`fixtures/printable-kit`), in SI.

mod common;

use std::f64::consts::PI;

use common::{close, comp, model};
use rw_geom::fins::{polygon_area_signed, tab_polygon, trapezoid_planform};
use rw_geom::meridian::Cavity;
use rw_geom::segments::{Contour2, Point2, Seg2};
use rw_geom::{ComponentGeometry, build, component_contours, contours_supported, fin_outline};
use rw_model::{EvalComponent, EvaluatedModel};
use serde_json::{Value, json};

/// Chord tolerance the export asks for by default: 0.01 mm.
const TOL: f64 = 1.0e-5;

fn tube(kind: &str, length: f64, od: f64, id: f64) -> Value {
    json!({ "type": kind, "length": length, "od": od, "id": id })
}

fn kit_fins(tab: Value) -> Value {
    json!({
        "type": "trapezoidal_fin_set", "count": 3,
        "root_chord": 0.1, "tip_chord": 0.04, "span": 0.08, "sweep": 0.05,
        "thickness": 0.003, "cross_section": "square", "cant": 0.0,
        "fillet_radius": 0.0, "tab": tab
    })
}

/// The kit's tubes, discs and fins at their stations (nose tip at 0, body
/// tube from 0.18 m).
fn kit() -> EvaluatedModel {
    let b = 0.18;
    model(
        vec![
            comp(
                "body",
                None,
                b,
                b + 0.24,
                tube("body_tube", 0.24, 0.098, 0.094),
            ),
            comp(
                "fins",
                Some("body"),
                b + 0.13,
                b + 0.23,
                kit_fins(json!({ "height": 0.004, "length": 0.06, "offset": 0.02 })),
            ),
            comp(
                "bulkhead",
                Some("body"),
                b + 0.092,
                b + 0.098,
                json!({ "type": "bulkhead", "length": 0.006, "od": 0.094 }),
            ),
            comp(
                "coupler",
                Some("body"),
                b + 0.1,
                b + 0.13,
                tube("coupler", 0.03, 0.094, 0.09),
            ),
            comp(
                "mount",
                Some("body"),
                b + 0.134,
                b + 0.24,
                json!({
                    "type": "inner_tube", "length": 0.106, "od": 0.038, "id": 0.036,
                    "motor_mount": true, "overhang": 0.0
                }),
            ),
            comp(
                "ring_fwd",
                Some("body"),
                b + 0.134,
                b + 0.14,
                tube("centering_ring", 0.006, 0.094, 0.038),
            ),
            comp(
                "block",
                Some("body"),
                b + 0.128,
                b + 0.134,
                tube("engine_block", 0.006, 0.038, 0.02),
            ),
            comp(
                "lug",
                Some("body"),
                b + 0.06,
                b + 0.1,
                tube("launch_lug", 0.04, 0.01, 0.008),
            ),
            comp(
                "nose",
                None,
                0.0,
                b,
                json!({
                    "type": "nose_cone", "shape": "ogive", "shape_param": 1.0,
                    "length": 0.18, "od": 0.098, "thickness": 0.0025
                }),
            ),
            comp(
                "chute",
                Some("body"),
                b + 0.045,
                b + 0.075,
                json!({
                    "type": "parachute", "diameter": 0.3, "cd": 0.8, "spill_hole": 0.0, "line_count": 6,
                    "line_length": 0.3, "packed_length": 0.03, "packed_diameter": 0.04
                }),
            ),
        ],
        0.098,
    )
}

fn eval<'a>(m: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    m.components.iter().find(|c| c.id == id).expect(id)
}

fn geom<'a>(g: &'a [ComponentGeometry], id: &str) -> &'a ComponentGeometry {
    g.iter().find(|c| c.id == id).expect(id)
}

/// The corners of a path of lines, `start` first.
fn corners(c: &Contour2) -> Vec<Point2> {
    let Contour2::Path { start, segs } = c else {
        panic!("not a path");
    };
    let mut v = vec![*start];
    for s in segs {
        let Seg2::Line { to } = s else {
            panic!("not a line");
        };
        v.push(*to);
    }
    assert_eq!(v.pop(), Some(*start));
    v
}

/// Volume swept by a counter-clockwise polygon in `(x, r)` turned once about
/// the x axis: Green's theorem on `V = 2 pi * integral of r dA`.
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

#[test]
fn tube_contours_revolve_to_the_mass_volume() {
    let m = kit();
    let g = build(&m).components;
    for id in [
        "body", "bulkhead", "coupler", "mount", "ring_fwd", "block", "lug",
    ] {
        let shape = &eval(&m, id).shape;
        assert!(contours_supported(shape), "{id}");
        let contours = component_contours(shape, TOL, Cavity::Offset, 0.0).expect("closes");
        assert_eq!(contours.len(), 1, "{id}: one connected region");
        assert_eq!(contours[0].validate(0.0), Ok(()), "{id}");
        let p = corners(&contours[0]);
        assert_eq!(p.len(), 4, "{id}: a rectangle");
        // Fore end at x = 0, the model's length along the axis.
        let c = geom(&g, id);
        let (x0, x1) = p
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), q| (a.min(q[0]), b.max(q[0])));
        assert_eq!(x0, 0.0, "{id}");
        assert!(close(x1, c.x_aft - c.x_fore, 1e-12), "{id}");
        // The same radii as the display profile.
        let ro = p.iter().map(|q| q[1]).fold(0.0, f64::max);
        let ri = p.iter().map(|q| q[1]).fold(f64::MAX, f64::min);
        assert_eq!(ro, c.outer[0].r, "{id}");
        assert_eq!(ri, c.inner.first().map_or(0.0, |q| q.r), "{id}");
        let v = revolved_volume(&p);
        assert!(v > 0.0, "{id}: counter-clockwise");
        assert!(close(v, c.volume, 1e-12), "{id}: {v} vs {}", c.volume);
    }
}

#[test]
fn kit_ring_and_body_volumes_match_the_gold_parts() {
    // Closed forms of the gold parts before cuts and slots, in mm^3:
    // body pi (49^2 - 47^2) 240, ring pi (47^2 - 19^2) 6.
    let m = kit();
    for (id, mm3) in [
        ("body", PI * (49.0 * 49.0 - 47.0 * 47.0) * 240.0),
        ("ring_fwd", PI * (47.0 * 47.0 - 19.0 * 19.0) * 6.0),
    ] {
        let contours =
            component_contours(&eval(&m, id).shape, TOL, Cavity::Offset, 0.0).expect("closes");
        let v = revolved_volume(&corners(&contours[0])) * 1.0e9;
        assert!(close(v, mm3, 1e-12), "{id}: {v} vs {mm3}");
    }
}

#[test]
fn kit_fin_outline_is_the_planform_and_tab_of_build() {
    let m = kit();
    let g = build(&m).components;
    let c = geom(&g, "fins");
    let fin = c.fins.as_ref().expect("fin geometry");
    let outline = fin_outline(&eval(&m, "fins").shape, TOL).expect("outline");
    assert_eq!(outline.validate(0.0), Ok(()));
    let p = corners(&outline);
    assert_eq!(p.len(), 8, "gold: 28 triangles, ten planes");

    // Every corner of the display planform and tab, moved to the root LE,
    // is a corner of the outline, and the outline has no other corner.
    let (planform, tab) = (
        trapezoid_planform(0.0, 0.1, 0.04, 0.08, 0.05),
        tab_polygon(0.0, 0.004, 0.06, 0.02),
    );
    assert_eq!(planform.len() + tab.len(), 8);
    for q in planform.iter().chain(&tab) {
        assert!(p.contains(q), "{q:?} is missing from {p:?}");
    }
    for (local, body) in planform.iter().zip(&fin.planform) {
        assert!(close(local[0] + c.x_fore, body[0], 1e-12));
        assert_eq!(local[1], body[1]);
    }

    // One plate: the area of both polygons, and the volume mass uses.
    let area = polygon_area_signed(&p);
    let parts =
        polygon_area_signed(&fin.planform) + polygon_area_signed(fin.tab.as_ref().expect("tab"));
    assert!(area > 0.0, "counter-clockwise");
    assert!(close(area, parts, 1e-12));
    let one_fin = c.volume / f64::from(fin.count);
    assert!(close(area * fin.thickness, one_fin, 1e-12));
    // The gold fin: 17,520 mm^3.
    assert!(close(area * fin.thickness * 1.0e9, 17_520.0, 1e-12));
}

#[test]
fn a_zero_height_tab_is_no_tab() {
    // `fixtures/case1` carries a fin tab of no height.
    let with = kit_fins(json!({ "height": 0.0, "length": 0.06, "offset": 0.02 }));
    let m = model(vec![comp("fins", None, 0.31, 0.41, with)], 0.098);
    let outline = fin_outline(&eval(&m, "fins").shape, TOL).expect("outline");
    assert_eq!(
        corners(&outline),
        trapezoid_planform(0.0, 0.1, 0.04, 0.08, 0.05)
    );
    assert!(
        build(&m).components[0]
            .fins
            .as_ref()
            .expect("fin")
            .tab
            .is_none()
    );
}

#[test]
fn kinds_without_a_typed_contour_give_none() {
    let m = kit();
    for id in ["chute", "fins"] {
        let shape = &eval(&m, id).shape;
        assert!(!contours_supported(shape), "{id}");
        assert!(
            component_contours(shape, TOL, Cavity::Offset, 0.0)
                .expect("closes")
                .is_empty(),
            "{id}"
        );
    }
    // The nose has a typed meridian (see `tests/meridians.rs`).
    let nose = &eval(&m, "nose").shape;
    assert!(contours_supported(nose));
    assert_eq!(
        component_contours(nose, TOL, Cavity::Offset, 0.0)
            .expect("closes")
            .len(),
        1
    );
    for id in ["nose", "chute", "body", "ring_fwd"] {
        assert_eq!(fin_outline(&eval(&m, id).shape, TOL), None, "{id}");
    }
}

#[test]
fn contours_serialize_as_plain_lines() {
    let m = kit();
    let contours =
        component_contours(&eval(&m, "ring_fwd").shape, TOL, Cavity::Offset, 0.0).expect("closes");
    let text = serde_json::to_string(&contours).expect("json");
    assert_eq!(
        text,
        concat!(
            r#"[{"path":{"start":[0.0,0.019],"segs":["#,
            r#"{"line":{"to":[0.006,0.019]}},{"line":{"to":[0.006,0.047]}},"#,
            r#"{"line":{"to":[0.0,0.047]}},{"line":{"to":[0.0,0.019]}}]}}]"#
        )
    );
    let back: Vec<Contour2> = serde_json::from_str(&text).expect("back");
    assert_eq!(back, contours);
}

/// `model_outer` and `host_radius` are the display geometry's own outline
/// and host radius: every fin set, lug and tube fin set on a nose, a
/// transition and a tube stands where `build` stands it, and every body's
/// outline is `build`'s less its station.
#[test]
fn host_radius_twin_is_the_models() {
    use rw_geom::contours::host_radius;
    use rw_geom::meridian::model_outer;

    let shoulder = json!({ "length": 0.03, "od": 0.05, "thickness": 0.002, "capped": true });
    let fin = |kind: Value| {
        let mut f = json!({
            "count": 3, "thickness": 0.003, "cross_section": "square", "cant": 0.0,
            "fillet_radius": 0.0, "tab": null
        });
        for (k, v) in kind.as_object().unwrap() {
            f[k] = v.clone();
        }
        f
    };
    let trap = || {
        fin(json!({
            "type": "trapezoidal_fin_set", "root_chord": 0.06, "tip_chord": 0.03,
            "span": 0.04, "sweep": 0.02
        }))
    };
    // A closed freeform outline with a repeated point, whose root runs
    // from 0.01 to 0.07.
    let free = || {
        fin(json!({
            "type": "freeform_fin_set",
            "points": [[0.01, 0.0], [0.03, 0.04], [0.03, 0.04], [0.07, 0.0], [0.01, 0.0]]
        }))
    };
    let mut comps = Vec::new();
    for (k, shape) in ["conical", "ogive", "haack", "power", "ellipsoid"]
        .into_iter()
        .enumerate()
    {
        let x0 = k as f64;
        let nose = format!("nose_{k}");
        comps.push(comp(
            &nose,
            None,
            x0,
            x0 + 0.2,
            json!({
                "type": "nose_cone", "shape": shape, "shape_param": 0.5, "length": 0.2,
                "od": 0.054, "thickness": 0.002, "shoulder": shoulder
            }),
        ));
        let flare = format!("flare_{k}");
        comps.push(comp(
            &flare,
            None,
            x0 + 0.5,
            x0 + 0.6,
            json!({
                "type": "transition", "shape": shape, "shape_param": 0.5, "length": 0.1,
                "fore_od": 0.03, "aft_od": 0.06, "thickness": 0.0015,
                "fore_shoulder": shoulder, "aft_shoulder": null
            }),
        ));
        comps.push(comp(
            &format!("tf_{k}"),
            Some(&nose),
            x0 + 0.05,
            x0 + 0.11,
            trap(),
        ));
        comps.push(comp(
            &format!("ff_{k}"),
            Some(&flare),
            x0 + 0.51,
            x0 + 0.58,
            free(),
        ));
        comps.push(comp(
            &format!("lug_{k}"),
            Some(&nose),
            x0 + 0.1,
            x0 + 0.15,
            tube("launch_lug", 0.05, 0.008, 0.0065),
        ));
        comps.push(comp(
            &format!("tubes_{k}"),
            Some(&flare),
            x0 + 0.52,
            x0 + 0.56,
            json!({ "type": "tube_fin_set", "count": 4, "length": 0.04, "od": 0.01, "id": 0.008 }),
        ));
    }
    comps.push(comp(
        "tube",
        None,
        10.0,
        10.5,
        tube("body_tube", 0.5, 0.054, 0.05),
    ));
    comps.push(comp("tube_fins", Some("tube"), 10.4, 10.46, trap()));
    let m = model(comps, 0.054);
    let built = build(&m);
    let mut checked = 0;
    for c in &m.components {
        let g = built.components.iter().find(|g| g.id == c.id).unwrap();
        match &c.shape {
            rw_model::EvalShape::NoseCone { .. }
            | rw_model::EvalShape::Transition { .. }
            | rw_model::EvalShape::BodyTube { .. } => {
                let ours = model_outer(&c.shape);
                assert_eq!(ours.len(), g.outer.len(), "{}", c.id);
                for (p, q) in ours.iter().zip(&g.outer) {
                    assert!((p[0] + c.x_fore - q.x).abs() < 1e-12, "{} {p:?}", c.id);
                    assert!((p[1] - q.r).abs() < 1e-12, "{} {p:?}", c.id);
                }
            }
            rw_model::EvalShape::TrapezoidalFinSet { .. }
            | rw_model::EvalShape::FreeformFinSet { .. } => {
                let [a, b] = rw_geom::contours::fin_root(&c.shape).unwrap();
                let ours = host_radius(&m.components, c, c.x_fore + 0.5 * (a + b));
                let want = g.fins.as_ref().unwrap().root_radius;
                assert!((ours - want).abs() < 1e-12, "{}: {ours} {want}", c.id);
                assert!(want > 0.0 && want < 0.03, "{}: {want}", c.id);
            }
            rw_model::EvalShape::LaunchLug { length, od, .. }
            | rw_model::EvalShape::TubeFinSet { length, od, .. } => {
                let ours = host_radius(&m.components, c, c.x_fore + 0.5 * length) + 0.5 * od;
                let want = g.instances[0].offset[1].hypot(g.instances[0].offset[2]);
                assert!((ours - want).abs() < 1e-12, "{}: {ours} {want}", c.id);
            }
            _ => continue,
        }
        checked += 1;
    }
    assert_eq!(checked, 32);
}
