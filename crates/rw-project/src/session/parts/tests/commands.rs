//! The part tools: what they answer, and what they leave on disk.

use rw_api::{
    ExportFileIn, ExportFormat, ExportOut, ExportPlacement, PartEditIn, PartEditOut,
    PartFeatureChangeKind as Kind, PartFeatureStatus as Status, PartGetIn, PartGetOut, PartHelpIn,
    PartMeasureIn, PartNameKind, PartNamesIn, PartNamesOut, PartRefusalReason as Reason, PartRound,
};
use serde_json::Value;

use super::*;
use crate::export_preview::{EXPORT_PREVIEW_MAX_BYTES, ExportPreviewSolid};
use crate::session::part_help;

pub(super) fn call(s: &mut Session, name: &str, input: Value) -> Result<Response, ApiError> {
    let cmd = serde_json::from_value(json!({ "command": name, "input": input }))
        .unwrap_or_else(|e| panic!("{name} {input}: {e}"));
    s.execute(&cmd, &ctx())
}

pub(super) fn try_edit(s: &mut Session, input: Value) -> Result<PartEditOut, ApiError> {
    call(s, "part_edit", input).map(|r| match r {
        Response::PartEdit(o) => o,
        other => panic!("{other:?}"),
    })
}

/// An edit that is answered, whatever the answer is.
pub(super) fn edit(s: &mut Session, part: &str, ops: Value) -> PartEditOut {
    try_edit(s, json!({ "part": part, "ops": ops })).unwrap()
}

pub(super) fn done(s: &mut Session, part: &str, ops: Value) -> PartEditOut {
    let out = edit(s, part, ops);
    assert!(out.applied, "{:?}", out.refused);
    out
}

pub(super) fn get(s: &mut Session, part: &str) -> PartGetOut {
    let i = PartGetIn {
        part: part.into(),
        ..PartGetIn::default()
    };
    s.part_get(&i).unwrap()
}

fn shroud() -> Value {
    json!([
        { "op": "create_part", "name": "Shroud" },
        { "op": "set_param", "name": "height", "value": "20 mm" },
        { "op": "add_feature", "name": "Outline", "feature": {
            "kind": "sketch",
            "on": { "plane": "xy" },
            "entities": [
                { "id": "middle", "type": "point", "at": [0, 0] },
                { "id": "rim", "type": "circle", "center": "middle", "radius": 10 }
            ],
            "constraints": [{ "type": "coincident", "of": ["middle", "origin"] }],
            "dimensions": [{ "name": "Bore", "type": "diameter", "of": ["rim"], "value": "20 mm" }]
        }},
        { "op": "add_feature", "name": "Shell", "feature": {
            "kind": "extrude",
            "profiles": { "sketch": "Outline", "pick": "regions", "regions": [{ "outer": ["rim"] }] },
            "distance": "= params.height"
        }},
        { "op": "add_feature", "name": "Round", "feature": {
            "kind": "fillet",
            "edges": [{ "edge": "shell \u{b7} END and side" }],
            "radius": "2 mm"
        }},
        { "op": "set_appearance", "on": [{ "body": "Body 1" }], "look": { "color": "#102030" } }
    ])
}

/// The fixture rocket with the part `shroud`.
pub(super) fn with_shroud(tag: &str) -> (TempDir, Arc<Fake>, Session) {
    let (d, cad, mut s) = project(tag, &[]);
    done(&mut s, "shroud", shroud());
    cad.asked();
    (d, cad, s)
}

fn kinds(out: &PartEditOut) -> Vec<(&str, Kind)> {
    (out.features.iter())
        .map(|f| (f.name.as_str(), f.change))
        .collect()
}

#[test]
fn a_part_is_made_in_one_call() {
    let (d, _, mut s) = project("tool-make", &[]);
    let steps_before = steps(&s).len();
    let dry = json!({ "part": "shroud", "ops": shroud(), "dry_run": true });
    let tried = try_edit(&mut s, dry).unwrap();
    assert!(!tried.applied && tried.refused.is_none(), "{tried:?}");
    assert!(tried.mutation.dry_run && tried.revision.is_none());
    assert_eq!(steps(&s).len(), steps_before);
    assert!(!d.path().join(file("shroud")).exists());

    let out = done(&mut s, "shroud", shroud());
    // The try said what the write did.
    assert_eq!(tried.features, out.features);
    assert_eq!(tried.bodies, out.bodies);
    assert_eq!((&tried.ids, &tried.meshes), (&out.ids, &out.meshes));
    assert_eq!(steps(&s).len(), steps_before + 1);
    assert_true(&d, &s);

    let all = [
        ("Outline", Kind::Added),
        ("Shell", Kind::Added),
        ("Round", Kind::Added),
    ];
    assert_eq!(kinds(&out), all);
    assert!(out.features.iter().all(|f| f.status == Some(Status::Ok)));
    let sketch = &out.ids["Outline"];
    let rim = &out.ids[&format!("{sketch}/rim")];
    assert!(rim.starts_with('c'), "{rim}");
    assert_eq!(out.bodies.len(), 1);
    assert!(out.bodies[0].before.is_none() && out.bodies[0].after.is_some());
    assert_eq!(out.meshes.len(), 1);
    let mesh = format!(".rw/cache/parts/{}.rwmesh", out.meshes[0].key);
    let bytes = std::fs::read(d.path().join(mesh)).unwrap();
    assert_eq!(bytes.len() as u64, out.meshes[0].bytes);
    assert_eq!(steps(&s).last().unwrap().1, "Create the part Shroud");

    let p = get(&mut s, "shroud");
    assert_eq!(Some(&p.revision), out.revision.as_ref());
    assert_eq!(p.params[0].resolved, Some(20.0));
    let shell = &p.features[1];
    assert_eq!(shell.fields["profiles"]["sketch"], sketch.as_str());
    assert_eq!(
        shell.fields["profiles"]["regions"][0]["outer"][0],
        rim.as_str()
    );
    assert_eq!(shell.fields["distance"], "= params.height");
    assert_eq!(shell.resolved["/distance"], 20.0);
    let edge = &p.features[2].fields["edges"][0];
    assert_eq!(edge["edge"], format!("{}/end+side", shell.id));
    assert_eq!(edge["label"], "Shell \u{b7} end and side");
    assert_eq!(p.appearances[0]["on"][0]["body"], shell.id.as_str());
}

