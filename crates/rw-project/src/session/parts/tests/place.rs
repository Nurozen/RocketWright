//! `part_place`: a part put into the rocket, and one that is there changed.

use rw_api::{PartPlaceIn, PartPlaceOut};
use rw_model::MountStatus;
use serde_json::{Value, json};

use super::mounts::night;
use super::*;

fn place(s: &mut Session, v: Value) -> Result<PartPlaceOut, ApiError> {
    let i: PartPlaceIn = serde_json::from_value(v).unwrap();
    s.execute(&Command::PartPlace(i), &ctx()).map(|r| match r {
        Response::PartPlace(o) => o,
        other => panic!("{other:?}"),
    })
}

fn held(s: &Session, id: &str) -> Value {
    s.model_value()["c"][id].clone()
}

#[test]
fn a_part_goes_in_with_its_values_built_in_one_step() {
    let parts = [("a", plain("10 mm"))];
    let (d, cad, mut s) = project("pp-add", &parts);
    let before = steps(&s).len();
    let i = json!({
        "part": "a", "params": { "length": "30 mm" }, "mass": "5 g",
        "attach": { "to": "body.fore", "at": "fore", "offset": "60 mm" }
    });
    // A dry run says where it would sit and writes nothing.
    let was = disk(&d);
    let mut dry = i.clone();
    dry["dry_run"] = json!(true);
    let would = place(&mut s, dry).unwrap();
    assert_eq!((disk(&d), would.mutation.step), (was, None));
    let out = place(&mut s, i).unwrap();
    assert!(out.added && out.id == "a");
    let sits = out.sits.unwrap();
    assert_eq!(Some(&sits), would.sits.as_ref());
    assert_eq!((sits.parent.as_deref(), sits.copies), (Some("body"), 1));
    assert!(sits.built && sits.mount.is_none());
    let body = s.model.components.iter().find(|c| c.id == "body").unwrap();
    assert!((sits.x_fore_mm - 1000.0 * body.x_fore - 60.0).abs() < 1e-6);
    assert!(sits.x_aft_mm > sits.x_fore_mm);
    assert_eq!(cad.asked(), ["a"], "for the length it has here");
    assert_eq!(steps(&s).len(), before + 1);
    assert_eq!(steps(&s).last().unwrap().1, "Place a");
    assert_true(&d, &s);

    // A second one of the same part needs a name of its own.
    let two = json!({ "part": "a", "id": "spare", "attach": { "to": "body.mid" } });
    assert!(place(&mut s, two).unwrap().added);
    assert_eq!(held(&s, "spare")["document"], "a");
}

/// The name is the document's for as long as the component has none: a part that
/// is renamed later takes the rocket's row with it.
#[test]
fn a_placed_part_goes_by_its_documents_name() {
    let (_d, _cad, mut s) = project("pp-name", &[("a", plain("10 mm"))]);
    let name = |s: &Session, id: &str| {
        let c = s.model.components.iter().find(|c| c.id == id).unwrap();
        c.name.clone()
    };
    let doc = s.document("a").unwrap().name.clone();
    assert_ne!(doc, "bay");
    let i = json!({ "part": "a", "id": "bay", "mass": "5 g", "attach": { "to": "body.fore", "at": "fore" } });
    place(&mut s, i).unwrap();
    assert_eq!(name(&s, "bay"), doc);
    assert_eq!(held(&s, "bay")["name"], Value::Null, "it is not written");
    let ops = json!([{ "op": "describe_part", "name": "Electronics sled" }]);
    super::commands::done(&mut s, "a", ops);
    assert_eq!(name(&s, "bay"), "Electronics sled");
}

