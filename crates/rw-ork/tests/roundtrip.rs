//! `.ork` export → import round trip on a RocketWright-authored snippet:
//! evaluated component ids and dimensions survive within 1e-9 m.

use std::collections::BTreeMap;

use rw_model::{EvalOptions, EvaluatedModel};
use rw_ork::export::write_ork;
use rw_ork::{ImportOptions, OrkFiles, import};
use serde_json::Value;

const SNIPPETS: [&str; 2] = [
    include_str!("data/simple.ork.xml"),
    include_str!("data/two_stage.ork.xml"),
];

fn eval(xml: &[u8]) -> (EvaluatedModel, rw_ork::OrkImport) {
    let imp = import(
        &OrkFiles {
            xml: xml.to_vec(),
            files: BTreeMap::new(),
        },
        &ImportOptions::default(),
    )
    .expect("imports");
    let m = rw_model::eval(&imp.source_set(None), &EvalOptions::default());
    (m, imp)
}

fn close(a: &Value, b: &Value, path: &str) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            assert!((x - y).abs() <= 1e-9, "{path}: {x} vs {y}");
        }
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                close(v, y.get(k).unwrap_or(&Value::Null), &format!("{path}/{k}"));
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            assert_eq!(x.len(), y.len(), "{path}");
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                close(p, q, &format!("{path}/{i}"));
            }
        }
        _ => assert_eq!(a, b, "{path}"),
    }
}

#[test]
fn export_then_import_keeps_ids_and_dimensions() {
    for s in SNIPPETS {
        round_trip(s);
    }
}

fn round_trip(snippet: &str) {
    let (a, imp) = eval(snippet.as_bytes());
    let source = imp.rocket.c.clone();
    let out = write_ork(&a, &source, &|_| None, "RocketWright test");
    let (b, _) = eval(out.xml.as_bytes());
    let ids = |m: &EvaluatedModel| {
        m.components
            .iter()
            .map(|c| c.id.clone())
            .collect::<Vec<_>>()
    };
    let (mut ia, mut ib) = (ids(&a), ids(&b));
    ia.sort();
    ib.sort();
    assert_eq!(ia, ib);
    for ca in &a.components {
        let cb = b.components.iter().find(|c| c.id == ca.id).unwrap();
        assert_eq!(ca.component_type(), cb.component_type(), "{}", ca.id);
        assert!((ca.x_fore - cb.x_fore).abs() <= 1e-9, "{} x_fore", ca.id);
        close(
            &serde_json::to_value(&ca.shape).unwrap(),
            &serde_json::to_value(&cb.shape).unwrap(),
            &ca.id,
        );
    }
    // UUIDs carry over.
    let (_, again) = eval(out.xml.as_bytes());
    for (id, uuid) in &imp.uuids {
        assert_eq!(again.uuids.get(id), Some(uuid), "{id}");
    }
}

/// A stage mass/CG override that covers its subcomponents (oracle case 5)
/// imports as `[stage.<id>] override` and survives the round trip; one that
/// leaves them out is dropped with a diagnostic.
#[test]
fn stage_override_round_trips() {
    let with = |extra: &str| {
        include_str!("data/two_stage.ork.xml").replacen(
            "<name>Sustainer</name>",
            &format!("<name>Sustainer</name>{extra}"),
            1,
        )
    };
    let xml = with(
        "<overridemass>0.5</overridemass><overridecg>0.1</overridecg>\
         <overridesubcomponents>true</overridesubcomponents>",
    );
    let (a, imp) = eval(xml.as_bytes());
    assert!(imp.rocket.stage["sustainer"].overrides.is_some());
    let oa = a.stages[0].overrides.clone().expect("stage override");
    assert!((oa.mass.unwrap() - 0.5).abs() < 1e-12);
    assert!((oa.cg.unwrap() - (a.stages[0].x_fore + 0.1)).abs() < 1e-12);
    let out = write_ork(&a, &imp.rocket.c, &|_| None, "RocketWright test");
    let (b, _) = eval(out.xml.as_bytes());
    assert_eq!(b.stages[0].overrides, Some(oa));

    let xml = with("<overridemass>0.5</overridemass>");
    let (a, imp) = eval(xml.as_bytes());
    assert!(a.stages[0].overrides.is_none());
    assert!(
        imp.diagnostics
            .iter()
            .any(|d| d.message.contains("leaves out the subcomponents"))
    );
}

