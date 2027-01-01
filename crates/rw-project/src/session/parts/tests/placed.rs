//! Parts placed in the rocket: every value set has its row, whatever changes
//! an input brings the new one along, and what the rocket weighs is what the
//! rows say.

use rw_model::PatchOp;
use serde_json::{Value, json};

use super::*;

/// Of what the parts here are made: 1 g/cm^3.
const DENSITY: f64 = 1000.0;

fn patch(s: &mut Session, ops: Value) -> Result<MutationOut, ApiError> {
    let ops: Vec<PatchOp> = serde_json::from_value(ops).unwrap();
    let cmd = Command::ModelPatch(ModelPatchIn {
        ops,
        dry_run: false,
        solids: false,
        label: None,
    });
    patched(s.execute(&cmd, &ctx()))
}

fn component(document: &str, params: Value) -> Value {
    json!({
        "type": "part", "document": document, "params": params, "material": "test_pla",
        "attach": { "to": "body.fore", "at": "fore", "offset": "60 mm" }
    })
}

/// The material the parts of these tests are made of.
fn material() -> Value {
    json!({ "op": "add", "path": "/materials/test_pla", "value": { "density": "1000 kg/m^3" } })
}

fn add(id: &str, component: Value) -> Value {
    json!({ "op": "add", "path": format!("/c/{id}"), "value": component })
}

/// Two copies of `a`: as it is, and 30 mm long.
fn two(s: &mut Session) -> MutationOut {
    let ops = json!([
        material(),
        add("near", component("a", json!({}))),
        add("far", component("a", json!({ "length": "30 mm" }))),
    ]);
    patch(s, ops).unwrap()
}

fn placed_part(s: &Session, id: &str) -> PlacedPart {
    s.placed_states()[id].0.clone()
}

/// Volume in mm^3, `None` while there is no row.
fn volume_of(s: &Session, id: &str) -> Option<f64> {
    let p = placed_part(s, id);
    p.solid.map(|s| (s.volume * 1e9 * 1e6).round() / 1e6)
}

/// Mass of the rocket without motors in the report of its check, in kg.
fn dry(s: &Session) -> f64 {
    assert_eq!(s.report.model_hash, s.model.model_hash);
    s.report.mass.dry
}

fn assert_near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-12, "{a} vs {b}");
}

#[test]
fn each_copy_finds_its_own_row_and_adds_its_own_mass() {
    let (d, cad, mut s) = project("pp-two", &[("a", plain("10 mm"))]);
    let (before, hash) = (dry(&s), s.model.model_hash.clone());
    let out = two(&mut s);
    // The one at the document's own values is there already.
    assert_eq!(cad.asked(), ["a"]);
    assert_eq!(out.warnings, [""; 0]);
    assert_ne!(out.model_hash, hash);
    // The stand-in: 1 + the length + a plane as far out, in mm^3.
    assert_eq!(volume_of(&s, "near"), Some(21.0));
    assert_eq!(volume_of(&s, "far"), Some(61.0));
    assert_near(dry(&s) - before, (21.0 + 61.0) * 1e-9 * DENSITY);
    assert_eq!(s.store.lock().parts["a"].rows.len(), 2);
    assert_true(&d, &s);

    // What was sent for the second is the value it is given.
    patch(
        &mut s,
        json!([{ "op": "replace", "path": "/c/far/params/length", "value": "40 mm" }]),
    )
    .unwrap();
    let asked = cad.asked.lock().unwrap().pop().unwrap();
    assert_eq!(asked.part.values["/params/length/value"], 40.0);
    assert_near(dry(&s) - before, (21.0 + 81.0) * 1e-9 * DENSITY);
    // The row nobody uses any more is gone, the other one is not.
    assert_eq!(s.store.lock().parts["a"].rows.len(), 2);

    // One of them out of the rocket takes its own mass along.
    patch(&mut s, json!([{ "op": "remove", "path": "/c/near" }])).unwrap();
    assert_near(dry(&s) - before, 81.0 * 1e-9 * DENSITY);
    // Opened again it is all there, and nothing is built.
    drop(s);
    cad.asked();
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    assert_eq!(cad.asked(), [""; 0]);
    assert_near(dry(&s) - before, 81.0 * 1e-9 * DENSITY);
}

