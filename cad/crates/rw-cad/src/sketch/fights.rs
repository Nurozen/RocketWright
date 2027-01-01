//! Solving a sketch, and what of it is in a conflict when that fails.
//!
//! The solver names the constraints it could not meet, often only the one said
//! last. What that one stands against is found by leaving others out for as long
//! as the sketch still does not solve: what is then left solves without any one
//! of them.

use std::collections::{BTreeMap, BTreeSet};

use rw_part::document::sketch::Geometry;
use rw_part::worker::RuleState;
use solidcraft_sketch::{Sketch, SolveReport, solve_after_value_edit};

use super::{Item, Work};
use crate::vector::vec2;

/// The most solves for one conflict. One of five among two hundred takes fewer
/// than sixty.
const MOST: u32 = 120;

impl Work {
    /// Solves `sk`, a sketch of this one's points and curves. Two lines drawn
    /// along each other that are to be square leave the solver where turning
    /// either way changes nothing. When it fails, one of them is turned first.
    pub(super) fn solved(&self, sk: &mut Sketch) -> SolveReport {
        let start = sk.clone();
        let report = solve_after_value_edit(sk, &BTreeMap::new());
        let mut other = (*self.from).clone();
        if report.ok() || !other.give_way() {
            return report;
        }
        let mut turned = start;
        for e in &other.entities {
            if let (Geometry::Point { at }, Some(Item::Point(p))) =
                (&e.geometry, self.items.get(&e.id))
                && self.from.entity(&e.id) != Some(e)
            {
                turned.points[*p].pos = vec2(*at);
            }
        }
        let again = solve_after_value_edit(&mut turned, &BTreeMap::new());
        if again.keeps_orientation() || again.failing.len() < report.failing.len() {
            *sk = turned;
            return again;
        }
        report
    }

    /// What is in a conflict with those of `rules` that are marked as
    /// conflicting. `start` is the sketch before it was solved.
    pub(super) fn partners(
        &self,
        start: &Sketch,
        rules: &BTreeMap<String, RuleState>,
    ) -> BTreeSet<String> {
        let (named, others): (Vec<_>, Vec<_>) =
            (rules.iter()).partition(|(_, r)| **r == RuleState::Conflicting);
        let ids = |of: Vec<(&String, &RuleState)>| -> Vec<String> {
            of.into_iter().map(|(id, _)| id.clone()).collect()
        };
        let mut left = MOST;
        partners(&ids(named), &ids(others), &mut |keep| {
            left = left.checked_sub(1)?;
            Some(self.fails(start, keep))
        })
    }

    /// Whether `start` does not solve with the constraints and dimensions `keep`
    /// alone.
    fn fails(&self, start: &Sketch, keep: &BTreeSet<&str>) -> bool {
        let mut sk = start.clone();
        let kept = |id: &str| (self.said.get(id)).is_none_or(|c| keep.contains(c.id.as_str()));
        sk.constraints.retain(|c| kept(&c.id));
        for (_, curve) in &self.held {
            let still = |(by, c): &(String, usize)| c == curve && keep.contains(by.as_str());
            sk.curves[*curve].fixed = self.held.iter().any(still);
        }
        let report = self.solved(&mut sk);
        !report.keeps_orientation() || self.leaning(&sk, &|id| keep.contains(id)).is_err()
    }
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
}