/// A project that has just been copied has no rows, and a command of the CLI has
/// no filler beside it: what is placed is built with the edit all the same.
#[test]
fn a_part_that_waited_for_its_build_gets_it_when_it_is_placed() {
    let d = TempDir::new("pp-fresh");
    fixture_project(d.path());
    for id in ["a", "b"] {
        write(&d, &file(id), &plain("10 mm"));
    }
    let cad = Fake::new();
    let mut s = open_with(&d, &cad);
    assert_eq!(status(&s, "a"), PartStatus::Pending);
    let i = json!({ "part": "a", "mass": "5 g", "attach": { "to": "body.fore", "at": "fore" } });
    let out = place(&mut s, i).unwrap();
    assert!(out.sits.unwrap().built);
    assert_eq!(cad.asked(), ["a"], "and nothing else");
    assert_eq!(status(&s, "a"), PartStatus::Current);
    assert_eq!(status(&s, "b"), PartStatus::Pending);
    assert!(disk(&d)["parts/parts.lock.toml"].contains("[[parts.a.rows]]"));
    assert_true(&d, &s);

    // The design check of one part: what involves it, and no more.
    let check = |s: &mut Session, part: &str| {
        let i = serde_json::from_value(json!({ "part": part })).unwrap();
        match s.execute(&Command::DesignCheck(i), &ctx()).unwrap() {
            Response::DesignCheck(r) => r,
            other => panic!("{other:?}"),
        }
    };
    let whole = s.report().clone();
    let of = check(&mut s, "a");
    let part = of.part.clone().unwrap();
    assert_eq!(
        (&*part.state, &part.placed_by),
        ("current", &vec!["a".to_owned()])
    );
    let names = |r: &rw_check::CheckReport| -> Vec<String> {
        r.mass
            .components
            .iter()
            .map(|c| c.component.clone())
            .collect()
    };
    assert_eq!(names(&of), ["a"]);
    assert_eq!(of.dims.components.len(), 1);
    assert!(of.inputs.keys().all(|p| *p == file("a")));
    let left_out = (part.errors_elsewhere + part.warnings_elsewhere) as usize;
    assert!(of.diagnostics.len() + left_out >= whole.diagnostics.len());
    // One that is not placed has nothing of the rocket.
    let of = check(&mut s, "b");
    let part = of.part.clone().unwrap();
    assert_eq!((&*part.state, part.placed_by.len()), ("pending", 0));
    assert_eq!((names(&of).len(), of.clearance.len()), (0, 0));
    assert_eq!(of.status, rw_check::CheckStatus::Clean);
    assert!(serde_json::to_string(&of).unwrap().len() < 1500);
    let none = s.execute(
        &Command::DesignCheck(serde_json::from_value(json!({ "part": "lid" })).unwrap()),
        &ctx(),
    );
    assert_eq!(none.unwrap_err().code, ApiErrorCode::NotFound);
}

#[test]
fn one_that_is_there_keeps_what_the_call_does_not_say() {
    let (d, _cad, mut s) = night("pp-change");
    let was = held(&s, "strip");
    let i = json!({ "part": "strip", "params": { "length": "100 mm" }, "appearance": { "color": "#ff8800" } });
    let out = place(&mut s, i).unwrap();
    assert!(!out.added);
    let sits = out.sits.unwrap();
    assert_eq!((sits.copies, sits.mount), (4, Some(MountStatus::Current)));
    let now = held(&s, "strip");
    assert_eq!(now["params"]["length"], "100 mm");
    assert_eq!(now["appearance"]["color"], "#ff8800");
    for k in ["attach", "mount", "instances", "mass"] {
        assert_eq!(now[k], was[k], "{k}");
    }
    assert_eq!(steps(&s).last().unwrap().1, "Change strip");
    // A mount that names nothing is told of with the edit.
    let bad = json!({ "part": "strip", "mount": { "on": "carrier.f99", "frame": "f2" } });
    match place(&mut s, bad) {
        Ok(o) => {
            assert_eq!(o.sits.unwrap().mount, Some(MountStatus::Invalid));
            assert!(!o.mutation.delta.new_diagnostics.is_empty());
        }
        Err(e) => assert!(!e.diagnostics.is_empty(), "{e:?}"),
    }
    assert_true(&d, &s);
}

