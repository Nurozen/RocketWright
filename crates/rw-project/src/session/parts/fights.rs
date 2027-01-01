//! Which constraints and dimensions of a sketch are in a conflict.
//!
//! The solver names those it could not meet, often only the one said last. What
//! that one stands against is found by leaving others out for as long as it still
//! does not solve: what is then left solves without any one of them.

use std::collections::{BTreeMap, BTreeSet};

use rw_api::ApiError;
use rw_part::worker::{RuleState, SketchSolved, SketchStatus, SolveSketch};
use serde_json::Value;

/// The most questions for one conflict. Each costs a solve; a conflict of five
/// among two hundred takes fewer than sixty.
const MOST: u32 = 120;

/// `solved`, the answer to `ask`, with everything that takes part in its
/// conflict marked. As it is when the worker does not answer meanwhile.
pub(super) fn told_whole(
    mut solved: SketchSolved,
    ask: &SolveSketch,
    solve: &mut dyn FnMut(SolveSketch) -> Result<SketchSolved, ApiError>,
) -> SketchSolved {
    if solved.state.status != SketchStatus::Conflict {
        return solved;
    }
    let rules = &mut solved.state.rules;
    let (named, others): (Vec<_>, Vec<_>) =
        (rules.iter()).partition(|(_, r)| **r == RuleState::Conflicting);
    let ids = |of: Vec<(&String, &RuleState)>| -> Vec<String> {
        of.into_iter().map(|(id, _)| id.clone()).collect()
    };
    let (named, others) = (ids(named), ids(others));
    let mut left = MOST;
    let fails = &mut |keep: &BTreeSet<&str>| -> Option<bool> {
        left = left.checked_sub(1)?;
        let s = solve(only(ask, keep)).ok()?;
        Some(matches!(
            s.state.status,
            SketchStatus::Conflict | SketchStatus::Failed
        ))
    };
    let with = partners(&named, &others, fails);
    if !with.is_empty() {
        let all: Vec<String> = (with.iter().chain(&named))
            .map(|id| called(ask, id))
            .collect();
        solved.state.message = Some(format!(
            "the sketch cannot be solved: {} cannot all hold",
            all.join(", ")
        ));
    }
    for id in with {
        rules.insert(id, RuleState::Conflicting);
    }
    solved
}

/// What of `others` the `named` are in a conflict with. A sketch can have more
/// than one conflict, so each of them is asked about by itself before all that
/// are left are taken together. Without an answer, the best there is so far.
fn partners(
    named: &[String],
    others: &[String],
    fails: &mut dyn FnMut(&BTreeSet<&str>) -> Option<bool>,
) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut together = Vec::new();
    for one in named {
        let alone = std::slice::from_ref(one);
        let all = alone.iter().chain(others).map(String::as_str).collect();
        // The only one there is fails with the rest: that is why this is asked.
        if named.len() == 1 || fails(&all) == Some(true) {
            found.extend(fighting(alone, others, fails));
        } else {
            together.push(one.clone());
        }
    }
    if !together.is_empty() {
        found.extend(fighting(&together, others, fails));
    }
    found
}

/// The fewest of `left` that fail together with `named`: none of them can be
/// left out. Nothing when `fails` stops answering before that is known. Halves
/// first, so that the many that have nothing to do with it go in few questions.
fn fighting(
    named: &[String],
    left: &[String],
    fails: &mut dyn FnMut(&BTreeSet<&str>) -> Option<bool>,
) -> Vec<String> {
    let mut left = left.to_vec();
    let (mut size, mut i) = (left.len(), 0);
    while !left.is_empty() {
        let end = (i + size).min(left.len());
        let rest = left[..i].iter().chain(&left[end..]);
        let keep = named.iter().chain(rest).map(String::as_str).collect();
        match fails(&keep) {
            Some(true) => drop(left.drain(i..end)),
            Some(false) => i = end,
            None => return Vec::new(),
        }
        if i < left.len() {
            continue;
        }
        if size == 1 {
            break;
        }
        size = size.div_ceil(2);
        i = 0;
    }
    left
}

