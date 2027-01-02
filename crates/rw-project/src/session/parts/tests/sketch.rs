//! The sketch tools and the frames of a drag, with the stand-in. What a tool
//! makes of a sketch is the worker's; here is what the session does with it.

use rw_api::{PartSketchDrag, PartSketchIn, PartSketchOut, PartSketchStatus as Sketch, Response};
use rw_part::worker::SketchTool;
use serde_json::Value;

use super::commands::{call, done, edit, get, try_edit};
use super::*;
use crate::session::part_sketch_shared;

/// A part with an empty sketch.
fn blank() -> Value {
    json!([
        { "op": "create_part", "name": "Plate" },
        { "op": "set_param", "name": "wide", "value": "20 mm", "add": true },
        { "op": "add_feature", "name": "Outline", "feature": {
            "kind": "sketch", "on": { "plane": "xy" } } }
    ])
}

fn with_blank(tag: &str) -> (TempDir, Arc<Fake>, Session) {
    let (d, cad, mut s) = project(tag, &[]);
    done(&mut s, "plate", blank());
    cad.questions();
    (d, cad, s)
}

fn tool(what: Value) -> Value {
    json!([{ "op": "sketch_tool", "feature": "Outline", "tool": what }])
}

fn rectangle() -> Value {
    json!({ "do": "draw", "shape": "rectangle", "from": [0, 0], "to": [30, 20],
            "width": "= params.wide * 1.5", "height": "20 mm" })
}

fn frame(sketch: Option<Value>, of: Option<&str>) -> PartSketchIn {
    PartSketchIn {
        part: "plate".into(),
        feature: Some("Outline".into()),
        sketch: sketch.map(|s| s.as_object().unwrap().clone()),
        drag: of.map(|of| PartSketchDrag {
            of: of.into(),
            from: None,
            to: [31.0, 22.0],
        }),
        ..PartSketchIn::default()
    }
}

/// The ids of a list of the sketch, by type.
fn ids(sketch: &Value, list: &str, kind: &str) -> Vec<String> {
    let all = sketch[list].as_array().into_iter().flatten();
    all.filter(|e| e["type"] == kind)
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect()
}

fn outline(s: &mut Session) -> Value {
    let p = get(s, "plate");
    serde_json::to_value(&p.features[0].fields).unwrap()
}