#[test]
fn a_rocket_edit_that_changes_a_placed_value_rebuilds_it_in_the_same_step() {
    let (d, cad, mut s) = project("pp-same", &[("a", plain("10 mm"))]);
    patch(
        &mut s,
        json!([
            { "op": "add", "path": "/params/rail", "value": { "value": "30 mm" } },
            material(),
            add("rail", component("a", json!({ "length": "= params.rail" }))),
        ]),
    )
    .unwrap();
    cad.asked();
    let (before, n) = (dry(&s), steps(&s).len());
    let out = patched(s.execute(&set("/params/rail/value", "35 mm"), &ctx())).unwrap();
    assert_eq!(cad.asked(), ["a"]);
    let files: Vec<&str> = out.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, ["rocket.rw.toml", PART_LOCK]);
    assert_eq!(steps(&s).len(), n + 1);
    assert_eq!(volume_of(&s, "rail"), Some(71.0));
    assert_eq!(
        s.model.model_hash, out.model_hash,
        "the hash of what was written"
    );
    assert_near(dry(&s) - before, 10.0 * 1e-9 * DENSITY);
    // The report of the step is of the new mass too.
    assert_eq!(s.report.model_hash, out.model_hash);
    assert!(!s.report.diagnostics.iter().any(|d| d.code == "RW-W151"));
    assert_true(&d, &s);

    // Back again with nothing to build, and to the state before in one undo.
    let v = last(&s);
    patched(s.execute(&set("/params/rail/value", "30 mm"), &ctx())).unwrap();
    restore(&mut s, &v);
    assert_eq!(cad.asked(), [""; 0]);
    assert_eq!(volume_of(&s, "rail"), Some(71.0));
}

/// A part cut with a tube of the rocket.
fn shaped(length: &str) -> String {
    let cut = r#"[[features]]
id = "f2"
name = "Cut"
kind = "boolean"
operation = "subtract"
target = { body = "a" }
tools = [{ component = "body" }]
"#;
    part(length, "= params.length", cut)
}

#[test]
fn a_change_to_a_cutting_tool_leaves_the_part_pending_until_it_is_rebuilt() {
    let (d, cad, mut s) = project("pp-tool", &[("a", shaped("10 mm"))]);
    patch(
        &mut s,
        json!([material(), add("plug", component("a", json!({})))]),
    )
    .unwrap();
    cad.asked();
    let whole = dry(&s);
    let key = placed_part(&s, "plug").key;

    // By hand, or with no worker, nothing stands in for it.
    cad.gone.store(true, Ordering::SeqCst);
    let out = patched(s.execute(&set("/c/body/id", "39 mm"), &ctx())).unwrap();
    assert!(
        out.warnings[0].contains("not built yet: `a`"),
        "{:?}",
        out.warnings
    );
    let p = placed_part(&s, "plug");
    assert_eq!((p.status, &p.solid), (PartStatus::Pending, &None));
    assert_ne!(p.key, key);
    assert!(s.report.diagnostics.iter().any(|d| d.code == "RW-W151"));
    assert_eq!(s.placed_states()["plug"].1, PartState::Pending);
    let without = dry(&s);

    cad.gone.store(false, Ordering::SeqCst);
    s.fill_parts().unwrap();
    assert_eq!(cad.asked(), ["a"]);
    assert_eq!(placed_part(&s, "plug").status, PartStatus::Current);
    assert_near(
        dry(&s) - without,
        volume_of(&s, "plug").unwrap() * 1e-9 * DENSITY,
    );
    assert_ne!(dry(&s), whole);
    assert!(!s.report.diagnostics.iter().any(|d| d.code == "RW-W151"));
    assert_true(&d, &s);

    // With a worker, the edit brings the new row itself.
    patched(s.execute(&set("/c/body/id", "38 mm"), &ctx())).unwrap();
    assert_eq!(cad.asked(), ["a"]);
    assert_eq!(placed_part(&s, "plug").status, PartStatus::Current);
}

