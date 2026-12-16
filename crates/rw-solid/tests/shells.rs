//! The shaped shells (`produce/shell.rs`): nose cones, transitions and tanks
//! go from the evaluated model through their producer and the mesh backend,
//! and each solid is held against the model's own volume
//! (`ComponentGeometry.volume`) within R3.4's bound, `2 x tolerance x surface
//! area`, summed over the parts of a component that splits.
//!
//! Every volume test states the difference it measured. The typed cavity is
//! the exact offset of the wall carried on to the end planes wherever that
//! holds the model's volume within R3.4 at the finest tolerance, and the
//! model's own form, held at its radius where it stops short of an end
//! plane, where it does not (`produce::shell::cavity_form`). The model
//! offsets a polyline, and holds its radius, so the two differ by a sliver.
//!
//! The kit parts are `fixtures/printable-kit`'s; the split noses are
//! `fixtures/case3`'s (a gap between shell and shoulder) and
//! `fixtures/research-vehicle`'s (a joint of no width). The sources are
//! embedded at compile time. Lengths here are millimetres unless a value is
//! handed to the model, which is SI.

use std::f64::consts::PI;

use rw_geom::meridian::Cavity;
use rw_geom::segments::circle_segments;
use rw_model::{
    EvalComponent, EvalOptions, EvalShape, EvaluatedModel, SourceSet, eval,
    parse_source_with_warnings,
};
use rw_solid::mesh::check::shell_count;
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::place::Rest;
use rw_solid::plan::plan;
use rw_solid::produce::revolved::section;
use rw_solid::produce::shell::{cavity_form, nose_cone, tank, transition};
use rw_solid::produce::{Part, ProduceCtx, produce};
use rw_solid::tree::{Contour2, IDENTITY, Op, contour_crossing, contour_mm};
use rw_solid::{BuildCaps, PartFormat, PartRequest, SolidError, SolidErrorKind, Topology};
use serde_json::{Value, json};

/// The default chord tolerance, millimetres.
const TOL: f64 = 0.01;

/// One solid with a sealed cavity: two shells.
const SEALED: Topology = Topology {
    solids: 1,
    shells: 2,
};

type Producer = fn(&ProduceCtx<'_>, &EvalComponent) -> Result<Part, SolidError>;

fn evaluated(name: &str, text: &str) -> EvaluatedModel {
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect(name);
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    eval(&set, &EvalOptions::default())
}

fn kit() -> EvaluatedModel {
    let model = evaluated(
        "kit",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/printable-kit/rocket.rw.toml"
        )),
    );
    assert_eq!(model.components.len(), 14, "{:#?}", model.diagnostics);
    model
}

fn case3() -> EvaluatedModel {
    evaluated(
        "case3",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/case3/rocket.rw.toml"
        )),
    )
}

/// The research vehicle's main file alone: its nose needs nothing from the
/// fin can it includes.
fn research_vehicle() -> EvaluatedModel {
    evaluated(
        "research vehicle",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/research-vehicle/rocket.rw.toml"
        )),
    )
}

/// A model that holds one component of the given evaluated shape (SI), its
/// fore end at `x_fore` metres on the body axis.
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

fn component<'a>(model: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    model
        .components
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no component {id}: {:#?}", model.diagnostics))
}

/// The model's own volume of a component, mm^3: what mass is computed from.
fn model_volume(model: &EvaluatedModel, id: &str) -> f64 {
    let geometry = rw_geom::build(model);
    let g = geometry
        .components
        .iter()
        .find(|g| g.id == id)
        .expect("geometry");
    g.volume * 1.0e9
}

fn produced(model: &EvaluatedModel, id: &str, producer: Producer) -> Part {
    let ctx = ProduceCtx {
        model,
        tolerance_mm: TOL,
    };
    let part = producer(&ctx, component(model, id)).unwrap_or_else(|e| panic!("{id}: {e}"));
    assert_eq!(part.id, id);
    assert_eq!(part.bodies.len(), part.expect.len());
    // On the body axis: one instance, no transform, and every body one bare
    // revolve that names its component.
    assert_eq!(part.instances, [IDENTITY]);
    assert!(part.coaxial_radius_mm.is_some());
    for (k, body) in part.bodies.iter().enumerate() {
        assert!(matches!(body.op, Op::Revolve { .. }), "{:?}", body.op);
        assert_eq!(body.source.as_deref(), Some(id));
        let name = if part.bodies.len() > 1 {
            format!("{id}-part{}", k + 1)
        } else {
            id.to_string()
        };
        assert_eq!(body.id, name);
    }
    part
}

/// Every body of the part as a checked mesh, all with the one segment count
/// of the part's largest radius (R3.2), and each held to the topology the
/// producer expects of it.
fn meshed(part: &Part) -> Vec<MeshSolid> {
    let radius = part.coaxial_radius_mm.expect("a part on the body axis");
    let opts = MeshOptions {
        tolerance_mm: TOL,
        segments: circle_segments(radius, TOL),
    };
    let solids: Vec<MeshSolid> = (0..part.bodies.len())
        .map(|k| {
            let body = part.body_at(k, 0).expect("body");
            evaluate(&body, &opts).unwrap_or_else(|e| panic!("{e}"))
        })
        .collect();
    for (solid, expect) in solids.iter().zip(&part.expect) {
        assert_eq!(solid.parts, expect.solids, "{}: solids", part.id);
        let shells = shell_count(&solid.positions, &solid.triangles).expect("closed");
        assert_eq!(shells, expect.shells, "{}: shells", part.id);
    }
    solids
}

/// R3.4 for one component: the summed volume of its solids is within
/// `2 x tolerance x summed surface area` of `reference`. Prints and returns
/// the measured difference, mesh minus reference, mm^3.
fn within_r3_4(what: &str, solids: &[MeshSolid], reference: f64) -> f64 {
    let volume: f64 = solids.iter().map(|s| s.volume).sum();
    let area: f64 = solids.iter().map(|s| s.area).sum();
    let bound = 2.0 * TOL * area;
    let difference = volume - reference;
    println!(
        "{what}: mesh {volume:.3} mm^3, reference {reference:.3} mm^3, difference {difference:+.3} mm^3, bound {bound:.1} mm^3 ({} solid(s))",
        solids.len()
    );
    assert!(
        difference.abs() <= bound,
        "{what}: {volume} is {difference} from {reference}, bound {bound}"
    );
    difference
}

/// The measured difference is the stated one, to `slack` mm^3.
fn stated(what: &str, measured: f64, stated: f64, slack: f64) {
    assert!(
        (measured - stated).abs() <= slack,
        "{what}: measured {measured:+.3} mm^3, stated {stated:+.3} mm^3"
    );
}

/// Volume between a tangent ogive of radius of curvature `p` whose centre is
/// `a` below the axis, from its base plane to `h` towards the tip.
fn ogive_volume(p: f64, a: f64, h: f64) -> f64 {
    PI * ((p * p + a * a) * h
        - h.powi(3) / 3.0
        - a * (h * (p * p - h * h).sqrt() + p * p * (h / p).asin()))
}

fn frustum(r0: f64, r1: f64, h: f64) -> f64 {
    PI * h / 3.0 * (r0 * r0 + r0 * r1 + r1 * r1)
}

