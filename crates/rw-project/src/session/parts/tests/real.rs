//! With the kernel itself. These run when `RW_CAD_WORKER` names a CAD worker
//! that has one, and are skipped (with a line that says so) without: everything
//! else here uses the stand-in, whose numbers are made up.

use rw_api::DesignCheckIn;
use rw_check::{CheckReport, SolidMeets, SolidsState};
use rw_model::MountStatus;
use rw_part::worker::{FeatureStatus, PartBuilt};
use serde_json::json;
use std::time::Duration;

use super::*;
use crate::cad::{CadConfig, CadSupervisor, WORKER_ENV, doctor};
use crate::testutil::copy_dir;

/// A session with the kernel on `fixture`, all of its parts built. `None`
/// without one.
fn with_kernel(tag: &str, fixture: &str, more: &[(&str, &str)]) -> Option<(TempDir, Session)> {
    let named = std::env::var_os(WORKER_ENV);
    let found = named.map(|_| doctor(&CadSupervisor::new(CadConfig::default())));
    let kernel = found.and_then(|d| d.kernel);
    if kernel.is_none_or(|k| k.solidcraft.ends_with("double")) {
        println!("skipped: {WORKER_ENV} names no CAD worker with a kernel");
        return None;
    }
    let d = TempDir::new(tag);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    copy_dir(&fixtures.join(fixture), d.path());
    for (path, text) in more {
        write(&d, path, text);
    }
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    s.fill_parts().unwrap();
    Some((d, s))
}

fn built(s: &Session, id: &str) -> Arc<PartBuilt> {
    let b = s.part_built(id).unwrap();
    for f in &b.features {
        assert_eq!(f.status, FeatureStatus::Ok, "{f:?}");
    }
    b
}

/// A slug across the wall of the simple rocket's tube, 80 mm behind its front
/// end, that the tube turns down to its bore; and the edge that leaves, broken.
const SLUG: &str = r#"format = 1
name = "Slug"
next_id = 6

[[features]]
id = "f1"
name = "Station"
kind = "plane"
base = { plane = "yz" }
offset = "200 mm"

[[features]]
id = "f2"
name = "Outline"
kind = "sketch"
on = { plane = "f1" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "c1", type = "circle", center = "p1", radius = 14.3 },
]

[[features]]
id = "f3"
name = "Slug"
kind = "extrude"
profiles = { sketch = "f2" }
distance = "40 mm"
operation = "new_body"

[[features]]
id = "f4"
name = "Fit the tube"
kind = "boolean"
operation = "subtract"
target = { body = "f3" }
tools = [{ component = "body" }]

[[features]]
id = "f5"
name = "Break the edge"
kind = "chamfer"
edges = [{ edge = "f3:start|f4:body/bore" }]
distance = "1 mm"
"#;

#[test]
fn a_part_cut_with_the_bore_of_a_tube_follows_its_diameter() {
    let slug = rw_part::document::format_text("parts/x.part.toml", SLUG).unwrap();
    let Some((d, mut s)) = with_kernel("rk-cut", "simple", &[("parts/slug.part.toml", &slug)])
    else {
        return;
    };
    // A plug of the bore, 40 mm long, less a chamfer of 1 mm around its front.
    let plug = |r: f64| std::f64::consts::PI * (r * r * 40.0 - (r - 1.0 / 3.0)) * 1e-9;
    #[track_caller]
    fn near(got: f64, want: f64) {
        assert!((got - want).abs() < 1e-7 * want, "{got}, not {want}");
    }
    near(volume(&s, "slug"), plug(14.1));
    let bore = |s: &Session| {
        let b = built(s, "slug");
        b.named.iter().any(|n| n.name == "f4:body/bore" && n.exact)
    };
    assert!(bore(&s));
    let key = |s: &Session| s.model.parts["slug"].key.clone();
    let was = key(&s);
    patched(s.execute(&set("/c/body/id", "28 mm"), &ctx())).unwrap();
    assert_eq!(status(&s, "slug"), PartStatus::Current);
    near(volume(&s, "slug"), plug(14.0));
    assert_ne!(key(&s), was);
    // A longer tube: built again, the same part, and no reference lost.
    let was = key(&s);
    let out = patched(s.execute(&set("/params/body_length/value", "450 mm"), &ctx())).unwrap();
    assert_eq!(out.warnings, [""; 0]);
    assert_eq!(status(&s, "slug"), PartStatus::Current);
    assert_ne!(key(&s), was);
    assert!(bore(&s));
    near(volume(&s, "slug"), plug(14.0));
    assert_true(&d, &s);
}

