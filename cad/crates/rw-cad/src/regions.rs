//! What the curves of a solved sketch enclose, and which of them only look as
//! if they did.

use std::collections::{BTreeMap, BTreeSet};

use rw_part::document::sketch as doc;
use rw_part::worker::{LoopFault, LoopFaultKind, OutlineCurve, OutlineLoop, SketchRegion};
use solidcraft_kernel::api::Vec2;
use solidcraft_sketch::{
    ConstraintKind, CurveKind, ENDPOINT_JOIN_TOL, Profile, Sketch, crossing_loops,
    find_profiles_checked, intersections, loose_ends,
};

use crate::flat::{area, joined, segment};
use crate::sketch::P2;
use crate::vector::Flat;

/// A loop thinner than this, in mm, encloses nothing.
const THIN: f64 = 1e-6;

/// More free-form pieces than this are not looked at for crossings.
const MOST_PIECES: usize = 4000;

/// Every closed region of `sk`, with a name of its own.
pub fn regions(sk: &Sketch, shapes: &[doc::Shape]) -> Vec<SketchRegion> {
    let found = find_profiles_checked(sk).profiles;
    let around: Vec<_> = (found.iter())
        .map(|p| {
            let holes: Vec<Vec<String>> = p.hole_curves.iter().map(|h| distinct(h)).collect();
            (distinct(&p.outer_curves), holes)
        })
        .collect();
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for (p, (outer, holes)) in found.iter().zip(&around) {
        let is_shape = |s: &&doc::Shape| {
            let members: BTreeSet<&String> = (s.members.iter())
                .filter(|m| sk.curves.iter().any(|c| c.id == **m && !c.construction))
                .collect();
            members == outer.iter().collect()
        };
        let mut name = match shapes.iter().find(is_shape) {
            Some(s) => s.name.clone(),
            None => one_of(outer).unwrap_or_else(|| outer.join(", ")),
        };
        let times = used.entry(name.clone()).or_default();
        *times += 1;
        if *times > 1 {
            name = format!("{name} ({times})");
        }
        let twins = around.iter().filter(|a| a.0 == *outer && a.1 == *holes);
        let sides = if twins.count() > 1 {
            sides(sk, p, outer)
        } else {
            Vec::new()
        };
        let all = std::iter::once(&p.region.outer).chain(&p.region.holes);
        out.push(SketchRegion {
            name,
            outer: outer.clone(),
            holes: holes.clone(),
            sides,
            area: p.area,
            loops: all
                .map(|l| OutlineLoop {
                    curves: joined(l.segs.iter().map(|s| segment(*s)).collect()),
                })
                .collect(),
        });
    }
    out
}

/// The entity all of `outer` are pieces of: `t5` for `t5.1` and `t5.2`.
fn one_of(outer: &[String]) -> Option<String> {
    let mut of = outer.iter().map(|id| id.split_once('.').map(|(e, _)| e));
    let first = of.next()??;
    of.all(|e| e == Some(first)).then(|| first.to_owned())
}

fn distinct(ids: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}

/// The side of each curve of `outer` the region is on, in a document's words;
/// empty when a curve has it on both, or has no sides.
fn sides(sk: &Sketch, p: &Profile, outer: &[String]) -> Vec<String> {
    let pieces = p.outer_pieces(sk).unwrap_or_default();
    let of = |id: &String| {
        let curve = sk.curves.iter().find(|c| c.id == *id)?;
        // The outer loop has the region at its left.
        let mut ways = (pieces.iter())
            .filter(|p| p.curve == *id)
            .map(|p| p.params[1] > p.params[0]);
        let forward = ways.next()?;
        if ways.any(|w| w != forward) {
            return None;
        }
        Some(match (&curve.kind, forward) {
            (CurveKind::Line { .. }, true) => "left",
            (CurveKind::Line { .. }, false) => "right",
            (CurveKind::Circle { .. } | CurveKind::Arc { .. }, true) => "inside",
            (CurveKind::Circle { .. } | CurveKind::Arc { .. }, false) => "outside",
            _ => return None,
        })
    };
    let all: Option<Vec<_>> = outer.iter().map(|c| of(c).map(str::to_owned)).collect();
    all.unwrap_or_default()
}