#[test]
fn shell_kit_nose_is_one_solid_of_110002_mm3() {
    let model = kit();
    let part = produced(&model, "nose", nose_cone);
    assert_eq!(part.bodies.len(), 1);
    assert_eq!(part.expect, [Topology::SIMPLE]);
    assert_eq!(part.rest, Rest::AftDown);
    assert_eq!(part.coaxial_radius_mm, Some(49.0));
    let solids = meshed(&part);
    // Tip at the station, 180 mm of ogive and 40 mm of shoulder; the base
    // diameter is exact at the vertices (R3.3).
    let b = &solids[0].bbox;
    assert_eq!([b.min[0], b.max[0]], [0.0, 220.0]);
    assert_eq!(
        [b.min[1], b.max[1], b.min[2], b.max[2]],
        [-49.0, 49.0, -49.0, 49.0]
    );

    // The closed form of the gold part: the ogive between two concentric
    // arcs (the wall is 2.5 mm along the normal) plus the shoulder tube.
    let (r, l, t) = (49.0_f64, 180.0_f64, 2.5_f64);
    let rho = (r * r + l * l) / (2.0 * r);
    let a = rho - r;
    let rho_i = rho - t;
    let l_i = (rho_i * rho_i - a * a).sqrt();
    let closed = ogive_volume(rho, a, l) - ogive_volume(rho_i, a, l_i)
        + PI * (47.0 * 47.0 - 45.5 * 45.5) * 40.0;
    assert!((closed - 110_002.41).abs() < 0.01, "{closed}");

    let d = within_r3_4("kit nose against its closed form", &solids, closed);
    stated("kit nose against its closed form", d, KIT_NOSE_CLOSED, 0.01);
    let d = within_r3_4(
        "kit nose against the model",
        &solids,
        model_volume(&model, "nose"),
    );
    stated("kit nose against the model", d, KIT_NOSE_MODEL, 0.01);
}

// The measured differences, mesh minus reference, mm^3, at the default
// tolerance of 0.01 mm. Against a closed form the difference is the mesh's
// own (inscribed polygons). Against the model it also holds the typed
// cavity's difference from the model's polyline cavity: -1.08 mm^3 for the
// kit nose's curved wall, and +15.60 mm^3 for the kit boattail, whose
// cavity is the plain offset (one cone, plan deviation 34) where the model
// holds its radius over the last 0.755 mm.
const KIT_NOSE_CLOSED: f64 = -48.746;
const KIT_NOSE_MODEL: f64 = -49.825;
const KIT_BOATTAIL_CLOSED: f64 = -10.209;
const KIT_BOATTAIL_MODEL: f64 = 5.396;
const CASE3_NOSE_MODEL: f64 = -18.297;
const RESEARCH_NOSE_MODEL: f64 = -12.708;

#[test]
fn shell_kit_boattail_is_one_solid_with_the_typed_cavity() {
    let model = kit();
    let part = produced(&model, "boattail", transition);
    assert_eq!(part.bodies.len(), 1);
    assert_eq!(part.expect, [Topology::SIMPLE]);
    // It stands on its larger end, the fore one.
    assert_eq!(part.rest, Rest::ForeDown);
    assert_eq!(part.coaxial_radius_mm, Some(49.0));
    let solids = meshed(&part);
    let station = component(&model, "boattail").x_fore * 1000.0;
    let b = &solids[0].bbox;
    assert!((b.min[0] - station).abs() < 1e-6 && (b.max[0] - station - 60.0).abs() < 1e-6);
    assert_eq!([b.min[1], b.max[1]], [-49.0, 49.0]);

    // A frustum less the frustum 2.5 mm inside it along the normal, which is
    // 2.5 sqrt(60^2 + 19^2) / 60 = 2.6224 mm across the axis: the plain
    // offset, which holds the model's volume within R3.4 (C4, deviation 34).
    let drop = 2.5 * (60.0_f64 * 60.0 + 19.0 * 19.0).sqrt() / 60.0;
    let closed = frustum(49.0, 30.0, 60.0) - frustum(49.0 - drop, 30.0 - drop, 60.0);
    let d = within_r3_4("kit boattail against its closed form", &solids, closed);
    stated(
        "kit boattail against its closed form",
        d,
        KIT_BOATTAIL_CLOSED,
        0.01,
    );
    // The model holds its cavity's radius over the last 0.755 mm of the aft
    // end, where the offset runs on to the end plane: the export is larger
    // by that sliver, about 15.6 mm^3 before meshing.
    let d = within_r3_4(
        "kit boattail against the model",
        &solids,
        model_volume(&model, "boattail"),
    );
    stated(
        "kit boattail against the model",
        d,
        KIT_BOATTAIL_MODEL,
        0.01,
    );
}

#[test]
fn shell_gapped_nose_is_two_solids_that_sum_to_the_model() {
    // `fixtures/case3`: the shell ends at 25.5 mm inside and the shoulder is
    // 24 mm outside, so 1.5 mm of nothing lies between them.
    let model = case3();
    let part = produced(&model, "nose_cone", nose_cone);
    assert_eq!(part.bodies.len(), 2);
    // The shoulder is capped, but the shell it would close is a body of its
    // own: a cup and an open shell, no sealed cavity.
    assert_eq!(part.expect, [Topology::SIMPLE; 2]);
    assert_eq!(part.coaxial_radius_mm, Some(27.5));
    let solids = meshed(&part);
    // Fore to aft: the shell to the base plane, the shoulder from it.
    let (shell, cup) = (&solids[0].bbox, &solids[1].bbox);
    assert_eq!([shell.min[0], shell.max[0]], [0.0, 100.0]);
    assert_eq!([cup.min[0], cup.max[0]], [100.0, 135.0]);
    assert_eq!([shell.max[1], cup.max[1]], [27.5, 24.0]);
    // Both took the count of the larger radius, so both are exact there.
    assert_eq!(solids[0].triangles.len() % 2, 0);
    // The cup alone is a closed form: a 2 mm tube with a 2 mm cap.
    let cup_volume = PI * (24.0 * 24.0 * 35.0 - 22.0 * 22.0 * 33.0);
    within_r3_4(
        "case3 shoulder cup against its closed form",
        &solids[1..],
        cup_volume,
    );

    let d = within_r3_4(
        "case3 nose (two solids) against the model",
        &solids,
        model_volume(&model, "nose_cone"),
    );
    stated("case3 nose against the model", d, CASE3_NOSE_MODEL, 0.01);
}

#[test]
fn shell_pinched_nose_is_two_solids_that_sum_to_the_model() {
    // `fixtures/research-vehicle`: the shell's inner edge and the shoulder's
    // outer edge are the same 26.4 mm circle, a joint of no width. One
    // welded mesh would put four triangles on each edge of that circle.
    let model = research_vehicle();
    let part = produced(&model, "nose", nose_cone);
    assert_eq!(part.bodies.len(), 2);
    assert_eq!(part.expect, [Topology::SIMPLE; 2]);
    assert_eq!(part.coaxial_radius_mm, Some(27.0));
    let solids = meshed(&part);
    let (shell, tube) = (&solids[0].bbox, &solids[1].bbox);
    assert_eq!([shell.min[0], shell.max[0]], [0.0, 150.0]);
    assert_eq!([tube.min[0], tube.max[0]], [150.0, 180.0]);
    assert_eq!([shell.max[1], tube.max[1]], [27.0, 26.4]);
    // The shoulder is a plain tube: 26.4 mm outside, 0.6 mm wall, 30 mm.
    let tube_volume = PI * (26.4 * 26.4 - 25.8 * 25.8) * 30.0;
    within_r3_4(
        "research shoulder tube against its closed form",
        &solids[1..],
        tube_volume,
    );

    let d = within_r3_4(
        "research nose (two solids) against the model",
        &solids,
        model_volume(&model, "nose"),
    );
    stated(
        "research nose against the model",
        d,
        RESEARCH_NOSE_MODEL,
        0.01,
    );
}