#[test]
fn a_part_on_the_bore_of_a_tube_follows_its_diameter() {
    let Some((d, mut s)) = with_kernel("rk-rail", "night-launch-lit", &[]) else {
        return;
    };
    let waits = |s: &Session| -> Vec<String> {
        let all = s.report.diagnostics.iter();
        all.filter(|d| d.code == "RW-W153" || d.code == "RW-W151")
            .map(|d| d.message.clone())
            .collect()
    };
    assert_eq!(waits(&s), [""; 0]);
    let states = s.placed_states();
    let mounts = states.values().filter_map(|(p, _)| p.mount.as_ref());
    let mounts: Vec<MountStatus> = mounts.map(|m| m.status).collect();
    assert_eq!(mounts, [MountStatus::Current]);

    // A strip on the bore of the payload tube, 30 mm behind its front.
    let on = json!({ "component": "payload_tube", "face": "bore", "label": "Bore" });
    let ops = json!([{ "op": "add", "path": "/c/rail", "value": {
        "type": "part", "document": "light_strip", "mass": "8 g",
        "attach": { "to": "payload_tube.mid" },
        "mount": { "on": on, "offset": { "x": "30 mm" } }
    }}]);
    let cmd = Command::ModelPatch(ModelPatchIn {
        ops: serde_json::from_value(ops).unwrap(),
        dry_run: false,
        label: None,
    });
    let out = patched(s.execute(&cmd, &ctx())).unwrap();
    assert_eq!(out.warnings, [""; 0]);
    let radius = |s: &Session| {
        assert_eq!(waits(s), [""; 0]);
        let find = |id: &str| s.model.components.iter().find(|c| c.id == id).unwrap();
        let (tube, c) = (find("payload_tube"), find("rail"));
        let at = s.placed_states()["rail"].0.pose(c.x_fore).apply([0.0; 3]);
        assert!((at[0] - tube.x_fore - 0.03).abs() < 1e-9, "{at:?}");
        at[1].hypot(at[2])
    };
    let before = radius(&s);
    assert!((before - 0.0315).abs() < 1e-9, "{before}");
    let was = last(&s);
    patched(s.execute(&set("/c/payload_tube/id", "62 mm"), &ctx())).unwrap();
    assert!((radius(&s) - 0.031).abs() < 1e-9, "{}", radius(&s));
    assert_eq!(s.store.lock().faces.len(), 1);
    assert_true(&d, &s);
    restore(&mut s, &was);
    assert_eq!(radius(&s), before);
}

fn check(s: &mut Session, i: DesignCheckIn) -> CheckReport {
    match s.execute(&Command::DesignCheck(i), &ctx()).unwrap() {
        Response::DesignCheck(r) => r,
        other => panic!("{other:?}"),
    }
}

/// The findings about solids in `r`, by code.
fn found(r: &CheckReport) -> Vec<(&str, &str)> {
    let ours = |code: &str| ("RW-E158"..="RW-E159").contains(&code) || code.starts_with("RW-W15");
    let all = r.diagnostics.iter().filter(|d| ours(&d.code));
    all.map(|d| (d.code.as_str(), d.message.as_str())).collect()
}

fn patch(s: &mut Session, ops: serde_json::Value) -> MutationOut {
    let cmd = Command::ModelPatch(ModelPatchIn {
        ops: serde_json::from_value(ops).unwrap(),
        dry_run: false,
        label: None,
    });
    patched(s.execute(&cmd, &ctx())).unwrap()
}