#[test]
fn what_cannot_be_placed_says_what_to_do() {
    let (d, _cad, mut s) = night("pp-refuse");
    let was = (disk(&d), steps(&s));
    let mut no = |v: Value| {
        let e = place(&mut s, v).unwrap_err();
        (e.code, e.message, e.hint.unwrap_or_default())
    };
    let (code, message, hint) = no(json!({ "part": "strip", "id": "loose" }));
    assert_eq!(code, ApiErrorCode::InvalidInput);
    assert!(
        message.contains("`attach`") && hint.contains("`airframe`"),
        "{hint}"
    );
    let attach = json!({ "to": "airframe.mid" });
    let (code, _, hint) = no(json!({ "part": "strip", "id": "fins", "attach": attach }));
    assert_eq!(code, ApiErrorCode::Conflict);
    assert!(hint.contains("`id`"), "{hint}");
    let (code, message, _) = no(json!({ "part": "strip", "id": "carrier", "attach": attach }));
    assert_eq!(code, ApiErrorCode::Conflict);
    assert!(message.contains("the part `carrier`"), "{message}");
    assert_eq!(
        no(json!({ "part": "lid", "attach": attach })).0,
        ApiErrorCode::NotFound
    );
    let (code, message, _) = no(json!({ "part": "strip" }));
    assert_eq!(code, ApiErrorCode::InvalidInput);
    assert!(message.contains("nothing new"), "{message}");
    assert_eq!((disk(&d), steps(&s)), was);
}

/// `attach.at` and a mount may not both be there, so the later word counts.
#[test]
fn a_new_place_takes_the_old_one_away() {
    let (_d, _cad, mut s) = night("pp-place");
    let held_at = |s: &Session| held(s, "strip")["attach"]["at"].clone();
    let on_axis = json!({ "part": "strip", "attach": { "to": "payload_tube.mid", "at": "mid" } });
    let out = place(&mut s, on_axis).unwrap();
    assert_eq!(out.mutation.delta.new_diagnostics, []);
    assert_eq!(out.sits.unwrap().mount, None);
    assert!(held(&s, "strip")["mount"].is_null());

    let seated = json!({ "part": "strip", "mount": { "on": "carrier.f45", "frame": "f2" } });
    let out = place(&mut s, seated).unwrap();
    assert_eq!(out.sits.unwrap().mount, Some(MountStatus::Current));
    assert!(held_at(&s).is_null());
    assert_eq!(held(&s, "strip")["attach"]["to"], "payload_tube.mid");
    assert!(s.model.diagnostics.is_empty(), "{:?}", s.model.diagnostics);
    // Another tube with no word on where in it leaves the mount.
    let tube = json!({ "part": "strip", "attach": { "to": "payload_tube.fore" } });
    let out = place(&mut s, tube).unwrap();
    assert_eq!(out.sits.unwrap().mount, Some(MountStatus::Current));
}

/// A name the part does not have cannot be built with, and the call that gives
/// the right one is how it is mended.
#[test]
fn a_name_the_part_does_not_have_goes_when_the_right_one_is_given() {
    let (_d, _cad, mut s) = project("pp-misspelt", &[("a", plain("10 mm"))]);
    let at = json!({ "to": "body.fore", "at": "fore", "offset": "60 mm" });
    let first = json!({ "part": "a", "attach": at, "params": { "len": "20 mm" } });
    let out = place(&mut s, first).unwrap();
    assert!(!out.sits.unwrap().built);
    let wrong = (s.report.diagnostics.iter())
        .find(|d| d.code == "RW-E081")
        .unwrap();
    let hint = wrong.hint.as_deref().unwrap();
    for said in ["`length`", "rw set c.a.params.len --unset", "part_place"] {
        assert!(hint.contains(said), "{hint}");
    }
    let out = place(
        &mut s,
        json!({ "part": "a", "params": { "length": "40 mm" } }),
    );
    assert!(out.unwrap().sits.unwrap().built);
    assert_eq!(held(&s, "a")["params"], json!({ "length": "40 mm" }));
    assert!(!s.report.diagnostics.iter().any(|d| d.code == "RW-E081"));
}
