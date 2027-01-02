//! What the session says of who does what to the parts: in a step of the
//! history, and while a call runs.

use rw_api::{
    HistoryListIn, HistoryShowIn, PartDraftIn, PartEditOut, PartFeatureChangeKind as Kind,
    PartStepRecord, ProjectCopy, SnapshotListIn, SnapshotRestoreIn,
};

use super::commands::{done, edit};
use super::*;
use crate::session::{URI_HISTORY, URI_WRITING};

pub(super) fn last_step(s: &Session) -> rw_api::HistoryStep {
    s.steps().unwrap().pop().unwrap()
}

/// The features a step names, and how each changed.
fn changed(r: &PartStepRecord) -> Vec<(&str, Kind)> {
    (r.features.iter())
        .map(|f| (f.name.as_str(), f.change))
        .collect()
}

#[test]
fn a_step_says_what_it_did_to_a_part() {
    let (_d, _, mut s) = project("told-step", &[("a", plain("10 mm"))]);
    let ops = json!([
        { "op": "add_feature", "name": "Side", "feature": {
            "kind": "plane", "base": { "plane": "xz" }, "offset": "5 mm"
        }},
        { "op": "set_param", "name": "length", "value": "20 mm" }
    ]);
    let cmd = json!({ "command": "part_edit", "input": {
        "part": "a", "ops": ops, "expect": { "volume_mm3": 46.0, "volume_within_pct": 5.0 }
    }});
    let cmd: Command = serde_json::from_value(cmd).unwrap();
    let Response::PartEdit(out) = s.execute(&cmd, &ctx()).unwrap() else {
        unreachable!()
    };
    assert!(out.applied, "{:?}", out.refused);
    let step = last_step(&s);
    let [r] = &step.parts[..] else {
        panic!("{:?}", step.parts)
    };
    assert_eq!(r.part, "a");
    // `Up` comes out elsewhere, which nobody did to it.
    assert!(out.features.iter().any(|f| f.change == Kind::Rebuilt));
    assert_eq!(changed(r), [("Side", Kind::Added)]);
    assert_eq!(r.numbers, out.numbers);
    assert_eq!(r.expect.as_ref().unwrap().volume_mm3, Some(46.0));
    assert_eq!(r.problems, []);

    // The project opened again has them, and so has the resource; the list an
    // agent reads leaves them to `history_show`.
    let resource = s.read_resource(URI_HISTORY).unwrap();
    let steps = resource["steps"].as_array().unwrap();
    assert_eq!(
        steps.last().unwrap()["parts"][0]["features"][0]["change"],
        "added"
    );
    let list = s.execute(&Command::HistoryList(HistoryListIn::default()), &ctx());
    let Response::HistoryList(list) = list.unwrap() else {
        unreachable!()
    };
    assert!(list.steps.iter().all(|s| s.parts.is_empty()));
    let show = Command::HistoryShow(HistoryShowIn { version: last(&s) });
    let Response::HistoryShow(show) = s.execute(&show, &ctx()).unwrap() else {
        unreachable!()
    };
    assert_eq!(show.step.parts, step.parts);
}

#[test]
fn a_problem_that_is_left_is_in_the_step() {
    let (_d, _, mut s) = project("told-problem", &[("a", plain("10 mm"))]);
    let input = json!({ "part": "a", "allow_errors": true, "ops": [
        { "op": "change_feature", "feature": "Up", "set": { "offset": "= params.gone" } }
    ]});
    let cmd = serde_json::from_value(json!({ "command": "part_edit", "input": input })).unwrap();
    let Response::PartEdit(out) = s.execute(&cmd, &ctx()).unwrap() else {
        unreachable!()
    };
    assert!(out.applied, "{:?}", out.refused);
    assert!(!out.problems.is_empty());
    let step = last_step(&s);
    assert_eq!(step.parts[0].problems, out.problems);
    assert_eq!(changed(&step.parts[0]), [("Up", Kind::Changed)]);
}

