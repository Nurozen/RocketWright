//! The side of a projected edge that something is drawn on.
//!
//! A dimension holds a point on the side it is drawn on. What is projected goes
//! with the part, and the drawing stays as it is in the document: once an edge has
//! moved past a point, the side cannot be read from the two any more. So where the
//! edge was is kept in the sketch's record ([`crate::record`]), and a sketch is
//! solved there first and then taken along to where the edge is now.
//!
//! A drawing that holds as it is drawn says its sides itself, and where the edge
//! was before is forgotten: whatever was saved from a solved sketch is such a one.

use std::collections::{BTreeMap, BTreeSet};

use rw_part::document::sketch::{Geometry, ORIGIN};
use solidcraft_kernel::api::Vec2;
use solidcraft_sketch::{
    Analysis, ConstraintKind, CurveKind, Sketch, SolveReport, flips_from_stored, solve_after_edit,
    solve_after_link_move, solve_after_value_edit,
};

use super::{Item, P2, Work, angle_between, distance, line};
use crate::record::Seen;
use crate::vector::vec2;

/// Places are written down to a millionth of a millimetre, and are the same when
/// they are as near as this.
const SAME: f64 = 2e-6;

fn same(a: P2, b: P2) -> bool {
    distance(a, b) < SAME
}

impl Work {
    /// The named points of what is projected and has something put on it that has
    /// a side, by entity; and the named points of the drawing that are put on it.
    fn on_sides(&self) -> (BTreeMap<String, Vec<usize>>, BTreeMap<String, usize>) {
        let projected: BTreeSet<&str> = (self.from.entities.iter())
            .filter(|e| matches!(e.geometry, Geometry::Projected { .. }))
            .map(|e| e.id.as_str())
            .collect();
        let mut names: BTreeMap<usize, (&str, &String)> = BTreeMap::new();
        for (id, item) in &self.items {
            if let Item::Point(p) = item {
                names.insert(*p, (id.split('.').next().unwrap_or(id), id));
            }
        }
        let outside = |p: &usize| names.get(p).filter(|(of, _)| projected.contains(of));
        let (mut edges, mut own) = (BTreeSet::new(), BTreeMap::new());
        for k in &self.sk.constraints {
            let sided =
                k.kind.value().is_some() || matches!(k.kind, ConstraintKind::Tangent { .. });
            let all = self.sk.constraint_points(&k.kind);
            if !sided || !all.iter().any(|p| outside(p).is_some()) {
                continue;
            }
            for p in all {
                match (outside(&p), names.get(&p)) {
                    (Some((of, _)), _) => drop(edges.insert((*of).to_owned())),
                    (None, Some((_, id))) if *id != ORIGIN && !self.sk.points[p].fixed => {
                        own.insert((*id).clone(), p);
                    }
                    _ => {}
                }
            }
        }
        let points = |of: &String| {
            let own = names.iter().filter(|(_, (e, _))| e == of);
            own.map(|(p, _)| *p).collect()
        };
        (edges.iter().map(|e| (e.clone(), points(e))).collect(), own)
    }

