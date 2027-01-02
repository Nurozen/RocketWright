//! Solving a sketch, and what of it is in a conflict when that fails.
//!
//! A line without a length runs every way, and a circle without a radius touches
//! everything that goes through its middle. So the solver can meet constraints
//! that say two things, by shrinking what they are on to nothing. That counts as a
//! conflict here, unless a size asks for it.
//!
//! The solver names the constraints it could not meet, often only the one said
//! last. What that one stands against is found by leaving others out for as long
//! as the sketch still does not solve: what is then left solves without any one
//! of them.

use std::collections::{BTreeMap, BTreeSet};

use rw_part::document::sketch::Geometry;
use rw_part::worker::RuleState;
use solidcraft_sketch::{ConstraintKind, CurveKind, Sketch, SolveReport, solve_after_value_edit};

use super::{Item, Work, distance};
use crate::vector::{Flat, vec2};

/// The most solves for one conflict. One of five among two hundred takes fewer
/// than sixty.
const MOST: u32 = 120;

/// A line, circle or arc from more than the first to less than the second, in mm,
/// was shrunk to a point: it then meets any constraint and has no direction.
pub(crate) const SHRINK_FROM: f64 = 1e-3;
pub(crate) const SHRINK_TO: f64 = 1e-4;

/// The same by its size: a solver stops as soon as what is left of it is as good as
/// nothing.
const PRESSED: f64 = 1e-3;

/// What the solver made of a sketch.
pub(super) struct Outcome {
    pub report: SolveReport,
    /// It only solves with something shrunk to nothing, and no size asks for
    /// that: the constraints say two things.
    pub gone: bool,
}

impl Outcome {
    pub fn stands(&self) -> bool {
        self.report.keeps_orientation() && !self.gone
    }
}

/// Whether anything that had a size in `was` has none in `now`, the same sketch.
fn shrank(was: &Sketch, now: &Sketch) -> bool {
    let size = |sk: &Sketch, c: usize| match sk.curves[c].kind {
        CurveKind::Line { a, b } => {
            Some(distance(sk.points[a].pos.into(), sk.points[b].pos.into()))
        }
        _ => sk.radius(c),
    };
    // Written so that a size that is no number counts too.
    let gone = |was: f64, now: f64| {
        was > SHRINK_FROM && !matches!(now, r if r >= SHRINK_TO.max(was * PRESSED))
    };
    (0..was.curves.len()).any(|c| {
        let sizes = size(was, c).zip(size(now, c));
        sizes.is_some_and(|(was, now)| gone(was, now))
    })
}

impl Work {
    /// Solves `sk`, a sketch of this one's points and curves.
    pub(super) fn solved(&self, sk: &mut Sketch) -> Outcome {
        let start = sk.clone();
        let (report, small) = self.tried(sk);
        let gone = report.ok() && small && self.shrinks_by_itself(&start);
        Outcome { report, gone }
    }

    /// Solves `sk`, and says whether something in it shrank to nothing. Two lines
    /// drawn along each other that are to be square leave the solver where turning
    /// either way changes nothing, and a level line that is to be upright it makes
    /// a point. Then one of them is turned first.
    fn tried(&self, sk: &mut Sketch) -> (SolveReport, bool) {
        let start = sk.clone();
        let report = solve_after_value_edit(sk, &BTreeMap::new());
        let small = report.ok() && shrank(&start, sk);
        let mut other = (*self.from).clone();
        // Some questions are about a part of what is said.
        let here: BTreeSet<&str> = (sk.constraints.iter())
            .filter_map(|k| Some(self.said.get(&k.id)?.id.as_str()))
            .collect();
        other.constraints.retain(|c| here.contains(&*c.id));
        if (report.ok() && !small) || !other.give_way() {
            return (report, small);
        }
        let mut turned = start.clone();
        for e in &other.entities {
            if let (Geometry::Point { at }, Some(Item::Point(p))) =
                (&e.geometry, self.items.get(&e.id))
                && self.from.entity(&e.id) != Some(e)
            {
                turned.points[*p].pos = vec2(*at);
            }
        }
        let again = solve_after_value_edit(&mut turned, &BTreeMap::new());
        let still = shrank(&start, &turned);
        if (again.keeps_orientation() && !still)
            || (!report.ok() && again.failing.len() < report.failing.len())
        {
            *sk = turned;
            return (again, still);
        }
        (report, small)
    }