#[test]
fn the_lit_rocket_has_no_interference_and_its_sled_fits() {
    let Some((_d, mut s)) = with_kernel("rk-solids", "night-launch-lit", &[]) else {
        return;
    };
    let start = std::time::Instant::now();
    let r = check(&mut s, DesignCheckIn::default());
    println!("checked in {:?}", start.elapsed());
    assert_eq!(found(&r), []);
    let solids = r.solids.unwrap();
    assert_eq!(solids.state, SolidsState::Done);
    // The four strips lie on the carrier.
    let touch = solids
        .meetings
        .iter()
        .filter(|m| m.how == SolidMeets::Contact);
    assert_eq!(touch.count(), 4, "{:?}", solids.meetings);
    let sled = solids
        .fits
        .iter()
        .find(|f| f.a.component == "sled")
        .unwrap();
    assert_eq!(sled.tube, "electronics_bay");
    // Its corners are 29.15 mm out in a bore of 63.
    assert!(
        (sled.clearance.unwrap() - 0.002345).abs() < 1e-6,
        "{sled:?}"
    );
    // Each LED shines out: 16 windows on each of 4 strips.
    assert_eq!(solids.openings.len(), 64);
    let start = std::time::Instant::now();
    check(&mut s, DesignCheckIn::default());
    println!("again in {:?}", start.elapsed());
}

/// A round bar about the x axis, or a pipe with a wall of 0.4 mm.
fn bar(length: &str, pipe: bool) -> String {
    let inner = match pipe {
        true => "  { id = \"c2\", type = \"circle\", center = \"p1\", radius = 4.6 },\n",
        false => "",
    };
    let text = format!(
        r#"format = 1
name = "Bar"
next_id = 3

[[features]]
id = "f1"
name = "Outline"
kind = "sketch"
on = {{ plane = "yz" }}
entities = [
  {{ id = "p1", type = "point", at = [0, 0] }},
  {{ id = "c1", type = "circle", center = "p1", radius = 5 }},
{inner}]

[[features]]
id = "f2"
name = "Bar"
kind = "extrude"
profiles = {{ sketch = "f1" }}
distance = "{length}"
operation = "new_body"
"#
    );
    rw_part::document::format_text("parts/x.part.toml", &text).unwrap()
}

#[test]
fn what_is_planted_is_found() {
    let parts = [
        ("parts/peg.part.toml", &*bar("20 mm", false)),
        ("parts/pipe.part.toml", &*bar("20 mm", true)),
        ("parts/rod.part.toml", &*bar("370 mm", false)),
    ];
    let Some((_d, mut s)) = with_kernel("rk-planted", "simple", &parts) else {
        return;
    };
    let place = |id: &str, document: &str, offset: &str| {
        json!({ "op": "add", "path": format!("/c/{id}"), "value": {
            "type": "part", "document": document, "material": "cardboard",
            "attach": { "to": "body.fore", "at": "fore", "offset": offset }
        }})
    };
    // The second peg begins 0.2 mm before the first one ends.
    let ops = json!([place("one", "peg", "60 mm"), place("two", "peg", "79.8 mm")]);
    let out = patch(&mut s, ops);
    let new = &out.delta.new_diagnostics;
    assert_eq!(new.len(), 1, "{new:?}");
    let says = "`one` and `two` share 15.708 mm^3";
    assert!(
        new[0].code == "RW-E158" && new[0].message.starts_with(says),
        "{new:?}"
    );
    // End to end they touch, which is nothing to report.
    let apart = json!([{ "op": "replace", "path": "/c/two/attach/offset", "value": "80 mm" }]);
    let out = patch(&mut s, apart);
    assert_eq!(out.delta.resolved_diagnostics, ["RW-E158@/c/one"]);

    let both = json!([
        { "op": "remove", "path": "/c/one" },
        { "op": "remove", "path": "/c/two" },
        place("thin", "pipe", "60 mm"),
        place("long", "rod", "10 mm")
    ]);
    patch(&mut s, both);
    let r = check(&mut s, DesignCheckIn::default());
    let got = found(&r);
    let has = |code: &str, says: &str| got.iter().any(|(c, m)| *c == code && m.starts_with(says));
    assert!(
        has("RW-W156", "the thinnest wall of `thin` is 0.4 mm"),
        "{got:?}"
    );
    assert!(
        has("RW-W157", "`long` is 370 x 10 x 10 mm, larger than"),
        "{got:?}"
    );
    assert!(has("RW-E158", "`long` and `thin` share"), "{got:?}");
}