fn tank_shape(end_cap: &str, wall: f64) -> Value {
    json!({
        "type": "tank", "length": 0.5, "od": 0.15, "wall": wall,
        "end_cap": end_cap, "volume": 0.0, "propellant_mass": 0.0
    })
}

#[test]
fn shell_sealed_tank_is_one_solid_with_two_shells() {
    // 500 mm long, 150 mm across, 3 mm wall, 100 mm down the body.
    let (len, r, w) = (500.0_f64, 75.0_f64, 3.0_f64);
    let (li, ri) = (len - 2.0 * w, r - w);
    let capsule = |len: f64, r: f64, h: f64| {
        // A cylinder with two half-ellipsoid heads of height `h`.
        PI * r * r * (len - 2.0 * h) + 4.0 / 3.0 * PI * r * r * h
    };
    let cases = [
        ("flat", capsule(len, r, 0.0) - capsule(li, ri, 0.0)),
        ("hemispherical", capsule(len, r, r) - capsule(li, ri, ri)),
        // The cavity's head is the outer head moved in by the wall, so it
        // is 3 mm lower than the outer one, not half the cavity's radius.
        (
            "ellipsoidal",
            capsule(len, r, 0.5 * r) - capsule(li, ri, 0.5 * r - w),
        ),
    ];
    for (end_cap, closed) in cases {
        let model = single("ox", 0.1, tank_shape(end_cap, 0.003));
        let part = produced(&model, "ox", tank);
        assert_eq!(part.bodies.len(), 1, "{end_cap}");
        assert_eq!(part.expect, [SEALED], "{end_cap}");
        assert_eq!(part.rest, Rest::AftDown);
        assert_eq!(part.coaxial_radius_mm, Some(75.0));
        // `meshed` holds the mesh to one part and two shells.
        let solids = meshed(&part);
        let b = &solids[0].bbox;
        assert_eq!([b.min[0], b.max[0]], [100.0, 600.0], "{end_cap}");
        assert_eq!([b.min[1], b.max[1]], [-75.0, 75.0], "{end_cap}");
        // The wall's material, not the capsule: the cavity is subtracted.
        assert!(solids[0].volume < 0.2 * capsule(len, r, 0.0), "{end_cap}");
        within_r3_4(
            &format!("{end_cap} tank against its closed form"),
            &solids,
            closed,
        );
        within_r3_4(
            &format!("{end_cap} tank against the model"),
            &solids,
            model_volume(&model, "ox"),
        );
    }
}

#[test]
fn shell_tank_with_no_cavity_is_solid() {
    // No wall, and a wall that leaves no cavity: one shell each.
    for wall in [0.0, 0.075] {
        let model = single("slug", 0.0, tank_shape("hemispherical", wall));
        let part = produced(&model, "slug", tank);
        assert_eq!(part.expect, [Topology::SIMPLE], "wall {wall}");
        let solids = meshed(&part);
        let closed = PI * 75.0 * 75.0 * 350.0 + 4.0 / 3.0 * PI * 75.0_f64.powi(3);
        within_r3_4("solid tank against its closed form", &solids, closed);
    }
}

fn nose_shape(shape: &str, param: f64, thickness: f64, shoulder: Value) -> Value {
    json!({
        "type": "nose_cone", "shape": shape, "shape_param": param,
        "length": 0.12, "od": 0.06, "thickness": thickness, "shoulder": shoulder
    })
}

#[test]
fn shell_part_with_no_thickness_is_solid() {
    // R1.11: a nose cone or transition with no `thickness` is solid, as the
    // model says. A cone and a frustum have closed forms.
    let model = single("cone", 0.0, nose_shape("conical", 0.0, 0.0, Value::Null));
    let part = produced(&model, "cone", nose_cone);
    assert_eq!(part.expect, [Topology::SIMPLE]);
    let solids = meshed(&part);
    let closed = frustum(0.0, 30.0, 120.0);
    let d = within_r3_4("solid cone against its closed form", &solids, closed);
    // Inscribed: a solid part never holds more than the true cone.
    assert!(d < 0.0, "{d}");
    within_r3_4(
        "solid cone against the model",
        &solids,
        model_volume(&model, "cone"),
    );

    let shape = json!({
        "type": "transition", "shape": "conical", "shape_param": 0.0,
        "length": 0.05, "fore_od": 0.04, "aft_od": 0.08, "thickness": 0.0
    });
    let model = single("flare", 0.3, shape);
    let part = produced(&model, "flare", transition);
    assert_eq!(part.expect, [Topology::SIMPLE]);
    // The aft end is the larger one, so it stands on it.
    assert_eq!(part.rest, Rest::AftDown);
    let solids = meshed(&part);
    let closed = frustum(20.0, 40.0, 50.0);
    let d = within_r3_4("solid frustum against its closed form", &solids, closed);
    assert!(d < 0.0, "{d}");
    within_r3_4(
        "solid frustum against the model",
        &solids,
        model_volume(&model, "flare"),
    );
    // A solid nose with a solid shoulder is still one shell.
    let shoulder = json!({ "length": 0.03, "od": 0.056, "thickness": 0.0, "capped": false });
    let model = single("plug", 0.0, nose_shape("ellipsoid", 0.0, 0.0, shoulder));
    let part = produced(&model, "plug", nose_cone);
    assert_eq!(part.expect, [Topology::SIMPLE]);
    let solids = meshed(&part);
    let closed = 2.0 / 3.0 * PI * 30.0 * 30.0 * 120.0 + PI * 28.0 * 28.0 * 30.0;
    within_r3_4(
        "solid ellipsoid with a plug against its closed form",
        &solids,
        closed,
    );
    within_r3_4(
        "solid ellipsoid with a plug against the model",
        &solids,
        model_volume(&model, "plug"),
    );
}

#[test]
fn shell_every_nose_shape_matches_the_model() {
    let shapes = [
        ("conical", 0.0),
        ("ogive", 1.0),
        ("ogive", 0.6),
        ("ellipsoid", 0.0),
        ("parabolic", 1.0),
        ("parabolic", 0.5),
        ("power", 0.5),
        ("power", 0.75),
        ("haack", 0.0),
    ];
    let shoulder = json!({ "length": 0.03, "od": 0.057, "thickness": 0.002, "capped": false });
    for (shape, param) in shapes {
        for thickness in [0.0, 0.002] {
            let what = format!("{shape} {param} nose, wall {} mm", thickness * 1000.0);
            let model = single(
                "n",
                0.0,
                nose_shape(shape, param, thickness, shoulder.clone()),
            );
            let part = produced(&model, "n", nose_cone);
            // The 28.5 mm shoulder overlaps the 30 mm wall: one body, open
            // at the base.
            assert_eq!(part.expect, [Topology::SIMPLE], "{what}");
            assert_eq!(part.coaxial_radius_mm, Some(30.0), "{what}");
            let solids = meshed(&part);
            let b = &solids[0].bbox;
            assert_eq!([b.min[0], b.max[0]], [0.0, 150.0], "{what}");
            assert_eq!([b.min[1], b.max[1]], [-30.0, 30.0], "{what}");
            within_r3_4(&what, &solids, model_volume(&model, "n"));
        }
    }
}