/// A name with a comma in it does not read as two.
#[test]
fn an_edit_names_its_features_one_by_one() {
    let (_d, _, mut s) = project("told-names", &[("a", plain("10 mm"))]);
    let plane = json!({ "kind": "plane", "base": { "plane": "xz" }, "offset": "5 mm" });
    let out = done(
        &mut s,
        "a",
        json!([
            { "op": "add_feature", "name": "Wall tops, inside", "feature": plane },
            { "op": "add_feature", "name": "Side", "feature": plane }
        ]),
    );
    let said = "Added “Wall tops, inside” and Side.";
    assert!(out.summary.contains(said), "{}", out.summary);
}

/// A step no `part_edit` made says what the documents tell.
#[test]
fn every_step_that_changes_a_part_says_so() {
    let (d, _, mut s) = project(
        "told-other",
        &[("a", plain("10 mm")), ("b", plain("10 mm"))],
    );
    let before = last(&s);
    done(
        &mut s,
        "a",
        json!([{ "op": "rename_feature", "feature": "Up", "name": "Lid" }]),
    );
    assert_eq!(changed(&last_step(&s).parts[0]), [("Lid", Kind::Changed)]);

    hand_edit(&d, &mut s, "b", &part("10 mm", "3 mm", ""));
    let step = last_step(&s);
    assert_eq!(step.origin, Origin::Watcher);
    assert_eq!(step.parts.len(), 1);
    assert_eq!(step.parts[0].part, "b");
    assert_eq!(changed(&step.parts[0]), [("Up", Kind::Changed)]);
    // Nobody has built it yet.
    assert_eq!(step.parts[0].numbers, None);
    // Building it is nobody's change.
    s.fill_parts().unwrap();
    assert_eq!(last_step(&s).parts, []);

    restore(&mut s, &before);
    let step = last_step(&s);
    let of: Vec<_> = step
        .parts
        .iter()
        .map(|p| (p.part.as_str(), changed(p)))
        .collect();
    assert_eq!(
        of,
        [
            ("a", vec![("Up", Kind::Changed)]),
            ("b", vec![("Up", Kind::Changed)])
        ]
    );
    assert!(step.parts.iter().all(|p| p.numbers.is_some()));

    // An edit of the rocket alone is about no part.
    patched(s.execute(&set("/params/span/value", "60 mm"), &ctx())).unwrap();
    assert_eq!(last_step(&s).parts, []);

    let out = edit(
        &mut s,
        "a",
        json!([{ "op": "set_param", "name": "length", "value": "12 mm" }]),
    );
    assert!(out.applied);
    assert_eq!(changed(&last_step(&s).parts[0]), []);
}

/// The sizes of what the last step did to its one part, as its readers get them:
/// those of parameters, then those of each feature.
fn sizes(s: &Session) -> serde_json::Value {
    let resource = s.read_resource(URI_HISTORY).unwrap();
    let step = resource["steps"].as_array().unwrap().last().unwrap();
    let [part] = &step["parts"].as_array().unwrap()[..] else {
        panic!("{step}")
    };
    let of = (part["features"].as_array().unwrap().iter())
        .map(|f| json!([f["name"], f["sizes"]]))
        .collect::<Vec<_>>();
    json!({ "params": part["params"], "features": of })
}

const DRAWN: &str = r#"[[features]]
id = "f2"
name = "Wire hole position"
kind = "sketch"
on = { plane = "xy" }
entities = [
    { id = "p3", type = "point", at = [15, 0] },
    { id = "t4", type = "text", at = "p3", text = "A", font = "Liberation Sans", height = "5 mm" },
]
dimensions = [
    { id = "d5", name = "From the end", type = "distance", of = ["origin", "p3"], along = "x", value = "15 mm" },
    { id = "d6", type = "distance", of = ["origin", "p3"], along = "y", value = "1 mm" },
]
"#;

