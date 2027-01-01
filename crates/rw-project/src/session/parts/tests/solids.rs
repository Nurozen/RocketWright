//! What the solids of placed parts say, one test for each code. The stand-in
//! takes every solid for the box round it (`double: solids`), so the numbers
//! here are those of cubes.

use rw_api::{DesignCheckIn, ProjectValidateIn};
use rw_check::{CheckReport, SolidMeets, SolidsState};
use rw_model::PatchOp;
use rw_part::worker::SolidAsk;
use serde_json::{Value, json};

use super::*;
use crate::session::PartFiller;
use crate::session::parts::fill::fill;

fn patch(s: &mut Session, ops: Value) -> Result<MutationOut, ApiError> {
    patch_as(s, ops, &ctx())
}

fn patch_as(s: &mut Session, ops: Value, ctx: &CallCtx) -> Result<MutationOut, ApiError> {
    let ops: Vec<PatchOp> = serde_json::from_value(ops).unwrap();
    let cmd = Command::ModelPatch(ModelPatchIn {
        ops,
        dry_run: false,
        solids: false,
        label: None,
    });
    patched(s.execute(&cmd, ctx))
}

/// A cube of 1 + 2 * `length` mm^3 whose neighbours count.
fn cube(length: &str, more: &str) -> String {
    let text = part(length, "= params.length", more);
    let loud = text.replace("description = \"\"", "description = \"double: solids\"");
    assert_ne!(loud, text);
    loud
}

/// The edge of that cube.
fn edge(length: f64) -> f64 {
    (((1.0 + 2.0 * length).cbrt() * 1e6).round() / 1e6) / 1000.0
}

fn add(id: &str, document: &str, offset: &str) -> Value {
    json!({ "op": "add", "path": format!("/c/{id}"), "value": {
        "type": "part", "document": document, "material": "test_pla",
        "attach": { "to": "body.fore", "at": "fore", "offset": offset }
    }})
}

fn material() -> Value {
    json!({ "op": "add", "path": "/materials/test_pla", "value": { "density": "1000 kg/m^3" } })
}

fn setting(name: &str, value: Value) -> Value {
    json!([{ "op": "add", "path": "/project/cad", "value": { name: value } }])
}

fn check(s: &mut Session, i: DesignCheckIn) -> CheckReport {
    match s.execute(&Command::DesignCheck(i), &ctx()).unwrap() {
        Response::DesignCheck(r) => r,
        other => panic!("{other:?}"),
    }
}

/// The findings about solids in `r`: code and message.
fn found(r: &CheckReport) -> Vec<(&str, &str)> {
    let ours = [
        "RW-E158", "RW-E159", "RW-W154", "RW-W155", "RW-W156", "RW-W157", "RW-W158",
    ];
    let all = r.diagnostics.iter().filter(|d| ours.contains(&&*d.code));
    all.map(|d| (d.code.as_str(), d.message.as_str())).collect()
}

#[track_caller]
fn only(r: &CheckReport, code: &str, starts: &str) {
    let got = found(r);
    assert!(
        got.len() == 1 && got[0].0 == code && got[0].1.starts_with(starts),
        "{got:?}"
    );
}

fn usual(s: &mut Session) -> CheckReport {
    check(s, DesignCheckIn::default())
}

#[test]
fn parts_that_share_space_are_told_with_the_volume() {
    let (d, cad, mut s) = project("so-meet", &[("a", cube("10 mm", ""))]);
    let e = edge(10.0);
    // The second begins half way along the first.
    let half = format!("{} mm", 60.0 + e * 500.0);
    let ops = json!([material(), add("one", "a", "60 mm"), add("two", "a", &half)]);
    let out = patch(&mut s, ops).unwrap();
    // The reply to an agent has waited for it.
    let new: Vec<&str> = (out.delta.new_diagnostics.iter())
        .map(|d| d.code.as_str())
        .collect();
    assert_eq!(new, ["RW-E158"]);
    assert!(!cad.questions().is_empty());
    let r = usual(&mut s);
    assert_eq!(cad.questions(), []);
    only(&r, "RW-E158", "`one` and `two` share 10.5 mm^3, ");
    let solids = r.solids.unwrap();
    assert_eq!(solids.state, SolidsState::Done);
    let m = &solids.meetings[0];
    assert_eq!((solids.meetings.len(), m.how), (1, SolidMeets::Overlap));
    assert!((m.volume.unwrap() - e.powi(3) / 2.0).abs() < 1e-14);
    let x = s
        .model
        .components
        .iter()
        .find(|c| c.id == "one")
        .unwrap()
        .x_fore;
    assert!((m.at.unwrap()[0] - x - 0.75 * e).abs() < 1e-8);
    assert_eq!(s.report.status, rw_check::CheckStatus::Errors);

    // The same finding is not new to the next edit, and one that is gone is
    // resolved by the edit that did it.
    let rename = json!([{ "op": "add", "path": "/name", "value": "Other" }]);
    let out = patch(&mut s, rename).unwrap();
    assert_eq!(out.delta.new_diagnostics, []);
    assert_eq!(cad.questions(), []);
    let away = json!([{ "op": "replace", "path": "/c/two/attach/offset", "value": "80 mm" }]);
    let out = patch(&mut s, away).unwrap();
    assert_eq!(out.delta.resolved_diagnostics, ["RW-E158@/c/one"]);
    // Too far apart to ask about; only how it fits the tube there.
    let fits = |c: &Call| match c {
        Call::CheckSolids(c) => matches!(c.asks[..], [SolidAsk::BoreFit { .. }]),
        _ => false,
    };
    let asked = cad.questions();
    assert!(asked.iter().all(fits), "{asked:?}");
    assert_eq!(found(&usual(&mut s)), []);

    // The answers are kept: another session on these files asks nothing.
    drop(s);
    let mut s = open_with(&d, &cad);
    patch(
        &mut s,
        json!([{ "op": "replace", "path": "/c/two/attach/offset", "value": half }]),
    )
    .unwrap();
    assert_eq!(found(&usual(&mut s)).len(), 1);
    assert_eq!(cad.questions(), []);
    // What the project calls interference is its own.
    patch(&mut s, setting("interference", json!("11 mm^3"))).unwrap();
    let r = usual(&mut s);
    assert_eq!(found(&r), []);
    assert_eq!(r.solids.unwrap().meetings[0].how, SolidMeets::Contact);
    let bad = patch(&mut s, setting("interference", json!("11 kg"))).unwrap();
    let bad = bad.delta.new_diagnostics;
    let unread = bad.iter().find(|d| d.code == "RW-E023").unwrap();
    assert_eq!(unread.path.as_deref(), Some("/project/cad/interference"));
}