#[test]
fn shell_capped_shoulder_seals_a_hollow_nose() {
    // The shoulder meets the wall and its cap closes the bore: the cavity
    // has no way out, so one solid with two shells.
    let capped = json!({ "length": 0.03, "od": 0.057, "thickness": 0.002, "capped": true });
    let model = single("n", 0.0, nose_shape("ogive", 1.0, 0.002, capped.clone()));
    let part = produced(&model, "n", nose_cone);
    assert_eq!(part.bodies.len(), 1);
    assert_eq!(part.expect, [SEALED]);
    let solids = meshed(&part);
    within_r3_4(
        "capped hollow nose against the model",
        &solids,
        model_volume(&model, "n"),
    );
    // A solid nose seals the same shoulder: its bore lies between the base
    // of the nose and the cap.
    let model = single("n", 0.0, nose_shape("ogive", 1.0, 0.0, capped));
    let part = produced(&model, "n", nose_cone);
    assert_eq!(part.expect, [SEALED]);
    let solids = meshed(&part);
    within_r3_4(
        "solid nose with a capped shoulder against the model",
        &solids,
        model_volume(&model, "n"),
    );
    // Without the cap the bore is open, whether the nose is hollow or not.
    let open = json!({ "length": 0.03, "od": 0.057, "thickness": 0.002, "capped": false });
    for thickness in [0.0, 0.002] {
        let model = single("n", 0.0, nose_shape("ogive", 1.0, thickness, open.clone()));
        assert_eq!(produced(&model, "n", nose_cone).expect, [Topology::SIMPLE]);
    }
}

fn shouldered_transition(thickness: f64, capped: bool) -> Value {
    json!({
        "type": "transition", "shape": "ogive", "shape_param": 1.0,
        "length": 0.08, "fore_od": 0.05, "aft_od": 0.09, "thickness": thickness,
        "fore_shoulder": { "length": 0.02, "od": 0.048, "thickness": 0.002, "capped": capped },
        "aft_shoulder": { "length": 0.03, "od": 0.088, "thickness": 0.002, "capped": capped }
    })
}

#[test]
fn shell_transition_carries_both_shoulders() {
    // The shaped length starts at the station, 200 mm; the fore shoulder
    // lies before it and the aft one past the aft end.
    let model = single("adapter", 0.2, shouldered_transition(0.002, false));
    let part = produced(&model, "adapter", transition);
    assert_eq!(part.bodies.len(), 1);
    assert_eq!(part.expect, [Topology::SIMPLE]);
    assert_eq!(part.rest, Rest::AftDown);
    assert_eq!(part.coaxial_radius_mm, Some(45.0));
    let solids = meshed(&part);
    let b = &solids[0].bbox;
    assert_eq!([b.min[0], b.max[0]], [180.0, 310.0]);
    assert_eq!([b.min[1], b.max[1]], [-45.0, 45.0]);
    within_r3_4(
        "transition with two shoulders against the model",
        &solids,
        model_volume(&model, "adapter"),
    );

    // Capped at both ends, the hollow wall is sealed.
    let model = single("adapter", 0.2, shouldered_transition(0.002, true));
    let part = produced(&model, "adapter", transition);
    assert_eq!(part.expect, [SEALED]);
    let solids = meshed(&part);
    within_r3_4(
        "capped transition against the model",
        &solids,
        model_volume(&model, "adapter"),
    );
    // Solid, each capped shoulder still closes its own bore against the
    // end of the wall: two sealed cavities, three shells.
    let model = single("adapter", 0.2, shouldered_transition(0.0, true));
    let part = produced(&model, "adapter", transition);
    assert_eq!(
        part.expect,
        [Topology {
            solids: 1,
            shells: 3
        }]
    );
    let solids = meshed(&part);
    within_r3_4(
        "solid transition with two capped shoulders against the model",
        &solids,
        model_volume(&model, "adapter"),
    );
    // Solid with open shoulders: one shell.
    let model = single("adapter", 0.2, shouldered_transition(0.0, false));
    assert_eq!(
        produced(&model, "adapter", transition).expect,
        [Topology::SIMPLE]
    );
}

#[test]
fn shell_transition_with_loose_shoulders_is_three_solids() {
    // Shoulders narrower than the bore at each end share no width of the
    // end planes with the wall: fore shoulder, wall, aft shoulder.
    let shape = json!({
        "type": "transition", "shape": "conical", "shape_param": 0.0,
        "length": 0.08, "fore_od": 0.05, "aft_od": 0.09, "thickness": 0.002,
        "fore_shoulder": { "length": 0.02, "od": 0.04, "thickness": 0.002, "capped": false },
        "aft_shoulder": { "length": 0.03, "od": 0.07, "thickness": 0.002, "capped": false }
    });
    let model = single("adapter", 0.2, shape);
    let part = produced(&model, "adapter", transition);
    assert_eq!(part.bodies.len(), 3);
    assert_eq!(part.expect, [Topology::SIMPLE; 3]);
    let solids = meshed(&part);
    let ends: Vec<[f64; 2]> = solids
        .iter()
        .map(|s| [s.bbox.min[0], s.bbox.max[0]])
        .collect();
    assert_eq!(ends, [[180.0, 200.0], [200.0, 280.0], [280.0, 310.0]]);
    within_r3_4(
        "transition in three solids against the model",
        &solids,
        model_volume(&model, "adapter"),
    );
}

#[test]
fn shell_producers_refuse_other_kinds_and_empty_parts() {
    let model = kit();
    let ctx = ProduceCtx {
        model: &model,
        tolerance_mm: TOL,
    };
    // Each producer takes its own kind only.
    let cases: [(Producer, &str); 4] = [
        (nose_cone, "body"),
        (nose_cone, "boattail"),
        (transition, "nose"),
        (tank, "nose"),
    ];
    for (producer, id) in cases {
        let e = producer(&ctx, component(&model, id)).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest, "{id}: {e}");
    }
    // No length, no volume: not exportable (R1.5).
    let mut flat = component(&model, "nose").clone();
    let EvalShape::NoseCone { length, .. } = &mut flat.shape else {
        panic!("the kit's nose is a nose cone");
    };
    *length = 0.0;
    let e = nose_cone(&ctx, &flat).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable, "{e}");
    let mut thin = component(&model, "boattail").clone();
    let EvalShape::Transition {
        fore_od, aft_od, ..
    } = &mut thin.shape
    else {
        panic!("the kit's boattail is a transition");
    };
    (*fore_od, *aft_od) = (0.0, 0.0);
    let e = transition(&ctx, &thin).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable, "{e}");
}

