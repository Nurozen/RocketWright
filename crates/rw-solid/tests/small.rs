//! Small parts (`produce/small.rs`): launch lugs, rail buttons and the tubes
//! of a tube fin set go from the evaluated model through their producer and
//! the mesh backend, and each is held against its closed form and the
//! model's own volume (`ComponentGeometry.volume`) within R3.4's bound,
//! `2 x tolerance x surface area`, and against where the model's geometry
//! puts it.
//!
//! The lug and the button are `fixtures/printable-kit`'s; the tube fin set is
//! `fixtures/case4`'s. The sources are embedded at compile time. Lengths
//! here are millimetres unless a value is handed to the model, which is SI.

use std::f64::consts::PI;

use rw_geom::segments::circle_segments;
use rw_model::{
    EvalComponent, EvalOptions, EvaluatedModel, SourceSet, eval, parse_source_with_warnings,
};
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::place::Rest;
use rw_solid::produce::small::{host_radius_mm, launch_lug, rail_button, tube_fin_set};
use rw_solid::produce::{Part, ProduceCtx, produce};
use rw_solid::tree::{IDENTITY, Op, apply, contour_box};
use rw_solid::{SolidErrorKind, Topology};
use serde_json::json;

/// The default chord tolerance, millimetres.
const TOL: f64 = 0.01;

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

fn case4() -> EvaluatedModel {
    evaluated(
        "case4",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/case4/rocket.rw.toml"
        )),
    )
}

fn component<'a>(model: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    model
        .components
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no component {id}: {:#?}", model.diagnostics))
}

fn ctx(model: &EvaluatedModel) -> ProduceCtx<'_> {
    ProduceCtx {
        model,
        tolerance_mm: TOL,
    }
}

/// The model's own geometry of a component.
fn geometry(model: &EvaluatedModel, id: &str) -> rw_geom::ComponentGeometry {
    rw_geom::build(model)
        .components
        .into_iter()
        .find(|g| g.id == id)
        .expect("geometry")
}

/// Every instance of every body in the body frame, meshed with the count of
/// its own largest radius (R3.2: the parts are off the body axis).
fn meshed_all(part: &Part) -> Vec<MeshSolid> {
    let mut out = Vec::new();
    for k in 0..part.bodies.len() {
        let radius = own_radius(&part.bodies[k]);
        let opts = MeshOptions {
            tolerance_mm: TOL,
            segments: circle_segments(radius, TOL),
        };
        for i in 0..part.instances.len() {
            let body = part.body_at(k, i).expect("body");
            let solid = evaluate(&body, &opts).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(solid.parts, part.expect[k].solids, "{}", part.id);
            out.push(solid);
        }
    }
    out
}

fn own_radius(node: &rw_solid::tree::Node) -> f64 {
    match &node.op {
        Op::Transform { child, .. } => own_radius(child),
        Op::Revolve { profile } => contour_box(profile).1[1],
        other => panic!("not a revolve: {other:?}"),
    }
}

/// R3.4 over a set of solids: the summed volume is within `2 x tolerance x
/// summed area` of `reference`. Prints and returns mesh minus reference.
fn within_r3_4(what: &str, solids: &[MeshSolid], reference: f64) -> f64 {
    let volume: f64 = solids.iter().map(|s| s.volume).sum();
    let area: f64 = solids.iter().map(|s| s.area).sum();
    let bound = 2.0 * TOL * area;
    let difference = volume - reference;
    println!(
        "{what}: mesh {volume:.3} mm^3, reference {reference:.3} mm^3, difference {difference:+.3} mm^3, bound {bound:.1} mm^3"
    );
    assert!(
        difference.abs() <= bound,
        "{what}: {volume} is {difference} from {reference}, bound {bound}"
    );
    difference
}

fn tube_volume(od: f64, bore: f64, length: f64) -> f64 {
    PI * 0.25 * (od * od - bore * bore) * length
}