#[test]
fn a_step_has_the_sizes_it_changed_and_what_they_were() {
    let text = part("10 mm", "= params.length + 1 mm", DRAWN);
    let (d, cad, mut s) = project("told-sizes", &[("a", text)]);
    let before = last(&s);
    let size = |name: &str, item: Option<&str>, from: serde_json::Value, to: serde_json::Value| {
        let mut out = json!({ "name": name, "kind": "length", "from": from, "to": to });
        if let Some(i) = item {
            out["item"] = json!(i);
        }
        out
    };
    let mm = |x: f64| json!({ "value": x });
    let none = serde_json::Value::Null;

    // A dimension by its name, or its id, and nothing of what was only renamed.
    done(
        &mut s,
        "a",
        json!([
            { "op": "edit_sketch", "feature": "Wire hole position", "set": {
                "From the end": "23 mm", "d6": "0.2 cm"
            }},
            { "op": "rename_feature", "feature": "Up", "name": "Lid" }
        ]),
    );
    let drawn = [
        size("From the end", Some("d5"), mm(15.0), mm(23.0)),
        size("d6", Some("d6"), mm(1.0), mm(2.0)),
    ];
    let want = json!({ "params": none, "features": [
        ["Lid", none], ["Wire hole position", drawn]
    ]});
    assert_eq!(sizes(&s), want);

    // A parameter. What is made with it was not set by anybody.
    done(
        &mut s,
        "a",
        json!([{ "op": "set_param", "name": "length", "value": "12.5 mm" }]),
    );
    let want = json!({
        "params": [size("length", None, mm(10.0), mm(12.5))], "features": []
    });
    assert_eq!(sizes(&s), want);

    // A field, from an expression to one that reads the rocket.
    done(
        &mut s,
        "a",
        json!([{ "op": "change_feature", "feature": "Lid", "set": {
            "offset": "= rocket.params.span / 2"
        }}]),
    );
    let was = json!({ "value": 13.5, "expression": "= params.length + 1 mm" });
    let now = json!({ "value": 25.0, "expression": "= rocket.params.span / 2" });
    let want = json!({ "params": none, "features": [
        ["Lid", [size("offset", None, was, now.clone())]]
    ]});
    assert_eq!(sizes(&s), want);

    // By hand, to something that comes to nothing, and a text made larger. What
    // is only written otherwise is no other size.
    let file = d.path().join(file("a"));
    let text = std::fs::read_to_string(&file).unwrap();
    let text = text.replace("params.span", "params.gone");
    let text = text.replace("\"5 mm\"", "\"0.6 cm\"");
    let text = text.replace("\"23 mm\"", "\"2.3 cm\"");
    hand_edit(&d, &mut s, "a", &text);
    let lost = json!({ "expression": "= rocket.params.gone / 2" });
    let want = json!({ "params": none, "features": [
        ["Lid", [size("offset", None, now, lost.clone())]],
        ["Wire hole position", [size("height", Some("t4"), mm(5.0), mm(6.0))]]
    ]});
    assert_eq!(sizes(&s), want);

    // And back to where it began.
    restore(&mut s, &before);
    let back = json!({ "value": 11.0, "expression": "= params.length + 1 mm" });
    let drawn = [
        size("height", Some("t4"), mm(6.0), mm(5.0)),
        size("From the end", Some("d5"), mm(23.0), mm(15.0)),
        size("d6", Some("d6"), mm(2.0), mm(1.0)),
    ];
    let want = json!({
        "params": [size("length", None, mm(12.5), mm(10.0))],
        "features": [
            ["Up", [size("offset", None, lost, back)]],
            ["Wire hole position", drawn]
        ]
    });
    assert_eq!(sizes(&s), want);
    // The project opened again has them.
    drop(s);
    assert_eq!(sizes(&open_with(&d, &cad)), want);
}

/// Steps recorded before a step had its sizes.
#[test]
fn a_step_of_before_reads_without_sizes() {
    let old = json!({ "part": "a", "features": [
        { "id": "f1", "name": "Up", "change": "changed" }
    ]});
    let read: PartStepRecord = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), old);
}

// ---- while a call runs ---------------------------------------------------------------

fn command(name: &str, input: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "command": name, "input": input })).unwrap()
}

fn longer(part: &str, dry_run: bool) -> Command {
    let ops = json!([{ "op": "set_param", "name": "length", "value": "20 mm" }]);
    command(
        "part_edit",
        json!({ "part": part, "ops": ops, "dry_run": dry_run }),
    )
}

