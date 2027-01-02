//! Trim, split and extend.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs

use std::f64::consts::TAU;

use rw_part::document::sketch::{Constraint, Geometry};
use solidcraft_kernel::api::Vec2;
use solidcraft_sketch::Shape;

use super::hits::hits;
use super::{Draft, ONE, on};
use crate::fault::Fault;
use crate::sketch::P2;
use crate::vector::{Flat, vec2};

/// A place where a curve is cut.
#[derive(Clone, Debug)]
struct Cut {
    t: f64,
    at: Vec2,
    /// The curve that crosses there.
    by: Option<String>,
    /// A point of the sketch that is held on the curve there.
    point: Option<String>,
}

/// The line or circle of `id`, or why it cannot be cut.
fn cuttable(d: &Draft, id: &str, what: &str) -> Result<Shape, Fault> {
    let e = d.own(id)?;
    if let Geometry::Ellipse { .. } | Geometry::Spline { .. } = e.geometry {
        let kind = e.geometry.kind();
        return Err(Fault::unsupported(format!(
            "`{id}` is a {kind}: a sketch has no piece of one, so it cannot be {what}"
        )));
    }
    d.shape(id)
        .ok_or_else(|| Fault::input(format!("`{id}` is no line, circle or arc")))
}

/// Everything that cuts `id`, in the order it runs, its own ends left out.
fn cuts(d: &Draft, id: &str, sh: &Shape) -> Vec<Cut> {
    let mut out: Vec<Cut> = Vec::new();
    for h in hits(d, id, sh) {
        let Some(t) = on(sh, h.at) else { continue };
        match out.iter_mut().find(|c| c.at.dist(h.at) < ONE) {
            // Of several curves at one place, the one that ends there: the new end
            // is then its end, and stays when another curve goes.
            Some(c) => {
                let ends = |by: &str| end_at(d, by, h.at).is_some();
                if !c.by.as_deref().is_some_and(ends) && ends(&h.by) {
                    c.by = Some(h.by);
                }
            }
            None => out.push(Cut {
                t,
                at: h.at,
                by: Some(h.by),
                point: None,
            }),
        }
    }
    for c in &d.sketch.constraints {
        let ("coincident" | "midpoint", [p, of]) = (c.kind, c.of.as_slice()) else {
            continue;
        };
        if of != id {
            continue;
        }
        let Some((at, t)) = d.at(p).and_then(|at| Some((at, on(sh, at)?))) else {
            continue;
        };
        match out.iter_mut().find(|c| c.at.dist(at) < ONE) {
            Some(cut) => cut.point = cut.point.take().or_else(|| Some(p.clone())),
            None => out.push(Cut {
                t,
                at,
                by: None,
                point: Some(p.clone()),
            }),
        }
    }
    if !sh.is_full() {
        let (t0, t1) = sh.range();
        let ends = [sh.point(t0), sh.point(t1)];
        out.retain(|c| c.t > t0 && c.t < t1 && ends.iter().all(|e| e.dist(c.at) >= ONE));
    }
    out.sort_by(|a, b| a.t.total_cmp(&b.t));
    out
}

/// The end of the curve `by` at `q`.
fn end_at(d: &Draft, by: &str, q: Vec2) -> Option<String> {
    let mut ends = d.ends(by)?.into_iter();
    ends.find(|e| d.at(e).is_some_and(|p| p.dist(q) < ONE))
}

/// Takes away the piece of `id` around `pick`.
pub(super) fn trim(d: &mut Draft, id: &str, pick: Vec2) -> Result<(), Fault> {
    let sh = cuttable(d, id, "trimmed")?;
    let all = cuts(d, id, &sh);
    let t = sh.param(sh.project(pick));
    let next = all.partition_point(|c| c.t <= t);
    let (before, after) = if sh.is_full() {
        if all.len() < 2 {
            (None, None)
        } else {
            let before = next.checked_sub(1).unwrap_or(all.len() - 1);
            (all.get(before), all.get(next % all.len()))
        }
    } else {
        (next.checked_sub(1).and_then(|i| all.get(i)), all.get(next))
    };
    let gone = match (before, after) {
        (None, None) => {
            d.remove(id);
            return Ok(());
        }
        // Once around from the cut after the pick to the one before it.
        (Some(b), Some(a)) if sh.is_full() => {
            return pieces(d, id, &[a.clone(), b.clone()], Some(1));
        }
        (Some(_), _) => 1,
        (None, Some(_)) => 0,
    };
    let near: Vec<Cut> = before.into_iter().chain(after).cloned().collect();
    pieces(d, id, &near, Some(gone))
}