/// `b` is cut with a tube that hangs on `a`: the length of `a` moves the tube,
/// and that changes `b`. All of it is one edit.
#[test]
fn a_part_made_with_what_hangs_on_another_is_built_after_it() {
    let hung = shaped("5 mm").replace("component = \"body\"", "component = \"hanger\"");
    let (d, cad, mut s) = project("pp-chain", &[("a", plain("10 mm")), ("b", hung)]);
    let mut hanger = component("a", json!({}));
    hanger["type"] = json!("inner_tube");
    hanger["length"] = json!("20 mm");
    hanger["od"] = json!("20 mm");
    hanger["id"] = json!("18 mm");
    hanger["attach"] = json!({ "to": "rail.aft", "at": "fore" });
    for k in ["document", "params"] {
        hanger.as_object_mut().unwrap().remove(k);
    }
    patch(
        &mut s,
        json!([
            material(),
            add("rail", component("a", json!({}))),
            add("hanger", hanger),
            add("plug", component("b", json!({ "length": "6 mm" }))),
        ]),
    )
    .unwrap();
    for id in ["rail", "plug"] {
        assert_eq!(placed_part(&s, id).status, PartStatus::Current, "{id}");
    }
    assert_eq!(status(&s, "b"), PartStatus::Current);
    cad.asked();
    let n = steps(&s).len();
    patch(
        &mut s,
        json!([{ "op": "add", "path": "/c/rail/params", "value": { "length": "90 mm" } }]),
    )
    .unwrap();
    // The rail first; then `b` as it is and as it is placed, each once.
    assert_eq!(cad.asked(), ["a", "b", "b"]);
    assert_eq!(steps(&s).len(), n + 1);
    for id in ["rail", "plug"] {
        assert_eq!(placed_part(&s, id).status, PartStatus::Current, "{id}");
    }
    assert_true(&d, &s);
}

/// The first build of a document adds its records, which changes the key of
/// every value set it is built at.
#[test]
fn a_part_edit_brings_the_rows_of_every_component_that_places_it() {
    let (d, cad, mut s) = project("pp-edit", &[("a", plain("10 mm"))]);
    two(&mut s);
    cad.asked();
    let n = steps(&s).len();
    let more = |s: &Session| {
        let text = part("12 mm", "= params.length + 1 mm", "");
        let doc = rw_part::document::parse(&file("a"), &text).unwrap();
        Ok(s.store().preview_part("a", Some(&doc)).unwrap())
    };
    s.edit_part(&more, EDIT, &ctx()).unwrap();
    assert_eq!(cad.asked(), ["a", "a"]);
    assert_eq!(steps(&s).len(), n + 1);
    assert_eq!(volume(&s, "a"), 26e-9);
    assert_eq!(volume_of(&s, "near"), Some(26.0));
    assert_eq!(volume_of(&s, "far"), Some(62.0));
    assert_eq!(s.store.lock().parts["a"].rows.len(), 2);
    assert_true(&d, &s);

    // A build the kernel gives up on, at the placed values alone, refuses the
    // whole edit and says which one it was.
    let was = disk(&d);
    cad.during(|b| {
        (b.part.values["/params/length/value"] == 30.0).then_some(CadErrorCode::Deadline)
    });
    let e = lengthen(&mut s, "a", "13 mm").unwrap_err();
    assert!(e.message.contains("a (length = 0.03 m)"), "{}", e.message);
    assert_eq!(disk(&d), was);
}