#[test]
fn small_kit_lug_is_a_tube_54_mm_out_at_its_roll() {
    let model = kit();
    let c = component(&model, "lug");
    let part = launch_lug(&ctx(&model), c).unwrap();
    assert_eq!(part.id, "lug");
    assert_eq!(part.expect, [Topology::SIMPLE]);
    assert_eq!(part.rest, Rest::AftDown);
    assert_eq!(part.coaxial_radius_mm, None);
    assert_eq!(part.bodies.len(), 1);
    assert_eq!(part.bodies[0].id, "lug");
    assert_eq!(part.bodies[0].source.as_deref(), Some("lug"));
    let Op::Revolve { profile } = &part.bodies[0].op else {
        panic!("a lug is one revolve");
    };
    // The body starts at 180 mm and the lug 60 mm down it: the profile holds
    // the station; 10 mm by 8 mm.
    let (lo, hi) = contour_box(profile);
    assert_eq!((lo, hi), ([240.0, 4.0], [280.0, 5.0]));
    // The dispatch reaches the same producer.
    assert_eq!(produce(&ctx(&model), c).unwrap(), part);

    // One instance: a shift to the lug's axis, 49 + 5 mm out, at the
    // model's roll, which is where the model's geometry puts it.
    assert_eq!(part.instances.len(), 1);
    let m = part.instances[0];
    let g = geometry(&model, "lug");
    let off = g.instances[0].offset;
    for k in 0..3 {
        assert!((m[k][3] - off[k] * 1000.0).abs() < 1e-6, "{m:?} {off:?}");
    }
    assert!(((m[1][3] * m[1][3] + m[2][3] * m[2][3]).sqrt() - 54.0).abs() < 1e-6);
    let roll = g.instances[0].roll;
    assert!((m[2][3].atan2(m[1][3]) - roll).abs() < 1e-7, "{roll} {m:?}");

    let solids = meshed_all(&part);
    let b = solids[0].bbox;
    assert_eq!([b.min[0], b.max[0]], [240.0, 280.0]);
    let closed = tube_volume(10.0, 8.0, 40.0);
    within_r3_4("kit lug against its closed form", &solids, closed);
    within_r3_4("kit lug against the model", &solids, g.volume * 1.0e9);
}

#[test]
fn small_kit_button_stands_on_its_base_on_the_body() {
    let model = kit();
    let c = component(&model, "button");
    let part = rail_button(&ctx(&model), c).unwrap();
    assert_eq!(produce(&ctx(&model), c).unwrap(), part);
    assert_eq!(part.rest, Rest::AsBuilt);
    assert_eq!(part.coaxial_radius_mm, None);
    assert_eq!(part.expect, [Topology::SIMPLE]);
    assert_eq!(part.bodies[0].id, "button");

    // As built: axis +Z, foot on z = 0, 10 mm tall, 11 mm across.
    let opts = MeshOptions {
        tolerance_mm: TOL,
        segments: circle_segments(5.5, TOL),
    };
    let flat = evaluate(&part.bodies[0], &opts).unwrap();
    assert_eq!(flat.parts, 1);
    assert_eq!([flat.bbox.min[2], flat.bbox.max[2]], [0.0, 10.0]);
    for k in 0..2 {
        assert!((flat.bbox.min[k] + 5.5).abs() < 1e-9 && (flat.bbox.max[k] - 5.5).abs() < 1e-9);
    }
    // Base and flange 2.5 mm each (a quarter of the height), 11 mm across;
    // a 6 mm neck between them.
    let closed = PI * (5.5 * 5.5 * 5.0 + 3.0 * 3.0 * 5.0);
    within_r3_4(
        "kit button against its closed form",
        std::slice::from_ref(&flat),
        closed,
    );
    let g = geometry(&model, "button");
    within_r3_4("kit button against the model", &[flat], g.volume * 1.0e9);

    // In the body frame: the foot's centre on the body surface at the
    // model's mid station and roll, the axis pointing out from the body.
    assert_eq!(part.instances.len(), 1);
    let m = part.instances[0];
    let mid = 1000.0 * 0.5 * (c.x_fore + c.x_aft);
    let foot = apply(&m, [0.0, 0.0, 0.0]);
    let top = apply(&m, [0.0, 0.0, 10.0]);
    let (s, co) = g.instances[0].roll.sin_cos();
    let want = |r: f64| [mid, r * co, r * s];
    for k in 0..3 {
        assert!((foot[k] - want(49.0)[k]).abs() < 1e-6, "{foot:?}");
        assert!((top[k] - want(59.0)[k]).abs() < 1e-6, "{top:?}");
    }
    // The model's geometry draws it in the same box.
    let solids = meshed_all(&part);
    for k in 0..3 {
        assert!((solids[0].bbox.min[k] - g.bbox.min[k] * 1000.0).abs() < 0.02);
        assert!((solids[0].bbox.max[k] - g.bbox.max[k] * 1000.0).abs() < 0.02);
    }
}