#[test]
fn a_shape_is_drawn_in_one_step() {
    let (d, cad, mut s) = with_blank("sk-draw");
    let n = steps(&s).len();
    let next = s.document("plate").unwrap().next_id;

    let dry = json!({ "part": "plate", "ops": tool(rectangle()), "dry_run": true });
    let tried = try_edit(&mut s, dry).unwrap();
    assert!(!tried.applied && tried.refused.is_none(), "{tried:?}");
    assert_eq!(steps(&s).len(), n);
    assert_eq!(cad.questions().len(), 1);

    let mut by = ctx();
    by.origin = Origin::Ui;
    let cmd = json!({ "command": "part_edit",
        "input": { "part": "plate", "ops": tool(rectangle()) } });
    let Response::PartEdit(out) = (s.execute(&serde_json::from_value(cmd).unwrap(), &by)).unwrap()
    else {
        panic!()
    };
    // The try's answer was kept.
    assert_eq!(cad.questions().len(), 0);
    assert!(out.applied, "{:?}", out.refused);
    assert_eq!(steps(&s).len(), n + 1);
    let step = s.steps().unwrap().pop().unwrap();
    assert_eq!(step.title, "Plate: draw a rectangle in Outline");
    assert_eq!(step.origin, Origin::Ui);

    // What the page draws is what was saved.
    let c = &out.sketches[0];
    let saved = outline(&mut s);
    let (sketch, solved) = (c.sketch.as_ref().unwrap(), c.solved.as_ref().unwrap());
    assert_eq!(sketch["entities"], saved["entities"]);
    assert_eq!(sketch["dimensions"], saved["dimensions"]);
    assert_eq!(c.status, solved.status);
    assert_eq!(c.freedom, solved.freedom);
    assert_eq!(solved.regions.as_ref().unwrap().closed.len(), 1);
    // An agent is told the same without them.
    assert_eq!(tried.sketches[0].added, c.added);
    assert!(tried.sketches[0].sketch.is_none() && tried.sketches[0].solved.is_none());

    // Its sizes as they were typed, its name the first free one, and no number
    // given twice.
    assert_eq!(saved["dimensions"][0]["value"], "= params.wide * 1.5");
    assert_eq!(saved["shapes"][0]["name"], "Rectangle 1");
    assert_eq!(ids(&saved, "entities", "line").len(), 4);
    let after = s.document("plate").unwrap().next_id;
    assert_eq!(after, next + c.added.len() as u64);
    assert_true(&d, &s);

    // The next one follows the parameter too, and is the second.
    done(
        &mut s,
        "plate",
        json!([{ "op": "set_param", "name": "wide", "value": "30 mm" }]),
    );
    done(&mut s, "plate", tool(rectangle()));
    let asked = cad.questions();
    let Some(Call::ApplySketchTool(ask)) = asked.last() else {
        panic!("{asked:?}")
    };
    let SketchTool::Draw { name, shape } = &ask.tool else {
        panic!("{ask:?}")
    };
    assert_eq!(name, "Rectangle 2");
    let width = serde_json::to_value(shape).unwrap()["width"].clone();
    assert_eq!(width, json!({ "value": "= params.wide * 1.5", "is": 45.0 }));
    assert_true(&d, &s);
}

#[test]
fn a_tool_follows_ops_of_the_same_call_and_theirs_it() {
    let (d, _, mut s) = project("sk-mixed", &[]);
    let n = steps(&s).len();
    let mut ops = blank().as_array().unwrap().clone();
    let more = json!([
        { "op": "edit_sketch", "feature": "Outline", "entities": [
            { "id": "a", "type": "point", "at": [-10, 5] },
            { "id": "b", "type": "point", "at": [40, 5] },
            { "id": "across", "type": "line", "start": "a", "end": "b" }] },
        { "op": "sketch_tool", "feature": "Outline", "tool": rectangle() },
        { "op": "sketch_tool", "feature": "Outline",
          "tool": { "do": "trim", "of": "across", "at": [35, 5] } },
        { "op": "add_feature", "name": "Slab", "feature": {
            "kind": "extrude", "profiles": { "sketch": "Outline", "pick": "material" }, "distance": "3 mm" } }
    ]);
    ops.extend(more.as_array().unwrap().iter().cloned());
    let out = done(&mut s, "plate", ops.into());
    assert_eq!(steps(&s).len(), n + 1);
    assert_eq!(out.sketches.len(), 2);
    let line = &out.ids[&format!("{}/across", out.ids["Outline"])];
    assert_eq!(out.sketches[1].removed, std::slice::from_ref(line));
    assert!(!ids(&outline(&mut s), "entities", "line").contains(line));
    assert_true(&d, &s);
}