/// The outcome of one exported case: `Ok` with the measured difference to
/// the model (mm^3) when it exported inside R3.4's bound, `Err` with what
/// went wrong otherwise. A typed error that names the component is a
/// refusal, which a part the model cannot describe may give: `Ok(Err)`
/// with its message.
fn exported_or_named(
    model: &EvaluatedModel,
    id: &str,
    producer: Producer,
    tol: f64,
) -> Result<Result<f64, String>, String> {
    let ctx = ProduceCtx {
        model,
        tolerance_mm: tol,
    };
    let named = |e: &SolidError| {
        e.component.as_deref() == Some(id)
            && !matches!(
                e.kind,
                SolidErrorKind::KernelPanic | SolidErrorKind::NotImplemented
            )
    };
    let part = match producer(&ctx, component(model, id)) {
        Ok(part) => part,
        Err(e) if named(&e) => return Ok(Err(e.to_string())),
        Err(e) => return Err(format!("unnamed error: {e:?}")),
    };
    let radius = part.coaxial_radius_mm.ok_or("not on the body axis")?;
    let opts = MeshOptions {
        tolerance_mm: tol,
        segments: circle_segments(radius, tol),
    };
    let (mut volume, mut area) = (0.0, 0.0);
    for (k, expect) in part.expect.iter().enumerate() {
        let body = part.body_at(k, 0).ok_or("no body")?;
        let solid = evaluate(&body, &opts).map_err(|e| format!("mesh: {e}"))?;
        if solid.parts != expect.solids {
            return Err(format!(
                "{} solids, expected {}",
                solid.parts, expect.solids
            ));
        }
        let shells = shell_count(&solid.positions, &solid.triangles).map_err(|e| e.to_string())?;
        if shells != expect.shells {
            return Err(format!("{shells} shells, expected {}", expect.shells));
        }
        volume += solid.volume;
        area += solid.area;
    }
    // The end planes are open where the model's cavity opens them.
    if matches!(
        component(model, id).shape,
        EvalShape::NoseCone { .. } | EvalShape::Transition { .. }
    ) {
        let got = section_openings(&section(component(model, id), tol).map_err(|e| e.to_string())?);
        let want = model_openings(model, id);
        if got.map(open) != want.map(open) {
            return Err(format!(
                "end planes open {got:?} mm, the model's {want:?} mm"
            ));
        }
    }
    let reference = model_volume(model, id);
    let bound = 2.0 * tol * area;
    let difference = volume - reference;
    if difference.abs() <= bound {
        Ok(Ok(difference))
    } else {
        Err(format!(
            "mesh {volume:.3} mm^3 against the model's {reference:.3}: {difference:+.3}, bound {bound:.3}"
        ))
    }
}

/// The shapes the sweeps run over, with the shape parameters that change
/// their kind of segment (line, arc, sampled curve) or their tip.
const SWEEP_SHAPES: [(&str, f64); 11] = [
    ("conical", 0.0),
    ("ogive", 1.0),
    ("ogive", 0.5),
    ("ogive", 0.1),
    ("ellipsoid", 0.0),
    ("parabolic", 1.0),
    ("parabolic", 0.5),
    ("power", 0.5),
    ("power", 0.25),
    ("haack", 0.0),
    ("haack", 1.0 / 3.0),
];

/// Length over radius change, from a disc to a needle.
const SWEEP_RATIOS: [f64; 9] = [0.05, 0.1, 0.25, 0.5, 0.75, 1.0, 2.0, 5.0, 10.0];

/// Chord tolerance of the sweeps, mm: coarser than the default to keep the
/// sweep quick; R3.4's bound tightens with it.
const SWEEP_TOL: f64 = 0.02;

/// One case of a sweep: what it is, its model, and whether it may be
/// refused by name rather than exported.
type SweepCase = (String, EvaluatedModel, bool);