#[test]
fn small_button_with_no_neck_is_two_discs() {
    let mut model = kit();
    let c = model
        .components
        .iter_mut()
        .find(|c| c.id == "button")
        .unwrap();
    c.shape = serde_json::from_value(json!({ "type": "rail_button", "od": 0.011,
        "id": 0.0, "height": 0.01, "base_height": 0.0025, "flange_height": 0.0025 }))
    .unwrap();
    let part = rail_button(&ctx(&model), component(&model, "button")).unwrap();
    let ids: Vec<&str> = part.bodies.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["button-part1", "button-part2"]);
    assert_eq!(part.expect, [Topology::SIMPLE; 2]);
    let solids = meshed_all(&part);
    within_r3_4(
        "neckless button against its closed form",
        &solids,
        PI * 5.5 * 5.5 * 5.0,
    );
}

#[test]
fn small_case4_tube_fins_are_six_tubes_round_the_body() {
    let model = case4();
    let c = component(&model, "tube_fin_set");
    let part = tube_fin_set(&ctx(&model), c).unwrap();
    assert_eq!(produce(&ctx(&model), c).unwrap(), part);
    assert_eq!(part.rest, Rest::AftDown);
    assert_eq!(part.coaxial_radius_mm, None);
    assert_eq!(part.bodies.len(), 1);
    assert_eq!(part.instances.len(), 6);

    // Each tube sits where the model's geometry draws it.
    let g = geometry(&model, "tube_fin_set");
    assert_eq!(g.instances.len(), 6);
    for (m, i) in part.instances.iter().zip(&g.instances) {
        for k in 0..3 {
            assert!((m[k][3] - i.offset[k] * 1000.0).abs() < 1e-6, "{m:?}");
        }
    }
    // Instances differ: six tubes, not one six times.
    for a in 0..6 {
        for b in a + 1..6 {
            assert_ne!(part.instances[a], part.instances[b]);
        }
    }
    let solids = meshed_all(&part);
    assert_eq!(solids.len(), 6);
    let (od, bore, length) = (24.7904, 24.13, 76.2);
    within_r3_4(
        "case4 tube fins against their closed form",
        &solids,
        6.0 * tube_volume(od, bore, length),
    );
    within_r3_4(
        "case4 tube fins against the model",
        &solids,
        g.volume * 1.0e9,
    );
}

#[test]
fn small_producers_refuse_what_they_cannot_build() {
    let model = kit();
    let ctx = ctx(&model);
    let body = component(&model, "body");
    for producer in [launch_lug, rail_button, tube_fin_set] {
        let e = producer(&ctx, body).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest, "{e}");
    }
    // A lug with no wall has no volume.
    let mut model = kit();
    let c = model.components.iter_mut().find(|c| c.id == "lug").unwrap();
    c.shape = serde_json::from_value(
        json!({ "type": "launch_lug", "length": 0.04, "od": 0.01, "id": 0.01 }),
    )
    .unwrap();
    let e = produce(&self::ctx(&model), component(&model, "lug")).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable, "{e}");
    assert_eq!(e.component.as_deref(), Some("lug"));
    // A button with no height has none either.
    let c = model
        .components
        .iter_mut()
        .find(|c| c.id == "button")
        .unwrap();
    c.shape = serde_json::from_value(json!({ "type": "rail_button", "od": 0.011,
        "id": 0.006, "height": 0.0, "base_height": 0.0, "flange_height": 0.0 }))
    .unwrap();
    let e = produce(&self::ctx(&model), component(&model, "button")).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable, "{e}");
    // The identity is never an instance of a part off the axis.
    let part = launch_lug(&self::ctx(&kit()), component(&kit(), "lug")).unwrap();
    assert!(part.instances.iter().all(|m| *m != IDENTITY));
}