    /// Finds out what the sides are read from, by what the record has of it.
    pub(super) fn read_sides(&mut self) {
        let (edges, own) = self.on_sides();
        self.before.clear();
        self.seen.clear();
        if edges.is_empty() {
            return;
        }
        let at = |p: usize| <P2>::from(self.sk.points[p].pos);
        let now: Seen = (edges.iter())
            .map(|(e, points)| (e.clone(), points.iter().map(|p| at(*p)).collect()))
            .chain(own.iter().map(|(id, p)| (id.clone(), vec![at(*p)])))
            .collect();
        let outside = self.outside.clone();
        let had = |id: &String| outside.seen.get(id);
        let pairs: Vec<(P2, P2)> = (edges.keys())
            .filter_map(|e| {
                had(e)
                    .filter(|old| old.len() == now[e].len())
                    .map(|old| (old, e))
            })
            .flat_map(|(old, e)| old.iter().copied().zip(now[e].iter().copied()))
            .collect();
        if pairs.iter().all(|(old, now)| same(*old, *now)) && own.keys().all(|p| had(p).is_some()) {
            // Also what was read elsewhere than it is drawn.
            let known = edges.keys().all(|e| had(e).is_some());
            if known && own.keys().all(|p| had(p).is_some_and(|o| o.len() == 1)) {
                self.seen = now;
                return;
            }
        }
        if pairs.is_empty() || self.holds() {
            self.seen = now;
            return;
        }
        // What is new was drawn beside the edge as it is now.
        let n = pairs.len() as f64;
        let by = [0, 1].map(|i| pairs.iter().map(|(old, now)| old[i] - now[i]).sum::<f64>() / n);
        let back = |p: P2| [p[0] + by[0], p[1] + by[1]];
        let mut before = Vec::new();
        for (e, points) in &edges {
            let old = had(e).filter(|old| old.len() == points.len()).cloned();
            let old = old.unwrap_or_else(|| now[e].iter().map(|p| back(*p)).collect());
            before.extend(points.iter().copied().zip(old.iter().copied()));
            self.seen.insert(e.clone(), old);
        }
        for (id, &p) in &own {
            let drawn = at(p);
            let old = had(id).filter(|old| old.first().is_some_and(|d| same(*d, drawn)));
            let read = old
                .and_then(|old| old.last().copied())
                .unwrap_or_else(|| back(drawn));
            before.push((p, read));
            let mut kept = vec![drawn];
            kept.extend(Some(read).filter(|r| !same(*r, drawn)));
            self.seen.insert(id.clone(), kept);
        }
        self.before = before;
    }

    /// Whether everything that is said holds where it is drawn.
    fn holds(&self) -> bool {
        let mut sk = self.sk.clone();
        let report = solve_after_value_edit(&mut sk, &BTreeMap::new());
        let radius = |k: &CurveKind| match k {
            CurveKind::Circle { r, .. } | CurveKind::Ellipse { r, .. } => *r,
            _ => 0.0,
        };
        let points = sk.points.iter().zip(&self.sk.points);
        let curves = sk.curves.iter().zip(&self.sk.curves);
        report.keeps_orientation() && { points }.all(|(a, b)| same(a.pos.into(), b.pos.into())) && {
            curves
        }
        .all(|(a, b)| (radius(&a.kind) - radius(&b.kind)).abs() < SAME)
    }

    /// Solves `sk`, drawn as it is, with every side as it was drawn.
    pub(super) fn solved_on_its_side(&self, sk: &mut Sketch) -> SolveReport {
        if !self.before.is_empty()
            && let Some((solved, report)) = self.taken_along(sk)
        {
            *sk = solved;
            return report;
        }
        solve_after_value_edit(sk, &BTreeMap::new())
    }

    /// `sk` solved where its edges were, and from there where they are. `None` when
    /// it solves only on other sides, or did not there.
    fn taken_along(&self, sk: &Sketch) -> Option<(Sketch, SolveReport)> {
        let mut then = sk.clone();
        for &(p, at) in &self.before {
            then.points[p].pos = vec2(at);
        }
        // An angle has its side in its number.
        for i in 0..then.constraints.len() {
            if let ConstraintKind::Angle { a, b, value, flip } = then.constraints[i].kind {
                let drawn = angle_between(line(&then, a), line(&then, b));
                then.constraints[i].kind = ConstraintKind::Angle {
                    a,
                    b,
                    value: value.copysign(drawn),
                    flip,
                };
            }
        }
        if !solve_after_value_edit(&mut then, &BTreeMap::new()).keeps_orientation() {
            return None;
        }
        let mut start = then.clone();
        for (now, was) in start.points.iter_mut().zip(&sk.points) {
            if was.fixed {
                now.pos = was.pos;
            }
        }
        let values = then.driving_values();
        let places: Vec<Vec2> = then.points.iter().map(|p| p.pos).collect();
        let mut now = start.clone();
        let report = solve_after_edit(&mut now, &values, Some(&places));
        if report.keeps_orientation() && flips_from_stored(&now, &then).is_empty() {
            return Some((now, report));
        }
        let report = solve_after_link_move(&mut start, &then, &values, Analysis::Full)?;
        report.keeps_orientation().then_some((start, report))
    }
}