#[test]
fn a_tool_that_cannot_is_refused_and_writes_nothing() {
    let (d, cad, mut s) = with_blank("sk-refused");
    done(&mut s, "plate", tool(rectangle()));
    let lines = ids(&outline(&mut s), "entities", "line");
    let (a, b) = (&lines[0], &lines[1]);
    let n = steps(&s).len();
    let was = disk(&d);
    cad.questions();

    // Each with a part of what it says. The last is the worker's own word, and
    // it is asked for once.
    let wrong = [
        (
            json!({ "do": "trim", "of": "l99", "at": [0, 0] }),
            "no `l99`",
        ),
        (json!({ "do": "trim", "of": a }), "at"),
        (json!({ "do": "bend", "of": a }), "bend"),
        (
            json!({ "do": "trim", "of": a, "at": [0, 0], "near": [1, 1] }),
            "takes no `near`",
        ),
        (
            json!({ "do": "fillet", "of": [a, b], "radius": 3 }),
            "3 is not a size",
        ),
        (
            json!({ "do": "fillet", "of": [a, b], "radius": "3 deg" }),
            "radius",
        ),
        (
            json!({ "do": "fillet", "of": [a, b], "radius": "= params.gone" }),
            "gone",
        ),
        (
            json!({ "do": "fillet", "of": [a, b], "radius": "3 mm" }),
            "no kernel for that tool",
        ),
    ];
    for (what, says) in wrong {
        let out = edit(&mut s, "plate", tool(what.clone()));
        let r = out.refused.unwrap_or_else(|| panic!("{what}"));
        let text = serde_json::to_string(&r).unwrap();
        assert!(!out.applied && text.contains(says), "{what}: {text}");
    }
    assert_eq!(cad.questions().len(), 1);
    assert_eq!((steps(&s).len(), disk(&d)), (n, was));
    // The plane is no sketch.
    done(
        &mut s,
        "plate",
        json!([{ "op": "add_feature", "name": "Up", "feature": {
            "kind": "plane", "base": { "plane": "xy" }, "offset": "3 mm" } }]),
    );
    let on = json!([{ "op": "sketch_tool", "feature": "Up", "tool": rectangle() }]);
    let r = edit(&mut s, "plate", on).refused.unwrap();
    assert!(serde_json::to_string(&r).unwrap().contains("not a sketch"));

    // No worker is an error, not a refusal.
    cad.gone.store(true, Ordering::SeqCst);
    let e = try_edit(
        &mut s,
        json!({ "part": "plate", "ops": tool(json!({ "do": "trim", "of": a, "at": [1, 0] })) }),
    )
    .unwrap_err();
    assert_eq!(e.code, ApiErrorCode::CadUnavailable, "{e:?}");
}

#[test]
fn a_drag_frame_writes_nothing_and_says_when_there_is_more() {
    let (d, cad, mut s) = with_blank("sk-drag");
    done(&mut s, "plate", tool(rectangle()));
    let saved = outline(&mut s);
    let corner = ids(&saved, "entities", "point")[2].clone();
    let (n, was, revision) = (steps(&s).len(), disk(&d), s.project_revision());
    cad.questions();
    // Out of time on the way, once.
    let short = AtomicBool::new(true);
    *cad.changing.lock().unwrap() = Some(Box::new(move |_, o| {
        if let Output::SketchSolved(o) = o
            && let Some(drag) = &mut o.drag
        {
            drag.more = short.swap(false, Ordering::SeqCst);
        }
    }));

    let s = shared(s);
    let ask = |i: &PartSketchIn| -> PartSketchOut { part_sketch_shared(&s, i).unwrap() };
    let rest = ask(&frame(None, None));
    assert_eq!(rest.solved.status, Sketch::Under);
    assert!(rest.solved.drag.is_none() && rest.solved.regions.is_some());

    let first = ask(&frame(None, Some(&corner)));
    assert!(first.solved.drag.as_ref().unwrap().more);
    let again = ask(&frame(None, Some(&corner)));
    let drag = again.solved.drag.unwrap();
    assert!(!drag.more && drag.reached, "{drag:?}");
    assert_eq!(again.solved.points[&corner], [31.0, 22.0]);
    assert!(again.solved.regions.is_none());

    // As the window has it: a line more, that the part does not have.
    let mut own = saved.clone();
    let list = own["entities"].as_array_mut().unwrap();
    list.push(json!({ "id": "p90", "type": "point", "at": [50, 0] }));
    own.as_object_mut().unwrap().remove("kind");
    let drawn = ask(&frame(Some(own.clone()), Some("p90")));
    assert_eq!(drawn.solved.points["p90"], [31.0, 22.0]);
    // Which size counts is what is asked for, not what is saved.
    own["dimensions"][0]["value"] = "= params.wide * 3".into();
    ask(&frame(Some(own), None));
    let asked = cad.questions();
    let Some(Call::SolveSketch(q)) = asked.last() else {
        panic!("{asked:?}")
    };
    assert_eq!(q.values["dimensions/0/value"], 60.0);
    // What the worker noted about the sketch goes with it, however it is drawn.
    let noted = lock(&s).document("plate").unwrap().features[0]
        .record
        .clone();
    assert!(noted.is_some());
    assert_eq!(q.record, noted);

    let wrong = |i: &PartSketchIn| part_sketch_shared(&s, i).unwrap_err();
    assert_eq!(
        wrong(&frame(None, Some("p99"))).code,
        ApiErrorCode::InvalidInput
    );
    let mut other = frame(None, None);
    other.feature = Some("Nothing".into());
    assert_eq!(wrong(&other).code, ApiErrorCode::InvalidInput);
    other.part = "nothing".into();
    assert_eq!(wrong(&other).code, ApiErrorCode::NotFound);

    let mut s = lock(&s);
    assert_eq!((steps(&s).len(), disk(&d)), (n, was));
    assert_eq!(s.project_revision(), revision);
    // The same through the one door every command has.
    let one = json!({ "part": "plate", "feature": "Outline" });
    let Response::PartSketch(o) = call(&mut s, "part_sketch", one).unwrap() else {
        panic!()
    };
    assert_eq!(o.solved, rest.solved);
}