/// C3's sibling: a tube fin set on a conical nose stands where the model's
/// geometry stands it, on the cone under its middle, not at the radius of
/// its fore anchor; and the surface a lug or a rail button is fused down to
/// is the cone under its middle too. The nose is 200 mm long on a 100 mm
/// base, so its radius at station `x` is `x / 4`.
#[test]
fn small_parts_on_a_cone_stand_where_the_model_puts_them() {
    let model = evaluated(
        "cone",
        r#"
schema = 1
name = "Cone parts"

[c.nose]
type = "nose_cone"
shape = "conical"
length = "200 mm"
od = "100 mm"
thickness = "2 mm"

[c.lug]
type = "launch_lug"
attach = { to = "nose.tip", at = "fore", offset = "80 mm" }
length = "40 mm"
od = "10 mm"
id = "8 mm"

[c.tubes]
type = "tube_fin_set"
attach = { to = "nose.tip", at = "fore", offset = "120 mm" }
count = 3
length = "40 mm"
od = "12 mm"
id = "10 mm"

[c.button]
type = "rail_button"
attach = { to = "nose.tip", at = "fore", offset = "150 mm" }
od = "11 mm"
id = "6 mm"
height = "10 mm"
"#,
    );
    assert_eq!(model.components.len(), 4, "{:#?}", model.diagnostics);
    let r = |m: &rw_solid::tree::Mat34| (m[1][3] * m[1][3] + m[2][3] * m[2][3]).sqrt();
    // Tube fins: the cone's radius at 140 mm, 35 mm, plus 6 mm.
    let tubes = tube_fin_set(&ctx(&model), component(&model, "tubes")).unwrap();
    let g = geometry(&model, "tubes");
    assert_eq!(tubes.instances.len(), g.instances.len());
    for (m, i) in tubes.instances.iter().zip(&g.instances) {
        assert!(
            (i.offset[1].hypot(i.offset[2]) * 1000.0 - 41.0).abs() < 1e-6,
            "{i:?}"
        );
        assert!((r(m) - 41.0).abs() < 1e-6, "{m:?}");
    }
    // The model gives the lug and the button a radial of their own, and
    // they stand at it; the surface under them is the cone's at their
    // middle, 100 mm and 155.5 mm down.
    let nose = component(&model, "nose");
    for (id, middle) in [("lug", 100.0), ("button", 155.5)] {
        let c = component(&model, id);
        let surface = host_radius_mm(Some(nose), c);
        assert!((surface - middle / 4.0).abs() < 1e-6, "{id}: {surface}");
    }
    let lug = launch_lug(&ctx(&model), component(&model, "lug")).unwrap();
    let off = geometry(&model, "lug").instances[0].offset;
    assert!((r(&lug.instances[0]) - off[1].hypot(off[2]) * 1000.0).abs() < 1e-6);
    rail_button(&ctx(&model), component(&model, "button")).unwrap();
}