/// A rail button's base and flange heights import (an explicit 0 stays 0,
/// an absent one takes the `height / 4` default) and survive the round trip.
#[test]
fn rail_button_heights_round_trip() {
    let lug = "<launchlug>
                <name>Launch lug</name>
                <id>00000000-0000-4000-8000-00000000000a</id>
                <axialoffset method=\"middle\">0.0</axialoffset>
                <radialdirection>30.0</radialdirection>
                <radius>0.0025</radius>
                <thickness>0.0005</thickness>
                <length>0.03</length>
              </launchlug>";
    let button = |heights: &str| {
        format!(
            "<railbutton><name>Rail Button</name>\
             <id>00000000-0000-4000-8000-00000000000a</id>\
             <axialoffset method=\"middle\">0.0</axialoffset>\
             <outerdiameter>0.0097</outerdiameter><innerdiameter>0.008</innerdiameter>\
             <height>0.0097</height>{heights}</railbutton>"
        )
    };
    let base = include_str!("data/simple.ork.xml");
    assert!(base.contains(lug));
    let shape = |xml: &str| {
        let (m, _) = eval(xml.as_bytes());
        m.components
            .iter()
            .find_map(|c| match c.shape {
                rw_model::EvalShape::RailButton {
                    base_height,
                    flange_height,
                    ..
                } => Some((base_height, flange_height)),
                _ => None,
            })
            .expect("rail button")
    };
    let xml = base.replacen(
        lug,
        &button("<baseheight>0.002</baseheight><flangeheight>0.0</flangeheight>"),
        1,
    );
    assert_eq!(shape(&xml), (0.002, 0.0));
    round_trip(&xml);
    let xml = base.replacen(lug, &button(""), 1);
    let (b, f) = shape(&xml);
    assert!((b - 0.0097 / 4.0).abs() < 1e-15 && (f - 0.0097 / 4.0).abs() < 1e-15);
    round_trip(&xml);
}

#[test]
fn wedge_fin_exports_as_airfoil_and_records_approximation() {
    let base = include_str!("data/simple.ork.xml");
    let (mut m, imp) = eval(base.as_bytes());
    let mut fin_id = None;
    for c in &mut m.components {
        if let rw_model::EvalShape::TrapezoidalFinSet { fins, .. } = &mut c.shape {
            fins.cross_section = rw_model::FinCrossSection::Wedge;
            fin_id = Some(c.id.clone());
        }
    }
    let fin_id = fin_id.expect("fixture has a trapezoidal fin set");
    let out = write_ork(&m, &imp.rocket.c, &|_| None, "RocketWright test");
    assert!(out.xml.contains("<crosssection>airfoil</crosssection>"));
    assert_eq!(out.approximated.len(), 1);
    assert!(
        out.approximated[0].contains(&fin_id) && out.approximated[0].contains("airfoil"),
        "unexpected approximated entry: {:?}",
        out.approximated
    );
}