    /// Whether something in `start` shrinks to nothing with no size given.
    fn shrinks_by_itself(&self, start: &Sketch) -> bool {
        let sizes = self.from.dimensions.iter().filter(|d| d.kind != "angle");
        let sizes: BTreeSet<&str> = sizes.map(|d| d.id.as_str()).collect();
        let mut sk = start.clone();
        let is_size = |id: &str| (self.said.get(id)).is_some_and(|c| sizes.contains(&*c.id));
        sk.constraints.retain(|c| !is_size(&c.id));
        if sk.constraints.len() == start.constraints.len() {
            return true;
        }
        let (report, small) = self.tried(&mut sk);
        report.ok() && small
    }

    /// The fewest of all that is said that `start` does not solve with.
    pub(super) fn cannot_all_hold(&self, start: &Sketch) -> BTreeSet<String> {
        let all: BTreeSet<&String> = self.said.values().map(|c| &c.id).collect();
        let all: Vec<String> = all.into_iter().cloned().collect();
        let mut left = MOST;
        let found = fighting(&[], &all, &mut |keep| {
            left = left.checked_sub(1)?;
            Some(self.fails(start, keep))
        });
        found.into_iter().collect()
    }

    /// Puts both ends of an arc that is held by all its points as far from its
    /// centre. Few that are written down are so to the last digit, and with no
    /// point to move the solver would have no answer. The later one goes.
    pub(super) fn even_out(&self, sk: &mut Sketch) {
        let mut held: BTreeSet<usize> = BTreeSet::new();
        for k in &sk.constraints {
            if let ConstraintKind::Fix { p } = k.kind {
                held.insert(p);
            }
        }
        // What comes from outside is where it is.
        let pierced = (self.from.constraints.iter()).filter(|c| c.kind == "pierce");
        let mut stays: BTreeSet<usize> = (pierced.flat_map(|c| &c.of))
            .filter_map(|id| match self.items.get(id) {
                Some(Item::Point(p)) => Some(*p),
                _ => None,
            })
            .collect();
        stays.extend((0..sk.points.len()).filter(|p| sk.points[*p].fixed));
        held.extend(&stays);
        let arcs: Vec<[usize; 3]> = (sk.curves.iter())
            .filter_map(|c| match c.kind {
                CurveKind::Arc { c, a, b } => Some([c, a.min(b), a.max(b)]),
                _ => None,
            })
            .filter(|of| of.iter().all(|p| held.contains(p)))
            .collect();
        // Arcs that go on from each other about one centre take as many rounds.
        for _ in 0..arcs.len() {
            let mut moved = false;
            for [c, first, later] in &arcs {
                let (c, mut keep, mut goes) = (*c, *first, *later);
                if stays.contains(&goes) {
                    std::mem::swap(&mut keep, &mut goes);
                }
                let middle = sk.points[c].pos;
                let (r, d) = (
                    sk.points[keep].pos.dist(middle),
                    sk.points[goes].pos - middle,
                );
                if stays.contains(&goes) || d.len() < SHRINK_TO || (d.len() - r).abs() < 1e-12 {
                    continue;
                }
                sk.points[goes].pos = middle + d * (r / d.len());
                moved = true;
            }
            if !moved {
                break;
            }
        }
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
        !self.solved(&mut sk).stands() || self.leaning(&sk, &|id| keep.contains(id)).is_err()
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
