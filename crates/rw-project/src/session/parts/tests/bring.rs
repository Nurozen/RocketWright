//! The tool `import`: the curves of a file in a sketch. Reading the files has
//! its own tests (`crate::linework`).

use rw_api::{PartSketchIn, PartSketchStatus};
use serde_json::{Value, json};

use super::commands::{done, get, try_edit};
use super::real::with_kernel;
use super::*;

/// A plate of 60 by 40 mm with round ends and two holes, in inches.
fn panel() -> String {
    let k = |v: f64| v / 25.4;
    let mut all =
        vec!["0 SECTION 2 HEADER 9 $INSUNITS 70 1 0 ENDSEC 0 SECTION 2 ENTITIES".to_owned()];
    // From the lower left, the bulges at the ends: half a turn each.
    all.push("0 LWPOLYLINE 90 4 70 1".to_owned());
    for (x, y, bulge) in [
        (20.0, 0.0, 0.0),
        (40.0, 0.0, 1.0),
        (40.0, 40.0, 0.0),
        (20.0, 40.0, 1.0),
    ] {
        all.push(format!("10 {} 20 {} 42 {bulge}", k(x), k(y)));
    }
    for x in [20.0, 40.0] {
        all.push(format!("0 CIRCLE 10 {} 20 {} 40 {}", k(x), k(20.0), k(5.0)));
    }
    all.push("0 TEXT 1 PANEL 0 ENDSEC 0 EOF".to_owned());
    all.join(" ").split(' ').collect::<Vec<_>>().join("\n")
}