#[test]
fn a_part_is_being_written_for_as_long_as_the_call_runs() {
    let (_d, cad, s) = project("told-writing", &[("a", plain("10 mm"))]);
    let s = shared(s);
    let told: Arc<Mutex<Vec<Vec<&'static str>>>> = Arc::default();
    let hears = told.clone();
    lock(&s).on_event(move |e| hears.lock().unwrap().push(e.uris.clone()));
    let read = |s: &SharedSession| lock(s).read_resource(URI_WRITING).unwrap();
    assert_eq!(read(&s), json!([]));

    // Seen from outside while the kernel works.
    let seen: Arc<Mutex<Vec<serde_json::Value>>> = Arc::default();
    let (at, sees) = (s.clone(), seen.clone());
    cad.during(move |_| {
        sees.lock().unwrap().push(read(&at));
        None
    });
    let by = CallCtx {
        thread: Some("t1".into()),
        ..ctx()
    };
    execute_shared(&s, &longer("a", true), &by).unwrap();
    assert_eq!(*seen.lock().unwrap(), [json!([])], "a try writes nothing");
    assert!(told.lock().unwrap().is_empty());
    seen.lock().unwrap().clear();
    let other = command(
        "part_edit",
        json!({ "part": "a", "ops": [
            { "op": "set_param", "name": "length", "value": "30 mm" }
        ]}),
    );
    execute_shared(&s, &other, &by).unwrap();
    let on_its_way = json!([{ "part": "a", "origin": "mcp", "thread": "t1" }]);
    assert_eq!(*seen.lock().unwrap(), [on_its_way]);
    assert_eq!(read(&s), json!([]));
    let told_now = std::mem::take(&mut *told.lock().unwrap());
    assert_eq!(told_now.first().unwrap(), &[URI_WRITING]);
    assert_eq!(told_now.last().unwrap(), &[URI_WRITING]);
    assert_eq!(told_now.len(), 3, "{told_now:?}");

    // One that fails ends too.
    cad.during(|_| Some(CadErrorCode::WorkerDied));
    let other = command(
        "part_edit",
        json!({ "part": "a", "ops": [
            { "op": "set_param", "name": "length", "value": "40 mm" }
        ]}),
    );
    execute_shared(&s, &other, &by).unwrap_err();
    assert_eq!(read(&s), json!([]));
    cad.unhook();
}

