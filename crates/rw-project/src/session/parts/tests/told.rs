//! What the session says of who does what to the parts: in a step of the
//! history, and while a call runs.

use rw_api::{HistoryListIn, HistoryShowIn, PartFeatureChangeKind as Kind, PartStepRecord};

use super::commands::{done, edit};
use super::*;

fn last_step(s: &Session) -> rw_api::HistoryStep {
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
    let resource = s.read_resource(crate::session::URI_HISTORY).unwrap();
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
