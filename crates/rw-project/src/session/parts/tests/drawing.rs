//! What the sketcher asks while a person draws, with the kernel itself: a sketch
//! the part does not have yet, its axes, a tool on it, what is in a conflict,
//! and lines that are to be square. Skipped without one ([`super::real`]).

use std::time::Instant;

use rw_api::{
    PartSketchDrag, PartSketchFrame, PartSketchIn, PartSketchOut, PartSketchRule as Rule,
    PartSketchStatus as Is,
};
use serde_json::{Value, json};

use super::commands::{done, edit, get};
use super::real::with_kernel;
use super::*;
use crate::session::part_sketch_shared;

fn of(feature: Option<&str>, sketch: Value) -> PartSketchIn {
    PartSketchIn {
        part: "plate".into(),
        feature: feature.map(str::to_owned),
        sketch: sketch.as_object().cloned(),
        ..PartSketchIn::default()
    }
}

fn ask(s: &SharedSession, i: &PartSketchIn) -> PartSketchOut {
    let start = Instant::now();
    let out = part_sketch_shared(s, i).unwrap_or_else(|e| panic!("{i:?}: {e:?}"));
    println!("  {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
    out
}

/// A triangle whose first corner is on the origin and whose base lies along x.
fn triangle(on: Value) -> Value {
    json!({
        "on": on,
        "entities": [
            { "id": "p1", "type": "point", "at": [0, 0] },
            { "id": "p2", "type": "point", "at": [30, 1] },
            { "id": "p3", "type": "point", "at": [10, 20] },
            { "id": "l1", "type": "line", "start": "p1", "end": "p2" },
            { "id": "l2", "type": "line", "start": "p2", "end": "p3" },
            { "id": "l3", "type": "line", "start": "p3", "end": "p1" }
        ],
        "constraints": [
            { "id": "k1", "type": "coincident", "of": ["p1", "origin"] },
            { "id": "k2", "type": "horizontal", "of": ["l1"] }
        ],
        "dimensions": [
            { "id": "d1", "name": "Base", "type": "length", "of": ["l1"], "value": "= params.wide * 2" }
        ]
    })
}

/// A part with nothing in it but a parameter.
fn empty(tag: &str) -> Option<(TempDir, Session)> {
    let (d, mut s) = with_kernel(tag, "simple", &[])?;
    done(
        &mut s,
        "plate",
        json!([
            { "op": "create_part", "name": "Plate" },
            { "op": "set_param", "name": "wide", "value": "15 mm", "add": true }
        ]),
    );
    Some((d, s))
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-5
}

/// The first sketch of a part solves and follows the pointer as a saved one.
#[test]
fn a_sketch_the_part_does_not_have_is_solved_and_dragged() {
    let Some((d, s)) = empty("dr-new") else {
        return;
    };
    let (n, was) = (steps(&s).len(), disk(&d));
    let s = shared(s);
    let mut i = of(None, triangle(json!({ "plane": "xy" })));
    let rest = ask(&s, &i);
    assert_eq!(rest.solved.status, Is::Under);
    assert!(near(rest.solved.points["p2"], [30.0, 0.0]), "{rest:?}");
    let area = rest.solved.regions.unwrap().closed[0].area;
    assert!((area - 30.0 * rest.solved.points["p3"][1] / 2.0).abs() < 1e-6);
    assert_eq!(rest.frame.unwrap().normal, [0.0, 0.0, 1.0]);

    for to in [[12.0, 22.0], [14.0, 25.0], [15.0, 26.0]] {
        i.drag = Some(PartSketchDrag {
            of: "p3".into(),
            from: None,
            to,
        });
        let o = ask(&s, &i);
        assert!(o.solved.drag.unwrap().reached && near(o.solved.points["p3"], to));
        assert!(near(o.solved.points["p2"], [30.0, 0.0]));
        assert!(o.frame.is_some());
    }
    let s = lock(&s);
    assert_eq!((steps(&s).len(), disk(&d)), (n, was));
}

/// A tool changes what is drawn and not saved, whether the part has the sketch or
/// not, and nothing is built for it.
#[test]
fn a_tool_works_on_what_is_not_saved() {
    let Some((d, s)) = empty("dr-tool") else {
        return;
    };
    let was = disk(&d);
    let s = shared(s);
    let drawn = triangle(json!({ "plane": "xz" }));
    let with = |sketch: &Value, tool: Value| {
        let mut i = of(None, sketch.clone());
        i.tool = tool.as_object().cloned();
        let o = ask(&s, &i);
        let change = o.change.unwrap();
        assert!(change.solved.is_none(), "it is beside it");
        (
            Value::Object(change.sketch.clone().unwrap()),
            change,
            o.solved,
        )
    };
    let (round, c, solved) = with(
        &drawn,
        json!({ "do": "fillet", "of": ["l1", "l2"], "radius": "= params.wide / 5" }),
    );
    assert_eq!(c.status, Is::Under);
    assert!(!c.added.is_empty() && solved.radii.is_empty(), "{solved:?}");
    let arcs = |v: &Value| {
        let all = v["entities"].as_array().unwrap().iter();
        all.filter(|e| e["type"] == "arc").count()
    };
    assert_eq!(arcs(&round), 1);
    // Each of them, one on what the last one made.
    let lines = |v: &Value| -> Vec<String> {
        let all = v["entities"].as_array().unwrap().iter();
        all.filter(|e| e["type"] == "line")
            .map(|e| e["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let (mirrored, ..) = with(
        &round,
        json!({ "do": "mirror", "of": lines(&round), "line": "x_axis" }),
    );
    assert_eq!(lines(&mirrored).len(), 2 * lines(&round).len());
    let ids: Vec<&str> = (mirrored["entities"].as_array().unwrap().iter())
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
    for tool in [
        json!({ "do": "trim", "of": "l2", "at": [20, 10] }),
        json!({ "do": "split", "of": "l2", "at": [[20, 10]] }),
        json!({ "do": "chamfer", "of": ["l2", "l3"], "distance": "2 mm" }),
        json!({ "do": "offset", "of": ["l1"], "distance": "2 mm", "toward": [10, 5] }),
        json!({ "do": "linear_pattern", "of": ["l1", "l2", "l3"],
                "along": { "line": "x_axis", "count": 3, "spacing": "40 mm" } }),
        json!({ "do": "circular_pattern", "of": ["l1", "l2", "l3"], "center": "origin",
                "count": 4, "step": "90 deg" }),
    ] {
        let (_, c, solved) = with(&drawn, tool.clone());
        assert_ne!(solved.status, Is::Conflict, "{tool}: {c:?}");
    }
    // What it cannot do is said in words, and is an error of the call.
    let mut i = of(None, drawn.clone());
    i.tool = json!({ "do": "fillet", "of": ["l1", "l2"], "radius": "300 mm" })
        .as_object()
        .cloned();
    let e = part_sketch_shared(&s, &i).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    println!("  {}", e.message);
    assert_eq!(disk(&d), was);

    // What it makes is what the part gets.
    let mut lk = lock(&s);
    let mut feature = round.clone();
    feature["kind"] = "sketch".into();
    done(
        &mut lk,
        "plate",
        json!([
            { "op": "add_feature", "name": "Outline", "feature": feature },
            { "op": "add_feature", "name": "Slab", "feature": {
                "kind": "extrude", "profiles": { "sketch": "Outline", "pick": "material" }, "distance": "2 mm" } }
        ]),
    );
    let area: f64 = solved.regions.unwrap().closed.iter().map(|r| r.area).sum();
    let got = volume(&lk, "plate") * 1e9;
    assert!(
        (got - 2.0 * area).abs() < 1e-5 * got,
        "{got}, not 2 x {area}"
    );
}

fn apart(a: &PartSketchFrame, b: &PartSketchFrame) -> f64 {
    let pairs = [
        (a.origin_mm, b.origin_mm),
        (a.x, b.x),
        (a.y, b.y),
        (a.normal, b.normal),
    ];
    (pairs.iter())
        .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()))
        .fold(0.0, f64::max)
}

/// The axes of a sketch that is not saved are those the same sketch is built
/// with, on every kind of plane.
#[test]
fn the_axes_of_a_new_sketch_are_those_it_is_built_with() {
    let Some((_d, mut s)) = empty("dr-axes") else {
        return;
    };
    done(
        &mut s,
        "plate",
        json!([
            { "op": "add_feature", "name": "Outline", "feature": {
                "kind": "sketch", "on": { "plane": "yz" }, "entities": [
                    { "id": "a", "type": "point", "at": [5, 3] }, { "id": "b", "type": "point", "at": [45, 3] },
                    { "id": "c", "type": "point", "at": [45, 23] }, { "id": "e", "type": "point", "at": [5, 13] },
                    { "type": "line", "start": "a", "end": "b" }, { "type": "line", "start": "b", "end": "c" },
                    { "type": "line", "start": "c", "end": "e" }, { "type": "line", "start": "e", "end": "a" } ] } },
            { "op": "add_feature", "name": "Block", "feature": {
                "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "12 mm" } },
            { "op": "add_feature", "name": "Up", "feature": {
                "kind": "plane", "base": { "plane": "xz" }, "offset": "= params.wide", "flip": true } },
            { "op": "add_feature", "name": "Further", "feature": {
                "kind": "plane", "base": { "plane": "Up" }, "offset": "-4 mm" } }
        ]),
    );
    let names = |s: &mut Session| {
        let b = s.part_built("plate").unwrap();
        let flat = b
            .named
            .iter()
            .filter(|n| n.shape.as_deref() == Some("plane"));
        let faces: Vec<String> = flat.map(|n| n.name.clone()).collect();
        let corners = b
            .named
            .iter()
            .filter(|n| n.kind == rw_part::document::RefKind::Vertex);
        (faces, corners.map(|n| n.name.clone()).collect::<Vec<_>>())
    };
    let (faces, corners) = names(&mut s);
    assert!(
        faces.len() == 6 && corners.len() == 8,
        "{faces:?} {corners:?}"
    );
    // The one that is square to nothing.
    let b = s.part_built("plate").unwrap();
    let sloped = (b.named.iter().filter(|n| faces.contains(&n.name))).find(|n| {
        n.size
            .is_some_and(|a| (a - 12.0 * 1700f64.sqrt()).abs() < 1e-3)
    });
    let sloped = sloped.unwrap().name.clone();
    done(
        &mut s,
        "plate",
        json!([
            { "op": "add_feature", "name": "Three", "feature": { "kind": "plane", "by": "points",
                "points": [{ "vertex": corners[0] }, { "vertex": corners[3] }, { "vertex": corners[6] }] } },
            { "op": "add_feature", "name": "Above", "feature": { "kind": "plane", "base": { "face": sloped }, "offset": "2 mm" } },
            { "op": "add_feature", "name": "On it", "feature": { "kind": "plane", "by": "face", "face": { "face": sloped } } },
            { "op": "add_feature", "name": "Mate", "feature": { "kind": "mate_frame", "origin": { "face": sloped } } }
        ]),
    );
    let id = |s: &mut Session, name: &str| {
        let p = get(s, "plate");
        p.features
            .iter()
            .find(|f| f.name == name)
            .unwrap()
            .id
            .clone()
    };
    let planes: Vec<(Value, bool)> = [
        (json!({ "plane": "xy" }), false),
        (json!({ "plane": "yz" }), false),
        (json!({ "plane": "xz" }), false),
        (json!({ "frame": "origin" }), false),
        (json!({ "plane": id(&mut s, "Up") }), false),
        (json!({ "plane": id(&mut s, "Further") }), false),
        (json!({ "plane": id(&mut s, "Three") }), true),
        (json!({ "plane": id(&mut s, "Above") }), true),
        (json!({ "plane": id(&mut s, "On it") }), true),
        (json!({ "frame": id(&mut s, "Mate") }), true),
        (json!({ "face": sloped }), true),
        (json!({ "face": faces[0] }), true),
    ]
    .into();
    let s = shared(s);
    for (on, built) in planes {
        let origins: &[Option<&str>] = match on.get("face") {
            Some(_) => &[Some("projected"), Some("center")],
            None => &[None],
        };
        for origin in origins {
            println!("{on} {origin:?}");
            let mut given =
                json!({ "on": on, "flip": true, "turn": "= params.wide / 1 mm * 2 deg" });
            if let Some(o) = origin {
                given["origin"] = (*o).into();
            }
            let mut i = of(None, given.clone());
            let first = ask(&s, &i);
            assert_eq!(first.frame.is_none(), built, "{on}");
            i.place = true;
            let now = ask(&s, &i).frame.unwrap();
            i.place = false;
            assert_eq!(ask(&s, &i).frame.as_ref(), Some(&now), "it is kept");
            // Turning it asks for no other build.
            given["turn"] = "0 deg".into();
            assert!(ask(&s, &of(None, given.clone())).frame.is_some());
            given["turn"] = "= params.wide / 1 mm * 2 deg".into();

            let mut lk = lock(&s);
            given["kind"] = "sketch".into();
            let out = done(
                &mut lk,
                "plate",
                json!([{ "op": "add_feature", "name": "It", "feature": given }]),
            );
            let p = get(&mut lk, "plate");
            let is = p.features.last().unwrap();
            assert_eq!(is.status, rw_api::PartFeatureStatus::Ok, "{is:?}");
            let is_at = is.frame.clone().unwrap();
            assert!(apart(&is_at, &now) < 2e-6, "{on}: {is_at:?}, not {now:?}");
            assert_eq!(out.ids["It"], first.feature, "the id it was told");
            drop(lk);
            // Saved, and with something more drawn in it.
            given["entities"] = json!([{ "id": "p900", "type": "point", "at": [1, 2] }]);
            let saved = ask(&s, &of(Some("It"), given.clone()));
            assert!(apart(&saved.frame.unwrap(), &now) < 2e-6);
            given["turn"] = "0 deg".into();
            let turned = ask(&s, &of(Some("It"), given)).frame.unwrap();
            assert_eq!(turned.normal, now.normal, "nor is it built for a turn");
            done(
                &mut lock(&s),
                "plate",
                json!([{ "op": "delete_feature", "feature": "It" }]),
            );
        }
    }
    // A plane that is not there is an error for who wants the axes, and no
    // hindrance to who draws.
    let mut gone = of(None, json!({ "on": { "face": "f2:gone" } }));
    assert!(ask(&s, &gone).frame.is_none());
    gone.place = true;
    let e = part_sketch_shared(&s, &gone).unwrap_err();
    assert!(e.message.contains("cannot be worked out"), "{e:?}");
    println!("  {}", e.message);
}

/// Everything that takes part in a conflict is named, and nothing that does not.
#[test]
fn a_conflict_names_all_that_is_in_it() {
    let Some((_d, s)) = empty("dr-fight") else {
        return;
    };
    let s = shared(s);
    let mut drawn = triangle(json!({ "plane": "xy" }));
    let more = json!([
        { "id": "d2", "name": "Left", "type": "length", "of": ["l3"], "value": "20 mm" },
        { "id": "d3", "name": "Right", "type": "length", "of": ["l2"], "value": "25 mm" },
        { "id": "d4", "name": "Right again", "type": "length", "of": ["l2"], "driven": true }
    ]);
    let all = drawn["dimensions"].as_array_mut().unwrap();
    all.extend(more.as_array().unwrap().iter().cloned());
    assert_eq!(ask(&s, &of(None, drawn.clone())).solved.status, Is::Full);

    let fights = |drawn: &Value| -> (BTreeSet<String>, String) {
        let o = ask(&s, &of(None, drawn.clone()));
        assert_eq!(o.solved.status, Is::Conflict, "{o:?}");
        let bad = o
            .solved
            .rules
            .iter()
            .filter(|(_, r)| **r == Rule::Conflicting);
        (
            bad.map(|(id, _)| id.clone()).collect(),
            o.solved.message.unwrap(),
        )
    };
    let set = |ids: &[&str]| -> BTreeSet<String> { ids.iter().map(|s| (*s).to_owned()).collect() };
    // Three sides that make no triangle.
    let mut long = drawn.clone();
    long["dimensions"][2]["value"] = "80 mm".into();
    let (bad, said) = fights(&long);
    assert_eq!(bad, set(&["d1", "d2", "d3"]), "{said}");
    for name in ["\"Base\"", "\"Left\"", "\"Right\""] {
        assert!(said.contains(name), "{said}");
    }
    println!("  {said}");
    // Two of three angles are right ones, and what has nothing to do with it.
    let mut square = drawn.clone();
    square["dimensions"].as_array_mut().unwrap().truncate(1);
    let more = json!([
        { "id": "k3", "type": "perpendicular", "of": ["l1", "l3"] },
        { "id": "k4", "type": "perpendicular", "of": ["l1", "l2"] }
    ]);
    let all = square["constraints"].as_array_mut().unwrap();
    all.extend(more.as_array().unwrap().iter().cloned());
    let (bad, said) = fights(&square);
    assert!(bad.is_superset(&set(&["k3", "k4"])), "{bad:?} {said}");
    assert!(!bad.contains("k1") && !bad.contains("k2"), "{bad:?}");
}

/// A conflict in a large sketch is found while a person waits for it.
#[test]
fn a_conflict_in_a_large_sketch_is_found_soon() {
    let Some((_d, s)) = empty("dr-large") else {
        return;
    };
    let s = shared(s);
    let (mut entities, mut rules, mut sizes) = (Vec::new(), Vec::new(), Vec::new());
    for n in 0..30 {
        let id = |k: &str| format!("{k}{}", n + 1);
        let corner = |k: u32| format!("p{}", n * 4 + k + 1);
        let side = |k: u32| format!("l{}", n * 4 + k + 1);
        let x = f64::from(n) * 30.0;
        for (k, at) in [
            (0, [x, 0.0]),
            (1, [x + 20.0, 1.0]),
            (2, [x + 21.0, 15.0]),
            (3, [x, 14.0]),
        ] {
            entities.push(json!({ "id": corner(k), "type": "point", "at": at }));
        }
        for k in 0..4 {
            entities.push(json!({ "id": side(k), "type": "line", "start": corner(k), "end": corner((k + 1) % 4) }));
            let kind = ["horizontal", "vertical"][k as usize % 2];
            rules.push(
                json!({ "id": format!("k{}", n * 4 + k + 1), "type": kind, "of": [side(k)] }),
            );
        }
        sizes.push(json!({ "id": id("d"), "type": "length", "of": [side(0)], "value": "20 mm" }));
        sizes.push(json!({ "id": id("e"), "type": "length", "of": [side(1)], "value": "14 mm" }));
    }
    sizes.push(json!({ "id": "d99", "type": "length", "of": ["l43"], "value": "25 mm" }));
    let drawn = json!({ "on": { "plane": "xy" }, "entities": entities, "constraints": rules, "dimensions": sizes });
    let o = ask(&s, &of(None, drawn)).solved;
    assert_eq!(o.status, Is::Conflict);
    println!("  {}", o.message.unwrap());
    let bad: BTreeSet<&str> = (o.rules.iter())
        .filter(|(_, r)| **r == Rule::Conflicting)
        .map(|(id, _)| id.as_str())
        .collect();
    // Not `k41`, level: 20 mm never spans 25 mm, whichever way it runs.
    assert_eq!(bad, ["d11", "d99", "k42", "k43", "k44"].into());
}

/// Two lines drawn along each other are made square, whichever way they are
/// drawn and whatever holds them, by the window and by an edit.
#[test]
fn lines_along_each_other_are_made_square() {
    let Some((d, s)) = empty("dr-square") else {
        return;
    };
    let p = |id: &str, at: [f64; 2]| json!({ "id": id, "type": "point", "at": at });
    let l = |id: &str, a: &str, b: &str| json!({ "id": id, "type": "line", "start": a, "end": b });
    let k = |id: &str, kind: &str, of: &[&str]| json!({ "id": id, "type": kind, "of": of });
    let on = json!({ "plane": "xy" });
    let two = vec![
        p("p1", [0.0, 0.0]),
        p("p2", [30.0, 0.0]),
        p("p3", [0.0, 10.0]),
        p("p4", [30.0, 10.0]),
        l("l1", "p1", "p2"),
        l("l2", "p3", "p4"),
    ];
    let row = vec![
        p("p1", [0.0, 0.0]),
        p("p2", [30.0, 0.0]),
        p("p3", [55.0, 0.0]),
        l("l1", "p1", "p2"),
        l("l2", "p3", "p2"),
    ];
    let fixed = vec![
        p("p2", [30.0, 0.0]),
        p("p3", [60.0, 0.0]),
        l("l1", "origin", "p2"),
        l("l2", "p2", "p3"),
    ];
    let square = ["l1", "l2"];
    let cases = [
        ("apart", &two, vec![], square),
        ("apart, the other way", &two, vec![], ["l2", "l1"]),
        (
            "apart, one level",
            &two,
            vec![k("k2", "horizontal", &["l1"])],
            square,
        ),
        (
            "apart, the last one level",
            &two,
            vec![k("k2", "horizontal", &["l2"])],
            square,
        ),
        (
            "apart, level by its ends",
            &two,
            vec![k("k2", "horizontal", &["p3", "p4"])],
            square,
        ),
        (
            "apart, one fixed",
            &two,
            vec![k("k2", "fix", &["p3"]), k("k3", "fix", &["p4"])],
            square,
        ),
        (
            "apart, as long",
            &two,
            vec![k("k2", "equal", &["l1", "l2"])],
            square,
        ),
        (
            "apart, one held at its start",
            &two,
            vec![
                k("k2", "coincident", &["p1", "origin"]),
                k("k3", "fix", &["p3"]),
            ],
            square,
        ),
        ("in a row", &row, vec![], square),
        (
            "in a row, level",
            &row,
            vec![k("k2", "horizontal", &["l2"])],
            square,
        ),
        ("from the origin", &fixed, vec![], square),
        (
            "from the origin, ends fixed",
            &fixed,
            vec![k("k2", "fix", &["p3"])],
            square,
        ),
        ("to an axis", &two, vec![], ["x_axis", "l2"]),
        (
            "to an axis, from the origin",
            &fixed,
            vec![],
            ["l1", "x_axis"],
        ),
    ];
    let angle = |of: &dyn Fn(&str) -> [f64; 2], entities: &[Value], line: &str| {
        if line == "x_axis" {
            return 0.0;
        }
        let e = entities.iter().find(|e| e["id"] == line).unwrap();
        let (a, b) = (
            of(e["start"].as_str().unwrap()),
            of(e["end"].as_str().unwrap()),
        );
        (b[1] - a[1]).atan2(b[0] - a[0])
    };
    let s = shared(s);
    for (what, entities, mut rules, of_) in cases {
        println!("{what}");
        rules.push(k("k9", "perpendicular", &of_));
        let drawn = json!({ "on": on, "entities": entities, "constraints": rules });
        let o = ask(&s, &of(None, drawn.clone())).solved;
        assert!(matches!(o.status, Is::Under | Is::Full), "{what}: {o:?}");
        let at = |id: &str| o.points[id];
        let turn = angle(&at, entities, of_[0]) - angle(&at, entities, of_[1]);
        assert!(turn.cos().abs() < 1e-6, "{what}: {turn}");
        let length = |id: &str| {
            let e = entities.iter().find(|e| e["id"] == id).unwrap();
            let (a, b) = (
                at(e["start"].as_str().unwrap()),
                at(e["end"].as_str().unwrap()),
            );
            (a[0] - b[0]).hypot(a[1] - b[1])
        };
        println!("  {:.1} and {:.1} long", length("l1"), length("l2"));
        // A line that is turned stays as long as it is, where nothing holds it.
        let least = if what.contains("origin, ") || what.contains("axis, ") {
            20.0
        } else {
            24.99
        };
        let longest = length("l1").max(length("l2"));
        assert!(
            length("l1").min(length("l2")) > least && longest < 70.0,
            "{what}"
        );

        // An edit that puts the constraint on what is saved.
        let mut lk = lock(&s);
        let mut before = drawn.clone();
        before["kind"] = "sketch".into();
        before["constraints"].as_array_mut().unwrap().pop();
        done(
            &mut lk,
            "plate",
            json!([{ "op": "add_feature", "name": what, "feature": before }]),
        );
        let p = get(&mut lk, "plate");
        let saved = &p.features.last().unwrap().fields["entities"];
        let to = |id: &str| -> String {
            match entities.iter().position(|e| e["id"] == id) {
                Some(n) => saved[n]["id"].as_str().unwrap().to_owned(),
                None => id.to_owned(),
            }
        };
        let out = edit(
            &mut lk,
            "plate",
            json!([{ "op": "edit_sketch", "feature": what, "constraints": [
                { "type": "perpendicular", "of": [to(of_[0]), to(of_[1])] }] }]),
        );
        assert!(out.applied, "{what}: {:?}", out.refused);
        assert_true(&d, &lk);
    }
}