#[test]
fn a_part_is_held_to_its_bore_and_to_the_clearance_of_the_project() {
    let (_d, _, mut s) = project("so-fit", &[("a", cube("10 mm", ""))]);
    patch(&mut s, json!([material(), add("one", "a", "60 mm")])).unwrap();
    let r = usual(&mut s);
    assert_eq!(found(&r), []);
    let fit = &r.solids.unwrap().fits[0];
    let far = edge(10.0) * 2.0_f64.sqrt();
    assert_eq!(
        (fit.a.component.as_str(), fit.tube.as_str()),
        ("one", "body")
    );
    assert!(
        (fit.clearance.unwrap() - (0.0199 - far)).abs() < 1e-8,
        "{fit:?}"
    );
    patch(&mut s, setting("clearance", json!("17 mm"))).unwrap();
    only(
        &usual(&mut s),
        "RW-W154",
        "`one` has 15.998 mm to the wall of `body`",
    );

    // A cube of 21.5 mm reaches past the wall with a corner.
    patch(&mut s, setting("clearance", json!("0 mm"))).unwrap();
    patch(
        &mut s,
        json!([{ "op": "add", "path": "/c/one/params", "value": { "length": "5000 mm" } }]),
    )
    .unwrap();
    let r = usual(&mut s);
    let got = found(&r);
    assert_eq!(got[0].0, "RW-E158", "with the wall itself: {got:?}");
    assert_eq!(got[1].0, "RW-E159");
    let says = "`one` does not fit the bore of `body`: it reaches 10.569 mm beyond the wall";
    assert!(got[1].1.starts_with(says), "{got:?}");
}

/// A part moved on through the wall is no better for it: it is told of as long
/// as nobody mounted it out there.
#[test]
fn a_part_outside_its_tube_does_not_fit_it() {
    let (_d, _, mut s) = project("so-outside", &[("a", cube("10 mm", ""))]);
    patch(&mut s, json!([material(), add("one", "a", "60 mm")])).unwrap();
    let codes = |r: &CheckReport| -> Vec<String> {
        let all = r.diagnostics.iter().map(|d| d.code.clone());
        all.filter(|c| ["RW-E159", "RW-W152"].contains(&&**c))
            .collect()
    };
    assert_eq!(codes(&usual(&mut s)), [""; 0]);
    for (radial, says) in [
        ("19 mm", &["RW-E159"][..]),
        ("24 mm", &["RW-E159", "RW-W152"]),
        ("80 mm", &["RW-E159", "RW-W152"]),
    ] {
        let out = json!([{ "op": "add", "path": "/c/one/attach/radial", "value": radial }]);
        patch(&mut s, out).unwrap();
        let r = usual(&mut s);
        let mut got = codes(&r);
        got.sort();
        assert_eq!(got, says, "{radial}");
    }
    let r = usual(&mut s);
    let fit = &r.solids.as_ref().unwrap().fits[0];
    assert!(fit.clearance.unwrap() < -0.06, "{fit:?}");

    // Mounted there it is where it was meant to be, and so is what is on it.
    let on = |id: &str, on: &str| {
        json!([
            { "op": "remove", "path": format!("/c/{id}/attach/radial") },
            { "op": "add", "path": format!("/c/{id}/mount"), "value": { "on": on } }
        ])
    };
    patch(&mut s, on("one", "body.outer")).unwrap();
    let mut two = add("two", "a", "60 mm");
    two["value"]["attach"]["radial"] = json!("0 mm");
    patch(&mut s, json!([two])).unwrap();
    patch(&mut s, on("two", "one.fore")).unwrap();
    let r = usual(&mut s);
    assert_eq!(codes(&r), ["RW-W152", "RW-W152"]);
    assert_eq!(r.solids.unwrap().fits, []);
}