/// A rocket written in RocketWright's own format, evaluated, with its
/// source components.
fn authored(text: &str) -> (EvaluatedModel, BTreeMap<String, rw_model::Component>) {
    let (doc, warnings) = rw_model::parse_source_with_warnings("rocket.rw.toml", text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let rw_model::SourceDoc::Rocket(rocket) = &doc else {
        panic!("not a rocket document");
    };
    let source = rocket.c.clone();
    let mut set = rw_model::SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    let m = rw_model::eval(&set, &EvalOptions::default());
    assert!(m.diagnostics.is_empty(), "{:#?}", m.diagnostics);
    (m, source)
}

/// A hole cut in a ring, bulkhead or engine block (D10) has no place in the
/// format: it is left out and listed in `skipped`. A cut in a tube is written
/// as before.
#[test]
fn cuts_in_a_ring_bulkhead_or_engine_block_are_skipped() {
    let (m, source) = authored(
        r#"
[c.nose]
type = "nose_cone"
shape = "ogive"
length = "150 mm"
od = "54 mm"
thickness = "2 mm"

[c.body]
type = "body_tube"
attach = { to = "nose.base" }
length = "300 mm"
od = "54 mm"
id = "50 mm"

[c.plate]
type = "bulkhead"
attach = { to = "body.fore", at = "fore", offset = "100 mm" }
length = "6 mm"

[c.mount]
type = "inner_tube"
attach = { to = "body.aft", at = "aft" }
length = "100 mm"
od = "26 mm"
id = "24 mm"

[c.ring]
type = "centering_ring"
attach = { to = "mount.fore", at = "fore" }
length = "6 mm"
id = "26 mm"

[c.block]
type = "engine_block"
attach = { to = "mount.inner", at = "fore" }
length = "5 mm"
od = "24 mm"
id = "12 mm"

[c.vents]
type = "bulkhead"
name = "Ring vents"
attach = { to = "ring.fore", at = "fore", radial = "19 mm" }
instances = { count = 3, pattern = "radial" }
cut = true
length = "6 mm"
od = "6 mm"

[c.port]
type = "bulkhead"
name = "Plate port"
attach = { to = "plate.fore", at = "fore" }
cut = true
length = "6 mm"
od = "8 mm"

[c.wire]
type = "bulkhead"
name = "Block wire hole"
attach = { to = "block.fore", at = "fore", radial = "9 mm" }
cut = true
length = "5 mm"
od = "2 mm"

[c.window]
type = "bulkhead"
name = "Tube cut"
attach = { to = "body.fore", at = "fore", offset = "20 mm" }
cut = true
length = "6 mm"
od = "10 mm"
"#,
    );
    let parent = |id: &str| {
        let c = m.components.iter().find(|c| c.id == id).unwrap();
        c.parent.clone().unwrap()
    };
    assert_eq!(
        [parent("vents"), parent("port"), parent("wire")],
        ["ring", "plate", "block"]
    );
    assert_eq!(parent("window"), "body");

    let out = write_ork(&m, &source, &|_| None, "RocketWright test");
    let mut skipped = out.skipped.clone();
    skipped.sort();
    assert_eq!(skipped, ["port", "vents", "wire"]);
    for name in ["Ring vents", "Plate port", "Block wire hole"] {
        assert!(!out.xml.contains(name), "`{name}` was written");
    }
    assert!(out.xml.contains("<name>Tube cut</name>"), "tube cuts stay");

    // What was written reads back as the same parts, minus the three cuts.
    let (back, _) = eval(out.xml.as_bytes());
    let mut ids: Vec<&str> = back.components.iter().map(|c| c.id.as_str()).collect();
    ids.sort();
    assert_eq!(
        ids,
        ["block", "body", "mount", "nose", "plate", "ring", "window"]
    );
    for id in ["ring", "plate", "block"] {
        let c = back.components.iter().find(|c| c.id == id).unwrap();
        assert!(c.children.is_empty(), "{id} has children");
    }
}

/// A custom part has no counterpart: what flies is its mass, where it is.
#[test]
fn a_custom_part_is_written_as_a_mass_object() {
    let (mut m, mut source) = authored(
        r#"
name = "Part"
[c.nose]
type = "nose_cone"
shape = "ogive"
length = "100 mm"
od = "50 mm"
[c.body]
type = "body_tube"
attach = { to = "nose.base" }
length = "300 mm"
od = "50 mm"
id = "48 mm"
[c.rail]
type = "mass_component"
mass = "1 g"
length = "60 mm"
od = "10 mm"
attach = { to = "body.fore", at = "fore", offset = "40 mm" }
"#,
    );
    let rail = m.components.iter_mut().find(|c| c.id == "rail").unwrap();
    // Two copies, 20 mm apart along the tube and each 10 mm off its axis on
    // the same side; 12 g each.
    rail.shape = serde_json::from_value(serde_json::json!({
        "type": "part", "document": "rail", "status": "current", "key": "k", "mass": 0.012,
        "solid": {
            "bodies": 1, "volume": 1.0e-5, "area": 0.01,
            "center": [0.025, 0.01, 0.0], "inertia": [1e-9, 1e-9, 1e-9, 0.0, 0.0, 0.0],
            "min": [0.005, 0.005, -0.005], "max": [0.065, 0.015, 0.005]
        }
    }))
    .unwrap();
    let mut second = rail.instances[0].clone();
    second.index = 1;
    second.offset = [0.02, 0.0, 0.0];
    rail.instances.push(second);
    source.remove("rail");
    let out = write_ork(&m, &source, &|_| None, "RocketWright test");
    assert_eq!(out.skipped, Vec::<String>::new());
    assert_eq!(
        out.approximated,
        ["rail: custom part written as a mass object"]
    );

    let (back, _) = eval(out.xml.as_bytes());
    let c = back.components.iter().find(|c| c.id == "rail").unwrap();
    let rw_model::EvalShape::MassComponent {
        mass, length, od, ..
    } = c.shape
    else {
        panic!("{:?}", c.shape);
    };
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} vs {b}");
    near(mass, 0.024);
    near(length, 0.06);
    near(od, 0.03);
    near(c.x_fore, 0.14);
    near(c.radial, 0.01);
    // 20 mm into the first copy, which starts at 140 mm; half the spacing on.
    near(c.overrides.as_ref().unwrap().cg.unwrap(), 0.17);

    // Not built: the stated mass, and a word about the rest.
    let rail = m.components.iter_mut().find(|c| c.id == "rail").unwrap();
    let rw_model::EvalShape::Part(p) = &mut rail.shape else {
        unreachable!()
    };
    p.status = rw_model::PartStatus::Pending;
    p.solid = None;
    let out = write_ork(&m, &source, &|_| None, "RocketWright test");
    assert!(
        out.approximated[0].contains("not built"),
        "{:?}",
        out.approximated
    );
    assert!(out.xml.contains("<mass>0.024</mass>"), "{}", out.xml);
}