#[test]
fn a_hand_edit_is_filled_one_row_at_a_time() {
    let (d, cad, mut s) = project("pp-hand", &[("a", plain("10 mm"))]);
    two(&mut s);
    cad.asked();
    let whole = dry(&s);
    hand_edit(&d, &mut s, "a", &plain("20 mm"));
    assert_eq!(volume_of(&s, "near"), None);
    assert_eq!(volume_of(&s, "far"), None, "the document is another one");
    s.fill_parts().unwrap();
    assert_eq!(cad.asked(), ["a", "a"]);
    assert_eq!(volume_of(&s, "near"), Some(41.0));
    assert_eq!(volume_of(&s, "far"), Some(61.0));
    assert_near(dry(&s) - whole, 20.0 * 1e-9 * DENSITY);
    let titles: Vec<String> = steps(&s).into_iter().rev().take(2).map(|t| t.1).collect();
    assert_eq!(titles, ["Built a (length = 0.03 m)", "Built a"]);
    assert_true(&d, &s);
}

#[test]
fn what_another_kernel_built_is_taken_for_every_copy() {
    let (d, _, mut s) = project("pp-pin", &[("a", plain("10 mm"))]);
    two(&mut s);
    drop(s);
    let other = Fake::of("pin-3", 1.01);
    let mut s = open_with(&d, &other);
    s.fill_parts().unwrap();
    assert_eq!(other.asked(), ["a", "a"]);
    let differs = |s: &Session, id: &str| matches!(s.placed_states()[id].1, PartState::Differs(_));
    assert!(differs(&s, "near") && differs(&s, "far"));
    assert_eq!(volume_of(&s, "far"), Some(61.0), "reported, not taken");
    let hash = s.model.model_hash.clone();
    s.accept_rebuilt("a", &ctx()).unwrap();
    assert_eq!(volume_of(&s, "near"), Some(21.21));
    assert_eq!(volume_of(&s, "far"), Some(61.61));
    assert!(!differs(&s, "near") && !differs(&s, "far"));
    assert_ne!(s.model.model_hash, hash);
    assert_true(&d, &s);
}

#[test]
fn a_part_in_the_rocket_is_not_deleted_from_under_it() {
    let (d, cad, mut s) = project("pp-delete", &[("a", plain("10 mm"))]);
    two(&mut s);
    let was = disk(&d);
    let delete = json!({ "part": "a", "ops": [{ "op": "delete_part" }], "confirm_delete": true });
    let edit = |s: &mut Session| {
        let cmd =
            serde_json::from_value(json!({ "command": "part_edit", "input": delete })).unwrap();
        // Nobody is asked about something that will not happen.
        assert_eq!(s.preflight(&cmd).unwrap().asks, None);
        match s.execute(&cmd, &ctx()).unwrap() {
            Response::PartEdit(o) => o,
            other => panic!("{other:?}"),
        }
    };
    let out = edit(&mut s);
    assert!(!out.applied);
    let why = format!("{:?}", out.refused.unwrap());
    assert!(why.contains("near") && why.contains("far"), "{why:?}");
    assert_eq!(disk(&d), was);

    // The list says who places it, and that one copy is not as it should be.
    let entry = |s: &Session| s.part_list().parts.remove(0);
    let names = ["far".to_owned(), "near".to_owned()];
    let mut by = entry(&s).placed_by;
    by.sort();
    assert_eq!(by, names);
    assert_eq!(entry(&s).state, rw_api::PartBuildState::Current);
    cad.gone.store(true, Ordering::SeqCst);
    patch(
        &mut s,
        json!([{ "op": "replace", "path": "/c/far/params/length", "value": "44 mm" }]),
    )
    .unwrap();
    let e = entry(&s);
    assert_eq!(e.state, rw_api::PartBuildState::Pending);
    assert!(e.state_message.unwrap().contains("`far`"));
}

#[test]
fn features_that_fail_at_a_placed_value_are_named() {
    let fillet = r#"[[features]]
id = "f2"
name = "Round"
kind = "fillet"
edges = [{ edge = "a" }]
radius = "= params.length"
"#;
    let text = part("5 mm", "= params.length", fillet);
    let (_d, _, mut s) = project("pp-fail", &[("a", text)]);
    let out = patch(
        &mut s,
        json!([
            material(),
            add("big", component("a", json!({ "length": "30 mm" })))
        ]),
    )
    .unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("`big`") && w.contains("`Round`")),
        "{:?}",
        out.warnings
    );
}