/// The outer wall of a tube in the rocket is not the outside of the rocket. A
/// part put there is held to the tube around both, however far out it is.
#[test]
fn a_part_on_the_wall_of_a_tube_inside_does_not_go_through_the_body() {
    let (_d, _, mut s) = project("so-through", &[("a", cube("10 mm", ""))]);
    let on = |mount: Value| {
        let mut one = add("one", "a", "0 mm");
        one["value"]["attach"] = json!({ "to": "mount.fore", "at": "fore", "offset": "20 mm" });
        one["value"]["mount"] = mount;
        one
    };
    let held = |s: &mut Session, what: &str| {
        let r = usual(s);
        let codes = || r.diagnostics.iter().map(|d| d.code.as_str());
        assert!(codes().any(|c| c == "RW-E159"), "{what}: {:?}", found(&r));
        let fits = &r.solids.as_ref().unwrap().fits;
        let [fit] = &fits[..] else {
            panic!("{what}: {fits:?}")
        };
        assert_eq!(fit.tube, "body", "{what}");
        assert!(fit.clearance.unwrap() < 0.0, "{what}: {fit:?}");
    };
    let out = |z: &str| json!({ "on": "mount.outer", "offset": { "z": z } });
    // Its middle is in the bore of the body, then no longer.
    patch(&mut s, json!([material(), on(out("8 mm"))])).unwrap();
    held(&mut s, "8 mm");
    for z in ["12 mm", "30 mm"] {
        let to = json!([{ "op": "replace", "path": "/c/one/mount", "value": out(z) }]);
        patch(&mut s, to).unwrap();
        held(&mut s, z);
    }
    // The same on the body is where it was meant to be.
    let to = json!([{ "op": "replace", "path": "/c/one/mount/on", "value": "body.outer" }]);
    patch(&mut s, to).unwrap();
    assert_eq!(usual(&mut s).solids.unwrap().fits, []);
}

/// The tube in front holds nothing of what is in the one behind it.
#[test]
fn a_part_outside_the_second_of_two_tubes_is_held_to_that_one() {
    let (_d, _, mut s) = project("so-stacked", &[("a", cube("10 mm", ""))]);
    let second = json!({ "op": "add", "path": "/c/second", "value": {
        "type": "body_tube", "material": "test_pla", "length": "100 mm", "od": "42 mm", "id": "40 mm",
        "attach": { "to": "body.aft", "at": "fore" }
    }});
    let mut one = add("one", "a", "20 mm");
    one["value"]["attach"]["to"] = json!("second.fore");
    one["value"]["mount"] =
        json!({ "on": "second.axis", "offset": { "x": "30 mm", "y": "60 mm" } });
    patch(&mut s, json!([material(), second, one])).unwrap();
    let r = usual(&mut s);
    assert!(
        r.diagnostics.iter().any(|d| d.code == "RW-E159"),
        "{:?}",
        found(&r)
    );
    assert!(!r.diagnostics.iter().any(|d| d.code == "RW-W158"));
    assert_eq!(r.solids.unwrap().fits[0].tube, "second");
}

/// What hangs on a motor tube and is beside it is in the tube around both.
#[test]
fn a_part_beside_an_inner_tube_is_held_to_the_one_around_it() {
    let (_d, _, mut s) = project("so-beside", &[("a", cube("10 mm", ""))]);
    let mut one = add("one", "a", "5 mm");
    one["value"]["attach"] = json!({ "to": "mount.fore", "at": "fore", "radial": "14 mm" });
    patch(&mut s, json!([material(), one])).unwrap();
    let r = usual(&mut s);
    let fits = &r.solids.as_ref().unwrap().fits;
    assert_eq!((fits.len(), fits[0].tube.as_str()), (1, "body"));
    assert!(
        !r.diagnostics
            .iter()
            .any(|d| ["RW-E159", "RW-W152"].contains(&&*d.code))
    );
}

/// A coupler in the tube is nearer than the tube, where it is around the part.
#[test]
fn the_room_of_a_part_is_told_with_the_wall_it_is_to() {
    let (_d, _, mut s) = project("so-room", &[("a", cube("10 mm", ""))]);
    let coupler = json!({ "op": "add", "path": "/c/joint", "value": {
        "type": "coupler", "material": "test_pla", "length": "20 mm", "od": "39.8 mm", "id": "24 mm",
        "attach": { "to": "body.fore", "at": "fore", "offset": "70 mm" }
    }});
    patch(
        &mut s,
        json!([material(), coupler, add("one", "a", "60 mm")]),
    )
    .unwrap();
    let mut room = |offset: &str| {
        let to = json!([{ "op": "replace", "path": "/c/one/attach/offset", "value": offset }]);
        patch(&mut s, to).unwrap();
        let r = usual(&mut s);
        assert_eq!(found(&r), []);
        let f = r.solids.unwrap().fits.remove(0);
        assert_eq!(f.tube, "body");
        let wall = f.wall.unwrap().component;
        (wall, f.clearance.unwrap(), f.tube_clearance.unwrap())
    };
    let far = edge(10.0) * 2.0_f64.sqrt();
    let near = |a: f64, b: f64| (a - b).abs() < 1e-8;
    let (wall, least, bare) = room("61 mm");
    assert!(
        wall == "body" && near(least, 0.0199 - far) && least == bare,
        "{least} to {wall}"
    );
    // Half in.
    let (wall, least, bare) = room("69 mm");
    assert!(
        wall == "joint" && near(least, 0.012 - far) && near(bare, 0.0199 - far),
        "{least} to {wall}, {bare}"
    );
}