/// Cuts `id` at each of `places`.
pub(super) fn split(d: &mut Draft, id: &str, places: &[P2]) -> Result<(), Fault> {
    let sh = cuttable(d, id, "split")?;
    let known = cuts(d, id, &sh);
    let mut at: Vec<Cut> = Vec::new();
    for p in places {
        let q = sh.project(vec2(*p));
        let cut = match known.iter().find(|c| c.at.dist(q) < ONE) {
            Some(c) => c.clone(),
            None => Cut {
                t: sh.param(q),
                at: q,
                by: None,
                point: None,
            },
        };
        let (t0, t1) = sh.range();
        let ends = [sh.point(t0), sh.point(t1)];
        if !sh.is_full() && (ends.iter().any(|e| e.dist(q) < ONE) || on(&sh, q).is_none()) {
            return Err(Fault::input(format!("`{id}` already ends there")));
        }
        if at.iter().any(|c| c.at.dist(q) < ONE) {
            return Err(Fault::input("two of these places are one"));
        }
        at.push(cut);
    }
    at.sort_by(|a, b| a.t.total_cmp(&b.t));
    match (sh.is_full(), at.len()) {
        (_, 0) => Err(Fault::input("pick where to split it")),
        (true, 1) => Err(Fault::input(format!(
            "`{id}` goes all the way round: pick two places to split it at"
        ))),
        _ => pieces(d, id, &at, None),
    }
}

/// Cuts `id` at `cuts` and takes the piece number `gone` away. The first piece
/// that stays is `id`; an arc or circle keeps its middle for all of them.
fn pieces(d: &mut Draft, id: &str, cuts: &[Cut], gone: Option<usize>) -> Result<(), Fault> {
    let e = d.own(id)?.clone();
    let ends = d.ends(id);
    let tangent = end_tangents(d, id, ends.as_ref());
    release_extent(d, id, ends.as_ref());
    let mut nodes: Vec<String> = Vec::new();
    for c in cuts {
        nodes.push(cut_point(d, id, c));
    }
    match &ends {
        Some([start, end]) => {
            nodes.insert(0, start.clone());
            nodes.push(end.clone());
        }
        None => nodes.push(nodes[0].clone()),
    }
    let piece = |a: &String, b: &String| match &e.geometry {
        Geometry::Line { .. } => Geometry::Line {
            start: a.clone(),
            end: b.clone(),
        },
        Geometry::Circle { center, .. } | Geometry::Arc { center, .. } => Geometry::Arc {
            center: center.clone(),
            start: a.clone(),
            end: b.clone(),
        },
        other => other.clone(),
    };
    let mut kept: Vec<String> = Vec::new();
    for (i, w) in nodes.windows(2).enumerate() {
        if Some(i) == gone {
            continue;
        }
        let g = piece(&w[0], &w[1]);
        if kept.is_empty() {
            if let Some(own) = d.geometry_mut(id) {
                *own = g;
            }
            kept.push(id.to_owned());
        } else {
            kept.push(d.add(g, e.construction));
        }
    }
    // Lines stay on one line. Arcs with a common end and middle are on one
    // circle as it is.
    for w in kept.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if d.is_line(a) {
            d.rule("collinear", &[a, b]);
        } else if !meet(d, a, b) {
            d.rule("equal", &[a, b]);
        }
    }
    hold_points(d, id, &kept);
    for (rule, end) in tangent {
        let owner = (kept.iter()).find(|k| d.ends(k).is_some_and(|e| e.contains(&end)));
        match (
            owner,
            d.sketch.constraints.iter().position(|c| c.id == rule),
        ) {
            (Some(owner), Some(i)) => {
                for o in &mut d.sketch.constraints[i].of {
                    if o == id {
                        o.clone_from(owner);
                    }
                }
            }
            (None, Some(i)) => {
                d.sketch.constraints.remove(i);
            }
            _ => {}
        }
    }
    if gone.is_some() {
        (d.sketch.shapes).retain(|s| !s.members.iter().any(|m| m == id));
    } else {
        for s in &mut d.sketch.shapes {
            if s.members.iter().any(|m| m == id) {
                s.members.extend(kept[1..].iter().cloned());
            }
        }
    }
    for p in ends.into_iter().flatten() {
        d.drop_loose(&p);
    }
    Ok(())
}