/// An edit of the tube builds the carrier and the strips anew and checks them,
/// and the project can be read all along.
#[test]
fn a_tube_edit_that_rebuilds_parts_lets_others_read() {
    let Some((_d, s)) = with_kernel("rk-reads", "night-launch-lit", &[]) else {
        return;
    };
    let s = shared(s);
    let writer = s.clone();
    let edit = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        let cmd = set("/c/payload_tube/length", "310 mm");
        super::super::execute_shared(&writer, &cmd, &ctx()).unwrap();
        start.elapsed()
    });
    let (mut longest, mut reads) = (Duration::ZERO, 0);
    while !edit.is_finished() {
        let start = std::time::Instant::now();
        let cmd = Command::ModelGet(ModelGetIn::default());
        super::super::execute_shared(&s, &cmd, &ctx()).unwrap();
        longest = longest.max(start.elapsed());
        reads += 1;
        std::thread::sleep(Duration::from_millis(50));
    }
    let took = edit.join().unwrap();
    println!("the edit took {took:?}; {reads} reads, the longest {longest:?}");
    assert!(
        reads > 3 && longest < took / 2,
        "{reads} reads, {longest:?} of {took:?}"
    );
}

fn exported(s: &mut Session, i: serde_json::Value) -> Result<rw_api::ExportOut, ApiError> {
    let cmd = Command::ExportFile(serde_json::from_value(i).unwrap());
    s.execute(&cmd, &ctx()).map(|r| match r {
        Response::ExportFile(o) => o,
        other => panic!("{other:?}"),
    })
}

/// The drawing of a flat face is the sketch it was made from.
#[test]
fn a_flat_part_is_drawn_as_its_sketch_is() {
    let plate = rw_part::document::format_text("parts/x.part.toml", PLATE).unwrap();
    let parts = [("parts/plate.part.toml", &*plate)];
    let Some((d, mut s)) = with_kernel("rk-flat", "night-launch-lit", &parts) else {
        return;
    };
    let o = exported(
        &mut s,
        json!({ "format": "dxf", "part": "plate", "path": "out/" }),
    )
    .unwrap();
    assert_eq!(o.solids[0].size_mm, [40.0, 24.0, 0.0]);
    let of = o.files[0].entities.iter();
    let of: Vec<_> = of.map(|e| (&*e.layer, &*e.kind, e.count)).collect();
    assert_eq!(of, [("HOLES", "CIRCLE", 1), ("OUTLINE", "LWPOLYLINE", 1)]);
    let dxf = std::fs::read_to_string(d.path().join("out/plate.dxf")).unwrap();
    let circle: Vec<&str> = dxf.split("AcDbCircle").nth(1).unwrap().lines().collect();
    let number = |code: &str| {
        let at = circle.iter().position(|l| l.trim() == code).unwrap();
        circle[at + 1].trim().parse::<f64>().unwrap()
    };
    // From the corner of the drawing; the sketch has it 5 mm right of its middle.
    assert_eq!(
        (number("10"), number("20"), number("40")),
        (25.0, 12.0, 4.0)
    );

    // LEDs stand on the strip, so no outline says all of it. Its back does have
    // the outline of the sketch.
    let e = exported(
        &mut s,
        json!({ "format": "svg", "part": "light_strip", "dry_run": true }),
    );
    let e = e.unwrap_err();
    println!("{}", e.message);
    assert!(
        e.message.starts_with("`light_strip` has no flat outline"),
        "{e:?}"
    );
    let back = rw_part::worker::Plate {
        thickness: 0.3,
        face: "f18:start".into(),
        opposite: "f18:end".into(),
    };
    let drawn = drive(OnFault::Refuse, CadRole::Batch, |m| {
        s.attempt(m, |s| {
            let looked = s.look_now("light_strip")?;
            s.drawing(&looked.request, &back, 0.02)
        })
    });
    let (lo, hi) = drawn.unwrap().bbox();
    assert_eq!(lo, [0.0, 0.0]);
    assert!(
        (hi[0] - 265.6).abs() < 1e-9 && (hi[1] - 10.0).abs() < 1e-9,
        "{hi:?}"
    );
}

/// 40 by 24 mm with a hole of 8 mm, 5 mm right of the middle.
const PLATE: &str = r#"format = 1
name = "Plate"
next_id = 3

[[features]]
id = "f1"
name = "Outline"
kind = "sketch"
on = { plane = "xy" }
entities = [
  { id = "p1", type = "point", at = [-20, -12] },
  { id = "p2", type = "point", at = [20, -12] },
  { id = "p3", type = "point", at = [20, 12] },
  { id = "p4", type = "point", at = [-20, 12] },
  { id = "p5", type = "point", at = [5, 0] },
  { id = "l1", type = "line", start = "p1", end = "p2" },
  { id = "l2", type = "line", start = "p2", end = "p3" },
  { id = "l3", type = "line", start = "p3", end = "p4" },
  { id = "l4", type = "line", start = "p4", end = "p1" },
  { id = "c1", type = "circle", center = "p5", radius = 4 },
]