const HOLE: &str = r#"[[features]]
id = "f2"
name = "Wire hole"
kind = "hole"
place = "position"
at = { point = "origin" }
along = { axis = "z" }
mouth = "simple"
diameter = "4 mm"
extent = "through_all"
keep_clear = true
"#;

#[test]
fn an_opening_that_is_to_be_kept_clear_is_looked_at() {
    let parts = [
        ("a", cube("10 mm", HOLE)),
        (
            "b",
            cube(
                "10 mm",
                &HOLE.replace("keep_clear = true", "keep_clear = false"),
            ),
        ),
    ];
    let (_d, cad, mut s) = project("so-open", &parts);
    let ops = json!([
        material(),
        add("one", "a", "60 mm"),
        add("two", "b", "80 mm")
    ]);
    patch(&mut s, ops).unwrap();
    let r = usual(&mut s);
    assert_eq!(found(&r), []);
    let open = r.solids.unwrap().openings;
    assert_eq!(open.len(), 1, "the other one is not marked: {open:?}");
    assert_eq!(
        (open[0].face.as_str(), open[0].ends[0].covered),
        ("f2/side", Some(false))
    );
    let near = json!([
        { "op": "replace", "path": "/c/two/attach", "value": { "to": "body.fore" } },
        { "op": "add", "path": "/c/two/mount", "value": {
            "on": "one.fore", "frame": "fore", "offset": { "z": "4 mm" }
        }}
    ]);
    patch(&mut s, near).unwrap();
    let r = usual(&mut s);
    let got = found(&r);
    let covered = "the opening `f2/side` of `one`, which is to be kept clear, is covered by `two`";
    let all = (got.iter()).all(|(c, m)| *c == "RW-W155" && m.starts_with(covered));
    assert!(!got.is_empty() && all, "{got:?}");

    // The hole of the other, for who asks.
    cad.questions();
    let asked = |part: &str, of: &str| DesignCheckIn {
        part: Some(part.into()),
        openings: vec![of.into()],
        ..DesignCheckIn::default()
    };
    let r = check(&mut s, asked("b", "f2"));
    let open = r.solids.unwrap().openings;
    assert_eq!((open.len(), open[0].keep_clear), (1, false));
    assert_eq!(open[0].a.component, "two");
    assert_eq!(cad.questions().len(), 1);
    // It is no part of the usual report.
    assert_eq!(usual(&mut s).solids.unwrap().openings.len(), 1);
    let alone = DesignCheckIn {
        openings: vec!["f2".into()],
        ..DesignCheckIn::default()
    };
    let e = s.execute(&Command::DesignCheck(alone), &ctx()).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    let e = s
        .execute(&Command::DesignCheck(asked("b", "f9")), &ctx())
        .unwrap_err();
    assert!(e.message.contains("`b` has no round hole `f9`"), "{e:?}");
}

#[test]
fn walls_and_sizes_are_held_to_the_printer() {
    let (_d, _, mut s) = project("so-print", &[("a", cube("10 mm", ""))]);
    patch(&mut s, json!([material(), add("one", "a", "60 mm")])).unwrap();
    assert_eq!(found(&usual(&mut s)), []);
    patch(&mut s, setting("min_wall", json!("3 mm"))).unwrap();
    only(
        &usual(&mut s),
        "RW-W156",
        "the thinnest wall of `one` is 2.759 mm, between `start` and `end`, thinner than 3 mm",
    );
    patch(&mut s, setting("bed", json!(["2 mm", "2 mm", "2 mm"]))).unwrap();
    only(
        &usual(&mut s),
        "RW-W157",
        "`one` is 2.759 x 2.759 x 2.759 mm, larger than the 2 x 2 x 2 mm printer bed",
    );
    // What is bought is not printed.
    patch(
        &mut s,
        json!([{ "op": "add", "path": "/c/one/mass", "value": "1 g" }]),
    )
    .unwrap();
    assert_eq!(found(&usual(&mut s)), []);
    // The same part printed next to it is held to the printer, whichever of the
    // two comes first.
    let cad = json!({ "bed": ["2 mm", "2 mm", "2 mm"], "min_wall": "3 mm" });
    for other in ["two", "a_spare"] {
        let ops = json!([
            add(other, "a", "90 mm"),
            { "op": "add", "path": "/project/cad", "value": cad },
        ]);
        patch(&mut s, ops).unwrap();
        let r = usual(&mut s);
        let codes: Vec<&str> = found(&r).iter().map(|f| f.0).collect();
        assert_eq!(codes, ["RW-W156", "RW-W157"], "{other}");
        let walls = r.solids.unwrap().walls;
        assert_eq!((walls.len(), walls[0].component.as_str()), (1, other));
        let ops = json!([{ "op": "remove", "path": format!("/c/{other}") }]);
        patch(&mut s, ops).unwrap();
    }
}