#[test]
fn an_agents_edit_says_that_a_person_has_the_part_open() {
    let (_d, _, mut s) = project("told-draft", &[("a", plain("10 mm"))]);
    let said = |s: &mut Session, length: &str, origin: Origin| -> PartEditOut {
        let by = CallCtx { origin, ..ctx() };
        let ops = json!([{ "op": "set_param", "name": "length", "value": length }]);
        match s.execute(
            &command("part_edit", json!({ "part": "a", "ops": ops })),
            &by,
        ) {
            Ok(Response::PartEdit(o)) => o,
            other => panic!("{other:?}"),
        }
    };
    assert!(!said(&mut s, "11 mm", Origin::Mcp).draft_open);
    let open = |s: &mut Session, parts: &[&str]| {
        let parts = parts.iter().map(|p| (*p).to_owned()).collect();
        let r = s.execute(&Command::PartDraft(PartDraftIn { parts }), &ctx());
        match r.unwrap() {
            Response::PartDraft(o) => o.parts,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(open(&mut s, &["b", "a", "a"]), ["a", "b"]);
    let out = said(&mut s, "12 mm", Origin::Mcp);
    assert!(out.applied && out.draft_open);
    assert!(out.summary.contains("A person has this part open"));
    // Whoever writes in the window has the draft themselves.
    let out = said(&mut s, "13 mm", Origin::Ui);
    assert!(!out.draft_open && !out.summary.contains("person"));
    // The list takes the place of the one before.
    assert_eq!(open(&mut s, &["b"]), ["b"]);
    assert!(!said(&mut s, "14 mm", Origin::Mcp).draft_open);
    open(&mut s, &["a"]);
    s.forget_drafts();
    assert!(!said(&mut s, "15 mm", Origin::Mcp).draft_open);
}

// ---- copies --------------------------------------------------------------------------

pub(super) fn open_keeping(d: &TempDir, cad: &Arc<Fake>, copies: &TempDir) -> Session {
    let opts = SessionOptions::writer()
        .with_cad(cad.clone())
        .with_copies(Some(copies.path().to_owned()));
    Session::open(d.path(), opts).unwrap()
}

pub(super) fn turn(n: &str) -> CallCtx {
    CallCtx {
        thread: Some("t1".into()),
        turn: Some(n.into()),
        ..ctx()
    }
}

pub(super) fn copies(s: &mut Session) -> Vec<ProjectCopy> {
    let r = s.execute(&Command::SnapshotList(SnapshotListIn {}), &ctx());
    match r.unwrap() {
        Response::SnapshotList(o) => o.snapshots,
        other => panic!("{other:?}"),
    }
}

pub(super) fn put_back(
    s: &mut Session,
    id: &str,
    by: Origin,
    confirm_delete: bool,
) -> Result<MutationOut, ApiError> {
    let i = SnapshotRestoreIn {
        id: id.into(),
        dry_run: false,
        confirm_delete,
    };
    let by = CallCtx {
        origin: by,
        ..ctx()
    };
    match s.execute(&Command::SnapshotRestore(i), &by)? {
        Response::SnapshotRestore(o) => Ok(o),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_first_write_of_a_turn_is_preceded_by_a_copy() {
    let (d, cad, s) = project("told-copy", &[("a", plain("10 mm"))]);
    drop(s);
    let kept = TempDir::new("told-copy-kept");
    let mut s = open_keeping(&d, &cad, &kept);
    let motor = "lib/motors/x.eng";
    std::fs::create_dir_all(d.path().join("lib/motors")).unwrap();
    std::fs::write(d.path().join(motor), "as it was").unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    let before = disk(&d);
    let step = s.steps().unwrap().last().unwrap().seq;

    // Looking and trying write nothing; nor does a person's edit need a copy.
    s.execute(&longer("a", true), &turn("one")).unwrap();
    s.execute(
        &Command::HistoryList(HistoryListIn::default()),
        &turn("one"),
    )
    .unwrap();
    let person = CallCtx {
        origin: Origin::Ui,
        ..turn("one")
    };
    s.execute(&set("/params/span/value", "61 mm"), &person)
        .unwrap();
    s.execute(&set("/params/span/value", "60 mm"), &person)
        .unwrap();
    assert_eq!(copies(&mut s), []);

    let was = disk(&d);
    s.execute(&longer("a", false), &turn("one")).unwrap();
    s.execute(&set("/params/span/value", "70 mm"), &turn("one"))
        .unwrap();
    let new = json!([{ "op": "create_part", "name": "New" }]);
    s.execute(
        &command("part_edit", json!({ "part": "n", "ops": new })),
        &turn("one"),
    )
    .unwrap();
    std::fs::write(d.path().join(motor), "spoilt").unwrap();
    let all = copies(&mut s);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].thread.as_deref(), Some("t1"));
    assert_eq!(all[0].step, Some(step + 2));
    // The same turn in another process has its copy already.
    drop(s);
    let mut s = open_keeping(&d, &cad, &kept);
    s.execute(&set("/params/span/value", "71 mm"), &turn("one"))
        .unwrap();
    assert_eq!(copies(&mut s), all);
    s.execute(&set("/params/span/value", "72 mm"), &turn("two"))
        .unwrap();
    assert_eq!(copies(&mut s).len(), 2);
    assert_eq!(copies(&mut s)[1], all[0]);

    // Putting it back takes the new part away, which is asked about where
    // nobody pressed the button.
    let e = put_back(&mut s, &all[0].id, Origin::Cli, false).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::ApprovalRequired);
    assert!(e.message.contains("New"), "{e:?}");
    let steps_before = steps(&s).len();
    let out = put_back(&mut s, &all[0].id, Origin::Ui, false).unwrap();
    assert_eq!(disk(&d), was);
    assert_ne!(disk(&d), before);
    assert_eq!(steps(&s).len(), steps_before + 1);
    let text = std::fs::read_to_string(d.path().join(motor)).unwrap();
    assert_eq!(text, "as it was");
    assert!(out.files.iter().any(|f| f.path == motor));
    assert_eq!(status(&s, "a"), PartStatus::Current);
    assert_true(&d, &s);
    let r = s.sync_from_disk(Origin::Watcher).unwrap();
    assert_eq!(r, SyncOutcome::Unchanged);
    // It is a step like any other.
    let step = last_step(&s);
    assert_eq!(step.tool.as_deref(), Some("snapshot_restore"));
    assert!(step.parts.iter().any(|p| p.part == "n"));
    assert_eq!(step.copied_after, all[0].step);
    // Once more is nothing to do.
    let out = put_back(&mut s, &all[0].id, Origin::Ui, false).unwrap();
    assert_eq!((out.step, out.files.len()), (None, 0));
    let e = put_back(&mut s, "nothing", Origin::Ui, false).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::NotFound);
}

