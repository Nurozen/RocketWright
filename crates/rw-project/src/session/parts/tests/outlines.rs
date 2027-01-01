//! `component_outlines`: what of a component a sketch can project.

use rw_api::{ComponentOutlinesIn, ComponentOutlinesOut, PartSketchCurve};
use serde_json::json;

use super::real::with_kernel;
use super::*;

fn outlines(
    s: &mut Session,
    component: &str,
    on: serde_json::Value,
) -> Result<ComponentOutlinesOut, ApiError> {
    let sketch = json!({ "on": on });
    let ask = Command::ComponentOutlines(ComponentOutlinesIn {
        component: component.to_owned(),
        part: "ring".to_owned(),
        sketch: sketch.as_object().cloned(),
        ..ComponentOutlinesIn::default()
    });
    match s.execute(&ask, &ctx())? {
        Response::ComponentOutlines(o) => Ok(o),
        r => panic!("{r:?}"),
    }
}

/// One plane across the rocket, 200 mm behind the nose tip.
const RING: &str = r#"format = 1
name = "Ring"
next_id = 2

[[features]]
id = "f1"
name = "Station"
kind = "plane"
base = { plane = "yz" }
offset = "200 mm"
"#;

fn ring() -> String {
    rw_part::document::format_text("parts/x.part.toml", RING).unwrap()
}

#[test]
fn what_a_sketch_can_take_of_a_component_is_listed() {
    let parts = [("parts/ring.part.toml", &*ring())];
    let Some((_d, mut s)) = with_kernel("outlines", "simple", &parts) else {
        return;
    };
    let names = |o: &ComponentOutlinesOut| -> Vec<String> {
        let all = o.outlines.iter();
        all.map(|o| format!("{} {}", o.kind, o.name)).collect()
    };
    // Across the tube: both its rims at either end, and its ends whole.
    let out = outlines(&mut s, "body", json!({"plane": "f1"})).unwrap();
    let mut all = names(&out);
    all.sort();
    assert_eq!(
        all,
        [
            "edge aft|bore",
            "edge aft|outer",
            "edge bore|fore",
            "edge fore|outer",
            "face aft",
            "face fore",
        ]
    );
    assert!(out.left.is_empty(), "{:?}", out.left);
    assert_eq!(out.frame.origin_mm, [200.0, 0.0, 0.0]);
    let bore = out.outlines.iter().find(|o| o.name == "bore|fore").unwrap();
    assert_eq!(bore.at_mm.unwrap()[0], 120.0);
    let [PartSketchCurve::Circle { center, radius, .. }] = bore.curves[..] else {
        panic!("{bore:?}");
    };
    assert_eq!((center, radius), ([0.0; 2], 14.1));
    // What is listed is what a sketch takes: the same name, and the same curve.
    let taken = json!({"on": {"plane": "f1"}, "entities": [
        {"id": "j1", "type": "projected", "from": {"edge": "bore|fore", "component": "body"}},
    ]});
    let ask = Command::PartSketch(rw_api::PartSketchIn {
        part: "ring".into(),
        sketch: taken.as_object().cloned(),
        ..Default::default()
    });
    let Response::PartSketch(got) = s.execute(&ask, &ctx()).unwrap() else {
        panic!();
    };
    assert_eq!(got.solved.drawn["j1"], bore.curves);

    // Along it there is nothing to see, and it says so of each.
    let out = outlines(&mut s, "body", json!({"plane": "xy"})).unwrap();
    assert_eq!(names(&out), [""; 0]);
    assert_eq!(out.left.len(), 6);
    assert!(out.left[0].why.starts_with("a round edge is seen"));
    // The fin that lies in the plane, by both its sides.
    let out = outlines(&mut s, "fins", json!({"plane": "xy"})).unwrap();
    assert_eq!(names(&out), ["face flat_b", "face flat_a"]);
    assert_eq!(out.outlines[0].curves.len(), 4);

    let e = outlines(&mut s, "chute", json!({"plane": "xy"})).unwrap_err();
    assert_eq!(e.message, "`chute` has no solid, so it has no faces");
    let e = outlines(&mut s, "nobody", json!({"plane": "xy"})).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::NotFound);
    let e = outlines(&mut s, "body", json!({"plane": "f9"})).unwrap_err();
    assert!(e.message.contains("f9"), "{}", e.message);
}