/// The loops of `sk` that stay open, cross themselves or enclose nothing.
pub fn faults(sk: &Sketch) -> Vec<LoopFault> {
    let chains = Chains::new(sk);
    let mut out = Vec::new();
    let ends = loose_ends(sk);
    let mut crossed: BTreeSet<String> = BTreeSet::new();
    let id = |c: usize| sk.curves[c].id.clone();
    for l in crossing_loops(sk) {
        let of = |id: &String| sk.curves.iter().position(|c| c.id == *id);
        let at = (l.crossings.iter())
            .filter_map(|(a, b)| Some((of(a)?, of(b)?)))
            .flat_map(|(a, b)| crossings(sk, a, b));
        let pairs: Vec<String> = (l.crossings.iter())
            .map(|(a, b)| format!("`{a}` and `{b}`"))
            .collect();
        crossed.extend(l.curves.iter().cloned());
        out.push(fault(
            LoopFaultKind::Crossing,
            l.curves.clone(),
            at.collect(),
            &format!("crosses itself where {} meet", pairs.join(", ")),
        ));
    }
    for chain in &chains.list {
        let curves: Vec<String> = chain.iter().map(|&c| id(c)).collect();
        let open: Vec<P2> = (ends.open.iter())
            .filter(|&&p| chain.iter().any(|&c| ends_of(sk, c).contains(&p)))
            .filter_map(|&p| Some(sk.point(p)?.into()))
            .collect();
        if !open.is_empty() {
            out.push(fault(LoopFaultKind::Open, curves, open, "is not closed"));
            continue;
        }
        if curves.iter().any(|c| crossed.contains(c)) || !chains.closed(sk, chain) {
            continue;
        }
        if chain.iter().any(|&c| sk.curves[c].kind.is_freeform()) {
            let at = passes(sk, chain);
            if !at.is_empty() {
                out.push(fault(LoopFaultKind::Crossing, curves, at, "crosses itself"));
                continue;
            }
        }
        let (area, length) = chains.size(sk, chain);
        if area.abs() <= THIN * length {
            let at = chain.first().and_then(|&c| ends_of(sk, c).first().copied());
            let at = at.and_then(|p| sk.point(p)).map(Into::into);
            out.push(fault(
                LoopFaultKind::Empty,
                curves,
                at.into_iter().collect(),
                "encloses no area",
            ));
        }
    }
    out
}

fn fault(what: LoopFaultKind, curves: Vec<String>, at: Vec<P2>, why: &str) -> LoopFault {
    let places: Vec<String> = (at.iter())
        .take(4)
        .map(|p| format!("[{:.3}, {:.3}]", p[0] + 0.0, p[1] + 0.0))
        .collect();
    let place = match places.len() {
        0 => String::new(),
        _ => format!(", at {}", places.join(" and ")),
    };
    LoopFault {
        what,
        message: format!("the loop of {} {why}{place}", curves.join(", ")),
        curves,
        at,
    }
}

fn ends_of(sk: &Sketch, c: usize) -> Vec<usize> {
    sk.curves[c]
        .kind
        .ends()
        .map_or_else(Vec::new, |(a, b)| vec![a, b])
}

/// Where two lines or arcs cross, away from their ends.
fn crossings(sk: &Sketch, a: usize, b: usize) -> Vec<P2> {
    let (Some(a), Some(b)) = (sk.shape(a), sk.shape(b)) else {
        return Vec::new();
    };
    let on = |s: &solidcraft_sketch::Shape, p: Vec2| s.param_on(p, ENDPOINT_JOIN_TOL).is_some();
    let all = intersections(&a, &b).into_iter();
    all.filter(|p| on(&a, *p) && on(&b, *p))
        .map(Into::into)
        .collect()
}

/// Drawn curves that hang together at their ends.
struct Chains {
    list: Vec<Vec<usize>>,
    /// For each point, one that stands for all in its place.
    place: Vec<usize>,
}