[[features]]
id = "f2"
name = "Plate"
kind = "extrude"
profiles = { sketch = "f1" }
distance = "3 mm"
operation = "new_body"
"#;

/// The whole rocket, and the payload section with six bodies.
#[test]
fn the_lit_rocket_is_one_step_file() {
    let Some((d, mut s)) = with_kernel("rk-step", "night-launch-lit", &[]) else {
        return;
    };
    let start = std::time::Instant::now();
    let whole = json!({ "format": "step", "assembly": true, "path": "out/whole.step" });
    let o = exported(&mut s, whole).unwrap();
    println!(
        "the whole rocket in {:?}, {} bytes",
        start.elapsed(),
        o.bytes
    );
    let names: Vec<&str> = o.solids.iter().map(|s| s.name.as_str()).collect();
    println!("{names:?}, without {:?}", o.skipped);
    assert!(names.contains(&"nose") && names.contains(&"fins-3") && names.contains(&"sled"));
    let section = json!({ "format": "step", "assembly": true, "path": "out/section.step",
        "components": ["payload_tube", "carrier", "light_strip"] });
    let o = exported(&mut s, section).unwrap();
    let names: Vec<&str> = o.solids.iter().map(|s| s.name.as_str()).collect();
    let strips = [
        "light_strip-1",
        "light_strip-2",
        "light_strip-3",
        "light_strip-4",
    ];
    assert_eq!(names[..2], ["payload_tube", "carrier"]);
    assert_eq!(names[2..], strips);
    assert!(o.solids.iter().all(|s| s.parts == 1), "{:?}", o.solids);
    let text = std::fs::read_to_string(d.path().join("out/section.step")).unwrap();
    assert_eq!(text.matches("MANIFOLD_SOLID_BREP").count(), 6);
}