/// The format repeats what is in a cluster in every tube of it, so a part there
/// is written once, where it is in its own tube.
#[test]
fn a_custom_part_in_a_cluster_weighs_what_it_does_here() {
    let (mut m, mut source) = authored(
        r#"
name = "Cluster"
[c.nose]
type = "nose_cone"
shape = "ogive"
length = "100 mm"
od = "80 mm"
[c.body]
type = "body_tube"
attach = { to = "nose.base" }
length = "300 mm"
od = "80 mm"
id = "78 mm"
[c.pods]
type = "inner_tube"
attach = { to = "body.aft", at = "aft" }
length = "120 mm"
od = "24 mm"
id = "22 mm"
instances = { count = 3, pattern = "cluster", preset = "3-ring", scale = "30 mm", start = "20 deg" }
[c.liner]
type = "inner_tube"
attach = { to = "pods.fore", at = "fore" }
length = "100 mm"
od = "21 mm"
id = "20 mm"
[c.sled]
type = "mass_component"
mass = "1 g"
length = "60 mm"
od = "10 mm"
attach = { to = "liner.fore", at = "fore", offset = "10 mm" }
[c.beside]
type = "mass_component"
mass = "1 g"
length = "60 mm"
od = "10 mm"
attach = { to = "body.fore", at = "fore", offset = "10 mm" }
"#,
    );
    for id in ["sled", "beside"] {
        let c = m.components.iter_mut().find(|c| c.id == id).unwrap();
        c.shape = serde_json::from_value(serde_json::json!({
            "type": "part", "document": id, "status": "current", "key": "k", "mass": 0.1,
            "solid": {
                "bodies": 1, "volume": 1.0e-5, "area": 0.01,
                "center": [0.025, 0.004, 0.0], "inertia": [1e-9, 1e-9, 1e-9, 0.0, 0.0, 0.0],
                "min": [0.0, -0.005, -0.005], "max": [0.06, 0.005, 0.005]
            }
        }))
        .unwrap();
        source.remove(id);
    }
    let out = write_ork(&m, &source, &|_| None, "RocketWright test");
    assert_eq!(out.xml.matches("<clusterconfiguration>").count(), 1);
    assert_eq!(
        out.xml.matches("<mass>0.1</mass>").count(),
        2,
        "{}",
        out.xml
    );

    let (back, _) = eval(out.xml.as_bytes());
    for id in ["sled", "beside"] {
        let of = |m: &EvaluatedModel| m.components.iter().find(|c| c.id == id).unwrap().clone();
        let (was, is) = (of(&m), of(&back));
        assert_eq!(was.instances.len(), is.instances.len(), "{id}");
        let rw_model::EvalShape::MassComponent { mass, .. } = is.shape else {
            panic!("{:?}", is.shape);
        };
        assert!((mass - 0.1).abs() < 1e-12, "{id}: {mass}");
        let cg = is.overrides.as_ref().unwrap().cg.unwrap();
        assert!((cg - was.x_fore - 0.025).abs() < 1e-9, "{id}: {cg}");
        // Every copy, across the rocket.
        for (a, b) in was.instances.iter().zip(&is.instances) {
            let at = |c: &rw_model::EvalComponent, i: &rw_model::EvalInstance, y: f64| {
                let (s, k) = (c.roll + i.roll).sin_cos();
                let y = c.radial + y;
                [i.offset[1] + k * y, i.offset[2] + s * y]
            };
            let (p, q) = (at(&was, a, 0.004), at(&is, b, 0.0));
            assert!((p[0] - q[0]).hypot(p[1] - q[1]) < 1e-9, "{id}: {p:?} {q:?}");
        }
    }
}