impl Chains {
    fn new(sk: &Sketch) -> Chains {
        fn root(all: &mut [usize], mut i: usize) -> usize {
            while all[i] != i {
                all[i] = all[all[i]];
                i = all[i];
            }
            i
        }
        let n = sk.points.len();
        let mut place: Vec<usize> = (0..n).collect();
        for c in sk.constraints.iter() {
            if let ConstraintKind::Coincident { p, q } = c.kind {
                let (a, b) = (root(&mut place, p), root(&mut place, q));
                place[a.max(b)] = a.min(b);
            }
        }
        for i in 0..n {
            place[i] = root(&mut place, i);
        }
        let mut chain = place.clone();
        let drawn = |c: usize| {
            let c = &sk.curves[c];
            !(c.construction || c.centerline || c.infinite)
        };
        let ended = (0..sk.curves.len()).filter(|&c| drawn(c));
        let ended: Vec<(usize, usize, usize)> = ended
            .filter_map(|c| sk.curves[c].kind.ends().map(|(a, b)| (c, a, b)))
            .collect();
        let alone = (0..sk.curves.len()).filter(|&c| {
            let ring = matches!(sk.curves[c].kind, CurveKind::Spline { periodic: true, .. });
            ring && drawn(c)
        });
        for &(_, a, b) in &ended {
            let (a, b) = (root(&mut chain, a), root(&mut chain, b));
            chain[a.max(b)] = a.min(b);
        }
        let mut by_root: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &(c, a, _) in &ended {
            by_root.entry(root(&mut chain, a)).or_default().push(c);
        }
        let mut list: Vec<Vec<usize>> = by_root.into_values().collect();
        list.extend(alone.map(|c| vec![c]));
        list.sort();
        Chains { list, place }
    }

    /// Every place in it is the end of two curves, or the one end of a closed
    /// spline.
    fn closed(&self, sk: &Sketch, chain: &[usize]) -> bool {
        let mut meet: BTreeMap<usize, usize> = BTreeMap::new();
        for p in chain.iter().flat_map(|&c| ends_of(sk, c)) {
            *meet.entry(self.place[p]).or_default() += 1;
        }
        meet.values().all(|n| *n == 2)
    }

    /// The area a closed chain runs around, and at least how long it is.
    fn size(&self, sk: &Sketch, chain: &[usize]) -> (f64, f64) {
        let curves = |c: usize| sk.segs(c).into_iter().map(segment);
        let mut left = chain.to_vec();
        let mut way: Vec<OutlineCurve> = Vec::new();
        let ends = |c: usize| ends_of(sk, c).into_iter().map(|p| self.place[p]);
        let mut at = left.first().and_then(|&c| ends(c).next());
        if at.is_none() {
            way.extend(left.drain(..).flat_map(curves));
        }
        while let Some(here) = at {
            let Some(next) = left.iter().position(|&c| ends(c).any(|p| p == here)) else {
                break;
            };
            let c = left.swap_remove(next);
            if ends(c).next() == Some(here) {
                way.extend(curves(c));
                at = ends(c).next_back();
            } else {
                let back: Vec<_> = curves(c).map(OutlineCurve::reversed).collect();
                way.extend(back.into_iter().rev());
                at = ends(c).next();
            }
        }
        let long = |c: &OutlineCurve| {
            let [a, b] = c.ends();
            (a[0] - b[0]).hypot(a[1] - b[1])
        };
        (area(&way), way.iter().map(long).sum())
    }
}

/// Where a chain with a free-form curve passes through itself, found on the
/// straight pieces it is drawn with: so near a touch it may be told wrong, and
/// it stops nothing.
fn passes(sk: &Sketch, chain: &[usize]) -> Vec<P2> {
    let pieces: Vec<(Vec2, Vec2)> = (chain.iter())
        .flat_map(|&c| {
            let line = sk.polyline(c);
            (1..line.len())
                .map(|i| (line[i - 1], line[i]))
                .collect::<Vec<_>>()
        })
        .collect();
    let mut out: Vec<P2> = Vec::new();
    if pieces.len() > MOST_PIECES {
        return out;
    }
    let near = |a: Vec2, b: Vec2| a.dist(b) < ENDPOINT_JOIN_TOL;
    for (i, &(a, b)) in pieces.iter().enumerate() {
        for &(c, d) in &pieces[i + 1..] {
            let apart = |x: fn(&Vec2) -> f64| {
                x(&a).max(x(&b)) < x(&c).min(x(&d)) || x(&c).max(x(&d)) < x(&a).min(x(&b))
            };
            if apart(|v| v.x) || apart(|v| v.y) {
                continue;
            }
            if near(a, c) || near(a, d) || near(b, c) || near(b, d) {
                continue;
            }
            let (u, v) = (b - a, d - c);
            let across = u.cross(v);
            if across == 0.0 {
                continue;
            }
            let (s, t) = ((c - a).cross(v) / across, (c - a).cross(u) / across);
            if (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t) {
                out.push((a + u * s).into());
            }
        }
    }
    out
}