#[test]
fn what_cannot_be_checked_is_told_with_why() {
    let broken = cube("10 mm", "").replace("double: solids", "double: solids\\ndouble: fail f1");
    let (d, cad, mut s) = project("so-none", &[("a", broken)]);
    patch(&mut s, json!([material(), add("one", "a", "60 mm")])).unwrap();
    let r = usual(&mut s);
    let got = found(&r);
    assert_eq!(got.len(), 2, "the fit and the walls: {got:?}");
    for (code, message) in got {
        assert_eq!(code, "RW-W158");
        assert!(message.starts_with("not checked: "), "{message}");
        assert!(
            message.contains("feature `f1` of `a` does not build"),
            "{message}"
        );
    }

    // Without a worker the check is not a pass either, and the rest of it is
    // there.
    drop(s);
    std::fs::remove_dir_all(d.path().join(".rw/parts")).unwrap();
    let mut s = open_with(&d, &cad);
    assert_eq!(
        s.report.solids.as_ref().unwrap().state,
        SolidsState::Pending
    );
    assert_eq!(found(&s.report), []);
    cad.gone.store(true, Ordering::SeqCst);
    let r = usual(&mut s);
    assert_eq!(r.solids.as_ref().unwrap().state, SolidsState::Unavailable);
    only(&r, "RW-W158", "not checked: the solids of the custom parts");
    // An edit goes through, and nothing is said to have changed.
    let rename = json!([{ "op": "add", "path": "/name", "value": "Other" }]);
    let out = patch(&mut s, rename).unwrap();
    assert_eq!(out.delta.new_diagnostics, []);
    cad.gone.store(false, Ordering::SeqCst);
    assert_eq!(found(&usual(&mut s)).len(), 2);
}

/// One crash is no property of the rocket. Who asks for the check, or for a
/// build, has asked again what ended in a fault; nobody does on their own.
#[test]
fn a_question_that_failed_is_asked_again_when_somebody_asks() {
    let ui = CallCtx {
        origin: Origin::Ui,
        ..ctx()
    };
    let by = |s: &mut Session, cmd: Command, who: &CallCtx| {
        s.execute(&cmd, who).unwrap();
    };
    let look = || Command::DesignCheck(DesignCheckIn::default());
    let build = || Command::PartBuild(rw_api::PartBuildIn {});
    for how in [CadErrorCode::WorkerDied, CadErrorCode::Deadline] {
        let (_d, cad, mut s) = project("so-again", &[("a", cube("10 mm", ""))]);
        *cad.failing.lock().unwrap() = Some(how);
        patch(&mut s, json!([material(), add("one", "a", "60 mm")])).unwrap();
        let unchecked = |s: &Session| found(&s.report).iter().all(|f| f.0 == "RW-W158");
        assert!(unchecked(&s) && found(&s.report).len() == 2, "{how}");
        let asked = cad.questions().len();

        // The filler does not, and an agent's check not what takes for ever. A
        // question that fails again is asked once for each time.
        fill(true, |step| step(&mut s)).unwrap();
        assert_eq!(cad.questions(), [], "{how}");
        by(&mut s, look(), &ctx());
        let again = how == CadErrorCode::WorkerDied;
        assert_eq!(
            cad.questions().len(),
            if again { asked } else { 0 },
            "{how}"
        );
        by(&mut s, look(), &ui);
        assert_eq!(cad.questions().len(), asked, "{how}");
        assert_eq!(found(&s.report).len(), 2, "{how}");

        *cad.failing.lock().unwrap() = None;
        let (tx, rx) = std::sync::mpsc::channel();
        s.on_event(move |e| {
            let _ = tx.send(e.uris.clone());
        });
        if again {
            by(&mut s, look(), &ui);
        } else {
            // A build asks nothing of the solids; it has the filler do it.
            by(&mut s, build(), &ctx());
            let state = s.report.solids.as_ref().unwrap().state;
            assert_eq!(state, SolidsState::Pending);
            fill(true, |step| step(&mut s)).unwrap();
        }
        assert_eq!(found(&s.report), [], "{how}");
        assert_eq!(rx.recv().unwrap(), [crate::session::URI_CHECK]);
    }
}

/// What ran past the old limit is asked again, and the report is not the one
/// from before.
#[test]
fn another_time_limit_has_the_check_made_again() {
    let (d, cad, mut s) = project("so-limit", &[("a", cube("10 mm", ""))]);
    *cad.failing.lock().unwrap() = Some(CadErrorCode::Deadline);
    patch(&mut s, json!([material(), add("one", "a", "60 mm")])).unwrap();
    assert_eq!(found(&s.report).len(), 2);
    *cad.failing.lock().unwrap() = None;
    let path = d.path().join("rocketwright.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text + "\n[cad]\ntimeout = \"5 min\"\n").unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    let pending = |s: &Session| s.report.solids.as_ref().unwrap().state == SolidsState::Pending;
    assert!(pending(&s), "{:?}", found(&s.report));
    fill(true, |step| step(&mut s)).unwrap();
    assert_eq!(found(&s.report), []);

    // The same through a command.
    *cad.failing.lock().unwrap() = Some(CadErrorCode::Deadline);
    let on = json!([{ "op": "replace", "path": "/c/one/attach/offset", "value": "70 mm" },
        { "op": "add", "path": "/c/one/params", "value": { "length": "11 mm" } }]);
    patch(&mut s, on).unwrap();
    assert!(!found(&s.report).is_empty());
    *cad.failing.lock().unwrap() = None;
    patch(&mut s, setting("timeout", json!("6 min"))).unwrap();
    assert!(pending(&s), "{:?}", found(&s.report));
    assert_eq!(found(&usual(&mut s)), []);
}