fn meet(d: &Draft, a: &str, b: &str) -> bool {
    let (Some(a), Some(b)) = (d.ends(a), d.ends(b)) else {
        return false;
    };
    a.iter().any(|p| b.contains(p))
}

/// The point a piece ends on at `c`: one that is held there, the end of the curve
/// that cuts, or a new one held on that curve.
fn cut_point(d: &mut Draft, id: &str, c: &Cut) -> String {
    // Nothing can be said of one piece of a face's outline.
    let by = c.by.as_deref().filter(|b| d.sketch.entity(b).is_some());
    let end = by.and_then(|b| end_at(d, b, c.at));
    if let Some(p) = &c.point {
        if let (Some(by), None) = (by, end) {
            d.rule("coincident", &[p, by]);
        }
        return p.clone();
    }
    if let Some(end) = end {
        return end;
    }
    let p = d.add_point(c.at);
    if let Some(by) = by.filter(|b| *b != id) {
        d.rule("coincident", &[&p, by]);
    }
    p
}

/// A length, an equal length and a middle measure the whole line and would stay
/// on the piece that keeps its id. A length becomes the distance between the old
/// ends, a middle a point on the line; an equal length goes.
fn release_extent(d: &mut Draft, id: &str, ends: Option<&[String; 2]>) {
    if !d.is_line(id) {
        return;
    }
    let Some(ends) = ends else { return };
    for x in &mut d.sketch.dimensions {
        if x.kind == "length" && x.of == [id] {
            x.kind = "distance";
            x.of = ends.to_vec();
            x.along = "shortest";
        }
    }
    let had = d.sketch.constraints.len();
    let on_it = |c: &Constraint| c.of.iter().any(|o| o == id);
    (d.sketch.constraints).retain(|c| !(c.kind == "equal" && on_it(c)));
    if d.sketch.constraints.len() < had {
        let what = format!("`{id}` no longer has the length of another line");
        d.notes.push(what);
    }
    for c in &mut d.sketch.constraints {
        if c.kind == "midpoint" && c.of[1] == id {
            c.kind = "coincident";
        }
    }
}

/// The tangencies that hold at one end of `id`, with that end.
fn end_tangents(d: &Draft, id: &str, ends: Option<&[String; 2]>) -> Vec<(String, String)> {
    let Some(ends) = ends else { return Vec::new() };
    let joined = ends.each_ref().map(|e| d.joined(e));
    let mut out = Vec::new();
    for c in d.sketch.constraints.iter().filter(|c| c.kind == "tangent") {
        let other = match c.of.as_slice() {
            [a, b] if a == id => b,
            [a, b] if b == id => a,
            _ => continue,
        };
        let Some(theirs) = d.ends(other) else {
            continue;
        };
        let at = |i: usize| theirs.iter().any(|p| joined[i].contains(p));
        match (at(0), at(1)) {
            (true, false) => out.push((c.id.clone(), ends[0].clone())),
            (false, true) => out.push((c.id.clone(), ends[1].clone())),
            _ => {}
        }
    }
    out
}

/// Keeps each point that was held on `id` on the piece it lies on. A piece that
/// ends on the point holds it without more.
fn hold_points(d: &mut Draft, id: &str, kept: &[String]) {
    let shape = |d: &Draft, k: &str| {
        let ends = d.ends(k)?.map(|e| d.at(&e));
        let ends = [ends[0]?, ends[1]?];
        Some(match &d.sketch.entity(k)?.geometry {
            Geometry::Arc { center, .. } => {
                let c = d.at(center)?;
                let start = (ends[0] - c).angle();
                Shape::Round {
                    c,
                    r: ends[0].dist(c),
                    start,
                    sweep: ((ends[1] - c).angle() - start).rem_euclid(TAU),
                }
            }
            _ => Shape::Line {
                a: ends[0],
                b: ends[1],
            },
        })
    };
    let mut out = Vec::new();
    for mut c in std::mem::take(&mut d.sketch.constraints) {
        if let ("coincident", [p, of]) = (c.kind, c.of.as_slice())
            && of == id
        {
            if (kept.iter()).any(|k| d.ends(k).is_some_and(|e| e.contains(p))) {
                continue;
            }
            let at = d.at(p);
            let owner = kept.iter().find(|k| {
                let sh = shape(d, k);
                sh.zip(at).is_some_and(|(sh, at)| on(&sh, at).is_some())
            });
            if let Some(owner) = owner {
                c.of[1].clone_from(owner);
            }
        }
        out.push(c);
    }
    d.sketch.constraints = out;
}

