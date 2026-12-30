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
