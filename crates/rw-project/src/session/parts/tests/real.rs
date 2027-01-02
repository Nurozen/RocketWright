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

/// Whether there is a kernel to test with; says so when there is not.
pub(super) fn kernel() -> bool {
    let named = std::env::var_os(WORKER_ENV);
    let found = named.map(|_| doctor(&CadSupervisor::new(CadConfig::default())));
    let kernel = found.and_then(|d| d.kernel);
    let real = kernel.is_some_and(|k| !k.solidcraft.ends_with("double"));
    if !real {
        println!("skipped: {WORKER_ENV} names no CAD worker with a kernel");
    }
    real
}

/// A session with the kernel on `fixture`, all of its parts built. `None`
/// without one.
pub(super) fn with_kernel(
    tag: &str,
    fixture: &str,
    more: &[(&str, &str)],
) -> Option<(TempDir, Session)> {
    if !kernel() {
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
        solids: false,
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
        solids: false,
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
    // Each part, mm: the room over its length and what it is to, and the room in
    // a tube that were bare. The payload coupler is 58 mm inside and reaches over
    // the last 10 mm of the carrier. Over a strip it has only the bare end of the
    // tape, so the LEDs are nearer to the nose cone's shoulder, 59 mm inside.
    let room: Vec<(&str, f64, &str, f64)> = (solids.fits.iter())
        .map(|f| {
            let mm = |v: Option<f64>| (v.unwrap() * 1e6).round() / 1e3;
            let wall = &f.wall.as_ref().unwrap().component;
            let bare = mm(f.tube_clearance);
            (&*f.a.component, mm(f.clearance), &**wall, bare)
        })
        .collect();
    let strip = ("light_strip", 9.171, "nose", 11.171);
    assert_eq!(
        room,
        [
            ("carrier", 10.0, "payload_coupler", 12.5),
            strip,
            strip,
            strip,
            strip,
            // Its corners are 29.15 mm out in a bore of 63.
            ("sled", 2.345, "electronics_bay", 2.345),
        ]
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

/// Round pieces about the x axis, each from, to, its radius and that of the bore
/// in it (0: none), in mm. Each is a body of its own unless it touches the one
/// before.
fn turned(pieces: &[[f64; 4]]) -> String {
    let mut text = format!(
        "format = 1\nname = \"Turned\"\nnext_id = {}\n",
        2 * pieces.len() + 1
    );
    for (i, [from, to, outer, inner]) in pieces.iter().enumerate() {
        let (sketch, body) = (2 * i + 1, 2 * i + 2);
        let bore = match *inner > 0.0 {
            true => format!(
                "  {{ id = \"c2\", type = \"circle\", center = \"p1\", radius = {inner:?} }},\n"
            ),
            false => String::new(),
        };
        let joined = i > 0 && pieces[i - 1][1] == *from;
        let operation = if joined { "add" } else { "new_body" };
        text += &format!(
            r#"
[[features]]
id = "f{sketch}"
name = "Outline {i}"
kind = "sketch"
on = {{ plane = "yz" }}
entities = [
  {{ id = "p1", type = "point", at = [0, 0] }},
  {{ id = "c1", type = "circle", center = "p1", radius = {outer:?} }},
{bore}]

[[features]]
id = "f{body}"
name = "Piece {i}"
kind = "extrude"
profiles = {{ sketch = "f{sketch}" }}
start_offset = "{from} mm"
distance = "{} mm"
operation = "{operation}"
"#,
            to - from
        );
    }
    rw_part::document::format_text("parts/x.part.toml", &text).unwrap()
}

/// The room of a part is that to the nearest wall around it over its whole
/// length, and it is told which that is.
#[test]
fn the_room_of_a_part_is_to_the_nearest_wall_along_it() {
    let parts = [
        ("parts/rod.part.toml", &*turned(&[[0.0, 100.0, 5.0, 0.0]])),
        (
            "parts/step.part.toml",
            &*turned(&[[0.0, 60.0, 5.0, 0.0], [60.0, 100.0, 9.0, 0.0]]),
        ),
        (
            "parts/gap.part.toml",
            &*turned(&[[0.0, 30.0, 5.0, 0.0], [70.0, 100.0, 5.0, 0.0]]),
        ),
        ("parts/collar.part.toml", &*turned(&[[0.0, 8.0, 14.0, 7.0]])),
        ("parts/tight.part.toml", &*turned(&[[0.0, 20.0, 9.0, 4.9]])),
        ("parts/plate.part.toml", &*turned(&[[0.0, 8.0, 14.0, 2.0]])),
    ];
    let Some((_d, mut s)) = with_kernel("rk-room", "simple", &parts) else {
        return;
    };
    let place = |id: &str, document: &str, offset: &str| {
        json!({ "op": "add", "path": format!("/c/{id}"), "value": {
            "type": "part", "document": document, "material": "cardboard",
            "attach": { "to": "body.fore", "at": "fore", "offset": offset }
        }})
    };
    let inside = |id: &str, value: serde_json::Value| {
        let mut value = value;
        value["attach"] = json!({ "to": "body.fore", "at": "fore", "offset": "100 mm" });
        value["material"] = json!("cardboard");
        json!({ "op": "add", "path": format!("/c/{id}"), "value": value })
    };
    let ring = |id: &str| {
        inside(
            "stop",
            json!({ "type": "centering_ring", "length": "5 mm", "id": id }),
        )
    };
    let gone = |id: &str| json!({ "op": "remove", "path": format!("/c/{id}") });
    // The bore of the body is 28.2 mm: a rod of 10 mm has 9.1 mm.
    let mut look = |ops: Vec<serde_json::Value>, id: &str| {
        if !ops.is_empty() {
            patch(&mut s, json!(ops));
        }
        let r = check(&mut s, DesignCheckIn::default());
        let codes: Vec<String> = found(&r).iter().map(|(c, _)| (*c).to_owned()).collect();
        let fits = r.solids.unwrap().fits;
        let f = fits.into_iter().find(|f| f.a.component == id).unwrap();
        assert_eq!((f.tube.as_str(), f.why.as_deref()), ("body", None));
        let mm = |v: Option<f64>| (v.unwrap() * 1e6).round() / 1e3;
        let wall = f.wall.unwrap().component;
        (mm(f.clearance), wall, mm(f.tube_clearance), codes)
    };
    let is = |room: f64, wall: &str, tube: f64, codes: &[&str]| {
        let codes: Vec<String> = codes.iter().map(|c| (*c).to_owned()).collect();
        (room, wall.to_owned(), tube, codes)
    };
    assert_eq!(
        look(vec![place("rod", "rod", "60 mm")], "rod"),
        is(9.1, "body", 9.1, &[])
    );
    assert_eq!(look(vec![ring("20 mm")], "rod"), is(5.0, "stop", 9.1, &[]));
    // Before the ring, and right up to it, it is not around the rod.
    let moved = json!({ "op": "replace", "path": "/c/stop/attach/offset", "value": "160 mm" });
    assert_eq!(look(vec![moved], "rod"), is(9.1, "body", 9.1, &[]));

    // A rod that is thicker behind the ring is held to each wall where it is.
    let step = vec![gone("rod"), gone("stop"), place("step", "step", "60 mm")];
    assert_eq!(look(step, "step"), is(5.1, "body", 5.1, &[]));
    assert_eq!(look(vec![ring("20 mm")], "step"), is(5.0, "stop", 5.1, &[]));
    assert_eq!(
        look(vec![gone("stop"), ring("22 mm")], "step"),
        is(5.1, "body", 5.1, &[])
    );

    // The ring is between the two bodies of this one and around neither.
    let gap = vec![
        gone("step"),
        gone("stop"),
        ring("8 mm"),
        place("gap", "gap", "60 mm"),
    ];
    assert_eq!(look(gap, "gap"), is(9.1, "body", 9.1, &[]));

    // Into a ring, and into what has no bore at all: one finding, and no fit.
    let into = vec![gone("gap"), place("rod", "rod", "60 mm")];
    assert_eq!(look(into, "rod"), is(-1.0, "stop", 9.1, &["RW-E158"]));
    let disc = vec![
        gone("stop"),
        inside("stop", json!({ "type": "bulkhead", "length": "5 mm" })),
        json!({ "op": "replace", "path": "/c/rod/attach/offset", "value": "3 mm" }),
    ];
    assert_eq!(look(disc, "rod"), is(-3.0, "stop", 9.1, &["RW-E158"]));

    // A custom part with a hole around the rod is a wall like any other.
    let collar = vec![
        gone("stop"),
        json!({ "op": "replace", "path": "/c/rod/attach/offset", "value": "60 mm" }),
        place("collar", "collar", "100 mm"),
    ];
    assert_eq!(look(collar, "rod"), is(2.0, "collar", 9.1, &[]));

    // A hole that is too narrow for the rod: by what there is to take off, told
    // of both, and not by how thick the rod is.
    let tight = vec![gone("collar"), place("tight", "tight", "100 mm")];
    assert_eq!(look(tight, "rod"), is(-0.1, "tight", 9.1, &["RW-E158"]));
    assert_eq!(look(vec![], "tight"), is(-0.1, "rod", 5.1, &["RW-E158"]));
    // Two plates that share 3 mm of their length, each with a small hole.
    let plates = vec![
        gone("rod"),
        gone("tight"),
        place("plate", "plate", "100 mm"),
        place("other", "plate", "105 mm"),
    ];
    assert_eq!(look(plates, "plate"), is(-3.0, "other", 0.1, &["RW-E158"]));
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
    assert_eq!(
        e.message,
        "DXF and SVG need a flat part: Light strip is not flat, because it has flat faces at 4 \
         heights instead of two"
    );
    let e = exported(
        &mut s,
        json!({ "format": "dxf", "part": "carrier", "dry_run": true }),
    );
    assert_eq!(
        e.unwrap_err().message,
        "DXF and SVG need a flat part: Light carrier is not flat, because a round face of Bore is \
         not square to its flat sides"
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
/// how to have it go through both ears.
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
    let hole = |name: &str, how: &str| {
        let mut f = json!({ "kind": "hole", "points": [{ "sketch_point": "Place/p10" }], "diameter": "4 mm" });
        f[how] = true.into();
        json!([{ "op": "add_feature", "name": name, "feature": f }])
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
    let without = |name: &str| json!([{ "op": "delete_feature", "feature": name }]);
    near(volume(hole("Back", "keep_clear")), fork - ear);
    near(volume(hole("Forward", "flip")), fork - 2.0 * ear);
    volume(without("Back"));
    near(volume(without("Forward")), fork);
    near(volume(hole("Both", "both_sides")), fork - 2.0 * ear);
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

    // A part that is the body and nothing else, moved and turned: its
    // cylinder lies along z now, 40 mm up.
    let ops = json!([
        { "op": "create_part", "name": "Battery" },
        { "op": "add_feature", "name": "Battery", "feature": { "kind": "transform",
            "bodies": [{ "part": "bar_from_outside" }], "z": "40 mm",
            "rotate": true, "axis": { "axis": "y" }, "angle": "-90 deg" } }
    ]);
    super::commands::done(&mut s, "battery", ops);
    built(&s, "battery");
    assert!((volume(&s, "battery") * 1e9 - bar_mm3).abs() < 1e-3);
    let whole = s.part_built("battery").unwrap().summary.clone();
    assert_eq!(whole.bodies, 1);
    for (got, want) in [
        (whole.min, [-6.0, -6.0, 40.0]),
        (whole.max, [6.0, 6.0, 70.0]),
    ] {
        assert!((0..3).all(|a| (got[a] - want[a]).abs() < 1e-6), "{got:?}");
    }
    assert!(step_of(&mut s, &d, "battery").contains("CYLINDRICAL_SURFACE"));

    // What the reader cannot use is a finding, not a crash.
    std::fs::write(d.path().join("junk.step"), "ISO-10303-21;\nHEADER;\n").unwrap();
    let no = import(&mut s, "junk.step", "junk").unwrap_err();
    println!("{}", no.message);
    assert_eq!(no.diagnostics[0].code, "RW-E079", "{no:?}");
    // One that OpenCascade wrote: the pointed nose of a rocket.
    let nose = include_str!("data/occ-nose.step");
    std::fs::write(d.path().join("nose.step"), nose).unwrap();
    let r = match import(&mut s, "nose.step", "nose") {
        Ok(Response::PartImportBody(r)) => r,
        other => panic!("{other:?}"),
    };
    // Between two circles turned about the axis, 0.6 mm apart: worked out by hand.
    assert!((r.volume_mm3 - 10_198.978_9).abs() < 0.01, "{r:?}");
    let size = [0, 1, 2].map(|k| r.max_mm[k] - r.min_mm[k]);
    for (got, want) in size.into_iter().zip([54.0, 54.0, 150.0]) {
        assert!((got - want).abs() < 1e-3, "{size:?}");
    }
    assert!(d.path().join("lib/bodies/nose.step").exists());
}

/// What the page and an agent do to a sketch, with the solver: drawn, trimmed,
/// rounded, and pulled at where it cannot go.
#[test]
fn a_sketch_is_drawn_and_changed_with_tools() {
    use super::commands::{done, get};
    let Some((d, mut s)) = with_kernel("rk-sketch", "simple", &[]) else {
        return;
    };
    let mut own = |ops: serde_json::Value| {
        let before = steps(&s).len();
        let out = done(&mut s, "plate", ops);
        assert_eq!(steps(&s).len(), before + 1);
        let p = get(&mut s, "plate");
        let sketch = serde_json::to_value(&p.features[0].fields).unwrap();
        (out, sketch)
    };
    let tool =
        |t: serde_json::Value| json!([{ "op": "sketch_tool", "feature": "Outline", "tool": t }]);
    let (out, _) = own(json!([
        { "op": "create_part", "name": "Plate" },
        { "op": "add_feature", "name": "Outline", "feature": {
            "kind": "sketch", "on": { "plane": "xy" } } },
        { "op": "sketch_tool", "feature": "Outline", "tool": {
            "do": "draw", "shape": "rectangle", "from": "origin", "to": [31, 19],
            "width": "30 mm", "height": "20 mm" } }
    ]));
    let c = &out.sketches[0];
    assert_eq!(
        (c.freedom, c.status),
        (0, rw_api::PartSketchStatus::Full),
        "{c:?}"
    );
    assert!(c.conflicts.is_empty() && c.problems.is_empty(), "{c:?}");

    // A line across it, trimmed where it leaves on the right.
    let (out, _) = own(
        json!([{ "op": "edit_sketch", "feature": "Outline", "entities": [
        { "id": "a", "type": "point", "at": [-10, 8] },
        { "id": "b", "type": "point", "at": [45, 8] },
        { "id": "across", "type": "line", "start": "a", "end": "b" } ] }]),
    );
    let across = (out
        .ids
        .iter()
        .find(|(k, _)| k.ends_with("/across"))
        .unwrap()
        .1)
        .clone();
    let (out, sketch) = own(tool(json!({ "do": "trim", "of": across, "at": [40, 8] })));
    assert_eq!(out.sketches.len(), 1);
    let ends = line_ends(&sketch, &across);
    assert!((ends[1][0] - 30.0).abs() < 1e-6, "{ends:?}");
    assert!((ends[0][0] + 10.0).abs() < 1e-6, "{ends:?}");
    // Then the piece inside, and the last one: there is no line any more.
    own(tool(json!({ "do": "trim", "of": across, "at": [15, 8] })));
    own(tool(json!({ "do": "trim", "of": across, "at": [-5, 8] })));

    // One corner rounded: 30 x 20 less what a quarter turn of 4 mm leaves.
    let sides = |sketch: &serde_json::Value| -> Vec<String> {
        let all = sketch["entities"].as_array().unwrap().iter();
        all.filter(|e| e["type"] == "line")
            .map(|e| e["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let lines = sides(&sketch);
    let (out, _) = own(tool(
        json!({ "do": "fillet", "of": [lines[0], lines[1]], "radius": "4 mm" }),
    ));
    assert_eq!(out.sketches[0].status, rw_api::PartSketchStatus::Full);
    own(json!([{ "op": "add_feature", "name": "Slab", "feature": {
        "kind": "extrude", "profiles": { "sketch": "Outline", "pick": "material" }, "distance": "5 mm" } }]));
    let want = (600.0 - 16.0 * (1.0 - std::f64::consts::FRAC_PI_4)) * 5.0 * 1e-9;
    let got = volume(&s, "plate");
    assert!((got - want).abs() < 1e-6 * want, "{got}, not {want}");
    assert_true(&d, &s);
}

/// Where a line of a sketch starts and ends.
fn line_ends(sketch: &serde_json::Value, line: &str) -> [[f64; 2]; 2] {
    let all = sketch["entities"].as_array().unwrap();
    let of = |id: &str| all.iter().find(|e| e["id"] == id).unwrap();
    ["start", "end"].map(|end| {
        let p = of(of(line)[end].as_str().unwrap());
        serde_json::from_value(p["at"].clone()).unwrap()
    })
}

/// Forty circles of one size, the first with its middle on the x axis and
/// pulled off it: a frame of a drag looks only at what is near by, and says that
/// there is more to do until the pointer rests.
#[test]
fn a_blocked_drag_settles_when_the_same_frame_is_sent_again() {
    use super::commands::done;
    let Some((d, mut s)) = with_kernel("rk-drag", "simple", &[]) else {
        return;
    };
    let (mut entities, mut rules) = (Vec::new(), Vec::new());
    rules.push(json!({ "id": "k1", "type": "coincident", "of": ["p1", "x_axis"] }));
    for i in 1..=40 {
        entities.push(json!({ "id": format!("p{i}"), "type": "point", "at": [20 * (i - 1), 0] }));
        entities.push(json!({
            "id": format!("c{i}"), "type": "circle", "center": format!("p{i}"), "radius": 5 }));
        if i > 1 {
            let of = ["c1".to_owned(), format!("c{i}")];
            rules.push(json!({ "id": format!("k{i}"), "type": "equal", "of": of }));
        }
    }
    let row = json!({ "on": { "plane": "xy" }, "entities": entities, "constraints": rules });
    done(
        &mut s,
        "row",
        json!([
            { "op": "create_part", "name": "Row" },
            { "op": "add_feature", "name": "Circles", "feature": { "kind": "sketch", "on": { "plane": "xy" } } }
        ]),
    );
    let (n, was) = (steps(&s).len(), disk(&d));
    let s = shared(s);
    let frame = |to: [f64; 2]| {
        let i = rw_api::PartSketchIn {
            part: "row".into(),
            feature: Some("Circles".into()),
            sketch: row.as_object().cloned(),
            drag: Some(rw_api::PartSketchDrag {
                of: "p1".into(),
                from: None,
                to,
            }),
            ..Default::default()
        };
        let start = std::time::Instant::now();
        let o = crate::session::part_sketch_shared(&s, &i).unwrap().solved;
        assert!(o.points["p1"][1].abs() < 1e-6, "it left its line");
        (o.drag.unwrap(), start.elapsed().as_secs_f64() * 1e3)
    };
    let mut took = Vec::new();
    let mut last = None;
    for i in 1..=20 {
        let t = f64::from(i) / 20.0;
        let (drag, ms) = frame([30.0 * t, 40.0 * t]);
        took.push(ms);
        last = Some(drag);
    }
    let last = last.unwrap();
    assert!(last.more && !last.reached, "{last:?}");
    let mut rest = last;
    for _ in 0..5 {
        if !rest.more {
            break;
        }
        rest = frame([30.0, 40.0]).0;
    }
    assert!(!rest.more && !rest.reached, "{rest:?}");
    assert!(
        (rest.at[0] - 30.0).abs() < 1e-6 && rest.at[1].abs() < 1e-6,
        "{rest:?}"
    );
    took.sort_by(f64::total_cmp);
    println!(
        "a frame through the session: {:.1} ms, {:.1} ms at most",
        took[10], took[19]
    );
    let s = lock(&s);
    assert_eq!((steps(&s).len(), disk(&d)), (n, was));
}

/// The kernel sets a text in a font file of the project, and in no other font
/// but its own: with the file gone the text fails, although this machine may
/// well have the font.
#[test]
fn a_text_in_a_font_of_the_project_is_built() {
    let of = |font: &str| {
        let text = format!(
            r#"format = 1
name = "Sign"
next_id = 3
[[features]]
id = "f1"
name = "Words"
kind = "sketch"
on = {{ plane = "xy" }}
entities = [
  {{ id = "p1", type = "point", at = [0, 0] }},
  {{ id = "t1", type = "text", at = "p1", text = "RW8", height = "10 mm", font = "{font}" }},
]
[[features]]
id = "f2"
name = "Raised"
kind = "extrude"
profiles = {{ sketch = "f1" }}
distance = "1 mm"
operation = "new_body"
"#
        );
        rw_part::document::format_text("parts/x.part.toml", &text).unwrap()
    };
    let font = "lib/fonts/Inter.ttf";
    let (ours, theirs) = (of("Liberation Sans"), of(font));
    let parts = [
        ("parts/ours.part.toml", ours.as_str()),
        ("parts/theirs.part.toml", theirs.as_str()),
    ];
    let Some((d, mut s)) = with_kernel("rk-font", "simple", &parts) else {
        return;
    };
    let failed = |s: &Session| {
        let b = s.part_built("theirs").unwrap();
        b.features[0].message.clone().unwrap_or_default()
    };
    assert!(failed(&s).contains(font), "{}", failed(&s));

    let inter =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../rw-cli/assets/fonts/Inter-Regular.ttf");
    std::fs::create_dir_all(d.path().join("lib/fonts")).unwrap();
    std::fs::copy(inter, d.path().join(font)).unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    s.fill_parts().unwrap();
    built(&s, "ours");
    built(&s, "theirs");
    let (a, b) = (volume(&s, "ours"), volume(&s, "theirs"));
    // Three letters 10 mm high and 1 mm thick, of two families.
    assert!(a > 20e-9 && b > 20e-9 && (a - b).abs() > 1e-9, "{a} {b}");
    assert_true(&d, &s);
}

/// What the help says of bold and italic letters in the font that is shipped.
#[test]
fn the_shipped_font_has_no_bold_and_leans() {
    use super::commands::edit;
    let Some((_d, mut s)) = with_kernel("rk-bold", "simple", &[]) else {
        return;
    };
    let mut of = |style: &str| {
        let mut text = json!({ "id": "t", "type": "text", "at": "p", "text": "RW8",
            "height": "10 mm", "font": "Liberation Sans" });
        text[style] = json!(true);
        let ops = json!([
            { "op": "create_part", "name": "Sign" },
            { "op": "add_feature", "name": "Words", "feature": {
                "kind": "sketch", "on": { "plane": "xy" },
                "entities": [{ "id": "p", "type": "point", "at": [0, 0] }, text] } },
        ]);
        let refused = edit(&mut s, &format!("sign_{style}"), ops).refused;
        refused.map(|r| (r.messages.join("; "), r.hint.unwrap()))
    };
    assert_eq!(of("italic"), None);
    let (why, hint) = of("bold").expect("it has none");
    assert!(
        why.contains("`Liberation Sans` has no bold letters"),
        "{why}"
    );
    assert!(hint.contains("leave `bold` out"), "{hint}");
}

/// A project an older kernel built is opened with this one: the parts come out
/// the same, and the two that were tampered with are told. Nothing is written.
#[test]
fn parts_of_an_older_kernel_are_compared_and_kept() {
    if with_kernel("rk-up-is", "simple", &[]).is_none() {
        return;
    }
    let d = TempDir::new("rk-up");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    copy_dir(&fixtures.join("night-launch-lit"), d.path());
    let lock = disk(&d)[PART_LOCK].clone();
    let pin = rw_model::source::parse_lock(PART_LOCK, &lock).unwrap();
    let pin = pin.parts["carrier"].rows[0].pin.clone();
    let old = "v0.76.0@0123456789abcdef";
    let of = |id: &str, from: &str, to: &str, text: &str| {
        let at = text.find(&format!("[[parts.{id}.rows]]")).unwrap();
        let after = text[at..].replacen(from, to, 1);
        format!("{}{after}", &text[..at])
    };
    let text = lock.replace(&pin, old);
    let text = of(
        "carrier",
        "volume = 4.24106637e-5",
        "volume = 4.24206637e-5",
        &text,
    );
    let text = of("led", "hash = \"", "hash = \"0", &text);
    assert_eq!(text.matches(old).count(), lock.matches(&pin).count());
    write(&d, PART_LOCK, &text);
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let was = (disk(&d), steps(&s).len());
    s.fill_parts().unwrap();
    // The next program knows as much, without a build.
    let found = s.part_list();
    drop(s);
    let s = Session::open(d.path(), SessionOptions::read_only()).unwrap();
    assert_eq!(s.part_list(), found);
    for p in found.parts {
        let up = p.upgrade.unwrap();
        assert_eq!(
            (up.built_with.as_str(), up.now.as_str()),
            (old, crate::cad::KERNEL_PIN)
        );
        println!("{}: {:?} {:?}", p.id, up.result, up.changes);
        let want = match p.id.as_str() {
            "carrier" => "volume 42410.6637 mm^3, was 42420.6637 mm^3 (-0.0236%)",
            "led" => "not all are the same",
            _ => {
                assert_eq!(up.result, rw_api::PartUpgradeResult::Agrees);
                continue;
            }
        };
        assert_eq!(up.result, rw_api::PartUpgradeResult::Differs);
        assert!(
            up.changes.len() == 1 && up.changes[0].contains(want),
            "{up:?}"
        );
    }
    assert_eq!((disk(&d), steps(&s).len()), was);
}

#[test]
fn the_faces_of_the_rockets_own_components_can_be_picked() {
    use super::faces::{drawn, faces_of};
    let mut whole = std::collections::BTreeSet::new();
    for fixture in ["night-launch-with-sled", "printable-kit"] {
        let Some((_d, mut s)) = with_kernel("rk-faces", fixture, &[]) else {
            return;
        };
        let solid = |c: &&rw_model::EvalComponent| {
            let kind = c.shape.component_type();
            let kind = format!("{kind:?}");
            !["Part", "Parachute", "Streamer", "ShockCord", "Mass"].contains(&&*kind)
        };
        let all: Vec<_> = (s.model.components.iter().filter(solid))
            .map(|c| (c.id.clone(), format!("{:?}", c.shape.component_type())))
            .collect();
        for (id, kind) in all {
            let out = faces_of(&mut s, &id).unwrap();
            assert_eq!(out.note, None, "{id}");
            let mesh = drawn(&s, &out);
            let not: Vec<_> = (out.faces.iter().filter(|f| !f.drawn))
                .map(|f| f.name.as_str())
                .collect();
            if id == "fins_airfoil" {
                // The two sides of an airfoil run into each other at its nose.
                assert!(not.iter().all(|n| n.starts_with("outline")), "{not:?}");
                assert_eq!((out.faces.len(), mesh.faces.len(), not.len()), (15, 12, 6));
                continue;
            }
            assert_eq!(not, [""; 0], "{id} of {fixture}");
            assert_eq!(mesh.faces.len(), out.faces.len(), "{id} of {fixture}");
            for f in out.faces.iter().filter(|f| f.exact) {
                let is = |m: &&rw_part::mesh::Face| m.name == f.name;
                assert_eq!(mesh.faces.iter().filter(is).count(), 1, "{id} {}", f.name);
            }
            whole.insert(kind);
        }
    }
    println!("{whole:?}");
    // A fin with round edges is one of them: its sides are flats.
    for kind in ["NoseCone", "Transition", "BodyTube", "TrapezoidalFinSet"] {
        assert!(whole.contains(kind), "{whole:?}");
    }
}

/// What a feature that fails says, from the kernel's own words to some that say
/// which size is too large and where.
#[test]
fn a_feature_that_fails_says_what_to_change() {
    use super::commands::edit;
    let Some((_d, mut s)) = with_kernel("rk-why", "simple", &[]) else {
        return;
    };
    let mut fails = |corners: &[[f64; 2]], height: &str, feature: serde_json::Value| {
        let n = corners.len();
        let mut all: Vec<serde_json::Value> = (corners.iter().enumerate())
            .map(|(i, p)| json!({ "id": format!("p{i}"), "type": "point", "at": p }))
            .collect();
        all.extend((0..n).map(|i| {
            json!({ "id": format!("l{i}"), "type": "line",
                "start": format!("p{i}"), "end": format!("p{}", (i + 1) % n) })
        }));
        if n == 1 {
            all.truncate(1);
            all.push(json!({ "id": "c", "type": "circle", "center": "p0", "radius": 3.5 }));
        }
        let ops = json!([
            { "op": "create_part", "name": "T" },
            { "op": "add_feature", "name": "O", "feature": {
                "kind": "sketch", "on": { "plane": "xy" }, "entities": all } },
            { "op": "add_feature", "name": "B", "feature": {
                "kind": "extrude", "profiles": { "sketch": "O" }, "distance": height } },
            { "op": "add_feature", "name": "F", "feature": feature },
        ]);
        let r = edit(&mut s, "t", ops).refused.expect("it fails");
        assert_eq!(r.messages.len(), 1, "{r:?}");
        (r.messages[0].clone(), r.hint.unwrap())
    };
    let (why, _) = fails(
        &[[0.0, 0.0]],
        "6 mm",
        json!({ "kind": "thread", "face": { "face": [3.5, 0, 3] }, "size": "M6" }),
    );
    assert_eq!(
        why,
        "`F` fails: an M6 thread goes in a rod 6 mm across, and this one is 7 mm"
    );

    let block = [[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [0.0, 40.0]];
    let round = |edges: &[[i32; 3]], start: [i32; 3], from: &str, to: &str| {
        let edges: Vec<_> = edges.iter().map(|e| json!({ "edge": e })).collect();
        json!({ "kind": "variable_fillet", "edges": edges, "start": { "vertex": start },
            "radius": from, "end_radius": to, "overflow": "roll_past" })
    };
    // Past the far edge of a side 10 mm high.
    let mut kept = round(&[[30, 0, 10]], [0, 0, 10], "6 mm", "15 mm");
    kept["overflow"] = "keep_edges".into();
    let (why, hint) = fails(&block, "10 mm", kept);
    assert_eq!(
        why,
        "`F` fails: the end radius of 15 mm, at (60, 0, 10), is too large"
    );
    let hinted = "it builds with an end_radius of 10 mm, or with `overflow` set to `roll_past`;";
    assert!(hint.starts_with(hinted), "{hint}");
    // On both long edges of a top 40 mm wide.
    let both = [[30, 0, 10], [30, 40, 10]];
    let (why, hint) = fails(&block, "10 mm", round(&both, [0, 0, 10], "6 mm", "25 mm"));
    assert_eq!(
        why,
        "`F` fails: the end radius of 25 mm, at (60, 0, 10) and (60, 40, 10), is too large: each edge alone takes it, but the rounds run into each other"
    );
    let hinted = "it builds with an end_radius of 20 mm;";
    assert!(hint.starts_with(hinted), "{hint}");
    let (why, hint) = fails(&block, "10 mm", round(&both, [0, 0, 10], "25 mm", "6 mm"));
    assert!(
        why.contains("the radius of 25 mm, at (0, 0, 10) and (0, 40, 10), is too large"),
        "{why}"
    );
    let hinted = "it builds with a radius of 20 mm;";
    assert!(hint.starts_with(hinted), "{hint}");
    let (why, hint) = fails(&block, "10 mm", round(&both, [0, 0, 10], "25 mm", "26 mm"));
    assert!(
        why.contains("25 mm at the start and 26 mm at the other end are both too large"),
        "{why}"
    );
    let hinted = "it builds when they are 12 mm and 13 mm;";
    assert!(hint.starts_with(hinted), "{hint}");

    // The tip of a wedge is as far from one end of its base as from the other.
    let wedge = [[0.0, 0.0], [60.0, 0.0], [30.0, 40.0]];
    let (why, hint) = fails(
        &wedge,
        "10 mm",
        round(&[[30, 0, 10]], [30, 40, 10], "2 mm", "3 mm"),
    );
    assert!(
        why.starts_with(
            "`F` fails: the start, the corner at (30, 40, 10), is as near to one end of the edge"
        ) && !why.contains("the edge `"),
        "{why}"
    );
    assert!(
        hint.contains("a corner that is an end of that edge"),
        "{hint}"
    );
}