/// Where a growing end stops.
struct Stop {
    /// How far it goes: mm on a line, radians on an arc.
    travel: f64,
    at: Vec2,
    by: String,
}

/// Lengthens the end of `id` nearer `pick`.
pub(super) fn extend(d: &mut Draft, id: &str, pick: Vec2) -> Result<(), Fault> {
    let sh = cuttable(d, id, "extended")?;
    let Some([start, end]) = d.ends(id) else {
        let what = format!("`{id}` goes all the way round: it has no end to extend");
        return Err(Fault::input(what));
    };
    let (a, b) = (d.place(&start)?, d.place(&end)?);
    let at_end = pick.dist(b) <= pick.dist(a);
    let (grows, from, other) = if at_end {
        (end.clone(), b, a)
    } else {
        (start.clone(), a, b)
    };
    let mut best: Option<Stop> = None;
    for h in hits(d, id, &sh) {
        let travel = match sh {
            Shape::Line { .. } => {
                let way = (from - other).normalized().unwrap_or(Vec2::X);
                (h.at - from).dot(way)
            }
            Shape::Round { c, .. } => {
                let turn = (h.at - c).angle() - (from - c).angle();
                let turn = if at_end { turn } else { -turn }.rem_euclid(TAU);
                // Its own far end is as far as it can go.
                let least = ONE / from.dist(c).max(ONE);
                let most = TAU - sh.range().1;
                if turn > TAU - least || turn > most + least {
                    continue;
                }
                turn
            }
        };
        let least = match sh {
            Shape::Line { .. } => ONE,
            Shape::Round { r, .. } => ONE / r.max(ONE),
        };
        if travel > least && best.as_ref().is_none_or(|b| travel < b.travel - least) {
            best = Some(Stop {
                travel,
                at: h.at,
                by: h.by,
            });
        }
    }
    let Some(stop) = best else {
        let what = format!("nothing lies in the way of `{id}` there: draw what it is to end at");
        return Err(Fault::input(what));
    };
    let by = d.sketch.entity(&stop.by).map(|e| e.id.clone());
    let new = by.as_ref().and_then(|b| end_at(d, b, stop.at));
    let new = new.unwrap_or_else(|| {
        let p = d.add_point(stop.at);
        if let Some(by) = &by {
            d.rule("coincident", &[&p, by]);
        }
        p
    });

    // What measures the line keeps it as long as it is: the rest is another line.
    let measured =
        |c: &Constraint| matches!(c.kind, "equal" | "midpoint") && c.of.iter().any(|o| o == id);
    let line = d.is_line(id);
    let fixed = line
        && (d.sketch.constraints.iter().any(measured)
            || (d.sketch.dimensions.iter()).any(|x| x.kind == "length" && x.of == [id]));
    if fixed {
        let more = d.add_line(&grows, &new, false);
        d.rule("collinear", &[&more, id]);
        let what = format!("`{id}` has a length of its own, so `{more}` goes on from it");
        d.notes.push(what);
        return Ok(());
    }
    // The end that was there stays when anything else needs it, held on the curve.
    d.end_on(id, &grows, &new);
    let mut held = d.sketch.constraints.iter().map(|c| (c.kind, &c.of));
    // On a curve it only happened to stop at, it is let go of.
    let needed = held.any(|(kind, of)| {
        let point = of.contains(&grows);
        point && !(kind == "coincident" && of.iter().any(|o| *o != grows && d.at(o).is_none()))
    }) || (d.sketch.dimensions.iter()).any(|x| x.of.contains(&grows));
    if needed || !d.users(&grows).is_empty() {
        d.rule("coincident", &[&grows, id]);
    } else {
        d.forget(&grows);
    }
    Ok(())
}