/// A part that is without one of its features looks finished and is not: the
/// check of the rocket says so, also where nobody has built the part yet, and
/// no export writes it.
#[test]
fn a_part_without_one_of_its_features_is_an_error_and_is_not_exported() {
    use rw_api::{ExportFileIn, ExportFormat};
    let round = r#"[[features]]
id = "f2"
name = "Round"
kind = "fillet"
edges = [{ edge = "f1/along" }]
radius = "60 mm"
"#;
    let parts = [("a", cube("10 mm", round)), ("b", cube("10 mm", ""))];
    let (d, cad, mut s) = project("so-failed", &parts);
    let ops = json!([
        material(),
        add("one", "a", "60 mm"),
        add("two", "b", "90 mm")
    ]);
    let out = patch(&mut s, ops).unwrap();
    let new = out.delta.new_diagnostics.iter();
    assert!(new.clone().any(|d| d.code == "RW-E160"), "{new:?}");
    let told = |r: &CheckReport| {
        let all = r.diagnostics.iter().filter(|d| d.code == "RW-E160");
        all.map(|d| (d.path.clone().unwrap(), d.message.clone()))
            .collect::<Vec<_>>()
    };
    let r = usual(&mut s);
    assert_eq!(r.status, rw_check::CheckStatus::Errors);
    let all = told(&r);
    let starts = "`one` places the part `a`, which comes out without `Round`: ";
    assert!(
        all.len() == 1 && all[0].0 == "/c/one/document" && all[0].1.starts_with(starts),
        "{all:?}"
    );

    let to = |format: &str, more: Value| -> ExportFileIn {
        let mut i = json!({ "format": format, "path": "out/" });
        (i.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        serde_json::from_value(i).unwrap()
    };
    let whole = json!({ "assembly": true, "tab_slots": false });
    let refused = [
        to("stl", json!({ "part": "a" })),
        to("3mf", json!({ "part": "a", "dry_run": true })),
        to("step", json!({ "part": "a" })),
        to("step", whole.clone()),
        to("step", json!({ "assembly": true, "components": ["one"] })),
    ];
    for i in refused {
        let e = s.execute(&Command::ExportFile(i), &ctx()).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
        assert!(
            e.message.contains("`a`") && e.message.contains("`Round`"),
            "{e:?}"
        );
        assert_eq!(e.diagnostics[0].code, "RW-E160");
    }
    assert!(!d.path().join("out").exists());
    let preview = to("stl", json!({ "part": "a" }));
    assert_eq!(preview.format, ExportFormat::Stl);
    let e = s.part_preview_within(&preview, 1 << 20).unwrap_err();
    assert_eq!(e.diagnostics[0].code, "RW-E160");
    let sound = to("step", json!({ "assembly": true, "components": ["two"] }));
    s.execute(&Command::ExportFile(sound), &ctx()).unwrap();

    // A clone has the row, which says nothing of it, and no answer.
    drop(s);
    std::fs::remove_dir_all(d.path().join(".rw")).unwrap();
    let mut s = open_with(&d, &cad);
    assert_eq!(told(&usual(&mut s)), all);
    let e = s.execute(&Command::ExportFile(to("step", whole)), &ctx());
    assert_eq!(e.unwrap_err().diagnostics[0].code, "RW-E160");
}

/// A person's edit does not wait; the check follows by itself.
#[test]
fn the_check_follows_an_edit_made_on_the_screen() {
    let (_d, cad, mut s) = project("so-ui", &[("a", cube("10 mm", ""))]);
    let ui = CallCtx {
        origin: Origin::Ui,
        ..ctx()
    };
    cad.questions();
    let ops = json!([
        material(),
        add("one", "a", "60 mm"),
        add("two", "a", "61 mm")
    ]);
    let out = patch_as(&mut s, ops, &ui).unwrap();
    assert_eq!(cad.questions(), []);
    assert_eq!(out.delta.new_diagnostics, []);
    assert_eq!(
        s.report.solids.as_ref().unwrap().state,
        SolidsState::Pending
    );
    let s = shared(s);
    let (tx, rx) = std::sync::mpsc::channel();
    lock(&s).on_event(move |e| {
        let _ = tx.send(e.uris.clone());
    });
    let filler = PartFiller::start(&s).unwrap();
    let done = || found(&lock(&s).report).len() == 1;
    assert!(wait_until(60_000, done));
    assert_eq!(rx.recv().unwrap(), [crate::session::URI_CHECK]);
    drop(s);
    filler._thread.join().unwrap();
}

/// The project can be read, and changed, while solids are looked at.
#[test]
fn reads_are_answered_while_solids_are_checked() {
    let (_d, cad, mut s) = project("so-reads", &[("a", cube("10 mm", ""))]);
    patch(&mut s, json!([material(), add("one", "a", "60 mm")])).unwrap();
    let s = shared(s);
    let other = s.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut tx = Some(tx);
    *cad.asking.lock().unwrap() = Some(Box::new(move || {
        let Some(tx) = tx.take() else { return };
        let mut s = other.try_lock().expect("the session is free");
        let read = s.execute(&Command::ModelGet(ModelGetIn::default()), &ctx());
        tx.send(matches!(read, Ok(Response::ModelGet(_)))).unwrap();
    }));
    let cmd = |ops: Value| {
        Command::ModelPatch(ModelPatchIn {
            ops: serde_json::from_value(ops).unwrap(),
            dry_run: false,
            solids: false,
            label: None,
        })
    };
    // Values nobody has built: a row and then the solids, neither with the lock.
    let ops = json!([{ "op": "add", "path": "/c/one/params", "value": { "length": "12 mm" } }]);
    super::super::execute_shared(&s, &cmd(ops), &ctx()).unwrap();
    assert!(rx.try_recv().unwrap());
    *cad.asking.lock().unwrap() = None;
}

/// Before the tick: the page asks a dry run how the part would fit where it is
/// held, and nothing is written.
#[test]
fn a_dry_run_tells_how_a_part_would_fit_when_it_is_asked() {
    let (d, cad, mut s) = project("so-dry", &[("a", cube("10 mm", ""))]);
    let ui = CallCtx {
        origin: Origin::Ui,
        ..ctx()
    };
    let ops = json!([
        material(),
        add("one", "a", "60 mm"),
        add("two", "a", "90 mm")
    ]);
    patch(&mut s, ops).unwrap();
    assert_eq!(found(&s.report), []);
    let was = disk(&d);
    cad.questions();

    let dry = |s: &mut Session, solids: bool| {
        let cmd = json!({ "dry_run": true, "solids": solids, "ops": [
            { "op": "replace", "path": "/c/two/attach/offset", "value": "61 mm" }
        ]});
        let cmd = Command::ModelPatch(serde_json::from_value(cmd).unwrap());
        patched(s.execute(&cmd, &ui)).unwrap()
    };
    // Unasked it does not wait, and says nothing of solids.
    let out = dry(&mut s, false);
    assert_eq!((out.solids, cad.questions()), (None, vec![]));
    assert_eq!((out.delta.new_diagnostics, out.diagnostics), (vec![], None));
    let out = dry(&mut s, true);
    let solids = out.solids.unwrap();
    assert_eq!((solids.state, solids.fits.len()), (SolidsState::Done, 2));
    let met = solids
        .meetings
        .iter()
        .find(|m| m.how == SolidMeets::Overlap);
    assert!(met.unwrap().volume.unwrap() > 0.0);
    assert_eq!(out.delta.new_diagnostics[0].code, "RW-E158");
    let all = out.diagnostics.unwrap();
    assert!(all.contains(&out.delta.new_diagnostics[0]), "{all:?}");

    // part_place says what is of the part and no more.
    let place = json!({ "part": "a", "id": "three", "material": "test_pla", "dry_run": true,
        "solids": true, "attach": { "to": "body.fore", "at": "fore", "offset": "61 mm" } });
    let cmd = Command::PartPlace(serde_json::from_value(place).unwrap());
    let Response::PartPlace(out) = s.execute(&cmd, &ui).unwrap() else {
        panic!("part_place");
    };
    let solids = out.mutation.solids.unwrap();
    assert_eq!(
        (solids.fits.len(), solids.fits[0].a.component.as_str()),
        (1, "three")
    );
    assert!((solids.meetings.iter()).all(|m| m.a.component == "three" || m.b.component == "three"));
    assert!(solids.meetings.iter().any(|m| m.how == SolidMeets::Overlap));
    assert_eq!(disk(&d), was);

    // Without a worker the answer is that there is none.
    cad.gone.store(true, Ordering::SeqCst);
    let cmd = json!({ "dry_run": true, "solids": true, "ops": [
        { "op": "replace", "path": "/c/two/attach/offset", "value": "62 mm" }
    ]});
    let cmd = Command::ModelPatch(serde_json::from_value(cmd).unwrap());
    let out = patched(s.execute(&cmd, &ui)).unwrap();
    assert_eq!(out.solids.unwrap().state, SolidsState::Unavailable);
}

/// A problem that is there before and after is not new, and what it says can be
/// out of date: the whole list has it as it would be.
#[test]
fn a_dry_run_has_the_words_of_what_stays() {
    let (_d, _cad, mut s) = project("so-stays", &[("a", cube("10 mm", ""))]);
    let ops = json!([
        material(),
        add("one", "a", "60 mm"),
        add("two", "a", "61 mm")
    ]);
    patch(&mut s, ops).unwrap();
    let met = |all: &[Diagnostic]| -> Vec<String> {
        let all = all.iter().filter(|d| d.code == "RW-E158");
        all.map(|d| d.message.clone()).collect()
    };
    let was = met(&s.report.diagnostics);
    assert_eq!(was.len(), 1, "{was:?}");
    let cmd = json!({ "dry_run": true, "solids": true, "ops": [
        { "op": "replace", "path": "/c/two/attach/offset", "value": "62 mm" }
    ]});
    let cmd = Command::ModelPatch(serde_json::from_value(cmd).unwrap());
    let out = patched(s.execute(&cmd, &ctx())).unwrap();
    assert_eq!(met(&out.delta.new_diagnostics), [""; 0]);
    let now = met(&out.diagnostics.unwrap());
    assert_eq!(now.len(), 1);
    assert_ne!(now, was);
}

/// As many parts in a row, each touching the next: more answers than there is
/// room for.
fn row_of(n: usize) -> Value {
    let mut ops = vec![material()];
    for i in 0..n {
        let at = format!("{} mm", 20.0 + edge(10.0) * 1000.0 * i as f64);
        ops.push(add(&format!("p{i:02}"), "a", &at));
    }
    json!(ops)
}

fn leave_room_for(s: &mut Session, n: usize) {
    let cache = Arc::get_mut(&mut s.parts.cache).unwrap();
    (cache.in_memory, cache.on_disk) = (n, n);
}

/// A rocket that needs more answers than are kept is still checked, each asked
/// for once, and looking at it again asks nothing.
#[test]
fn a_rocket_with_more_answers_than_there_is_room_for_is_checked() {
    for on_disk in [true, false] {
        let (d, cad, mut s) = project("so-many", &[("a", cube("10 mm", ""))]);
        leave_room_for(&mut s, 4);
        if !on_disk {
            // Nothing can be written there.
            std::fs::create_dir_all(d.path().join(".rw")).unwrap();
            let _ = std::fs::remove_dir_all(d.path().join(".rw/parts"));
            std::fs::write(d.path().join(".rw/parts"), "").unwrap();
        }
        patch(&mut s, row_of(6)).unwrap();
        let asked = cad.questions();
        let once: BTreeSet<String> = asked.iter().map(|c| format!("{c:?}")).collect();
        assert!(once.len() > 10);
        assert_eq!(asked.len(), once.len(), "each once");
        for _ in 0..2 {
            let r = usual(&mut s);
            assert_eq!(r.solids.unwrap().state, SolidsState::Done);
            assert_eq!(cad.questions(), []);
        }
        // The next edit asks only for what is new.
        let away = json!([{ "op": "replace", "path": "/c/p05/attach/offset", "value": "80 mm" }]);
        patch(&mut s, away).unwrap();
        assert!(cad.questions().len() < 4);
    }
}

/// The same for the filler, which takes a few at a time.
#[test]
fn the_filler_ends_on_a_rocket_with_more_answers_than_there_is_room_for() {
    let (_d, cad, mut s) = project("so-many-fill", &[("a", cube("10 mm", ""))]);
    leave_room_for(&mut s, 4);
    let ui = CallCtx {
        origin: Origin::Ui,
        ..ctx()
    };
    patch_as(&mut s, row_of(12), &ui).unwrap();
    assert_ne!(s.report.solids.as_ref().unwrap().state, SolidsState::Done);
    super::super::fill::fill(true, |step| step(&mut s)).unwrap();
    assert_eq!(s.report.solids.as_ref().unwrap().state, SolidsState::Done);
    let asked = cad.questions();
    let once: BTreeSet<String> = asked.iter().map(|c| format!("{c:?}")).collect();
    assert_eq!(asked.len(), once.len(), "each once");
}

/// An answer that is gone as soon as it was given is not asked for for ever.
#[test]
fn an_answer_that_is_lost_ends_the_command_and_the_filler() {
    let (_d, cad, mut s) = project("so-lost", &[("a", cube("10 mm", ""))]);
    let cache = s.parts.cache.clone();
    *cad.asking.lock().unwrap() = Some(Box::new(move || cache.lose()));
    let e = patch(&mut s, row_of(3)).unwrap_err();
    assert!(e.message.contains("its result was not kept"), "{e:?}");
    let ui = CallCtx {
        origin: Origin::Ui,
        ..ctx()
    };
    patch_as(&mut s, row_of(3), &ui).unwrap();
    super::super::fill::fill(true, |step| step(&mut s)).unwrap();
    let r = s.report.clone();
    let why = found(&r);
    assert!(why.iter().any(|(c, _)| *c == "RW-W158"), "{why:?}");
}

/// A limit nobody can wait for is said to be wrong, by a check and by the check
/// of the files, in a project with or without a custom part. It stops nothing.
#[test]
fn a_time_limit_past_a_day_is_wrong() {
    for with_part in [true, false] {
        let parts = [("a", cube("10 mm", ""))];
        let (_d, _, mut s) = project("so-timeout", &parts[..usize::from(with_part)]);
        for (limit, bad) in [
            ("1e30 s", true),
            ("1e19 s", true),
            ("86401 s", true),
            ("86400 s", false),
        ] {
            patch(&mut s, setting("timeout", json!(limit))).unwrap();
            let r = usual(&mut s);
            let told = |ds: &[rw_model::diag::Diagnostic]| {
                let mut of_it = ds
                    .iter()
                    .filter(|d| d.path.as_deref() == Some("/project/cad/timeout"));
                let one = of_it.next().map(|d| d.message.clone());
                assert!(of_it.next().is_none());
                assert_eq!(
                    one.is_some_and(|m| m.contains("longer than a day")),
                    bad,
                    "{limit}"
                );
            };
            told(&r.diagnostics);
            let valid = Command::ProjectValidate(ProjectValidateIn { files: Vec::new() });
            match s.execute(&valid, &ctx()).unwrap() {
                Response::ProjectValidate(v) => told(&v.diagnostics),
                other => panic!("{other:?}"),
            }
        }
    }
}