/// The frames of a drag name the sketch the session has and send where the
/// pointer is. They come to what the whole request comes to.
#[test]
fn a_frame_names_its_drawing_and_sends_the_pointer() {
    let (d, cad, mut s) = with_blank("sk-held");
    done(&mut s, "plate", tool(rectangle()));
    let corner = ids(&outline(&mut s), "entities", "point")[2].clone();
    let mut own = outline(&mut s);
    own.as_object_mut().unwrap().remove("kind");
    own["dimensions"][0]["value"] = "= params.wide * 3".into();
    let s = shared(s);
    let ask = |i: &PartSketchIn| part_sketch_shared(&s, i);

    let whole = frame(Some(own.clone()), Some(&corner));
    let rest = ask(&frame(Some(own.clone()), None)).unwrap();
    let name = rest.drawing.clone().unwrap();
    let as_one = ask(&whole).unwrap();
    assert_eq!(as_one.drawing.as_ref(), Some(&name));
    let held = PartSketchIn {
        part: "plate".into(),
        drawing: Some(name.clone()),
        drag: whole.drag.clone(),
        ..PartSketchIn::default()
    };
    cad.questions();
    let mut one = ask(&held).unwrap();
    assert!(one.drawing.is_none() && one.frame.is_none());
    assert!(one.solved.rules.is_empty() && one.solved.free.is_empty());
    assert!(!as_one.solved.rules.is_empty());
    (one.solved.rules, one.solved.free) = (as_one.solved.rules.clone(), as_one.solved.free.clone());
    assert_eq!(
        (&one.solved, &one.feature),
        (&as_one.solved, &as_one.feature)
    );
    ask(&whole).unwrap();
    let asked = cad.questions();
    assert_eq!(asked[0], asked[1]);

    // The number behind an expression changed meanwhile: the drag goes on with
    // the new one, without being told.
    let wide = |asked: &[Call]| match asked.last() {
        Some(Call::SolveSketch(q)) => q.values["dimensions/0/value"],
        other => panic!("{other:?}"),
    };
    assert_eq!(wide(&asked), 60.0);
    let set = json!([{ "op": "set_param", "name": "wide", "value": "30 mm" }]);
    done(&mut lock(&s), "plate", set);
    cad.questions();
    ask(&held).unwrap();
    assert_eq!(wide(&cad.questions()), 90.0);

    let (n, was) = (steps(&lock(&s)).len(), disk(&d));
    let refused = |i: &PartSketchIn, code: ApiErrorCode| {
        let e = ask(i).unwrap_err();
        assert_eq!(e.code, code, "{e:?}");
        assert!(e.hint.is_some(), "{e:?}");
    };
    let off = |of: &str| PartSketchDrag {
        of: of.into(),
        from: None,
        to: [0.0, 0.0],
    };
    refused(
        &PartSketchIn {
            drag: Some(off("p99")),
            ..held.clone()
        },
        ApiErrorCode::InvalidInput,
    );
    // It is for a drag, and stands for all of the sketch.
    let with = |f: &dyn Fn(&mut PartSketchIn)| {
        let mut i = held.clone();
        f(&mut i);
        i
    };
    refused(&with(&|i| i.drag = None), ApiErrorCode::InvalidInput);
    refused(
        &with(&|i| i.feature = Some("Outline".into())),
        ApiErrorCode::InvalidInput,
    );
    refused(&with(&|i| i.place = true), ApiErrorCode::InvalidInput);
    // One of another part, and one the session no longer has.
    refused(&with(&|i| i.part = "other".into()), ApiErrorCode::NotFound);
    for x in 0..4 {
        let mut other = own.clone();
        other["entities"][0]["at"] = json!([x, 50]);
        ask(&frame(Some(other), None)).unwrap();
    }
    refused(&held, ApiErrorCode::NotFound);
    // Sent whole it is there again, under the same name.
    assert_eq!(ask(&whole).unwrap().drawing, Some(name));
    ask(&held).unwrap();
    assert_eq!((steps(&lock(&s)).len(), disk(&d)), (n, was));
    // A tool's answer names none: what it drew is not what was asked about.
    let drawn = PartSketchIn {
        tool: rectangle().as_object().cloned(),
        ..frame(None, None)
    };
    assert!(ask(&drawn).unwrap().drawing.is_none());
}