fn import(more: Value) -> Value {
    let mut tool = json!({ "do": "import", "file": "art/panel.dxf" });
    (tool.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
    json!([{ "op": "sketch_tool", "feature": "Outline", "tool": tool }])
}

fn blank() -> Value {
    json!([
        { "op": "create_part", "name": "Plate" },
        { "op": "add_feature", "name": "Outline", "feature": {
            "kind": "sketch", "on": { "plane": "xy" } } }
    ])
}

fn put(d: &TempDir, name: &str, text: &str) {
    std::fs::create_dir_all(d.path().join("art")).unwrap();
    std::fs::write(d.path().join("art").join(name), text).unwrap();
}

#[test]
fn a_file_is_drawn_into_a_sketch_in_one_step() {
    let (d, _, mut s) = project("bring", &[]);
    put(&d, "panel.dxf", &panel());
    done(&mut s, "plate", blank());
    let n = steps(&s).len();
    let next = s.document("plate").unwrap().next_id;
    let out = done(&mut s, "plate", import(json!({ "at": [0, 0] })));
    assert_eq!(steps(&s).len(), n + 1);
    let step = s.steps().unwrap().pop().unwrap();
    assert_eq!(step.title, "Plate: bring panel.dxf into Outline");
    let [c] = &out.sketches[..] else {
        panic!("{out:?}");
    };
    assert_eq!(
        c.notes,
        [
            "6 curves of panel.dxf, 60 x 40 mm, from [-30, -20] to [30, 20]",
            "left out: 1 text",
        ]
    );
    let sketch = Value::Object(get(&mut s, "plate").features[0].fields.clone());
    let all = sketch["entities"].as_array().unwrap();
    let of = |kind: &str| all.iter().filter(|e| e["type"] == kind).count();
    // Ends that meet are one point, as is the middle of a round end and that of
    // the hole in it.
    assert_eq!(
        (of("point"), of("line"), of("arc"), of("circle")),
        (6, 2, 2, 2)
    );
    assert_eq!(c.added.len(), all.len());
    assert!(c.added[0] == format!("p{next}"), "{:?}", c.added);
    for list in ["constraints", "dimensions", "shapes"] {
        assert!(sketch[list].as_array().is_none_or(Vec::is_empty), "{list}");
    }
    // Once more, as help lines, twice as large and where the file has it.
    let more = import(json!({ "scale": 2, "construction": true }));
    let out = done(&mut s, "plate", more);
    assert!(out.sketches[0].notes[0].contains("from [0, 0] to [120, 80]"));
    let sketch = get(&mut s, "plate").features[0].fields.clone();
    let all = sketch["entities"].as_array().unwrap();
    assert_eq!(all.iter().filter(|e| e["construction"] == true).count(), 6);
}

/// Ends that meet are one point, so an arc whose ends do is a whole circle, or
/// nothing anybody sees.
#[test]
fn a_curve_that_ends_where_it_starts_is_told_by_its_length() {
    let (d, _, mut s) = project("bring-round", &[]);
    let all = "0 SECTION 2 ENTITIES 0 CIRCLE 10 0 20 0 40 5 0 ARC 10 0 20 0 40 9 50 0 51 359.9999 0 ARC 10 30 20 0 40 9 50 0 51 0.001 0 LINE 10 50 20 0 11 50.0001 21 0 0 CIRCLE 10 60 20 0 40 0.0001 0 CIRCLE 10 0 20 0 40 5 0 ENDSEC 0 EOF";
    put(&d, "panel.dxf", &all.replace(' ', "\n"));
    done(&mut s, "plate", blank());
    let out = done(&mut s, "plate", import(json!({ "unit": "mm" })));
    let notes = &out.sketches[0].notes;
    assert!(notes[0].starts_with("2 curves of panel.dxf"), "{notes:?}");
    assert_eq!(
        notes[1..],
        [
            "1 that lay on another left out",
            "3 too small to draw left out"
        ]
    );
    let sketch = Value::Object(get(&mut s, "plate").features[0].fields.clone());
    let all = sketch["entities"].as_array().unwrap();
    let radii: Vec<&Value> = (all.iter())
        .filter(|e| e["type"] == "circle")
        .map(|e| &e["radius"])
        .collect();
    assert_eq!(radii, [&json!(5), &json!(9)]);
    // No point is left of what was not drawn.
    assert_eq!(all.len(), 3, "{all:?}");
}

#[test]
fn what_cannot_be_brought_in_is_refused_with_the_reason() {
    let (d, _, mut s) = project("bring-not", &[]);
    put(&d, "panel.dxf", &panel());
    put(&d, "words.svg", "<svg><text>A</text></svg>");
    done(&mut s, "plate", blank());
    let mut says = |tool: Value, origin: Origin| -> String {
        let input = json!({ "part": "plate", "ops": [
            { "op": "sketch_tool", "feature": "Outline", "tool": tool }] });
        let cmd = serde_json::from_value(json!({ "command": "part_edit", "input": input }));
        let by = CallCtx { origin, ..ctx() };
        match s.execute(&cmd.unwrap(), &by) {
            Ok(Response::PartEdit(o)) => o.refused.map_or_else(
                || format!("done: {}", o.sketches[0].notes[0]),
                |r| r.messages.join("; "),
            ),
            Ok(r) => panic!("{r:?}"),
            Err(e) => e.message,
        }
    };
    let file = |f: &str| json!({ "do": "import", "file": f });
    assert_eq!(
        says(file("art/none.dxf"), Origin::Mcp),
        "there is no file `art/none.dxf`"
    );
    let why = says(file("art/words.svg"), Origin::Mcp);
    assert!(why.contains("`words.svg` cannot be drawn: there is no curve in it that a sketch can take, only 1 text"), "{why}");
    let why = says(
        json!({ "do": "import", "file": "art/panel.dxf", "unit": "yd" }),
        Origin::Mcp,
    );
    assert!(why.contains("unit: `yd`"), "{why}");
    let why = says(
        json!({ "do": "import", "file": "art/panel.dxf", "size": 2 }),
        Origin::Mcp,
    );
    assert!(why.contains("unknown field `size`"), "{why}");
    let why = says(
        json!({ "do": "import", "file": "art/panel.dxf", "unit": "m", "scale": 90 }),
        Origin::Mcp,
    );
    assert!(why.contains("would be"), "{why}");

    // An agent is not asked about a file, so it has only those of the project.
    // A person who names one has chosen it.
    let other = TempDir::new("bring-other");
    put(&other, "panel.dxf", &panel());
    let outside = other.path().join("art/panel.dxf");
    let outside = outside.to_str().unwrap();
    let why = says(file(outside), Origin::Mcp);
    assert!(
        why.contains("is outside the project; nothing is read"),
        "{why}"
    );
    let why = says(file(&format!("art/../../{}", "x.dxf")), Origin::Mcp);
    assert!(why.contains("there is no file"), "{why}");
    assert!(says(file(outside), Origin::Ui).starts_with("done: 6 curves"));
}

#[test]
fn the_window_sees_what_an_import_would_make() {
    let (d, _, mut s) = project("bring-look", &[]);
    put(&d, "panel.dxf", &panel());
    done(&mut s, "plate", blank());
    let n = steps(&s).len();
    let tool = json!({ "do": "import", "file": "art/panel.dxf" });
    let ask = Command::PartSketch(PartSketchIn {
        part: "plate".into(),
        feature: Some("Outline".into()),
        tool: tool.as_object().cloned(),
        ..PartSketchIn::default()
    });
    let Response::PartSketch(out) = s.execute(&ask, &ctx()).unwrap() else {
        panic!()
    };
    let change = out.change.unwrap();
    assert_eq!(change.notes.len(), 2);
    assert_eq!(
        change.sketch.unwrap()["entities"].as_array().unwrap().len(),
        12
    );
    assert_eq!(out.solved.points.len(), 6 + 1);
    assert!(out.drawing.is_none());
    assert_eq!(steps(&s).len(), n);
}

/// A plate is made of what came in, of the area the file has; and the most that
/// is taken is solved in the time a person waits.
#[test]
fn the_kernel_builds_what_was_brought_in() {
    let Some((d, mut s)) = with_kernel("rk-bring", "simple", &[]) else {
        return;
    };
    put(&d, "panel.dxf", &panel());
    done(&mut s, "plate", blank());
    let out = done(&mut s, "plate", import(json!({ "at": [0, 0] })));
    assert_eq!(out.sketches[0].status, PartSketchStatus::Under);
    done(
        &mut s,
        "plate",
        json!([{ "op": "add_feature", "name": "Slab", "feature": {
            "kind": "extrude", "profiles": { "sketch": "Outline", "pick": "material" }, "distance": "2 mm" } }]),
    );
    let round = std::f64::consts::PI;
    let want = (20.0 * 40.0 + round * 400.0 - 2.0 * round * 25.0) * 2.0 * 1e-9;
    let got = volume(&s, "plate");
    assert!((got - want).abs() < 1e-5 * want, "{got}, not {want}");

    // A letter-like outline of curves, and a grid of the most curves there may be.
    put(
        &d,
        "leaf.svg",
        r#"<svg width="40mm" viewBox="0 0 40 40"><path d="M0 20C5 0 25 0 40 20C25 40 5 40 0 20z"/></svg>"#,
    );
    done(
        &mut s,
        "leaf",
        json!([
            { "op": "create_part", "name": "Leaf" },
            { "op": "add_feature", "name": "Outline", "feature": { "kind": "sketch", "on": { "plane": "xy" } } },
            { "op": "sketch_tool", "feature": "Outline", "tool": { "do": "import", "file": "art/leaf.svg" } },
            { "op": "add_feature", "name": "Slab", "feature": {
                "kind": "extrude", "profiles": { "sketch": "Outline", "pick": "material" }, "distance": "1 mm" } }
        ]),
    );
    // Twice the integral of y dx along one side, in the picture's own curve.
    let got = volume(&s, "leaf") * 1e9;
    assert!((got - 840.0).abs() < 0.1, "{got}");
    let squares: Vec<String> = (0..375)
        .map(|i| {
            let (x, y) = (i % 25 * 4, i / 25 * 4);
            format!(r#"<rect x="{x}" y="{y}" width="3" height="3"/>"#)
        })
        .collect();
    put(&d, "grid.svg", &format!("<svg>{}</svg>", squares.concat()));
    let out = try_edit(
        &mut s,
        json!({ "part": "plate", "ops": [
        { "op": "sketch_tool", "feature": "Outline", "tool": { "do": "import", "file": "art/grid.svg" } }] }),
    );
    let out = out.unwrap();
    assert!(out.applied, "{:?}", out.refused);
    assert!(out.sketches[0].notes[0].starts_with("1500 curves of grid.svg"));
}