#[test]
fn a_component_without_its_document_builds_nothing_and_says_so() {
    let (_d, cad, mut s) = project("pp-gone", &[("a", plain("10 mm"))]);
    patch(
        &mut s,
        json!([material(), add("rail", component("nope", json!({})))]),
    )
    .unwrap();
    assert_eq!(cad.asked(), [""; 0]);
    let codes: Vec<&str> = s
        .model
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert_eq!(codes, ["RW-E080"]);
    // Making the part is all it takes.
    let text = plain("10 mm");
    let make = |s: &Session| {
        let doc = rw_part::document::parse(&file("nope"), &text).unwrap();
        Ok(s.store().preview_part("nope", Some(&doc)).unwrap())
    };
    s.edit_part(&make, EDIT, &ctx()).unwrap();
    assert_eq!(volume_of(&s, "rail"), Some(21.0));
    assert!(s.model.diagnostics.is_empty(), "{:?}", s.model.diagnostics);
}

/// A file of the document is not the part that is in the rocket, and says so;
/// with the component it is.
#[test]
fn an_export_has_the_values_of_the_component_it_names() {
    use rw_api::{ExportFileIn, ExportOut};
    let (d, _, mut s) = project("pp-export", &[("a", plain("10 mm")), ("b", plain("9 mm"))]);
    two(&mut s);
    let export = |s: &mut Session, more: Value| -> Result<ExportOut, ApiError> {
        let mut i = json!({ "format": "stl", "part": "a", "path": "out/" });
        (i.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        let i: ExportFileIn = serde_json::from_value(i).unwrap();
        let got = s.execute(&Command::ExportFile(i), &ctx())?;
        let Response::ExportFile(o) = got else {
            panic!("export_file");
        };
        Ok(o)
    };
    let volume = |o: &ExportOut| o.solids[0].volume_mm3;
    let codes =
        |o: &ExportOut| -> Vec<String> { o.diagnostics.iter().map(|d| d.code.clone()).collect() };
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{a} {b}");
    let own = export(&mut s, json!({})).unwrap();
    near(volume(&own), 21.0);
    assert_eq!(codes(&own), ["RW-W307"]);
    let said = &own.diagnostics[0];
    assert!(
        said.message.contains("`far` has a (length = 0.03 m)"),
        "{said:?}"
    );
    assert!(!said.message.contains("`near`"), "{said:?}");

    for (format, file) in [("stl", "far.stl"), ("3mf", "far.3mf"), ("step", "far.step")] {
        let more = json!({ "format": format, "components": ["far"] });
        let o = export(&mut s, more).unwrap();
        near(volume(&o), 61.0);
        assert_eq!(
            (codes(&o), o.files[0].path.as_str()),
            (vec![], &*format!("out/{file}"))
        );
        assert!(d.path().join("out").join(file).exists());
    }
    let preview = json!({ "format": "stl", "part": "a", "components": ["far"] });
    let preview: ExportFileIn = serde_json::from_value(preview).unwrap();
    let preview = s.part_preview_within(&preview, 1 << 20).unwrap();
    assert_eq!(preview.solids[0].name, "far");
    // The other one is as the document has it.
    near(
        volume(&export(&mut s, json!({ "components": ["near"] })).unwrap()),
        21.0,
    );
    for (more, says) in [
        (json!({ "components": ["near", "far"] }), "several"),
        (
            json!({ "components": ["body"] }),
            "does not place the part `a`",
        ),
        (
            json!({ "part": "b", "components": ["far"] }),
            "does not place the part `b`",
        ),
    ] {
        let e = export(&mut s, more).unwrap_err();
        assert!(e.message.contains(says) && e.hint.is_some(), "{e:?}");
    }
    // A part nothing gives values to says nothing.
    assert_eq!(
        codes(&export(&mut s, json!({ "part": "b" })).unwrap()),
        [""; 0]
    );
}

fn check(s: &mut Session, call: Value) -> rw_check::CheckReport {
    let cmd = Command::DesignCheck(serde_json::from_value(call).unwrap());
    match s.execute(&cmd, &ctx()).unwrap() {
        Response::DesignCheck(r) => r,
        other => panic!("{other:?}"),
    }
}

/// What a check says at values that are not in the project is what the project
/// would be with them, down to what its parts are made with.
#[test]
fn a_what_if_builds_the_parts_it_changes() {
    let (d, cad, mut s) = project("pp-what-if", &[("a", plain("10 mm"))]);
    patch(
        &mut s,
        json!([
            { "op": "add", "path": "/params/rail", "value": { "value": "30 mm" } },
            material(),
            add("rail", component("a", json!({ "length": "= params.rail" }))),
            add("plain", component("a", json!({}))),
        ]),
    )
    .unwrap();
    cad.asked();
    let (was, n, base) = (disk(&d), steps(&s).len(), dry(&s));
    for set in [
        json!({ "params.rail": "35 mm" }),
        json!({ "c.rail.params.length": "35 mm" }),
    ] {
        let r = check(&mut s, json!({ "set": set }));
        assert_near(r.mass.dry - base, 10.0 * 1e-9 * DENSITY);
        assert!(!r.diagnostics.iter().any(|d| d.code == "RW-W151"));
    }
    let asked = std::mem::take(&mut *cad.asked.lock().unwrap());
    assert_eq!(asked.len(), 1, "the same rail twice");
    assert_eq!(asked[0].part.values["/params/length/value"], 35.0);
    // The same paths as `rw set`, a table that is not there yet included.
    let r = check(
        &mut s,
        json!({ "set": { "c.plain.params.length": "12 mm" } }),
    );
    assert_near(r.mass.dry - base, 4.0 * 1e-9 * DENSITY);
    // Nothing of it is in the project, and the edit then finds it built.
    assert_eq!((disk(&d), steps(&s).len()), (was, n));
    cad.asked();
    patched(s.execute(&set("/params/rail/value", "35 mm"), &ctx())).unwrap();
    assert_eq!(cad.asked(), [""; 0]);
    assert_near(dry(&s) - base, 10.0 * 1e-9 * DENSITY);
}

/// The kernel gives up on one of two parts: that is in the report, and the other
/// one is built.
#[test]
fn a_what_if_says_what_could_not_be_built() {
    let (_d, cad, mut s) = project("pp-what-if-not", &[("a", plain("10 mm"))]);
    two(&mut s);
    let base = dry(&s);
    let set = json!({ "c.near.params.length": "20 mm", "c.far.params.length": "50 mm" });
    cad.during(|b| {
        (b.part.values["/params/length/value"] == 20.0).then_some(CadErrorCode::WorkerDied)
    });
    let r = check(&mut s, json!({ "set": set }));
    let missing: Vec<_> = (r.diagnostics.iter().filter(|d| d.code == "RW-W151"))
        .filter_map(|d| d.path.as_deref())
        .collect();
    assert_eq!(missing, ["/c/near/document"]);
    assert_near(r.mass.dry - base, (40.0 - 21.0) * 1e-9 * DENSITY);

    // With nobody to ask it still answers.
    cad.unhook();
    cad.gone.store(true, Ordering::SeqCst);
    let set = json!({ "c.near.params.length": "21 mm" });
    let r = check(&mut s, json!({ "set": set }));
    assert!(r.diagnostics.iter().any(|d| d.code == "RW-W151"));
}

/// An override that does not take is never only a number beside the part asked
/// about.
#[test]
fn a_check_of_one_part_tells_of_an_override_that_was_not_taken() {
    let parts = [("a", plain("10 mm")), ("b", plain("15 mm"))];
    let (_d, _cad, mut s) = project("pp-what-if-part", &parts);
    two(&mut s);
    for (set, code) in [
        (json!({ "c.nobody.params.length": "20 mm" }), "RW-E010"),
        (json!({ "c.far.params.length": "20 kg" }), "RW-E023"),
    ] {
        let r = check(&mut s, json!({ "part": "b", "set": set }));
        let codes: Vec<&str> = r.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert!(codes.contains(&code), "{codes:?}");
        assert_eq!(r.status, rw_check::CheckStatus::Errors);
    }
}