/// A sketch the window has and the part does not: it says what it sees, where
/// it would come in the list, and nothing is written.
#[test]
fn a_sketch_of_the_window_alone_is_asked_about() {
    let (d, cad, mut s) = with_blank("sk-new");
    done(
        &mut s,
        "plate",
        json!([
            { "op": "set_param", "name": "high", "value": "7 mm", "add": true },
            { "op": "add_feature", "name": "Up", "feature": {
                "kind": "plane", "base": { "plane": "xz" }, "offset": "= params.high", "flip": true } }
        ]),
    );
    cad.questions();
    let (n, was) = (steps(&s).len(), disk(&d));
    let p = s.document("plate").unwrap();
    let (next, up) = (p.next_id, p.feature_named("Up").unwrap().id.clone());
    let s = shared(s);
    let drawn = json!({ "on": { "plane": up }, "turn": "90 deg", "entities": [
        { "id": "p1", "type": "point", "at": [1, 2] }, { "id": "p2", "type": "point", "at": [9, 2] },
        { "id": "l1", "type": "line", "start": "p1", "end": "p2" } ],
        "dimensions": [{ "id": "d1", "type": "length", "of": ["l1"], "value": "= params.wide" }] });
    let mut new = PartSketchIn {
        feature: None,
        ..frame(Some(drawn), None)
    };
    let o = part_sketch_shared(&s, &new).unwrap();
    assert_eq!(o.feature, format!("f{next}"));
    let Some(Call::SolveSketch(q)) = cad.questions().pop() else {
        panic!()
    };
    assert_eq!(q.values["dimensions/0/value"], 20.0);
    // xz looks along -y; flipped, along y, with x the other way; then a quarter
    // turn about that.
    let f = o.frame.unwrap();
    assert_eq!(f.origin_mm, [0.0, -7.0, 0.0]);
    assert_eq!((f.x, f.y), ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
    assert_eq!(f.normal, [0.0, 1.0, 0.0]);

    new.drag = frame(None, Some("p2")).drag;
    let dragged = part_sketch_shared(&s, &new).unwrap();
    assert_eq!(dragged.solved.points["p2"], [31.0, 22.0]);
    assert!(dragged.frame.is_some());

    // With a tool, in place of a drag.
    new.tool = rectangle().as_object().cloned();
    let refused = |i: &PartSketchIn| {
        let e = part_sketch_shared(&s, i).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
        e.message
    };
    assert!(refused(&new).contains("both given"));
    new.drag = None;
    let o = part_sketch_shared(&s, &new).unwrap();
    let c = o.change.unwrap();
    let sketch = Value::Object(c.sketch.unwrap());
    assert_eq!(ids(&sketch, "entities", "line").len(), 5);
    assert!(
        c.added
            .iter()
            .all(|id| !["p1", "p2", "l1", "d1"].contains(&id.as_str()))
    );
    assert_eq!(sketch["dimensions"][1]["value"], "= params.wide * 1.5");
    assert_eq!(o.solved.regions.unwrap().closed.len(), 1);
    new.tool = json!({ "do": "nothing" }).as_object().cloned();
    refused(&new);
    new.tool = None;

    // Before the plane it lies on there are no axes yet; a name that is not
    // there is an error.
    new.before = Some("Up".into());
    assert!(part_sketch_shared(&s, &new).unwrap().frame.is_none());
    new.before = Some("Nothing".into());
    refused(&new);
    (new.before, new.after) = (None, Some("Up".into()));
    assert!(part_sketch_shared(&s, &new).is_ok());
    new.feature = Some("Outline".into());
    assert!(refused(&new).contains("its place"));
    (new.feature, new.after, new.sketch) = (None, None, None);
    assert!(refused(&new).contains("no sketch"));

    let mut s = lock(&s);
    assert_eq!((steps(&s).len(), disk(&d)), (n, was));
    // The same through the one door.
    let one = json!({ "part": "plate", "sketch": { "on": { "plane": "xy" } } });
    let Response::PartSketch(o) = call(&mut s, "part_sketch", one).unwrap() else {
        panic!()
    };
    assert_eq!(o.frame.unwrap().normal, [0.0, 0.0, 1.0]);
}

/// The axes of a sketch on a face take a build, which only who wants them waits
/// for, once.
#[test]
fn axes_that_take_a_build_are_had_on_request() {
    let (_d, cad, mut s) = with_blank("sk-axes");
    let slab = json!([{ "op": "add_feature", "name": "Slab", "feature": {
        "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "4 mm" } }]);
    done(&mut s, "plate", tool(rectangle()));
    done(&mut s, "plate", slab);
    let first = s.part_built("plate").unwrap();
    let face = (first.named.iter())
        .find(|n| n.shape.as_deref() == Some("plane"))
        .unwrap();
    let on = json!({ "on": { "face": face.name } });
    // Nothing of it is the same but the plane.
    let more = json!({ "on": { "face": face.name, "label": "the top" }, "flip": true,
        "entities": [{ "id": "p95", "type": "point", "at": [1, 2] }] });
    let s = shared(s);
    let mut new = PartSketchIn {
        feature: None,
        ..frame(Some(on), None)
    };
    cad.asked();
    assert!(part_sketch_shared(&s, &new).unwrap().frame.is_none());
    assert_eq!(cad.asked().len(), 0);
    new.place = true;
    let a = part_sketch_shared(&s, &new).unwrap().frame.unwrap();
    assert_eq!(cad.asked(), ["plate"]);
    new.place = false;
    new.sketch = more.as_object().cloned();
    let b = part_sketch_shared(&s, &new).unwrap().frame.unwrap();
    assert_eq!(cad.asked().len(), 0);
    assert_eq!(b.normal, a.normal.map(|x| 0.0 - x));
}