/// A lug, a tube fin set and a rail button whose middle lies past the
/// end of the tube they are on stand where the model's geometry (viewport
/// and mass) stands them, fore or aft of the tube, with a body part after
/// the tube in model order or none. The model takes the first body part
/// before the component that reaches its middle, and failing that its
/// `fore` anchor's radius as the surface, to which a lug and a tube fin add
/// half their diameter.
#[test]
fn small_parts_past_the_end_of_their_tube_stand_where_the_model_puts_them() {
    let parts = |at: &str, offset: &str| {
        format!(
            r#"
[c.tubes]
type = "tube_fin_set"
attach = {{ to = "body.{at}", at = "fore", offset = "{offset}" }}
count = 3
length = "40 mm"
od = "12 mm"
id = "10 mm"

[c.lug]
type = "launch_lug"
attach = {{ to = "body.{at}", at = "fore", offset = "{offset}" }}
length = "40 mm"
od = "10 mm"
id = "8 mm"

[c.button]
type = "rail_button"
attach = {{ to = "body.{at}", at = "fore", offset = "{offset}" }}
od = "11 mm"
id = "6 mm"
height = "10 mm"
"#
        )
    };
    let body = r#"
schema = 1
name = "Overhang"

[c.nose]
type = "nose_cone"
shape = "conical"
length = "100 mm"
od = "60 mm"
thickness = "2 mm"

[c.body]
type = "body_tube"
attach = { to = "nose.aft" }
length = "200 mm"
od = "60 mm"
id = "57 mm"
"#;
    let boattail = r#"
[c.boattail]
type = "transition"
attach = { to = "body.aft" }
shape = "conical"
length = "60 mm"
fore_od = "60 mm"
aft_od = "40 mm"
thickness = "2 mm"
"#;
    let cases = [
        ("aft, -10 mm", parts("aft", "-10 mm"), ""),
        ("aft, 0 mm", parts("aft", "0 mm"), ""),
        (
            "aft, -10 mm, a boattail first",
            parts("aft", "-10 mm"),
            boattail,
        ),
        ("fore, -30 mm", parts("fore", "-30 mm"), ""),
    ];
    for (what, parts, before) in cases {
        let model = evaluated(what, &format!("{body}{before}{parts}"));
        let r = |m: &rw_solid::tree::Mat34| (m[1][3] * m[1][3] + m[2][3] * m[2][3]).sqrt();
        for id in ["tubes", "lug"] {
            let c = component(&model, id);
            let part = produce(&ctx(&model), c).unwrap_or_else(|e| panic!("{what} {id}: {e}"));
            let g = geometry(&model, id);
            assert_eq!(part.instances.len(), g.instances.len(), "{what} {id}");
            for (m, i) in part.instances.iter().zip(&g.instances) {
                let want = i.offset[1].hypot(i.offset[2]) * 1000.0;
                assert!(
                    (r(m) - want).abs() < 1e-6,
                    "{what} {id}: export {} mm, model {want} mm",
                    r(m)
                );
            }
        }
        // The whole rocket in the body frame holds them there too.
        let whole = rw_solid::plan::plan_rocket(
            &model,
            &rw_solid::PartRequest {
                format: rw_solid::PartFormat::Stl,
                placement: Some(rw_solid::place::Placement::Design),
                ..rw_solid::PartRequest::default()
            },
            rw_solid::BuildCaps::default(),
        )
        .unwrap_or_else(|e| panic!("{what}: {e}"));
        for id in ["tubes", "lug", "button"] {
            let g = geometry(&model, id);
            let mut got: Option<rw_solid::tree::Bbox> = None;
            for s in whole.solids.iter().filter(|s| s.component_ids == [id]) {
                let b = rw_solid::tree::bounds(&s.tree, &s.place).expect("bounds");
                got = Some(got.map_or(b, |a| rw_solid::tree::Bbox {
                    min: [0, 1, 2].map(|k| a.min[k].min(b.min[k])),
                    max: [0, 1, 2].map(|k| a.max[k].max(b.max[k])),
                }));
            }
            let got = got.unwrap_or_else(|| panic!("{what}: no {id} in the whole rocket"));
            for k in 0..3 {
                for (a, b) in [(got.min[k], g.bbox.min[k]), (got.max[k], g.bbox.max[k])] {
                    assert!(
                        (a - b * 1000.0).abs() < 0.05,
                        "{what} {id} whole rocket: {got:?} against the model's {:?}",
                        g.bbox
                    );
                }
            }
        }
        let c = component(&model, "button");
        let part = produce(&ctx(&model), c).unwrap_or_else(|e| panic!("{what} button: {e}"));
        let g = geometry(&model, "button");
        let base = g.bbox.min[1] * 1000.0;
        assert!(
            (part.instances[0][1][3] - base).abs() < 1e-6,
            "{what} button: export {} mm, model {base} mm",
            part.instances[0][1][3]
        );
    }
}