/// Runs every case through the dispatcher (`produce`), prints the refusals
/// and fails with every case that neither exported inside R3.4's bound nor
/// failed by name, and with every refusal of a case that may not be refused.
fn sweep(cases: Vec<SweepCase>) -> usize {
    let (mut failures, mut refused, mut worst) = (Vec::new(), Vec::new(), 0.0_f64);
    let total = cases.len();
    for (what, model, may_refuse) in cases {
        match exported_or_named(&model, "s", produce, SWEEP_TOL) {
            Ok(Ok(d)) => worst = worst.max(d.abs()),
            // A section whose wall folds over itself, in the model's own
            // cavity too, is refused in every format whatever the case.
            Ok(Err(e)) if may_refuse || e.contains("crosses itself") => {
                refused.push(format!("{what}: {e}"));
            }
            Ok(Err(e)) => failures.push(format!("{what}: refused: {e}")),
            Err(e) => failures.push(format!("{what}: {e}")),
        }
    }
    println!(
        "{total} cases, {} refused by name, worst difference {worst:.3} mm^3",
        refused.len()
    );
    for r in &refused {
        println!("refused: {r}");
    }
    assert!(
        failures.is_empty(),
        "{} of {total} cases failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
    refused.len()
}

#[test]
fn shell_nose_sweep_exports_the_model_or_fails_by_name() {
    // C1/G1: every nose shape from a disc (length 0.05 radius) to a needle
    // (10 radii), solid and hollow, with no shoulder, one that overlaps the
    // wall, a capped one, and one narrower than the bore.
    let base = 0.03;
    let shoulders = [
        Value::Null,
        json!({ "length": 0.01, "od": 0.057, "thickness": 0.002, "capped": false }),
        json!({ "length": 0.01, "od": 0.057, "thickness": 0.002, "capped": true }),
        json!({ "length": 0.01, "od": 0.014, "thickness": 0.001, "capped": false }),
    ];
    let mut cases = Vec::new();
    for (shape, param) in SWEEP_SHAPES {
        for ratio in SWEEP_RATIOS {
            for thickness in [0.0, 0.001, 0.006] {
                for (k, shoulder) in shoulders.iter().enumerate() {
                    let what = format!(
                        "{shape} {param:.3} nose, length {:.1} mm, wall {} mm, shoulder {k}",
                        ratio * base * 1000.0,
                        thickness * 1000.0
                    );
                    let s = json!({
                        "type": "nose_cone", "shape": shape, "shape_param": param,
                        "length": ratio * base, "od": 2.0 * base, "thickness": thickness,
                        "shoulder": shoulder
                    });
                    cases.push((what, single("s", 0.0, s), false));
                }
            }
        }
    }
    sweep(cases);
}

#[test]
fn shell_transition_sweep_exports_the_model_or_fails_by_name() {
    // The same over transitions that widen and narrow aft, from 30 mm to
    // 60 mm, with shoulders on both ends that overlap the wall or stand
    // clear of it.
    let (small, big) = (0.015, 0.03);
    let mut cases = Vec::new();
    for (shape, param) in SWEEP_SHAPES {
        for ratio in SWEEP_RATIOS {
            for thickness in [0.0, 0.001, 0.006] {
                for widening in [true, false] {
                    let (rf, ra) = if widening { (small, big) } else { (big, small) };
                    for loose in [None, Some(false), Some(true)] {
                        let shoulder = |r: f64| match loose {
                            None => Value::Null,
                            Some(false) => json!({
                                "length": 0.01, "od": 2.0 * r - 0.002,
                                "thickness": 0.002, "capped": false
                            }),
                            Some(true) => json!({
                                "length": 0.01, "od": r,
                                "thickness": 0.001, "capped": false
                            }),
                        };
                        let what = format!(
                            "{shape} {param:.3} transition {} to {} mm, length {:.2} mm, wall {} mm, shoulders {loose:?}",
                            rf * 2000.0,
                            ra * 2000.0,
                            ratio * (big - small) * 1000.0,
                            thickness * 1000.0
                        );
                        let s = json!({
                            "type": "transition", "shape": shape, "shape_param": param,
                            "length": ratio * (big - small), "fore_od": 2.0 * rf,
                            "aft_od": 2.0 * ra, "thickness": thickness,
                            "fore_shoulder": shoulder(rf), "aft_shoulder": shoulder(ra)
                        });
                        // A narrowing part no longer than its wall, with a
                        // blunt narrow end, is one the model's own cavity
                        // pokes out of (its volume is then wrong, down to
                        // none): it may be refused by name.
                        let stubby = !widening && ratio * (big - small) <= thickness;
                        cases.push((what, single("s", 0.0, s), stubby));
                    }
                }
            }
        }
    }
    sweep(cases);
}

#[test]
fn shell_short_tangent_ogive_keeps_its_wall() {
    // C1 and G1 as the reviewers gave them: a tangent ogive 20 mm long on an
    // 80 mm base, its wall 2 mm, with a 14 mm shoulder that stands clear of
    // the bore, and with one that overlaps the wall. The model's radius
    // function runs on the circle through the tip to 20^2/40 = 10 mm at the
    // base (nose.rs, A.5); the export holds that and the model's volume.
    for shoulder in [
        json!({ "length": 0.01, "od": 0.014, "thickness": 0.001, "capped": false }),
        json!({ "length": 0.01, "od": 0.078, "thickness": 0.001, "capped": false }),
    ] {
        let s = json!({
            "type": "nose_cone", "shape": "ogive", "shape_param": 1.0,
            "length": 0.02, "od": 0.08, "thickness": 0.002, "shoulder": shoulder
        });
        let model = single("n", 0.0, s);
        let part = produced(&model, "n", nose_cone);
        let solids = meshed(&part);
        within_r3_4(
            "short tangent ogive against the model",
            &solids,
            model_volume(&model, "n"),
        );
    }
    // The ogive transition of G1: 20 mm long, 98 mm to 54 mm.
    let s = json!({
        "type": "transition", "shape": "ogive", "shape_param": 1.0,
        "length": 0.02, "fore_od": 0.098, "aft_od": 0.054, "thickness": 0.002
    });
    let model = single("t", 0.0, s);
    let part = produced(&model, "t", transition);
    let solids = meshed(&part);
    within_r3_4(
        "short ogive transition against the model",
        &solids,
        model_volume(&model, "t"),
    );
}

#[test]
fn shell_hemispherical_nose_lowers_to_spheres() {
    // C12: an ellipsoid nose as long as its base radius is a quarter circle,
    // so its B-rep has an exact sphere for its wall, and a concentric one
    // for its cavity when hollow, and no surface of revolution at all.
    use rw_solid::brep::{Surface, lower};
    for (t, spheres) in [(0.0, 1), (0.002, 2)] {
        let s = json!({
            "type": "nose_cone", "shape": "ellipsoid", "shape_param": 0.0,
            "length": 0.05, "od": 0.1, "thickness": t, "shoulder": null
        });
        let model = single("dome", 0.0, s);
        let part = produced(&model, "dome", nose_cone);
        let body = part.body_at(0, 0).expect("body");
        let program = lower(&body, TOL).unwrap_or_else(|e| panic!("{e}"));
        let surfaces: Vec<Surface> = program
            .primitives()
            .expect("primitives")
            .into_iter()
            .flat_map(|p| p.surfaces)
            .collect();
        let count = |k: Surface| surfaces.iter().filter(|s| **s == k).count();
        assert_eq!(count(Surface::Sphere), spheres, "{surfaces:?}");
        assert_eq!(count(Surface::Revolution), 0, "{surfaces:?}");
        let solids = meshed(&part);
        within_r3_4(
            "hemisphere against the model",
            &solids,
            model_volume(&model, "dome"),
        );
    }
}

#[test]
fn shell_cavity_form_is_the_offset_unless_it_leaves_the_bound() {
    // C4 and plan deviation 34: the kit boattail keeps the plain offset, one
    // cone (its sliver of +15.6 mm^3 is inside the bound even at the finest
    // tolerance, 0.001 mm, about 63 mm^3).
    let model = kit();
    let boattail = component(&model, "boattail");
    assert_eq!(cavity_form(boattail), Cavity::Offset);
    // The reviewer's steep transition, 40 mm to 100 mm in 20 mm with a 4 mm
    // wall: the offset's bore at the fore plane is 25.58 mm where the
    // model's is 35.56 mm, about 840 mm^3 off against a bound near 340, so
    // it takes the model's held cavity and exports the model's volume.
    let steep = json!({
        "type": "transition", "shape": "conical", "shape_param": 0.0,
        "length": 0.02, "fore_od": 0.04, "aft_od": 0.1, "thickness": 0.004
    });
    let model = single("t", 0.0, steep);
    let t = component(&model, "t");
    assert_eq!(cavity_form(t), Cavity::Model);
    let h = (20.0_f64 * 20.0 + 30.0 * 30.0).sqrt();
    let bore = 20.0 - 4.0 * 20.0 / h;
    for tol in [0.001, TOL, 0.1] {
        let contours = section(t, tol).expect("closes");
        let Contour2::Path { start, .. } = &contours[0] else {
            panic!("not a path");
        };
        assert!((start[1] * 1000.0 - bore).abs() < 1.0e-9, "{start:?}");
    }
    let solids = meshed(&produced(&model, "t", transition));
    within_r3_4(
        "steep transition against the model",
        &solids,
        model_volume(&model, "t"),
    );
    // A blunt transition widening aft, whose offset loops at its narrow end
    // and lands 640 mm^3 off the model: inside the default tolerance's
    // bound, not the finest one's, so it takes the model's form and exports
    // at 0.005 mm too.
    let blunt = json!({
        "type": "transition", "shape": "haack", "shape_param": 0.0,
        "length": 0.08, "fore_od": 0.05, "aft_od": 0.09, "thickness": 0.0025
    });
    let model = single("b", 0.2, blunt);
    assert_eq!(cavity_form(component(&model, "b")), Cavity::Model);
    let ctx = ProduceCtx {
        model: &model,
        tolerance_mm: 0.005,
    };
    transition(&ctx, component(&model, "b")).expect("exports at 0.005 mm");
    // One part, one shape: the form does not move with the tolerance, and a
    // finer export of the kit boattail is the same four lines.
    for tol in [0.001, 0.003, TOL, 0.1, 1.0] {
        let contours = section(boattail, tol).expect("closes");
        let Contour2::Path { segs, .. } = &contours[0] else {
            panic!("not a path");
        };
        assert_eq!(segs.len(), 4, "tolerance {tol}");
    }
}

#[test]
fn shell_cavity_form_keeps_the_models_separate_shoulder() {
    // A conical transition 30 mm to 90 mm in 40 mm, wall 1.5 mm, with a
    // 27 mm shoulder 1.5 mm thick on its narrow end. The model's bore there
    // is 13.8 mm in radius, 0.3 mm clear of the shoulder: two solids. The
    // plain offset's bore (13.125 mm) would overlap the shoulder and weld
    // it on while staying inside the volume bound. The export keeps the
    // model's two solids, at either end, narrowing or widening aft.
    let shoulder = json!({ "length": 0.02, "od": 0.027, "thickness": 0.0015, "capped": false });
    for widening in [true, false] {
        let (fore, aft) = if widening { (0.03, 0.09) } else { (0.09, 0.03) };
        let (fs, a_s) = if widening {
            (shoulder.clone(), Value::Null)
        } else {
            (Value::Null, shoulder.clone())
        };
        let s = json!({
            "type": "transition", "shape": "conical", "shape_param": 0.0,
            "length": 0.04, "fore_od": fore, "aft_od": aft, "thickness": 0.0015,
            "fore_shoulder": fs, "aft_shoulder": a_s
        });
        let model = single("t", 0.0, s);
        let what = format!("widening {widening}");
        assert_eq!(cavity_form(component(&model, "t")), Cavity::Model, "{what}");
        let part = produced(&model, "t", transition);
        assert_eq!(part.bodies.len(), 2, "{what}: the shoulder is welded on");
        let solids = meshed(&part);
        within_r3_4(&what, &solids, model_volume(&model, "t"));
    }
    // The kit's own boattail still takes the plain offset.
    assert_eq!(cavity_form(component(&kit(), "boattail")), Cavity::Offset);
}

#[test]
fn shell_transition_closing_to_a_point_is_as_solid_as_the_model() {
    // A transition narrowing aft to a point is solid in the model
    // (its offset ends under the axis), whatever its wall: 20 mm to a point
    // in 30 mm with an 8 mm wall (3,141.59 mm^3), and 98 mm to a point in
    // 60 mm with a 2 mm wall, which was refused. Both export solid, as one
    // cone; at the finest tolerance too.
    for (od, len, wall, shape) in [
        (0.02, 0.03, 0.008, "conical"),
        (0.098, 0.06, 0.002, "conical"),
        (0.098, 0.06, 0.002, "ogive"),
        (0.098, 0.06, 0.0005, "haack"),
    ] {
        let s = json!({
            "type": "transition", "shape": shape, "shape_param": if shape == "ogive" { 1.0 } else { 0.0 },
            "length": len, "fore_od": od, "aft_od": 0.0, "thickness": wall
        });
        let model = single("t", 0.0, s.clone());
        let mut solid = s;
        solid["thickness"] = json!(0.0);
        let what = format!("{shape} {od} to a point, wall {wall}");
        let reference = model_volume(&model, "t");
        assert_eq!(
            reference,
            model_volume(&single("t", 0.0, solid.clone()), "t"),
            "{what}: the model is solid"
        );
        let t = component(&model, "t");
        let solid_model = single("t", 0.0, solid);
        for tol in [0.001, TOL, 0.1] {
            assert_eq!(
                section(t, tol),
                section(component(&solid_model, "t"), tol),
                "{what} at {tol}"
            );
        }
        let solids = meshed(&produced(&model, "t", transition));
        within_r3_4(&what, &solids, reference);
    }
}

#[test]
fn shell_blunt_offset_that_crosses_itself_is_never_taken() {
    // A hollow power 0.05 transition (nearly a flat disc with a rounded
    // rim), 80 mm long, 2 mm wall: its plain offset loops back on itself
    // near the blunt end, which a mesh would fill by winding and a face
    // cannot be made of. The part takes the model's cavity, widening or
    // narrowing aft; that one folds over too, so the part is refused by
    // name at every tolerance, in STL, 3MF and STEP alike (every format
    // revolves this one section).
    let blunt = |param: f64, fore: f64, aft: f64| {
        single(
            "t",
            0.2,
            json!({
                "type": "transition", "shape": "power", "shape_param": param,
                "length": 0.08, "fore_od": fore, "aft_od": aft, "thickness": 0.002
            }),
        )
    };
    let crossing = |t: &EvalComponent, tol: f64| {
        section(t, tol)
            .expect("closes")
            .iter()
            .map(contour_mm)
            .find_map(|c| contour_crossing(&c))
    };
    for (fore, aft) in [(0.05, 0.07), (0.07, 0.05)] {
        let what = format!("{}-{}", fore * 1000.0, aft * 1000.0);
        let model = blunt(0.05, fore, aft);
        let t = component(&model, "t");
        assert_eq!(cavity_form(t), Cavity::Model, "{what}");
        for tol in [0.001, 0.01, 0.1, 0.3, 0.5, 1.0] {
            assert!(crossing(t, tol).is_some(), "{what} at {tol}");
            let ctx = ProduceCtx {
                model: &model,
                tolerance_mm: tol,
            };
            let e = transition(&ctx, t).unwrap_err();
            assert_eq!(e.kind, SolidErrorKind::Unsupported, "{what} at {tol}: {e}");
            assert_eq!(e.component.as_deref(), Some("t"));
            assert!(e.message.contains("crosses itself"), "{e}");
            for format in [PartFormat::Stl, PartFormat::ThreeMf, PartFormat::Step] {
                let request = PartRequest {
                    components: vec!["t".to_string()],
                    format,
                    tolerance: Some(tol / 1000.0),
                    ..PartRequest::default()
                };
                let planned = plan(&model, &request, BuildCaps { step: true }).unwrap_err();
                assert_eq!(planned, e, "{what} at {tol} as {format:?}");
            }
        }
        // A less blunt member of the family exports, its section clear of
        // itself at every tolerance.
        let model = blunt(0.2, fore, aft);
        let t = component(&model, "t");
        for tol in [0.001, 0.01, 0.1, 1.0] {
            assert_eq!(crossing(t, tol), None, "{what} power 0.2 at {tol}");
            let outcome = exported_or_named(&model, "t", transition, tol);
            assert!(
                matches!(outcome, Ok(Ok(_))),
                "{what} power 0.2 at {tol}: {outcome:?}"
            );
        }
    }
}

/// The radius of the opening the section `contours` (metres) leaves in its
/// fore and aft end planes, mm: the least radius of a corner on each plane,
/// 0 where the material reaches the axis there.
fn section_openings(contours: &[Contour2]) -> [f64; 2] {
    let corners: Vec<[f64; 2]> = contours
        .iter()
        .flat_map(|c| match c {
            Contour2::Path { start, segs } => std::iter::once(*start)
                .chain(segs.iter().filter_map(|s| s.end()))
                .collect::<Vec<_>>(),
            Contour2::Circle { .. } => Vec::new(),
        })
        .collect();
    let lo = corners.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let hi = corners
        .iter()
        .map(|p| p[0])
        .fold(f64::NEG_INFINITY, f64::max);
    let least = |x: f64| {
        corners
            .iter()
            .filter(|p| (p[0] - x).abs() <= 1.0e-12)
            .map(|p| p[1] * 1000.0)
            .fold(f64::INFINITY, f64::min)
    };
    [least(lo), least(hi)]
}

/// The radius of the opening the model's own cavity (`ComponentGeometry`'s
/// `inner`, what the viewport draws) leaves at the part's fore and aft end,
/// mm; 0 where it has none.
fn model_openings(model: &EvaluatedModel, id: &str) -> [f64; 2] {
    let geometry = rw_geom::build(model);
    let g = geometry
        .components
        .iter()
        .find(|g| g.id == id)
        .expect("geometry");
    match (g.inner.first(), g.inner.last()) {
        (Some(a), Some(b)) => [a.r * 1000.0, b.r * 1000.0],
        _ => [0.0, 0.0],
    }
}

/// Open or closed, to the finest tolerance an export may ask (0.001 mm).
fn open(r: f64) -> bool {
    r > 0.001
}

#[test]
fn shell_transition_to_a_point_is_hollow_where_the_model_is() {
    // A conical transition 76 mm to 4 mm in 48 mm with a 2.5 mm wall: its
    // offset ends on the axis, to the last bit, at its narrow end. Where
    // the model's own sum, made at the part's station, leaves it a cavity
    // (on a 220 mm tube, about 17,379 mm^3 of material), the export is that
    // shell; where it does not, solid. Every station and both ways round
    // export the model's volume.
    let mut hollow = 0;
    for x_fore in [0.0, 0.05, 0.1, 0.22, 0.4, 0.8, 1.5] {
        for (fore, aft) in [(0.076, 0.004), (0.004, 0.076)] {
            let s = json!({
                "type": "transition", "shape": "conical", "shape_param": 0.0,
                "length": 0.048, "fore_od": fore, "aft_od": aft, "thickness": 0.0025
            });
            let model = single("t", x_fore, s);
            let what = format!("{fore} to {aft} at {x_fore}");
            let reference = model_volume(&model, "t");
            if reference < 30_000.0 {
                hollow += 1;
            }
            let solids = meshed(&produced(&model, "t", transition));
            within_r3_4(&what, &solids, reference);
        }
    }
    // A 76 to 4 mm transition at 0.22 m, where the model makes it hollow.
    let model = single(
        "t",
        0.22,
        json!({
            "type": "transition", "shape": "conical", "shape_param": 0.0,
            "length": 0.048, "fore_od": 0.076, "aft_od": 0.004, "thickness": 0.0025
        }),
    );
    let reference = model_volume(&model, "t");
    assert!((reference - 17_379.0).abs() < 1.0, "{reference}");
    assert!(hollow >= 1);
}

#[test]
fn shell_cavity_openings_are_the_models() {
    // A transition 3 mm to 98 mm in 4 mm with a 6 mm wall: the offset of
    // its wall starts past the aft plane, so the model holds the cavity at
    // the radius of the narrow end moved along the normal, a through-bore
    // 1.993 mm across; the plain cone offset has no cavity at all. Its
    // neighbours, short and steep with a narrow end that is open, both
    // ways round, conical and ogive, at two stations: the export's end
    // planes are open where the model's are and closed where they are
    // closed, and it holds the model's volume.
    let mut cases = 0;
    for x_fore in [0.0, 0.22] {
        for (shape, param) in [("conical", 0.0), ("ogive", 1.0), ("power", 0.5)] {
            for narrow in [0.001, 0.003, 0.006] {
                for len in [0.002, 0.004, 0.008] {
                    for wall in [0.003, 0.006] {
                        for widening in [true, false] {
                            let (fore, aft) = if widening {
                                (narrow, 0.098)
                            } else {
                                (0.098, narrow)
                            };
                            let s = json!({
                                "type": "transition", "shape": shape, "shape_param": param,
                                "length": len, "fore_od": fore, "aft_od": aft, "thickness": wall
                            });
                            let model = single("t", x_fore, s);
                            let what = format!(
                                "{shape} {fore} to {aft} in {len}, wall {wall}, at {x_fore}"
                            );
                            let want = model_openings(&model, "t");
                            match exported_or_named(&model, "t", transition, TOL) {
                                Ok(Ok(_)) => {}
                                Ok(Err(e)) => {
                                    println!("{what}: refused: {e}");
                                    continue;
                                }
                                Err(e) => panic!("{what}: {e}"),
                            }
                            let got = section_openings(
                                &section(component(&model, "t"), TOL).expect("closes"),
                            );
                            assert_eq!(
                                got.map(open),
                                want.map(open),
                                "{what}: export {got:?} mm, model {want:?} mm"
                            );
                            cases += 1;
                        }
                    }
                }
            }
        }
    }
    println!("{cases} cases exported");
    let x3 = single(
        "t",
        0.0,
        json!({
            "type": "transition", "shape": "conical", "shape_param": 0.0,
            "length": 0.004, "fore_od": 0.003, "aft_od": 0.098, "thickness": 0.006
        }),
    );
    let t = component(&x3, "t");
    assert_eq!(cavity_form(t), Cavity::Model);
    let got = section_openings(&section(t, TOL).expect("closes"));
    assert!((got[0] - 0.99652).abs() < 1.0e-4, "{got:?}");
    assert!((got[1] - 0.99652).abs() < 1.0e-4, "{got:?}");
}

/// Whether a section (metres) leaves a passage along the axis from its fore
/// end plane to its aft one: at every station, the material nearest the
/// axis stays clear of it by more than the finest tolerance (0.001 mm).
fn passage_through(contours: &[Contour2]) -> bool {
    let polys: Vec<Vec<[f64; 2]>> = contours
        .iter()
        .map(|c| rw_solid::mesh::sample::contour_polygon(&contour_mm(c), 0.001).expect("samples"))
        .collect();
    let xs: Vec<f64> = polys.iter().flatten().map(|p| p[0]).collect();
    let (lo, hi) = xs
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
            (a.min(*x), b.max(*x))
        });
    let mut stations: Vec<f64> = xs.clone();
    stations.extend((0..=2000).map(|k| lo + (hi - lo) * f64::from(k) / 2000.0));
    stations.iter().all(|&x| {
        let x = x.clamp(lo + 1.0e-7, hi - 1.0e-7);
        let least = polys
            .iter()
            .flat_map(|poly| {
                (0..poly.len()).filter_map(move |k| {
                    let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
                    if p[0] == q[0] || x < p[0].min(q[0]) || x > p[0].max(q[0]) {
                        return None;
                    }
                    Some(p[1] + (x - p[0]) / (q[0] - p[0]) * (q[1] - p[1]))
                })
            })
            .fold(f64::INFINITY, f64::min);
        least > 0.001
    })
}