/// A plate 10 mm thick with two holes, one square to it and one that leans by
/// 30 degrees, 40 mm apart where the sketch has them.
#[test]
fn an_axis_is_measured_against_a_face_and_another_axis() {
    let Some((_d, mut s)) = with_kernel("rk-axes", "simple", &[]) else {
        return;
    };
    let circle = |id: &str, at: [f64; 2], radius: f64| {
        let mid = format!("{id}m");
        json!([{ "id": mid, "type": "point", "at": at },
               { "id": id, "type": "circle", "center": mid, "radius": radius }])
    };
    let sketch = |on: serde_json::Value, entities: &[serde_json::Value]| {
        let all = entities.iter().flat_map(|e| e.as_array().unwrap().clone());
        json!({ "kind": "sketch", "on": on, "entities": all.collect::<Vec<_>>() })
    };
    let cut = |sketch: &str| {
        json!({ "kind": "extrude", "profiles": { "sketch": sketch }, "operation": "remove",
            "extent": "through_all", "both_sides": true })
    };
    let feature = |name: &str, f: serde_json::Value| json!({ "op": "add_feature", "name": name, "feature": f });
    let lean = 30f64.to_radians();
    let ops = json!([
        { "op": "create_part", "name": "Plate" },
        feature("Outline", sketch(json!({ "plane": "xy" }), &[circle("rim", [0.0, 0.0], 60.0)])),
        feature("Plate", json!({ "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "10 mm" })),
        feature("Places", sketch(json!({ "plane": "xy" }), &[circle("one", [-20.0, 0.0], 2.5), circle("two", [20.0, 0.0], 4.0)])),
        feature("Holes", cut("Places")),
        feature("Ahead", sketch(json!({ "plane": "xy" }), &[json!([{ "id": "x", "type": "point", "at": [10, 0] }])])),
        feature("Beside", sketch(json!({ "plane": "yz" }), &[json!([{ "id": "y", "type": "point", "at": [10.0 * lean.cos(), 10.0 * lean.sin()] }])])),
        feature("Lean", json!({ "kind": "plane", "by": "points",
            "points": [{ "point": "origin" }, { "sketch_point": "Ahead/x" }, { "sketch_point": "Beside/y" }] })),
        feature("Leaning place", sketch(json!({ "plane": "Lean" }), &[circle("three", [0.0, 0.0], 3.0)])),
        feature("Leaning hole", cut("Leaning place")),
    ]);
    let edit = json!({ "command": "part_edit", "input": { "part": "plate", "ops": ops } });
    let edit: Command = serde_json::from_value(edit).unwrap();
    let Response::PartEdit(out) = s.execute(&edit, &ctx()).unwrap() else {
        panic!("not an edit");
    };
    assert!(out.applied, "{:?}", out.refused);
    let mut faces = |feature: &str| {
        let i = json!({ "part": "plate", "kind": "face", "feature": feature });
        let i = json!({ "command": "part_names", "input": i });
        let i: Command = serde_json::from_value(i).unwrap();
        let Response::PartNames(all) = s.execute(&i, &ctx()).unwrap() else {
            panic!("not names");
        };
        all.names.into_iter().map(|n| n.name).collect::<Vec<_>>()
    };
    let (holes, leaning, plate) = (faces("Holes"), faces("Leaning hole"), faces("Plate"));
    let mut measure = |a: &str, b: &str| {
        let i = json!({ "part": "plate", "a": { "face": a }, "b": { "face": b } });
        let i = json!({ "command": "part_measure", "input": i });
        let i: Command = serde_json::from_value(i).unwrap();
        match s.execute(&i, &ctx()).unwrap() {
            Response::PartMeasure(m) => m,
            other => panic!("{other:?}"),
        }
    };
    let near = |got: f64, want: f64| assert!((got - want).abs() < 1e-6, "{got}, not {want}");

    let m = measure(&holes[0], &holes[1]);
    let axes = m.axes.unwrap();
    near(axes.distance_mm, 40.0);
    assert!(axes.parallel);
    near(m.distance_mm.unwrap(), 40.0 - 2.5 - 4.0);
    let wide = [m.round, m.other_round].map(|r| r.unwrap().diameter_mm.unwrap());
    near(wide[0] + wide[1], 13.0);
    assert_eq!(m.round.unwrap().along, [0.0, 0.0, 1.0]);

    // Against the top: 90 when square to it, and there is no second axis.
    let top = plate.iter().find(|n| n.ends_with(":top")).unwrap();
    let m = measure(&holes[0], top);
    near(m.angle_deg.unwrap(), 90.0);
    assert!(m.round.is_some() && m.other_round.is_none() && m.axes.is_none());
    let m = measure(&leaning[0], top);
    near(m.angle_deg.unwrap(), 60.0);
    near(m.round.unwrap().along[2].abs(), lean.cos());
    let m = measure(&holes[0], &leaning[0]);
    near(m.angle_deg.unwrap(), 30.0);
    assert!(!m.axes.unwrap().parallel);
}

/// The kernel's box is the part's, so what is laid on the bed by it lies on
/// the bed. A curve is drawn a little inside of itself.
#[test]
fn every_part_of_the_lit_rocket_lies_on_the_bed() {
    let Some((_d, mut s)) = with_kernel("rk-bed", "night-launch-lit", &[]) else {
        return;
    };
    let parts: Vec<String> = s.model.parts.keys().cloned().collect();
    assert!(!parts.is_empty());
    for part in parts {
        let i = rw_api::ExportFileIn {
            part: Some(part.clone()),
            format: rw_api::ExportFormat::ThreeMf,
            placement: Some(rw_api::ExportPlacement::Print),
            ..Default::default()
        };
        let most = crate::export_preview::EXPORT_PREVIEW_MAX_BYTES;
        let shown = s.part_preview_within(&i, most).unwrap();
        assert!(!shown.solids.is_empty());
        for solid in &shown.solids {
            let (min, max) = super::commands::drawn(solid);
            for a in 0..3 {
                for (got, want) in [(min[a], solid.min_mm[a]), (max[a], solid.max_mm[a])] {
                    let off = (got - want).abs();
                    assert!(off < 0.03, "{}: {min:?} {max:?} {solid:?}", solid.name);
                }
            }
            assert!(min[2] > -1e-3, "{} is at {}", solid.name, min[2]);
        }
    }
}

/// What the help on holes says of one drilled from the gap of a fork, and of
/// the two ways to have it go through both ears.
#[test]
fn a_hole_from_the_gap_of_a_fork_goes_one_way() {
    let Some((_d, mut s)) = with_kernel("rk-one-way", "simple", &[]) else {
        return;
    };
    let mut volume = |ops: serde_json::Value| {
        let i = json!({ "command": "part_edit", "input": { "part": "fork", "ops": ops } });
        let i: Command = serde_json::from_value(i).unwrap();
        let Response::PartEdit(out) = s.execute(&i, &ctx()).unwrap() else {
            panic!("not an edit");
        };
        assert!(out.applied, "{:?}", out.refused);
        let read = json!({ "command": "part_measure", "input": { "part": "fork" } });
        let read: Command = serde_json::from_value(read).unwrap();
        match s.execute(&read, &ctx()).unwrap() {
            Response::PartMeasure(m) => m.numbers.unwrap().volume_mm3,
            other => panic!("{other:?}"),
        }
    };
    let circle = |on: &str, radius: f64| {
        json!({ "kind": "sketch", "on": { "plane": on }, "entities": [
            { "id": "m", "type": "point", "at": [0, 0] },
            { "id": "c", "type": "circle", "center": "m", "radius": radius }] })
    };
    let hole = |flip: bool| {
        json!({ "op": "add_feature", "name": format!("Hole {flip}"), "feature": { "kind": "hole",
            "points": [{ "sketch_point": "Place/p10" }], "diameter": "4 mm", "flip": flip } })
    };
    let fork = volume(json!([
        { "op": "create_part", "name": "Fork" },
        { "op": "add_feature", "name": "Outline", "feature": circle("xy", 20.0) },
        { "op": "add_feature", "name": "Fork", "feature": { "kind": "extrude",
            "profiles": { "sketch": "Outline" }, "extent": "symmetric", "distance": "10 mm" } },
        { "op": "add_feature", "name": "Gap", "feature": circle("xy", 15.0) },
        { "op": "add_feature", "name": "Slot", "feature": { "kind": "extrude",
            "profiles": { "sketch": "Gap" }, "extent": "symmetric", "distance": "4 mm",
            "operation": "remove" } },
        { "op": "add_feature", "name": "Place", "feature": circle("xy", 2.0) },
    ]));
    let ear = std::f64::consts::PI * 4.0 * 3.0;
    let near = |got: f64, want: f64| assert!((got - want).abs() < 1e-4, "{got}, not {want}");
    near(volume(json!([hole(false)])), fork - ear);
    near(volume(json!([hole(true)])), fork - 2.0 * ear);
    let cut = volume(json!([
        { "op": "delete_feature", "feature": "Hole false" },
        { "op": "delete_feature", "feature": "Hole true" },
        { "op": "add_feature", "name": "Cut", "feature": { "kind": "extrude",
            "profiles": { "sketch": "Place" }, "operation": "remove",
            "extent": "through_all", "both_sides": true } },
    ]));
    near(cut, fork - 2.0 * ear);
}

/// A bar of 12 mm across, 30 mm long, for another program to have made.
const BAR: &str = r#"format = 1
name = "Bar"
next_id = 3

[[features]]
id = "f1"
name = "Outline"
kind = "sketch"
on = { plane = "yz" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "c1", type = "circle", center = "p1", radius = 6 },
]

[[features]]
id = "f2"
name = "Bar"
kind = "extrude"
profiles = { sketch = "f1" }
distance = "30 mm"
operation = "new_body"
"#;

/// A block with the bar taken out of it, or in one with it.
fn holder(operation: &str) -> String {
    format!(
        r#"format = 1
name = "Holder"
next_id = 4

[[features]]
id = "f1"
name = "Outline"
kind = "sketch"
on = {{ plane = "yz" }}
entities = [
  {{ id = "p1", type = "point", at = [-10, -10] }},
  {{ id = "p2", type = "point", at = [10, -10] }},
  {{ id = "p3", type = "point", at = [10, 10] }},
  {{ id = "p4", type = "point", at = [-10, 10] }},
  {{ id = "l1", type = "line", start = "p1", end = "p2" }},
  {{ id = "l2", type = "line", start = "p2", end = "p3" }},
  {{ id = "l3", type = "line", start = "p3", end = "p4" }},
  {{ id = "l4", type = "line", start = "p4", end = "p1" }},
]

[[features]]
id = "f2"
name = "Block"
kind = "extrude"
profiles = {{ sketch = "f1" }}
distance = "20 mm"
operation = "new_body"

[[features]]
id = "f3"
name = "With the bar"
kind = "boolean"
operation = "{operation}"
target = {{ body = "f2" }}
tools = [{{ part = "bar_from_outside" }}]
"#
    )
}

/// The STEP file of a part, as text.
fn step_of(s: &mut Session, d: &TempDir, part: &str) -> String {
    let path = format!("exports/{part}.step");
    let cmd = json!({ "command": "export_file", "input": {
        "part": part, "format": "step", "path": path
    }});
    s.execute(&serde_json::from_value(cmd).unwrap(), &ctx())
        .unwrap();
    std::fs::read_to_string(d.path().join(path)).unwrap()
}

/// A cylinder that went out as STEP, came in as a body and goes out in another
/// part is a cylinder the whole way: 6 mm in radius, not a net of flat faces.
#[test]
fn an_imported_cylinder_stays_a_cylinder() {
    let bar = rw_part::document::format_text("parts/x.part.toml", BAR).unwrap();
    let more = [("parts/bar.part.toml", bar.as_str())];
    let Some((d, mut s)) = with_kernel("rk-body", "simple", &more) else {
        return;
    };
    let out = step_of(&mut s, &d, "bar");
    assert!(out.contains("CYLINDRICAL_SURFACE"));
    let import = |s: &mut Session, path: &str, id: &str| {
        let input = json!({ "path": path, "id": id });
        let cmd = json!({ "command": "part_import_body", "input": input });
        s.execute(&serde_json::from_value(cmd).unwrap(), &ctx())
    };
    let Response::PartImportBody(r) =
        import(&mut s, "exports/bar.step", "bar_from_outside").unwrap()
    else {
        unreachable!()
    };
    let bar_mm3 = std::f64::consts::PI * 36.0 * 30.0;
    assert_eq!(r.body_count, 1);
    assert!((r.volume_mm3 - bar_mm3).abs() < 1e-3, "{r:?}");
    assert_eq!((r.min_mm, r.max_mm), ([0.0, -6.0, -6.0], [30.0, 6.0, 6.0]));
    assert_eq!(r.surfaces["cylinder"], 1);

    let inside = bar_mm3 / 30.0 * 20.0;
    for (operation, want) in [
        ("subtract", 8000.0 - inside),
        ("union", 8000.0 + bar_mm3 - inside),
    ] {
        let text = rw_part::document::format_text("parts/x.part.toml", &holder(operation));
        write(&d, "parts/holder.part.toml", &text.unwrap());
        s.sync_from_disk(Origin::Watcher).unwrap();
        s.fill_parts().unwrap();
        built(&s, "holder");
        let got = volume(&s, "holder") * 1e9;
        assert!((got - want).abs() < 1e-3, "{operation}: {got}, not {want}");
        let out = step_of(&mut s, &d, "holder");
        let round = out.lines().filter(|l| l.contains("CYLINDRICAL_SURFACE"));
        assert!(round.clone().count() > 0, "{operation}");
        assert!(
            round
                .clone()
                .all(|l| l.contains(",6.") || l.contains(", 6.")),
            "{:?}",
            round.collect::<Vec<_>>()
        );
    }

    // What the reader cannot use is a finding, not a crash.
    std::fs::write(d.path().join("junk.step"), "ISO-10303-21;\nHEADER;\n").unwrap();
    let no = import(&mut s, "junk.step", "junk").unwrap_err();
    println!("{}", no.message);
    assert_eq!(no.diagnostics[0].code, "RW-E079", "{no:?}");
    // One that OpenCascade wrote, the nose of a rocket. A reader that has no way
    // with its surface says so; one that has gives its solid.
    let nose = include_str!("data/occ-nose.step");
    std::fs::write(d.path().join("nose.step"), nose).unwrap();
    let kept = match import(&mut s, "nose.step", "nose") {
        Ok(Response::PartImportBody(r)) => {
            assert!((r.max_mm[0] - r.min_mm[0]).max(r.max_mm[2] - r.min_mm[2]) > 149.0);
            true
        }
        Ok(other) => panic!("{other:?}"),
        Err(no) => {
            println!("{}", no.message);
            assert_eq!(no.diagnostics[0].code, "RW-E079", "{no:?}");
            false
        }
    };
    assert_eq!(d.path().join("lib/bodies/nose.step").exists(), kept);
}