/// `ask` with no constraint and no dimension that sets something but `keep`.
fn only(ask: &SolveSketch, keep: &BTreeSet<&str>) -> SolveSketch {
    let mut less = ask.clone();
    // A shape may name what goes, and nothing here is about regions.
    less.sketch.remove("shapes");
    less.values.retain(|at, _| !at.starts_with("dimensions/"));
    let kept = |v: &Value| v["id"].as_str().is_some_and(|id| keep.contains(id));
    if let Some(Value::Array(all)) = less.sketch.get_mut("constraints") {
        all.retain(kept);
    }
    if let Some(Value::Array(all)) = less.sketch.get_mut("dimensions") {
        let mut values = BTreeMap::new();
        let mut n = 0;
        let mut was = 0;
        all.retain(|v| {
            let stays = v["driven"] == true || kept(v);
            if stays {
                let value = ask.values.get(&format!("dimensions/{was}/value"));
                values.extend(value.map(|v| (format!("dimensions/{n}/value"), *v)));
                n += 1;
            }
            was += 1;
            stays
        });
        less.values.extend(values);
    }
    less
}

/// What a person calls an item: its name, else its id.
fn called(ask: &SolveSketch, id: &str) -> String {
    let dimensions = ask.sketch.get("dimensions").and_then(Value::as_array);
    let found = dimensions.into_iter().flatten().find(|d| d["id"] == id);
    match found.and_then(|d| d["name"].as_str()) {
        Some(name) if !name.is_empty() => format!("\"{name}\""),
        _ => format!("`{id}`"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A solver that fails while all of one of `sets` are said, and how often it
    /// was asked.
    fn among(named: &[&str], n: usize, sets: &[&[&str]]) -> (BTreeSet<String>, u32) {
        let others = (0..n).map(|i| format!("k{i}"));
        let others: Vec<String> = (others.filter(|k| !named.contains(&k.as_str()))).collect();
        let named: Vec<String> = named.iter().map(|k| (*k).to_owned()).collect();
        let mut asked = 0;
        let found = partners(&named, &others, &mut |keep| {
            asked += 1;
            Some(sets.iter().any(|s| s.iter().all(|id| keep.contains(id))))
        });
        (found, asked)
    }

    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn what_a_rule_stands_against_is_found_in_few_questions() {
        let (found, asked) = among(&["k199"], 200, &[&["k3", "k77", "k78", "k150", "k199"]]);
        assert_eq!(found, set(&["k3", "k77", "k78", "k150"]));
        assert!(asked < 60, "{asked}");
        // By itself, when it needs no other.
        assert_eq!(among(&["k8"], 30, &[&["k8"]]), (set(&[]), 1));
    }

    #[test]
    fn each_of_several_conflicts_is_told_whole() {
        let sets: &[&[&str]] = &[&["k1", "k2"], &["k7", "k20"], &["k4", "k5", "k6"]];
        let (found, _) = among(&["k2", "k20", "k5", "k6"], 21, sets);
        assert_eq!(found, set(&["k1", "k7", "k4"]));
        // All of it was named: nothing to add.
        assert_eq!(among(&["k4", "k5", "k6"], 21, sets[2..].into()).0, set(&[]));
        // No answer is no reason to say what is not known.
        let all = ["k1".to_owned(), "k2".to_owned()];
        assert_eq!(partners(&all[..1], &all[1..], &mut |_| None), set(&[]));
    }

    #[test]
    fn what_is_left_out_takes_its_number_with_it() {
        let ask: SolveSketch = serde_json::from_value(serde_json::json!({
            "feature": "f1",
            "sketch": {
                "kind": "sketch",
                "constraints": [{ "id": "k1" }, { "id": "k2" }],
                "dimensions": [{ "id": "d1" }, { "id": "d2", "driven": true }, { "id": "d3" }],
                "shapes": [{ "id": "s1" }]
            },
            "values": { "dimensions/0/value": 1.0, "dimensions/2/value": 3.0, "turn": 9.0 }
        }))
        .unwrap();
        let less = only(&ask, &BTreeSet::from(["k2", "d3"]));
        let ids = |list: &str| -> Vec<String> {
            let all = less.sketch[list].as_array().unwrap().iter();
            all.map(|v| v["id"].as_str().unwrap().to_owned()).collect()
        };
        assert_eq!(
            (ids("constraints"), ids("dimensions")),
            (vec!["k2".into()], vec!["d2".into(), "d3".into()])
        );
        assert_eq!(
            less.values,
            BTreeMap::from([("dimensions/1/value".into(), 3.0), ("turn".into(), 9.0)])
        );
        assert!(!less.sketch.contains_key("shapes"));
    }
}