#[test]
fn only_what_changed_is_told() {
    let (d, _, mut s) = with_shroud("tool-change");
    let out = done(
        &mut s,
        "shroud",
        json!([{ "op": "set_param", "name": "height", "value": "30 mm" }]),
    );
    assert_eq!(kinds(&out), [("Shell", Kind::Rebuilt)]);
    let b = &out.bodies[0];
    assert!(b.before.as_ref().unwrap().volume_mm3 < b.after.as_ref().unwrap().volume_mm3);
    assert!(
        out.summary.starts_with("Rebuilt Shell. 1 body, "),
        "{}",
        out.summary
    );
    assert!(out.problems.is_empty());

    // The same again is no step.
    let n = steps(&s).len();
    let out = done(
        &mut s,
        "shroud",
        json!([{ "op": "set_param", "name": "height", "value": "30 mm" }]),
    );
    assert_eq!((out.mutation.step, out.features.len()), (None, 0));
    assert!(
        out.summary.starts_with("Nothing changed."),
        "{}",
        out.summary
    );
    assert_eq!(steps(&s).len(), n);

    // A second body is said first.
    let out = done(
        &mut s,
        "shroud",
        json!([
            { "op": "add_feature", "before": "Round", "feature": {
                "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "3 mm" } },
            { "op": "move_feature", "feature": "Round", "after": "Shell" },
            { "op": "rename_feature", "feature": "Shell", "name": "Outer" },
            { "op": "describe_part", "description": "For the camera" }
        ]),
    );
    assert!(
        out.summary
            .starts_with("The number of bodies changes: 2 bodies, was 1.")
    );
    let told = [
        ("Outer", Kind::Changed),
        ("Round", Kind::Moved),
        ("Extrude", Kind::Added),
    ];
    assert_eq!(kinds(&out), told);
    assert_eq!(steps(&s).last().unwrap().1, "Shroud: 4 changes");
    assert_true(&d, &s);
}

#[test]
fn a_call_that_is_wrong_is_answered_and_writes_nothing() {
    let (d, _, mut s) = with_shroud("tool-wrong");
    let before = (disk(&d), steps(&s).len());
    let extrude =
        json!({ "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "3 mm" });
    let with = |key: &str, v: Value| {
        let mut f = extrude.clone();
        f[key] = v;
        json!({ "op": "add_feature", "feature": f })
    };
    // An op, what the message says, what the hint says, a candidate.
    let cases = [
        (
            json!({ "op": "delete_feature", "feature": "Shel" }),
            "no feature `Shel`",
            "by its id or its name",
            "f4",
        ),
        (
            with("distanse", json!("3 mm")),
            "`distanse` is not a field",
            "did you mean `distance`",
            "",
        ),
        (
            with("distance", json!("-3 mm")),
            "it must be above 0 mm",
            "above 0 mm",
            "",
        ),
        (with("distance", json!("3")), "", "unit", ""),
        (
            with("extent", json!("halfway")),
            "`halfway` is not one of",
            "",
            "",
        ),
        (
            with("distance", json!("= params.hight")),
            "no parameter `hight`",
            "params.height",
            "",
        ),
        (
            json!({ "op": "add_feature", "feature": { "kind": "fillet", "radius": "1 mm",
                "edges": [{ "edge": "Shell \u{b7} rim" }] } }),
            "no edge `Shell \u{b7} rim`",
            "part_names",
            "f5/end+side",
        ),
        (
            json!({ "op": "add_feature", "feature": { "kind": "fillet", "radius": "1 mm",
                "edges": [{ "edge": "Shell \u{b7} seam" }] } }),
            "would not survive",
            "another edge",
            "f5/end+side",
        ),
        (
            json!({ "op": "edit_sketch", "feature": "Shell", "set": { "Bore": "3 mm" } }),
            "is extrude, not a sketch",
            "change_feature",
            "",
        ),
        (
            json!({ "op": "edit_sketch", "feature": "Outline", "set": { "Boar": "3 mm" } }),
            "no dimension `Boar`",
            "its name",
            "",
        ),
        (
            json!({ "op": "set_param", "name": "ribs", "value": 4 }),
            "does not tell what `ribs` measures",
            "`kind`",
            "",
        ),
        (
            json!({ "op": "delete_param", "name": "height" }),
            "`height` is used by `Shell`",
            "another value first",
            "",
        ),
        (
            json!({ "op": "change_feature", "feature": "Shell", "set": { "kind": "revolve" } }),
            "is extrude, and stays one",
            "add another",
            "",
        ),
        (
            json!({ "op": "rename_feature", "feature": "Shell", "name": "Round" }),
            "another feature is called `Round`",
            "`Round 2` is free",
            "",
        ),
    ];
    for (op, message, hint, candidate) in cases {
        let ops = json!([{ "op": "describe_part", "description": "x" }, op]);
        let out = edit(&mut s, "shroud", ops);
        let r = out
            .refused
            .as_ref()
            .unwrap_or_else(|| panic!("{op} was taken"));
        let said = r.messages.join("\n");
        assert!(said.contains(message), "{op}: {said}");
        assert!(
            r.hint.as_deref().unwrap_or("").contains(hint),
            "{op}: {:?}",
            r.hint
        );
        assert!(
            candidate.is_empty()
                || r.candidates
                    .iter()
                    .any(|c| c.name.starts_with(&candidate[..1])),
            "{op}: {:?}",
            r.candidates
        );
        assert!(
            !out.applied && out.summary.contains("Nothing is written"),
            "{}",
            out.summary
        );
        assert_eq!(out.revision, s.part_revision("shroud"));
        if r.reason == Reason::Op {
            assert_eq!(r.op, Some(1), "{op}");
        }
        assert_eq!((disk(&d), steps(&s).len()), before, "{op}");
    }
}

#[test]
fn a_feature_left_in_error_is_refused_unless_it_is_meant() {
    let (_d, _, mut s) = with_shroud("tool-error");
    let ops = json!([{ "op": "change_feature", "feature": "Round", "set": { "radius": "12 mm" } }]);
    let out = edit(&mut s, "shroud", ops.clone());
    let r = out.refused.unwrap();
    assert_eq!(r.reason, Reason::FeatureErrors);
    assert!(
        r.messages[0].starts_with("`Round` fails: "),
        "{:?}",
        r.messages
    );
    let hint = r.hint.unwrap();
    assert!(
        hint.contains("the largest radius that builds is 10 mm"),
        "{hint}"
    );
    assert!(hint.contains("allow_errors"), "{hint}");
    // What it would have come to is told all the same.
    assert_eq!(out.features[0].status, Some(Status::Failed));
    assert_eq!(out.features[0].was, Some(Status::Ok));
    assert!(out.numbers.is_some());

    let meant = json!({ "part": "shroud", "ops": ops, "allow_errors": true });
    let out = try_edit(&mut s, meant).unwrap();
    assert!(
        out.applied && out.summary.contains("1 feature is in error"),
        "{}",
        out.summary
    );
    // It was in error before the next call, so that one is free to leave it.
    let out = done(
        &mut s,
        "shroud",
        json!([{ "op": "set_param", "name": "height", "value": "9 mm" }]),
    );
    assert!(
        out.features.iter().all(|f| f.name != "Round"),
        "{:?}",
        out.features
    );
    let p = get(&mut s, "shroud");
    assert_eq!(p.features[2].status, Status::Failed);
    assert!(p.features[2].hint.as_ref().unwrap().contains("10 mm"));
}

#[test]
fn a_lost_reference_lists_what_it_can_mean() {
    let (_d, _, mut s) = with_shroud("tool-lost");
    let more = json!([{ "op": "add_feature", "name": "Ring", "after": "Shell", "feature": {
        "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "3 mm" } }]);
    done(&mut s, "shroud", more);
    let out = edit(
        &mut s,
        "shroud",
        json!([{ "op": "delete_feature", "feature": "Shell" }]),
    );
    let r = out.refused.unwrap();
    assert_eq!(r.reason, Reason::FeatureErrors);
    let ring = &get(&mut s, "shroud").features[2].id;
    assert_eq!(r.candidates[0].name, format!("{ring}/end+side"));
    assert_eq!(r.candidates[0].label, "Ring \u{b7} end and side");
    let round = out.features.iter().find(|f| f.name == "Round").unwrap();
    assert_eq!(round.lost[0].kind, "edge");
    // Pointed there in the same call, it goes through.
    let out = done(
        &mut s,
        "shroud",
        json!([
            { "op": "delete_feature", "feature": "Shell" },
            { "op": "change_feature", "feature": "Round",
              "set": { "edges": [{ "edge": r.candidates[0].name }] } }
        ]),
    );
    assert_eq!(
        kinds(&out),
        [("Round", Kind::Changed), ("Shell", Kind::Deleted)]
    );
}

#[test]
fn an_expectation_that_is_not_met_is_refused() {
    let (d, _, mut s) = with_shroud("tool-expect");
    let was = get(&mut s, "shroud").numbers.unwrap();
    let files = disk(&d);
    let ops = json!([{ "op": "set_param", "name": "height", "value": "20.5 mm" }]);
    let with = |expect: Value| json!({ "part": "shroud", "ops": ops, "expect": expect });
    let wrong = [
        (json!({ "bodies": 2 }), "2 bodies were expected; it has 1"),
        (
            json!({ "volume_mm3": was.volume_mm3 * 2.0 }),
            "within 1 % was expected",
        ),
        (
            json!({ "size_mm": [1, 1, 1] }),
            "a box of size [1, 1, 1] mm within 0.1 mm",
        ),
        (
            json!({ "features": { "Shell": "failed" } }),
            "`Shell` was expected to be failed; it is ok",
        ),
        (json!({ "features": { "Lid": "ok" } }), "no such feature"),
    ];
    for (e, says) in wrong {
        let out = try_edit(&mut s, with(e.clone())).unwrap();
        let r = out.refused.unwrap_or_else(|| panic!("{e} held"));
        assert_eq!(r.reason, Reason::Expect);
        assert!(r.messages[0].contains(says), "{:?}", r.messages);
        assert_eq!(disk(&d), files);
    }
    let right = json!({ "bodies": 1, "volume_mm3": was.volume_mm3, "volume_within_pct": 5,
        "min_mm": [0, 0, 0], "features": { "Round": "ok" } });
    assert!(try_edit(&mut s, with(right)).unwrap().applied);
}

#[test]
fn an_edit_of_a_part_that_moved_is_a_conflict() {
    let (_d, _, mut s) = with_shroud("tool-revision");
    let read = get(&mut s, "shroud").revision;
    let to = |h: &str, rev: &str| {
        json!({ "part": "shroud", "if_revision": rev,
            "ops": [{ "op": "set_param", "name": "height", "value": h }] })
    };
    assert!(try_edit(&mut s, to("21 mm", &read)).unwrap().applied);
    let e = try_edit(&mut s, to("22 mm", &read)).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict);
    assert!(e.hint.unwrap().contains("part_get"));
    assert_eq!(get(&mut s, "shroud").params[0].value, "21 mm");
}

#[test]
fn a_thing_can_be_named_by_a_point_on_it() {
    let (_d, _, mut s) = with_shroud("tool-point");
    // The stand-in puts the round face of the second feature here.
    let ops = json!([{ "op": "set_appearance", "on": [{ "face": [1, 2, 0] }],
        "look": { "color": "#ffffff" } }]);
    let out = done(&mut s, "shroud", ops);
    assert!(out.features.is_empty(), "{:?}", out.features);
    let p = get(&mut s, "shroud");
    let on = &p.appearances[1]["on"][0];
    assert_eq!(on["face"], format!("{}/side", p.features[1].id));
    assert_eq!(on["label"], "Shell \u{b7} side");
    let nowhere = json!([{ "op": "set_appearance", "on": [{ "face": [50, 0, 0] }],
        "look": { "color": "#ffffff" } }]);
    let r = edit(&mut s, "shroud", nowhere).refused.unwrap();
    assert!(
        r.messages[0].contains("no face `[50,0,0]`"),
        "{:?}",
        r.messages
    );
    // Taking the look away again needs no look.
    let off = json!([{ "op": "set_appearance", "on": [{ "face": "Shell \u{b7} side" }] }]);
    done(&mut s, "shroud", off);
    assert_eq!(get(&mut s, "shroud").appearances.len(), 1);
}

#[test]
fn a_sketch_is_drawn_in() {
    let (_d, _, mut s) = with_shroud("tool-sketch");
    let out = done(
        &mut s,
        "shroud",
        json!([{ "op": "edit_sketch", "feature": "Outline",
            "entities": [
                { "id": "p", "type": "point", "at": [4, 0] },
                { "id": "small", "type": "circle", "center": "p", "radius": 1 }
            ],
            "dimensions": [{ "type": "radius", "of": ["small"], "value": "1 mm" }],
            "set": { "Bore": "24 mm" } }]),
    );
    let sketch = get(&mut s, "shroud").features[0].clone();
    let small = &out.ids[&format!("{}/small", sketch.id)];
    let list = |f: &rw_api::PartFeature, l: &str| f.fields[l].as_array().unwrap().clone();
    assert_eq!(list(&sketch, "entities").len(), 4);
    assert_eq!(list(&sketch, "dimensions")[0]["value"], "24 mm");
    assert_eq!(list(&sketch, "dimensions")[1]["of"][0], small.as_str());
    // What is said of a circle goes with it.
    done(
        &mut s,
        "shroud",
        json!([{ "op": "edit_sketch", "feature": "Outline", "remove": [small] }]),
    );
    let sketch = get(&mut s, "shroud").features[0].clone();
    assert_eq!(list(&sketch, "entities").len(), 3);
    assert_eq!(list(&sketch, "dimensions").len(), 1);
}

#[test]
fn an_option_takes_its_fields_along() {
    let (_d, _, mut s) = with_shroud("tool-option");
    done(
        &mut s,
        "shroud",
        json!([{ "op": "change_feature", "feature": "Shell", "set": { "extent": "through_all" } }]),
    );
    let shell = &get(&mut s, "shroud").features[1];
    assert!(!shell.fields.contains_key("distance"));
    let back =
        json!([{ "op": "change_feature", "feature": "Shell", "set": { "extent": "blind" } }]);
    let r = edit(&mut s, "shroud", back).refused.unwrap();
    assert!(
        r.messages[0].contains("missing field `distance`"),
        "{:?}",
        r.messages
    );
    let off = json!([{ "op": "suppress_feature", "feature": "Round" }]);
    let out = done(&mut s, "shroud", off);
    assert_eq!(out.features[0].status, Some(Status::Suppressed));
}

#[test]
fn a_part_is_deleted_when_nothing_uses_it() {
    let (d, _, mut s) = project(
        "tool-delete",
        &[("a", plain("40 mm")), ("b", cut_with("9 mm", "a"))],
    );
    let list = s.part_list();
    assert_eq!(list.parts[0].used_by, ["b"]);
    let delete = json!([{ "op": "delete_part" }]);
    let gone = |s: &mut Session, part: &str| {
        let sure =
            json!({ "part": part, "ops": [{ "op": "delete_part" }], "confirm_delete": true });
        try_edit(s, sure).unwrap()
    };
    let r = edit(&mut s, "a", delete).refused.unwrap();
    assert!(r.messages[0].contains("used by `b`"), "{:?}", r.messages);
    let both = json!([{ "op": "delete_part" }, { "op": "describe_part", "name": "x" }]);
    let r = edit(&mut s, "b", both).refused.unwrap();
    assert!(r.messages[0].contains("the only one"), "{:?}", r.messages);
    let out = gone(&mut s, "b");
    assert!(out.applied && out.revision.is_none() && out.summary.contains("history_restore"));
    gone(&mut s, "a");
    assert!(!d.path().join(file("a")).exists());
    assert!(s.part_list().parts.is_empty());
    assert_true(&d, &s);
}

#[test]
fn meshes_that_are_gone_are_made_again_for_who_draws_them() {
    let (d, cad, mut s) = with_shroud("tool-lost-meshes");
    let lose = || std::fs::remove_dir_all(d.path().join(crate::cad::MESH_CACHE)).unwrap();
    let drawn = |s: &mut Session, meshes: bool| {
        let i = PartGetIn {
            part: "shroud".into(),
            meshes,
            ..PartGetIn::default()
        };
        match s.execute(&Command::PartGet(i), &ctx()).unwrap() {
            Response::PartGet(p) => p,
            other => panic!("{other:?}"),
        }
    };
    let files = disk(&d);
    let keys = drawn(&mut s, false).meshes;
    assert_eq!(keys.len(), 1);

    lose();
    assert_eq!(drawn(&mut s, false).meshes, []);
    assert!(cad.asked().is_empty(), "a read builds nothing");
    assert_eq!(drawn(&mut s, true).meshes, keys);
    assert_eq!(cad.asked().len(), 1);
    drawn(&mut s, true);
    assert!(cad.asked().is_empty());

    // The page tries an edit to see it; an agent's try has the numbers.
    let ops = json!([{ "op": "set_param", "name": "height", "value": "25 mm" }]);
    let i: PartEditIn =
        serde_json::from_value(json!({ "part": "shroud", "ops": ops, "dry_run": true })).unwrap();
    let tried = |s: &mut Session, origin: Origin| {
        let ctx = CallCtx { origin, ..ctx() };
        match s.execute(&Command::PartEdit(i.clone()), &ctx).unwrap() {
            Response::PartEdit(p) => p.meshes.len(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(tried(&mut s, Origin::Ui), 1);
    lose();
    assert_eq!(tried(&mut s, Origin::Mcp), 0);
    assert_eq!(tried(&mut s, Origin::Ui), 1);
    cad.asked();

    // With nobody to make them the answer is as good as without.
    lose();
    cad.gone.store(true, Ordering::SeqCst);
    assert_eq!(tried(&mut s, Origin::Ui), 0);
    let p = drawn(&mut s, true);
    assert!(p.meshes.is_empty() && p.numbers.is_some());
    assert_eq!(disk(&d), files);
}

#[test]
fn without_a_worker_reads_work_and_edits_write_nothing() {
    let (d, _, s) = with_shroud("tool-no-worker");
    drop(s);
    for kept in [crate::cad::cache::PART_CACHE, crate::cad::MESH_CACHE] {
        std::fs::remove_dir_all(d.path().join(kept)).unwrap();
    }
    let cad = Fake::new();
    cad.gone.store(true, Ordering::SeqCst);
    let mut s = open_with(&d, &cad);
    let files = disk(&d);

    let p = get(&mut s, "shroud");
    assert_eq!(p.state, rw_api::PartBuildState::Current);
    assert!(p.numbers.is_some() && p.bodies.is_empty() && p.meshes.is_empty());
    assert_eq!(p.features[1].status, Status::Unknown);
    assert_eq!(p.features[1].resolved["/distance"], 20.0);
    assert_eq!(s.part_list().parts[0].features, 3);

    let ops = json!([{ "op": "set_param", "name": "height", "value": "30 mm" }]);
    let e = try_edit(&mut s, json!({ "part": "shroud", "ops": ops })).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::CadUnavailable);
    assert!(e.hint.is_some());
    let e = call(&mut s, "part_names", json!({ "part": "shroud" })).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::CadUnavailable);
    assert_eq!(disk(&d), files);
}

fn names(s: &mut Session, i: PartNamesIn) -> PartNamesOut {
    s.part_names(&PartNamesIn {
        part: "shroud".into(),
        ..i
    })
    .unwrap()
}

#[test]
fn names_come_in_pages_and_by_what_they_are() {
    let (_d, _, mut s) = with_shroud("tool-names");
    let all = names(&mut s, PartNamesIn::default());
    // A body, six things each of the extrude and the fillet, a sketch.
    assert_eq!(
        (all.total, all.names.len(), all.next_offset),
        (14, 14, None)
    );
    let page = |offset, limit| PartNamesIn {
        offset: Some(offset),
        limit: Some(limit),
        ..PartNamesIn::default()
    };
    let first = names(&mut s, page(0, 10));
    let rest = names(&mut s, page(first.next_offset.unwrap(), 10));
    assert_eq!([first.names, rest.names].concat(), all.names);

    let edges = names(
        &mut s,
        PartNamesIn {
            kind: Some(PartNameKind::Edge),
            feature: Some("Shell".into()),
            ..PartNamesIn::default()
        },
    );
    let told: Vec<(&str, bool)> = (edges.names.iter())
        .map(|n| (n.label.as_str(), n.exact))
        .collect();
    assert_eq!(
        told,
        [
            ("Shell \u{b7} end and side", true),
            ("Shell \u{b7} seam", false)
        ]
    );
    assert_eq!(edges.names[0].length_mm, Some(6.25));
    let seams = PartNamesIn {
        text: Some("SEAM".into()),
        body: Some("Body 1".into()),
        ..PartNamesIn::default()
    };
    assert_eq!(names(&mut s, seams).total, 2);
    let e = s
        .part_names(&PartNamesIn {
            part: "shroud".into(),
            feature: Some("Lid".into()),
            ..PartNamesIn::default()
        })
        .unwrap_err();
    assert_eq!(e.code, ApiErrorCode::NotFound);
    assert!(e.hint.unwrap().contains("(Shell)"));
    let e = call(&mut s, "part_get", json!({ "part": "shrowd" })).unwrap_err();
    assert!(e.hint.unwrap().contains("`shroud`"));
}

#[test]
fn a_part_is_measured() {
    let (_d, _, mut s) = with_shroud("tool-measure");
    let mut ask = |i: Value| {
        let mut i = i;
        i["part"] = "shroud".into();
        let i: PartMeasureIn = serde_json::from_value(i).unwrap();
        let cmd = Command::PartMeasure(i);
        s.execute(&cmd, &ctx()).map(|r| match r {
            Response::PartMeasure(o) => o,
            other => panic!("{other:?}"),
        })
    };
    let whole = ask(json!({ "density_kg_m3": 1240 })).unwrap();
    let n = whole.numbers.unwrap();
    assert!((whole.mass_kg.unwrap() - n.volume_mm3 * 1.24e-6).abs() < 1e-12);
    let body = ask(json!({ "a": { "body": "Body 1" } })).unwrap();
    assert_eq!(body.numbers.unwrap().bodies, 1);
    let side = ask(json!({ "a": { "face": "Shell \u{b7} side" } })).unwrap();
    assert_eq!((side.radius_mm, side.area_mm2), (Some(1.0), Some(12.5)));
    let two = ask(json!({ "a": { "face": "Shell \u{b7} side" }, "b": { "edge": [2, 3, 0] } }));
    let two = two.unwrap();
    assert_eq!(two.b.unwrap().label, "Round \u{b7} end and side");
    assert!((two.distance_mm.unwrap() - 2f64.sqrt()).abs() < 1e-8);
    // Both are round, and the stand-in gives every round thing an axis along z.
    assert_eq!(two.angle_deg, Some(0.0));
    let axis = |at_mm| PartRound {
        at_mm,
        along: [0.0, 0.0, 1.0],
        diameter_mm: Some(2.0),
    };
    assert_eq!(side.round, Some(axis([1.0, 2.0, 0.0])));
    assert_eq!((side.other_round, side.axes), (None, None));
    assert_eq!(two.round, side.round);
    assert_eq!(two.other_round, Some(axis([2.0, 3.0, 0.0])));
    let axes = two.axes.unwrap();
    assert!(axes.parallel);
    assert!((axes.distance_mm - 2f64.sqrt()).abs() < 1e-8);
    for wrong in [
        json!({ "a": { "bolt": "x" } }),
        json!({ "a": "x" }),
        json!({ "b": { "body": "Body 1" } }),
    ] {
        let e = ask(wrong.clone()).unwrap_err();
        assert!(e.hint.is_some(), "{wrong}: {e:?}");
    }
}

fn export(s: &mut Session, i: ExportFileIn) -> Result<ExportOut, ApiError> {
    export_of(s, "shroud", i)
}

pub(super) fn export_of(
    s: &mut Session,
    part: &str,
    i: ExportFileIn,
) -> Result<ExportOut, ApiError> {
    let i = ExportFileIn {
        part: Some(part.into()),
        ..i
    };
    s.execute(&Command::ExportFile(i), &ctx()).map(|r| match r {
        Response::ExportFile(o) => o,
        other => panic!("{other:?}"),
    })
}

pub(super) fn to(format: ExportFormat, path: &str) -> ExportFileIn {
    ExportFileIn {
        format,
        path: Some(path.into()),
        ..ExportFileIn::default()
    }
}

#[test]
fn a_part_is_exported_by_itself() {
    let (d, _, mut s) = with_shroud("tool-export");
    let read = |rel: &str| std::fs::read(d.path().join(rel)).unwrap();
    let stl = export(&mut s, to(ExportFormat::Stl, "out/")).unwrap();
    assert_eq!(stl.files[0].path, "out/shroud.stl");
    assert_eq!(stl.solids[0].triangles, Some(12));
    assert_eq!(read("out/shroud.stl").len(), 84 + 12 * 50);
    let mf = export(&mut s, to(ExportFormat::ThreeMf, "out/shroud.3mf")).unwrap();
    assert_eq!(mf.files[0].solids, ["shroud"]);
    // STEP is the worker's, whatever this build can write itself.
    let step = export(&mut s, to(ExportFormat::Step, "out/shroud.step")).unwrap();
    assert!(read("out/shroud.step").starts_with(b"ISO-10303-21;"));
    assert_eq!(step.solids[0].faces, Some(6));
    let can = [ExportFormat::Stl, ExportFormat::ThreeMf, ExportFormat::Step];
    assert_eq!(step.writable_formats, can);

    // Another session writes the same bytes.
    drop(s);
    let mut s = open_with(&d, &Fake::new());
    for (format, name) in [
        (ExportFormat::Stl, "shroud.stl"),
        (ExportFormat::ThreeMf, "shroud.3mf"),
        (ExportFormat::Step, "shroud.step"),
    ] {
        export(&mut s, to(format, "again/")).unwrap();
        assert_eq!(
            read(&format!("again/{name}")),
            read(&format!("out/{name}")),
            "{name}"
        );
    }

    // Two bodies are two STL files, two objects in one 3MF file, one STEP file.
    let more = json!([{ "op": "add_feature", "feature": {
        "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "3 mm" } }]);
    done(&mut s, "shroud", more);
    let two = export(&mut s, to(ExportFormat::Stl, "two/")).unwrap();
    let paths: Vec<&str> = two.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["two/shroud-part1.stl", "two/shroud-part2.stl"]);
    let mf = export(&mut s, to(ExportFormat::ThreeMf, "two/")).unwrap();
    assert_eq!(mf.files[0].solids, ["shroud-part1", "shroud-part2"]);
    let step = export(&mut s, to(ExportFormat::Step, "two/")).unwrap();
    assert_eq!(step.solids[0].parts, 2);
}

/// The solids of an export, by name with their boxes.
fn boxes(out: &ExportOut) -> Vec<(String, [f64; 3], [f64; 3])> {
    let all = out.solids.iter();
    all.map(|s| (s.name.clone(), s.min_mm, s.max_mm)).collect()
}

/// The lowest and the highest corner of what a preview draws of a solid.
pub(super) fn drawn(s: &ExportPreviewSolid) -> ([f64; 3], [f64; 3]) {
    const DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let digits: Vec<u32> = (s.positions_f32_b64.bytes())
        .filter_map(|c| DIGITS.bytes().position(|d| d == c))
        .map(|n| n as u32)
        .collect();
    let mut bytes = Vec::new();
    for four in digits.chunks(4) {
        let n = four.iter().fold(0, |n, d| n << 6 | d) << (6 * (4 - four.len()));
        bytes.extend_from_slice(&n.to_be_bytes()[1..four.len()]);
    }
    let f = |n: usize| f64::from(f32::from_le_bytes(bytes[n..n + 4].try_into().unwrap()));
    let of = |a: usize, pick: fn(f64, f64) -> f64| {
        let all = (0..bytes.len() / 12).map(|v| f(v * 12 + a * 4));
        all.reduce(pick).unwrap()
    };
    let (min, max) = ([0, 1, 2], [0, 1, 2]);
    (min.map(|a| of(a, f64::min)), max.map(|a| of(a, f64::max)))
}

const TWO_BODIES: &str = r#"[{ "op": "add_feature", "feature": {
    "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "3 mm" } }]"#;

#[test]
fn a_part_is_laid_on_the_bed() {
    let (d, _, mut s) = with_shroud("tool-bed");
    done(&mut s, "shroud", serde_json::from_str(TWO_BODIES).unwrap());
    let print = |format, path: &str| ExportFileIn {
        placement: Some(ExportPlacement::Print),
        ..to(format, path)
    };
    let drawn = export(&mut s, to(ExportFormat::Stl, "as/")).unwrap();
    assert_eq!(drawn.options.unwrap().placement, ExportPlacement::Design);
    let stl = export(&mut s, print(ExportFormat::Stl, "bed/")).unwrap();
    let used = stl.options.as_ref().unwrap();
    assert_eq!(used.placement, ExportPlacement::Print);
    assert_eq!(used.bed_mm, [256.0; 3]);
    assert!(stl.diagnostics.is_empty(), "{:?}", stl.diagnostics);
    for ((_, min, max), was) in boxes(&stl).iter().zip(&drawn.solids) {
        assert!(min[2].abs() < 1e-9, "{min:?}");
        for a in 0..2 {
            assert!((min[a] + max[a]).abs() < 1e-5, "{min:?} {max:?}");
        }
        for a in 0..3 {
            assert!((max[a] - min[a] - was.size_mm[a]).abs() < 1e-5);
        }
    }
    let bytes = std::fs::read(d.path().join("bed/shroud-part2.stl")).unwrap();
    let z =
        bytes[84..].as_chunks::<50>().0.iter().flat_map(|t| {
            [20, 32, 44].map(|at| f32::from_le_bytes(t[at..at + 4].try_into().unwrap()))
        });
    assert_eq!(z.reduce(f32::min), Some(0.0));

    // In one file they are beside each other, a gap apart.
    let small = ExportFileIn {
        bed: Some(["5 mm", "3 mm", "9 mm"].map(rw_units::QLength::text)),
        ..print(ExportFormat::ThreeMf, "bed/")
    };
    let mf = export(&mut s, small).unwrap();
    let [(_, _, first), (_, second, _)] = &boxes(&mf)[..] else {
        panic!("{mf:?}");
    };
    assert!((second[0] - first[0] - rw_solid::plan::BED_GAP_MM).abs() < 1e-5);
    assert!(second[2].abs() < 1e-9);
    let codes: Vec<&str> = mf.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["RW-W301", "RW-W301", "RW-W306"]);
    assert!(mf.diagnostics[0].message.ends_with("along y"));

    // Without one in the call, the bed is the project's.
    write(&d, "rocketwright.toml", &{
        let text = std::fs::read_to_string(d.path().join("rocketwright.toml")).unwrap();
        format!("{text}\n[cad]\nbed = [\"200 mm\", \"3 mm\", \"200 mm\"]\n")
    });
    let stl = export(&mut s, print(ExportFormat::Stl, "bed/")).unwrap();
    assert_eq!(stl.options.unwrap().bed_mm, [200.0, 3.0, 200.0]);
    assert_eq!(stl.diagnostics.len(), 2);
    // Where it was drawn it is not on a bed.
    let out = export(&mut s, to(ExportFormat::Stl, "as/")).unwrap();
    assert!(out.diagnostics.is_empty());

    let e = export(&mut s, print(ExportFormat::Step, "bed/")).unwrap_err();
    assert!(e.hint.unwrap().contains("stl or 3mf"));
    let none = ExportFileIn {
        bed: Some(["0 mm", "3 mm", "9 mm"].map(rw_units::QLength::text)),
        ..print(ExportFormat::Stl, "bed/")
    };
    assert_eq!(
        export(&mut s, none).unwrap_err().code,
        ApiErrorCode::InvalidInput
    );
    // What was agreed to for one place is not agreed to for another.
    let dry = ExportFileIn {
        dry_run: true,
        ..print(ExportFormat::Stl, "bed/")
    };
    let agreed = ExportFileIn {
        approved: export(&mut s, dry).unwrap().approval,
        ..to(ExportFormat::Stl, "bed/")
    };
    assert_eq!(
        export(&mut s, agreed).unwrap_err().code,
        ApiErrorCode::Conflict
    );
}

/// The preview draws the solids that a dry run of the same request lists,
/// where it has them, and leaves nothing behind.
#[test]
fn a_part_is_previewed_as_it_would_be_written() {
    let (d, _, mut s) = with_shroud("tool-preview");
    done(&mut s, "shroud", serde_json::from_str(TWO_BODIES).unwrap());
    let place = [ExportPlacement::Design, ExportPlacement::Print];
    for (format, placement) in [
        (ExportFormat::Stl, Some(place[0])),
        (ExportFormat::Stl, Some(place[1])),
        (ExportFormat::ThreeMf, Some(place[1])),
        (ExportFormat::Step, None),
    ] {
        let i = ExportFileIn {
            part: Some("shroud".into()),
            format,
            placement,
            dry_run: true,
            ..ExportFileIn::default()
        };
        let p = s.part_preview_within(&i, EXPORT_PREVIEW_MAX_BYTES).unwrap();
        assert!(p.svg.is_none() && !p.coarsened);
        let whole = ExportFileIn {
            assembly: true,
            ..i.clone()
        };
        let e = (s.part_preview_within(&whole, EXPORT_PREVIEW_MAX_BYTES)).unwrap_err();
        assert!(e.message.contains("`assembly` has no preview"), "{e:?}");
        let dry = export(&mut s, i.clone()).unwrap();
        let listed: Vec<_> = (p.solids.iter())
            .map(|s| (s.name.clone(), s.min_mm, s.max_mm))
            .collect();
        assert_eq!(listed, boxes(&dry), "{format:?} {placement:?}");
        for s in &p.solids {
            let (min, max) = drawn(s);
            for a in 0..3 {
                assert!((min[a] - s.min_mm[a]).abs() < 1e-4, "{format:?} {min:?}");
                assert!((max[a] - s.max_mm[a]).abs() < 1e-4, "{format:?} {max:?}");
            }
        }
        // One that nothing fits is an error, not half an answer.
        let e = s.part_preview_within(&i, 16 * 1024 + 100).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    }

    let flat = |format| ExportFileIn {
        part: Some("shroud".into()),
        format,
        ..ExportFileIn::default()
    };
    let e = s.part_preview_within(&flat(ExportFormat::Svg), EXPORT_PREVIEW_MAX_BYTES);
    assert!(e.unwrap_err().message.contains("not square"));
    let gone = ExportFileIn {
        part: Some("shrowd".into()),
        ..flat(ExportFormat::Stl)
    };
    let e = s.part_preview_within(&gone, EXPORT_PREVIEW_MAX_BYTES);
    assert_eq!(e.unwrap_err().code, ApiErrorCode::NotFound);
    let sharp = json!([{ "op": "suppress_feature", "feature": "Round" }]);
    done(&mut s, "shroud", sharp);
    let p = s.part_preview_within(&flat(ExportFormat::Dxf), EXPORT_PREVIEW_MAX_BYTES);
    let p = p.unwrap();
    assert!(p.solids.is_empty() && p.svg.unwrap().matches("<path").count() == 2);

    // A part that waits is built to be drawn, and the project is as it was.
    let text = s_text(&disk(&d), "shroud").replace("20 mm", "26 mm");
    hand_edit(&d, &mut s, "shroud", &text);
    let (before, n) = (disk(&d), steps(&s).len());
    let p = s.part_preview_within(&flat(ExportFormat::Stl), EXPORT_PREVIEW_MAX_BYTES);
    assert_eq!(p.unwrap().solids.len(), 2);
    assert_eq!((disk(&d), steps(&s).len()), (before, n));
}

/// The list says of each part what `part_get` says it is.
#[test]
fn the_list_has_the_revision_of_each_part() {
    let (d, _, mut s) = with_shroud("tool-revision");
    let listed = |s: &mut Session| match call(s, "part_list", json!({})).unwrap() {
        Response::PartList(l) => l.parts[0].revision.clone(),
        other => panic!("{other:?}"),
    };
    let was = listed(&mut s);
    assert_eq!(was, Some(get(&mut s, "shroud").revision));
    done(
        &mut s,
        "shroud",
        json!([{ "op": "describe_part", "description": "x" }]),
    );
    let now = listed(&mut s);
    assert_ne!(now, was);
    assert_eq!(now, Some(get(&mut s, "shroud").revision));
    let broken = s_text(&disk(&d), "shroud").replace("format = 1", "format = ");
    write(&d, &file("shroud"), &broken);
    let _ = s.sync_from_disk(Origin::Watcher);
    assert_eq!(listed(&mut s), None);
}

/// The stand-in calls a part without a round edge a plate, with a round hole.
#[test]
fn a_flat_part_is_exported_as_a_drawing() {
    let (d, _, mut s) = with_shroud("tool-flat");
    let read = |rel: &str| std::fs::read(d.path().join(rel)).unwrap();
    let e = export(&mut s, to(ExportFormat::Dxf, "out/")).unwrap_err();
    assert!(e.message.contains("not square"), "{e:?}");
    // A dry run says so for the formats that were not asked for.
    let dry = ExportFileIn {
        dry_run: true,
        ..to(ExportFormat::Stl, "out/")
    };
    let out = export(&mut s, dry.clone()).unwrap();
    let can = [ExportFormat::Stl, ExportFormat::ThreeMf, ExportFormat::Step];
    assert_eq!(out.writable_formats, can);
    assert_eq!(
        out.formats[3].reason.as_deref(),
        Some(
            "DXF and SVG need a flat part: Shroud is not flat, because a round face is not square \
             to its flat sides. Export it as STL, 3MF or STEP."
        )
    );

    let sharp = json!([{ "op": "suppress_feature", "feature": "Round" }]);
    done(&mut s, "shroud", sharp);
    let out = export(&mut s, dry.clone()).unwrap();
    assert_eq!(out.writable_formats.len(), 5);
    let dxf = export(&mut s, to(ExportFormat::Dxf, "out/")).unwrap();
    assert_eq!(dxf.files[0].path, "out/shroud.dxf");
    let of = dxf.files[0].entities.iter();
    let of: Vec<_> = of.map(|e| (&*e.layer, &*e.kind, e.count)).collect();
    assert_eq!(of, [("HOLES", "CIRCLE", 1), ("OUTLINE", "LWPOLYLINE", 1)]);
    let [w, h, _] = out.solids[0].size_mm;
    assert_eq!(dxf.solids[0].size_mm, [w, h, 0.0]);
    let svg = export(&mut s, to(ExportFormat::Svg, "out/")).unwrap();
    assert_eq!(svg.solids, dxf.solids);
    assert!(read("out/shroud.svg").starts_with(b"<?xml"));

    // One file for each of two bodies.
    let more = json!([{ "op": "add_feature", "feature": {
        "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "3 mm" } }]);
    done(&mut s, "shroud", more);
    let two = export(&mut s, to(ExportFormat::Dxf, "two/")).unwrap();
    assert_eq!(two.files.len(), 2);

    // With nobody to say whether it is flat, a mesh that is at hand is written
    // as ever, and a dry run of it goes on.
    drop(s);
    let cad = Fake::new();
    cad.gone.store(true, Ordering::SeqCst);
    let mut s = open_with(&d, &cad);
    let out = export(&mut s, dry).unwrap();
    assert_eq!(out.writable_formats, can);
    export(&mut s, to(ExportFormat::Dxf, "two/")).unwrap_err();
}

#[test]
fn an_export_takes_what_applies_and_what_was_approved() {
    let (d, _, mut s) = with_shroud("tool-approve");
    let wrong = [
        json!({ "format": "glb" }),
        json!({ "format": "stl", "components": ["fins"] }),
        json!({ "format": "stl", "merge": true }),
        json!({ "format": "step", "placement": "print" }),
        json!({ "format": "stl", "min_wall": "1 mm" }),
        json!({ "format": "step", "tolerance": "0.1 mm" }),
        json!({ "format": "stl", "tolerance": "3 mm" }),
    ];
    for i in wrong {
        let mut i: ExportFileIn = serde_json::from_value(i).unwrap();
        i.dry_run = true;
        let e = export(&mut s, i.clone()).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{i:?}");
        assert!(e.hint.is_some(), "{i:?}");
    }
    let dry = |approved| ExportFileIn {
        dry_run: true,
        approved,
        ..to(ExportFormat::Stl, "out/")
    };
    let asked = export(&mut s, dry(None)).unwrap();
    assert!(!d.path().join("out").exists());
    let write = ExportFileIn {
        dry_run: false,
        ..dry(asked.approval)
    };
    // The rocket is as it was; the part is not.
    let ops = json!([{ "op": "set_param", "name": "height", "value": "30 mm" }]);
    done(&mut s, "shroud", ops);
    let e = export(&mut s, write.clone()).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict);
    let back = json!([{ "op": "set_param", "name": "height", "value": "20 mm" }]);
    done(&mut s, "shroud", back);
    export(&mut s, write).unwrap();
}

/// A cosmetic thread is in no file, so whoever reads the part or gets the file
/// has to be told of it.
#[test]
fn a_thread_is_told_with_the_part_and_with_its_files() {
    let (_d, _, mut s) = with_shroud("tool-thread");
    let before = get(&mut s, "shroud").numbers.unwrap();
    let ops = json!([{ "op": "add_feature", "name": "Tapped", "feature": {
        "kind": "thread", "face": { "face": "shell \u{b7} side" }, "size": "M20",
        "style": "cosmetic", "left_handed": true } }]);
    done(&mut s, "shroud", ops);
    let p = get(&mut s, "shroud");
    assert_eq!(p.numbers.as_ref().map(|n| n.bodies), Some(before.bodies));
    let i = PartGetIn {
        part: "shroud".into(),
        outline: true,
        ..PartGetIn::default()
    };
    let short = s.part_get(&i).unwrap();
    let told = short.features[3].thread.clone().unwrap();
    assert_eq!(p.features[3].thread.as_ref(), Some(&told));
    assert_eq!(
        (told.size.as_str(), told.pitch_mm, told.length_mm),
        ("M20", 1.0, 10.0)
    );
    assert!(told.left_handed && !told.modelled && told.feature.is_none());
    assert!(short.features[1].thread.is_none());

    let to = ExportFileIn {
        part: Some("shroud".into()),
        dry_run: true,
        ..to(ExportFormat::Stl, "out/")
    };
    let out = export(&mut s, to).unwrap();
    let with_name = rw_api::PartThread {
        feature: Some("Tapped".into()),
        ..told
    };
    assert_eq!(out.threads, [with_name]);
}

#[test]
fn another_kernels_part_is_accepted_by_an_op() {
    let (d, _, s) = with_shroud("tool-accept");
    drop(s);
    let cad = Fake::of("pin-2", 1.5);
    let mut s = open_with(&d, &cad);
    let accept = json!([{ "op": "accept_rebuilt" }]);
    s.fill_parts().unwrap();
    let p = get(&mut s, "shroud");
    assert_eq!(p.state, rw_api::PartBuildState::Differs);
    let new = p.rebuilt.unwrap();
    let out = done(&mut s, "shroud", accept.clone());
    assert_eq!(out.numbers.as_ref(), Some(&new));
    let r = edit(&mut s, "shroud", accept).refused.unwrap();
    assert!(r.hint.unwrap().contains("`differs`"));
    assert_eq!(get(&mut s, "shroud").numbers, Some(new));
    assert_eq!(
        s.part_list().parts[0].state,
        rw_api::PartBuildState::Current
    );
}

#[test]
fn reads_are_answered_while_a_batch_is_built() {
    let (_d, cad, s) = with_shroud("tool-long");
    let (built, waits) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
    let (started, go_on) = (built.0, waits.1);
    let go_on = Mutex::new(go_on);
    cad.once(move || {
        started.send(()).unwrap();
        go_on.lock().unwrap().recv().unwrap();
    });
    let s = shared(s);
    let t = s.clone();
    let batch = std::thread::spawn(move || {
        let ops = json!([{ "op": "set_param", "name": "height", "value": "30 mm" }]);
        let cmd = serde_json::from_value(
            json!({ "command": "part_edit", "input": { "part": "shroud", "ops": ops } }),
        )
        .unwrap();
        execute_json_shared(&t, &cmd, &ctx(), None).unwrap()
    });
    built.1.recv().unwrap();
    // As long as this takes nothing: the build is still going on.
    let old = go(&s).part_get(&PartGetIn {
        part: "shroud".into(),
        ..PartGetIn::default()
    });
    assert_eq!(old.unwrap().params[0].value, "20 mm");
    let read = Command::ModelGet(ModelGetIn::default());
    execute_json_shared(&s, &read, &ctx(), None).unwrap();
    waits.0.send(()).unwrap();
    assert_eq!(batch.join().unwrap()["applied"], true);
}

/// An agent can take any example, put its own names in, and have it applied.
#[test]
fn help_is_made_from_the_definitions() {
    let list = part_help(&PartHelpIn::default()).unwrap();
    assert_eq!(list.kinds.len(), rw_part::document::KINDS.len());
    for t in list.kinds.iter().chain(&list.ops).chain(&list.topics) {
        let topic = PartHelpIn {
            topic: Some(t.name.clone()),
            ..PartHelpIn::default()
        };
        let h = part_help(&topic).unwrap();
        assert_eq!(h.summary, t.summary);
        assert!(h.schema.is_none(), "{}", t.name);
        // It is read again and again, so it has a size.
        let size = serde_json::to_string(&h).unwrap().len();
        assert!(size < 6000, "{}: {size} characters", t.name);
        if list.topics.contains(t) {
            let op: rw_api::PartOp = serde_json::from_value(h.example.unwrap()).unwrap();
            assert!(matches!(
                op,
                rw_api::PartOp::AddFeature { .. } | rw_api::PartOp::EditSketch { .. }
            ));
            continue;
        }
        // Every field of the definition is there, under its name.
        let schema = part_help(&PartHelpIn {
            schema: true,
            ..topic
        });
        let schema = schema.unwrap().schema.unwrap();
        for field in schema["properties"].as_object().unwrap().keys() {
            let row = |f: &String| f.starts_with(&format!("{field} ("));
            let said = matches!(field.as_str(), "kind" | "op") || h.fields.iter().any(row);
            assert!(said, "{} does not tell of {field}", t.name);
        }
        let op: rw_api::PartOp = serde_json::from_value(h.example.unwrap()).unwrap();
        if let rw_api::PartOp::AddFeature { feature, .. } = op {
            // The op's own example names a sketch; a kind's stands by itself.
            if t.name == "add_feature" {
                continue;
            }
            assert_eq!(feature["kind"], t.name.as_str());
            // A sketch is written with ids of the caller's own, which only a
            // call takes; below it is sent.
            if t.name == "sketch" {
                continue;
            }
            rw_part::document::feature_from_json("f1", "x", &feature.clone().into()).unwrap();
        }
    }
    // The sketch, and then what the topics about sketches draw in it.
    let (_d, _, mut s) = project("tool-help", &[]);
    let example = |t: &str| {
        let i = PartHelpIn {
            topic: Some(t.into()),
            ..PartHelpIn::default()
        };
        part_help(&i).unwrap().example.unwrap()
    };
    let made = done(
        &mut s,
        "plate",
        json!([
            { "op": "create_part", "name": "Plate" },
            { "op": "set_param", "name": "edge", "value": "5 mm", "add": true },
            example("sketch"),
        ]),
    );
    let two_holes = json!({ "op": "edit_sketch", "feature": "Sketch", "entities": [
        { "id": "p9", "type": "point", "at": [5, 5] }, { "id": "p11", "type": "point", "at": [25, 5] }] });
    let topics = ["entities", "constraints", "dimensions", "shapes"];
    let mut ops = vec![two_holes];
    ops.extend(topics.map(|t| example(&format!("sketch_{t}"))));
    // Their ids are those of the example; here the sketch has its own.
    let mut text = Value::from(ops).to_string();
    for (name, id) in &made.ids {
        if let Some((_, own)) = name.split_once('/') {
            text = text.replace(&format!("\"{own}\""), &format!("\"{id}\""));
        }
    }
    done(&mut s, "plate", serde_json::from_str(&text).unwrap());

    // A topic is found however its words are joined.
    let topic = |t: &str| PartHelpIn {
        topic: Some(t.into()),
        ..PartHelpIn::default()
    };
    assert!(part_help(&topic("Sketch constraints")).is_ok());
    let e = part_help(&topic("knit"));
    assert!(e.unwrap_err().hint.unwrap().contains("extrude"));
}

/// Several topics are one call, which says each thing as one call for each
/// would, and what holds for all of them once.
#[test]
fn help_takes_several_topics() {
    let ask = |topics: &[&str]| {
        part_help(&PartHelpIn {
            topics: Some(topics.iter().map(|t| (*t).to_owned()).collect()),
            ..PartHelpIn::default()
        })
    };
    let names = ["sketch", "extrude", "hole", "edit_sketch"];
    let all = ask(&names).unwrap();
    let got: Vec<&str> = all.answers.iter().map(|a| a.topic.as_str()).collect();
    assert_eq!(got, names);
    assert!(all.topic.is_none() && all.fields.is_empty() && all.kinds.is_empty());
    let size = |h: &rw_api::PartHelpOut| serde_json::to_string(h).unwrap().len();
    let mut alone = 0;
    for a in &all.answers {
        let one = ask(&[&a.topic]).unwrap();
        alone += size(&one);
        assert_eq!(one.topic.as_ref(), Some(&a.topic));
        assert_eq!((&one.fields, &one.example), (&a.fields, &a.example));
        assert_eq!((&one.summary, &one.topics), (&a.summary, &a.topics));
        for n in &one.notes {
            let said = all.notes.contains(n) != a.notes.contains(n);
            assert!(said, "{}: {n}", a.topic);
        }
    }
    assert!(!all.notes.is_empty());
    assert!(size(&all) < alone, "{} of {alone}", size(&all));
    let hole = &all.answers[2].notes;
    assert!(
        hole.iter()
            .any(|n| n.contains("one way") && n.contains("both_sides"))
    );
    // The two ways to ask go together, and one asked for twice is one.
    let both = part_help(&PartHelpIn {
        topic: Some("sketch".into()),
        topics: Some(vec!["sketch".into(), "hole".into()]),
        schema: false,
    });
    assert_eq!(both.unwrap().answers.len(), 2);
    assert!(!ask(&[]).unwrap().kinds.is_empty());
    let e = ask(&["hole", "knit", "sew"]).unwrap_err();
    assert_eq!(e.message, "there is no help on `knit`, `sew`");
}

// ---- what a person has to agree to ---------------------------------------------

fn command(name: &str, input: Value) -> Command {
    serde_json::from_value(json!({ "command": name, "input": input })).unwrap()
}

fn asks(s: &mut Session, name: &str, input: Value) -> Option<String> {
    s.preflight(&command(name, input)).unwrap().asks
}

#[test]
fn most_of_a_part_does_not_go_unasked() {
    // Three features: an outline, a solid of it, and a rounded edge.
    let (_d, _, mut s) = with_shroud("guard-asks");
    let ops = |ops: Value| json!({ "part": "shroud", "ops": ops });
    let one = json!([{ "op": "delete_feature", "feature": "Round" }]);
    assert_eq!(asks(&mut s, "part_edit", ops(one.clone())), None);
    let two = json!([
        { "op": "delete_feature", "feature": "Round" },
        { "op": "delete_feature", "feature": "Shell" }
    ]);
    let most = Some("Deletes 2 of 3 features of Shroud".to_owned());
    assert_eq!(asks(&mut s, "part_edit", ops(two.clone())), most);
    // Not by another name, nor by putting others in their place.
    let hidden = json!([
        { "op": "delete_feature", "feature": "Round" },
        { "op": "rename_feature", "feature": "Shell", "name": "Round" },
        { "op": "add_feature", "feature": { "kind": "plane", "from": { "plane": "xy" }, "offset": 3 } },
        { "op": "add_feature", "feature": { "kind": "plane", "from": { "plane": "xy" }, "offset": 4 } },
        { "op": "delete_feature", "feature": "Round" }
    ]);
    assert_eq!(asks(&mut s, "part_edit", ops(hidden)), most);
    let whole = json!([{ "op": "delete_part" }]);
    assert_eq!(
        asks(&mut s, "part_edit", ops(whole.clone())).as_deref(),
        Some("Deletes the part Shroud and its file")
    );
    // Nothing is lost by trying.
    let mut dry = ops(whole.clone());
    dry["dry_run"] = json!(true);
    assert_eq!(s.preflight(&command("part_edit", dry.clone())), None);
    assert!(!try_edit(&mut s, dry).unwrap().applied);
    // The step before the part was made does not have it.
    assert_eq!(
        asks(&mut s, "history_restore", json!({ "version": "step:1" })).as_deref(),
        Some("Restoring step:1 deletes the part Shroud")
    );

    // Where nobody can be asked, the call has to say that somebody was.
    for (name, input) in [
        ("part_edit", ops(two)),
        ("part_edit", ops(whole.clone())),
        ("history_restore", json!({ "version": "step:1" })),
    ] {
        let e = call(&mut s, name, input).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::ApprovalRequired);
        assert!(e.hint.unwrap().contains("confirm_delete"));
    }
    assert_eq!(get(&mut s, "shroud").features.len(), 3);
    // A person in the window asked for it themselves.
    let mut ui = ctx();
    ui.origin = Origin::Ui;
    s.execute(&command("part_edit", ops(whole)), &ui).unwrap();
    assert!(s.part_list().parts.is_empty());
}

/// R12.1, M6: an answer is about one call and one state of the project.
#[test]
fn an_answer_holds_for_what_was_asked() {
    let (_d, cad, s) = with_shroud("guard-drift");
    let s = shared(s);
    let run = |cmd: &Command, p: &Preflight| execute_json_shared(&s, cmd, &ctx(), Some(p));
    let ask = |cmd: &Command| go(&s).preflight(cmd).unwrap();
    let delete = |f: &[&str]| {
        let ops: Vec<Value> = (f.iter())
            .map(|f| json!({ "op": "delete_feature", "feature": f }))
            .collect();
        command("part_edit", json!({ "part": "shroud", "ops": ops }))
    };
    let edit = |h: &str| {
        let ops = json!([{ "op": "set_param", "name": "height", "value": h }]);
        command("part_edit", json!({ "part": "shroud", "ops": ops }))
    };
    let conflicts = |r: Result<Value, ApiError>| {
        let e = r.unwrap_err();
        assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
        assert!(e.message.contains("approval"), "{}", e.message);
    };
    let two = delete(&["Round", "Shell"]);
    // Another call than the one asked about.
    conflicts(run(&two, &ask(&delete(&["Round"]))));
    // The project moved after the person was asked, or while a part was built.
    let asked = ask(&two);
    execute_json_shared(&s, &edit("21 mm"), &ctx(), None).unwrap();
    conflicts(run(&two, &asked));
    let asked = ask(&two);
    let (t, other) = (s.clone(), edit("22 mm"));
    cad.once(move || {
        execute_json_shared(&t, &other, &ctx(), None).unwrap();
    });
    conflicts(run(&two, &asked));
    assert_eq!(go(&s).document("shroud").unwrap().features.len(), 3);
    // One of three needed no answer. It is two of two once the others went.
    let one = delete(&["Shell"]);
    let nothing = ask(&one);
    assert_eq!(nothing.asks, None);
    let rest = command(
        "part_edit",
        json!({ "part": "shroud", "confirm_delete": true,
        "ops": [{ "op": "delete_feature", "feature": "Round" },
                { "op": "delete_feature", "feature": "Outline" }], "allow_errors": true }),
    );
    execute_json_shared(&s, &rest, &ctx(), None).unwrap();
    conflicts(run(&one, &nothing));
    // Asked about it as it is, it goes.
    let done = run(&one, &ask(&one)).unwrap();
    assert_eq!(done["applied"], true, "{done}");
}

/// R12.1: the part loses features to somebody else while the approved delete
/// is worked out. Nothing of the delete is written, and nor is one that asked
/// for nothing until then.
#[test]
fn a_delete_is_not_made_on_a_part_that_lost_features_meanwhile() {
    for (features, title) in [
        (
            &["Round", "Shell"][..],
            Some("Deletes 2 of 3 features of Shroud"),
        ),
        (&["Shell"][..], None),
    ] {
        let (d, cad, s) = with_shroud("guard-meanwhile");
        let s = shared(s);
        let delete = |f: &[&str], confirm: bool| {
            let ops: Vec<Value> = (f.iter())
                .map(|f| json!({ "op": "delete_feature", "feature": f }))
                .collect();
            let input = json!({ "part": "shroud", "ops": ops, "allow_errors": true,
                "confirm_delete": confirm });
            command("part_edit", input)
        };
        let cmd = delete(features, false);
        let asked = go(&s).preflight(&cmd).unwrap();
        assert_eq!(asked.asks.as_deref(), title);
        let other = match title {
            Some(_) => delete(&["Round"], false),
            None => delete(&["Round", "Outline"], true),
        };
        let (t, left) = (s.clone(), Arc::new(Mutex::new(None)));
        let (root, after) = (d.path().to_owned(), left.clone());
        cad.once(move || {
            execute_json_shared(&t, &other, &ctx(), None).unwrap();
            let now = layout::read_project(&root).unwrap().sources;
            *after.lock().unwrap() = Some((now, steps(&go(&t)).len()));
        });
        let e = execute_json_shared(&s, &cmd, &ctx(), Some(&asked)).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
        assert!(e.message.contains("nothing is written"), "{}", e.message);
        assert!(e.hint.unwrap().contains("once more"));
        let left = left.lock().unwrap().take().expect("no build to wait for");
        assert_eq!((disk(&d), steps(&go(&s)).len()), left);
    }
}

/// An approved restore is for the project the person saw, as a delete is.
#[test]
fn a_restore_that_drops_a_part_holds_for_what_was_asked() {
    let (d, _, s) = with_shroud("guard-restore");
    let s = shared(s);
    let back = command("history_restore", json!({ "version": "step:1" }));
    let ask = || go(&s).preflight(&back).unwrap();
    let asked = ask();
    assert_eq!(
        asked.asks.as_deref(),
        Some("Restoring step:1 deletes the part Shroud")
    );
    let ops = json!([{ "op": "set_param", "name": "height", "value": "21 mm" }]);
    let edit = command("part_edit", json!({ "part": "shroud", "ops": ops }));
    execute_json_shared(&s, &edit, &ctx(), None).unwrap();
    let before = (disk(&d), steps(&go(&s)).len());
    let run = |p: &Preflight| execute_json_shared(&s, &back, &ctx(), Some(p));
    assert_eq!(run(&asked).unwrap_err().code, ApiErrorCode::Conflict);
    assert_eq!((disk(&d), steps(&go(&s)).len()), before);
    run(&ask()).unwrap();
    assert!(!d.path().join(file("shroud")).exists());
    // With the flag it needs nobody to be asked.
    let forth = json!({ "version": format!("step:{}", before.1) });
    let mut s = go(&s);
    call(&mut s, "history_restore", forth).unwrap();
    let flagged = json!({ "version": "step:1", "confirm_delete": true });
    call(&mut s, "history_restore", flagged).unwrap();
    assert!(!d.path().join(file("shroud")).exists());
}

/// A name that is misspelt is no new parameter: it is refused with the names
/// there are, unless something in the call uses it or the op says `add`.
#[test]
fn a_parameter_nothing_asks_for_is_not_added() {
    let (d, _, mut s) = with_shroud("tool-param");
    let before = (disk(&d), steps(&s).len());
    let misspelt = json!({ "op": "set_param", "name": "heigth", "value": "30 mm" });
    let out = edit(&mut s, "shroud", json!([misspelt.clone()]));
    let r = out.refused.as_ref().expect("it was taken");
    assert_eq!((r.reason, r.op), (Reason::Op, Some(0)));
    let said = &r.messages[0];
    assert!(said.contains("no parameter `heigth`"), "{said}");
    let hint = r.hint.as_deref().unwrap();
    assert!(hint.contains("`height`") && hint.contains("add"), "{hint}");
    assert_eq!(r.candidates[0].name, "height");
    // Nor is one that nothing but another unused one reads.
    let chain = json!([
        { "op": "set_param", "name": "a", "value": "1 mm" },
        { "op": "set_param", "name": "b", "value": "= params.a", "kind": "length" }
    ]);
    let out = edit(&mut s, "shroud", chain);
    assert_eq!(out.refused.unwrap().op, Some(1));
    assert_eq!((disk(&d), steps(&s).len()), before);

    let mut meant = misspelt;
    meant["add"] = json!(true);
    done(&mut s, "shroud", json!([meant]));
    let used = json!([
        { "op": "set_param", "name": "bore", "value": "18 mm" },
        { "op": "edit_sketch", "feature": "Outline", "set": { "Bore": "= params.bore" } }
    ]);
    done(&mut s, "shroud", used);
    let params = get(&mut s, "shroud").params;
    let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["bore", "height", "heigth"]);
}

/// The short form has every size an edit can set, by the name it is set by.
#[test]
fn the_outline_says_what_can_be_changed() {
    let (_d, _, mut s) = with_shroud("tool-outline");
    let i = PartGetIn {
        part: "shroud".into(),
        outline: true,
        ..PartGetIn::default()
    };
    let p = s.part_get(&i).unwrap();
    let sizes: Vec<(&str, &str, Value, Option<f64>)> = (p.features.iter())
        .flat_map(|f| f.values.iter().map(|v| (f.name.as_str(), v)))
        .map(|(f, v)| (f, v.name.as_str(), v.value.clone(), v.resolved))
        .collect();
    let all = [
        ("Outline", "Bore", json!("20 mm"), None),
        ("Shell", "distance", json!("= params.height"), Some(20.0)),
        ("Round", "radius", json!("2 mm"), None),
    ];
    assert_eq!(sizes, all);
    assert!(p.features.iter().all(|f| f.fields.is_empty()));
    // What it says can be sent back.
    let ops = json!([
        { "op": "edit_sketch", "feature": "Outline", "set": { "Bore": "22 mm" } },
        { "op": "change_feature", "feature": "Round", "set": { "radius": "1 mm" } }
    ]);
    done(&mut s, "shroud", ops);
    assert!(get(&mut s, "shroud").features[0].values.is_empty());
}

/// What a read had built is in the project, and the revision the read gave is
/// the one the part keeps.
#[test]
fn a_part_that_a_read_had_built_is_current() {
    let (d, cad, mut s) = with_shroud("tool-read-build");
    let text = s_text(&disk(&d), "shroud").replace("20 mm", "26 mm");
    hand_edit(&d, &mut s, "shroud", &text);
    assert_eq!(status(&s, "shroud"), PartStatus::Pending);
    let measure = json!({ "part": "shroud" });
    let Response::PartMeasure(m) = call(&mut s, "part_measure", measure.clone()).unwrap() else {
        panic!("not a measurement");
    };
    assert_eq!(cad.asked(), ["shroud"]);
    assert_eq!(status(&s, "shroud"), PartStatus::Current);
    let (_, title, is_fill) = steps(&s).pop().unwrap();
    assert_eq!((title.as_str(), is_fill), ("Built shroud", true));
    let now = get(&mut s, "shroud");
    assert_eq!((now.revision, now.numbers), (m.revision, m.numbers));
    assert_true(&d, &s);
    // Once.
    let n = steps(&s).len();
    call(&mut s, "part_measure", measure).unwrap();
    assert_eq!((steps(&s).len(), cad.asked().len()), (n, 0));
}

/// The forms the window's unit tests build are the ones it is given.
#[test]
fn the_page_tests_have_the_forms_as_they_are() {
    const KINDS: [&str; 13] = [
        "sketch",
        "extrude",
        "fillet",
        "plane",
        "mirror",
        "hole",
        "draft",
        "variable_fillet",
        "thicken",
        "offset_face",
        "thread",
        "emboss",
        "helix",
    ];
    let line = |kind: &&str| {
        let asked = PartHelpIn {
            topic: Some((*kind).into()),
            schema: true,
            topics: None,
        };
        let told = serde_json::to_value(part_help(&asked).unwrap()).unwrap();
        let of = |key: &str| format!("\"{key}\":{}", told[key]);
        format!(
            "{{{}}}",
            ["topic", "summary", "schema", "example"].map(of).join(",")
        )
    };
    let want = format!(
        "[\n{}\n]\n",
        KINDS.iter().map(line).collect::<Vec<_>>().join(",\n")
    );
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../app/apps/web/src/pages/parts/featureDefs.json");
    if std::env::var_os("RW_BLESS").is_some() {
        std::fs::write(&file, &want).unwrap();
    }
    let is = std::fs::read_to_string(&file).unwrap();
    assert!(
        is == want,
        "featureDefs.json is not part_help's answer; look at what changed and rerun with RW_BLESS=1"
    );
}

/// Parentheses without end are an answer like any other mistake, in a call and
/// in a file. A program that ran out of stack would end, with every other call.
#[test]
fn what_is_nested_too_deep_is_refused() {
    let (d, _, mut s) = with_shroud("tool-deep");
    let n = 50_000;
    let deep = format!("= {}1 mm{}", "(".repeat(n), ")".repeat(n));
    for op in [
        json!({ "op": "set_param", "name": "height", "value": deep }),
        json!({ "op": "set_param", "name": "height", "value": format!("2 {}mm{}", "(".repeat(n), ")".repeat(n)) }),
        json!({ "op": "change_feature", "feature": "Shell", "set": { "distance": deep } }),
        json!({ "op": "edit_sketch", "feature": "Outline", "set": { "Bore": deep } }),
    ] {
        let out = edit(&mut s, "shroud", json!([op]));
        let why = out.refused.unwrap().messages.join(" ");
        assert!(why.len() < 2 * n + 500 && !out.applied, "{}", &why[..200]);
    }
    let e = s
        .execute(&set("/params/span/value", &deep), &ctx())
        .unwrap();
    let Response::ModelPatch(out) = e else {
        panic!("{e:?}")
    };
    let new = &out.delta.new_diagnostics;
    assert!(new.iter().any(|d| d.code == "RW-E040"), "{new:?}");

    // A file that somebody sent: of a part, and of a rocket.
    let good = disk(&d)[&file("shroud")].clone();
    for (rel, text) in [
        (
            file("shroud"),
            good.replace("\"20 mm\"", &format!("\"{deep}\"")),
        ),
        (
            file("shroud"),
            format!("{good}\nmore = {}{}", "[".repeat(n), "]".repeat(n)),
        ),
        (
            "rocket.rw.toml".to_owned(),
            format!("more = {}{}", "[".repeat(n), "]".repeat(n)),
        ),
    ] {
        write(&d, &rel, &text);
        let r = s.sync_from_disk(Origin::Watcher).unwrap();
        assert!(matches!(r, SyncOutcome::ParseError(_)), "{rel}");
    }
    Session::open(d.path(), SessionOptions::read_only()).unwrap();
}

/// What a caller called an item is that item for the rest of the call, also
/// when another one has got that name as its id.
#[test]
fn a_sketch_can_be_given_again_by_the_names_it_was_drawn_with() {
    let (_d, _, mut s) = project("pt-again", &[]);
    let sketch = |radius: u32| {
        json!([
            { "id": "p3", "type": "point", "at": [0, 0] },
            { "id": "p2", "type": "point", "at": [10, 0] },
            { "id": "c", "type": "circle", "center": "p3", "radius": radius }
        ])
    };
    let add = json!([
        { "op": "create_part", "name": "Plate" },
        { "op": "add_feature", "name": "S", "feature": {
            "kind": "sketch", "on": { "plane": "xy" }, "entities": sketch(4) } }
    ]);
    done(&mut s, "one", add.clone());
    let first = get(&mut s, "one").features[0].fields["entities"].clone();

    let mut both = add.as_array().unwrap().clone();
    both.push(json!({ "op": "change_feature", "feature": "S", "set": { "entities": sketch(5) } }));
    done(&mut s, "two", both.clone().into());
    let mut want = first;
    want[2]["radius"] = json!(5);
    assert_eq!(get(&mut s, "two").features[0].fields["entities"], want);

    // The same name again is not another item.
    both[2] = json!({ "op": "edit_sketch", "feature": "S", "entities": [
        { "id": "c", "type": "circle", "center": "p2", "radius": 1 }] });
    let out = edit(&mut s, "three", both.clone().into());
    let why = out.refused.unwrap().messages.join("; ");
    assert!(why.contains("has an item `c` already"), "{why}");
    // Unless the first one goes.
    both[2]["remove"] = json!(["c"]);
    done(&mut s, "three", both.into());
}

/// A name that looks like an id goes on meaning the feature that has it.
#[test]
fn a_new_feature_never_gets_the_name_of_another_as_its_id() {
    let (_d, _, mut s) = project("pt-name-id", &[("p", plain("50 mm"))]);
    let plane = |name: &str| {
        json!({ "op": "add_feature", "name": name, "feature": {
            "kind": "plane", "base": { "plane": "xy" }, "offset": "5 mm" } })
    };
    done(&mut s, "p", json!([plane("A")]));
    let a = get(&mut s, "p").features.last().unwrap().id.clone();
    let n: u32 = a[1..].parse().unwrap();
    let (next, later) = (format!("f{}", n + 1), format!("f{}", n + 3));
    done(
        &mut s,
        "p",
        json!([
            { "op": "rename_feature", "feature": "A", "name": next },
            plane("B"),
            { "op": "suppress_feature", "feature": next, "suppressed": true },
            { "op": "rename_feature", "feature": "B", "name": later }
        ]),
    );
    done(
        &mut s,
        "p",
        json!([plane("C"), { "op": "delete_feature", "feature": later }]),
    );
    let all = get(&mut s, "p").features;
    let of = |name: &str| all.iter().find(|f| f.name == name);
    assert!(of(&next).is_some_and(|f| f.id == a && f.status == Status::Suppressed));
    assert!(of(&later).is_none());
    assert!(of("C").is_some_and(|f| f.status == Status::Ok));
}

/// A part is changed through ops alone, so what mends an edit is told as one, and
/// the example in the help is an edit that goes through.
#[test]
fn a_parameter_that_is_missing_is_told_as_the_op_that_adds_it() {
    let (_d, _, mut s) = project("pc-no-param", &[]);
    let sketch = shroud()[2].clone();
    done(
        &mut s,
        "shroud",
        json!([{ "op": "create_part", "name": "Shroud" }, sketch]),
    );
    let topic = PartHelpIn {
        topic: Some("add_feature".into()),
        ..PartHelpIn::default()
    };
    let mut ops = part_help(&topic).unwrap().example.unwrap();
    ops["feature"]["profiles"]["sketch"] = json!("Outline");
    let whole = edit(&mut s, "shroud", json!([ops.clone()]));
    assert!(whole.applied, "{}", whole.summary);

    ops["name"] = json!("Second");
    ops["feature"]["distance"] = json!("= params.depth");
    let out = edit(&mut s, "shroud", json!([ops]));
    let refused = out.refused.unwrap();
    let hint = refused.hint.unwrap();
    let op = r#"{"op": "set_param", "name": "depth""#;
    assert!(hint.contains(op) && !hint.contains("[params]"), "{hint}");
    assert!(
        out.problems
            .iter()
            .all(|d| d.hint.as_deref().is_none_or(|h| !h.contains("[params]"))),
        "{:?}",
        out.problems
    );
}