/// The step a copy was taken after is told only where it is a step of this
/// history: one that was deleted and begun again has others under its numbers.
#[test]
fn a_restored_copy_says_which_step_it_was_taken_after() {
    let (d, cad, s) = project("told-after", &[("a", plain("10 mm"))]);
    drop(s);
    let kept = TempDir::new("told-after-kept");
    let mut s = open_keeping(&d, &cad, &kept);
    s.execute(&set("/params/span/value", "61 mm"), &ctx())
        .unwrap();
    let head = last_step(&s);
    assert_eq!(head.copied_after, None);
    s.execute(&longer("a", false), &turn("one")).unwrap();
    let copy = copies(&mut s).remove(0);
    put_back(&mut s, &copy.id, Origin::Ui, false).unwrap();
    assert_eq!(last_step(&s).copied_after, Some(head.seq));
    // As it is listed, and when the list is made again from the commits.
    drop(s);
    let list = d.path().join(".rw/history/steps.jsonl");
    std::fs::remove_file(&list).unwrap();
    let mut s = open_keeping(&d, &cad, &kept);
    assert_eq!(last_step(&s).copied_after, Some(head.seq));

    // A copy of before this was written down.
    let folder = std::fs::read_dir(kept.path()).unwrap().next().unwrap();
    let about = folder.unwrap().path().join(&copy.id).join("copy.json");
    let text = std::fs::read_to_string(&about).unwrap();
    let mut old: serde_json::Value = serde_json::from_str(&text).unwrap();
    old.as_object_mut().unwrap().remove("after").unwrap();
    std::fs::write(&about, old.to_string()).unwrap();
    s.execute(&set("/params/span/value", "62 mm"), &ctx())
        .unwrap();
    put_back(&mut s, &copy.id, Origin::Ui, false).unwrap();
    assert_eq!(last_step(&s).copied_after, None);
    std::fs::write(&about, text).unwrap();

    drop(s);
    std::fs::remove_dir_all(d.path().join(".rw")).unwrap();
    let mut s = open_keeping(&d, &cad, &kept);
    for n in 0..head.seq {
        let span = format!("{} mm", 70 + n);
        s.execute(&set("/params/span/value", &span), &ctx())
            .unwrap();
    }
    assert!(last_step(&s).seq > head.seq);
    put_back(&mut s, &copy.id, Origin::Ui, false).unwrap();
    assert_eq!(last_step(&s).copied_after, None);
}

/// A folder nobody can write to does not keep an agent from its work.
#[test]
fn a_write_without_its_copy_says_so() {
    let (d, cad, s) = project("told-no-copy", &[("a", plain("10 mm"))]);
    drop(s);
    let kept = TempDir::new("told-no-copy-kept");
    let file = kept.path().join("file");
    std::fs::write(&file, "").unwrap();
    let opts = SessionOptions::writer()
        .with_cad(cad)
        .with_copies(Some(file));
    let mut s = Session::open(d.path(), opts).unwrap();
    let out = patched(s.execute(&set("/params/span/value", "70 mm"), &turn("one"))).unwrap();
    assert!(out.step.is_some());
    assert!(out.warnings[0].contains("no copy"), "{:?}", out.warnings);
}