#[test]
fn shell_passage_through_the_shoulders_is_the_models() {
    // A transition 5 mm to 98 mm in 4 mm with a 6 mm wall and a shoulder
    // open at each end: the model's cavity runs right through the web
    // (radius 1.986 mm), while the plain offset fills the web and leaves
    // two blind sockets with the same end openings and pieces. The export
    // keeps the passage. Its neighbours: the other way round, one shoulder
    // only, an ogive, a thinner wall and a longer web: wherever the model
    // has a passage right through, the export has one, and the other way.
    let mut cases = 0;
    for shape in ["conical", "ogive"] {
        for (len, wall) in [(0.004, 0.006), (0.004, 0.003), (0.010, 0.006)] {
            for widening in [true, false] {
                for (fore_s, aft_s) in [(true, true), (true, false), (false, true)] {
                    let small = json!({ "length": 0.005, "od": 0.0045, "thickness": 0.001, "capped": false });
                    let large = json!({ "length": 0.030, "od": 0.094, "thickness": 0.002, "capped": false });
                    let (fore_od, aft_od, fs, aft) = if widening {
                        (0.005, 0.098, small, large)
                    } else {
                        (0.098, 0.005, large, small)
                    };
                    let mut s = json!({
                        "type": "transition", "shape": shape, "shape_param": 1.0,
                        "length": len, "fore_od": fore_od, "aft_od": aft_od, "thickness": wall
                    });
                    if fore_s {
                        s["fore_shoulder"] = fs;
                    }
                    if aft_s {
                        s["aft_shoulder"] = aft;
                    }
                    let model = single("t", 0.1, s);
                    let t = component(&model, "t");
                    let what = format!(
                        "{shape} {fore_od} to {aft_od} in {len}, wall {wall}, shoulders {fore_s} {aft_s}"
                    );
                    let held = rw_geom::contours::component_contours(
                        &t.shape,
                        TOL / 1000.0,
                        Cavity::Model,
                        t.x_fore,
                    )
                    .expect("the model's section");
                    let Ok(got) = section(t, TOL) else {
                        println!("{what}: refused");
                        continue;
                    };
                    assert_eq!(
                        passage_through(&got),
                        passage_through(&held),
                        "{what}: the export's passage is not the model's ({:?})",
                        cavity_form(t)
                    );
                    cases += 1;
                }
            }
        }
    }
    assert!(cases > 20, "{cases}");
    let x3 = single(
        "t",
        0.0,
        json!({
            "type": "transition", "shape": "conical", "shape_param": 0.0,
            "length": 0.004, "fore_od": 0.005, "aft_od": 0.098, "thickness": 0.006,
            "fore_shoulder": { "length": 0.005, "od": 0.0045, "thickness": 0.001, "capped": false },
            "aft_shoulder": { "length": 0.030, "od": 0.094, "thickness": 0.002, "capped": false }
        }),
    );
    let t = component(&x3, "t");
    assert_eq!(cavity_form(t), Cavity::Model);
    assert!(passage_through(&section(t, TOL).expect("closes")));
}
