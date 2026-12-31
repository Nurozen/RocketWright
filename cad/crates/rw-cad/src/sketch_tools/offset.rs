//! A copy of a row of lines and arcs, everywhere as far from it.
//!
//! What the copies look like is upstream's: each is moved aside, the ones whose
//! neighbours swallow them go, and the others end where they meet. Upstream then
//! has a relation of its own that keeps them so. A document has none, so the
//! copies are held by constraints: a line parallel to its source at the distance,
//! an arc about the same middle and tangent to its neighbour where the source is,
//! else at the distance along a line from the middle.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

use rw_part::document::draw::Size;
use rw_part::document::sketch::Geometry;
use solidcraft_kernel::api::Vec2;
use solidcraft_sketch::{Shape, intersections, touches_by_corner};

use super::{Draft, ONE};
use crate::fault::Fault;
use crate::sketch::P2;
use crate::vector::{Flat, vec2};

/// The most curves in a row.
const MOST: usize = 1000;

/// A curve of the row and whether the row runs along it from its start.
type Step = (String, bool);

/// A curve moved aside, in the direction of the row.
#[derive(Clone, Copy, Debug)]
enum Piece {
    Line(Vec2, Vec2),
    Arc {
        c: Vec2,
        r: f64,
        from: Vec2,
        to: Vec2,
        left: bool,
    },
}

impl Piece {
    fn ends(&self) -> (Vec2, Vec2) {
        match *self {
            Piece::Line(a, b) => (a, b),
            Piece::Arc { from, to, .. } => (from, to),
        }
    }

    /// The whole line or circle it is on.
    fn under(&self) -> Shape {
        match *self {
            Piece::Line(a, b) => Shape::Line { a, b },
            Piece::Arc { c, r, .. } => Shape::Round {
                c,
                r,
                start: 0.0,
                sweep: TAU,
            },
        }
    }

    /// How far along it `q` is: 0 where it starts, 1 where it ends.
    fn along(&self, q: Vec2) -> f64 {
        match *self {
            Piece::Line(a, b) => (q - a).dot(b - a) / (b - a).dot(b - a),
            Piece::Arc {
                c, from, to, left, ..
            } => {
                let turn = |p: Vec2| {
                    let t = (p - c).angle() - (from - c).angle();
                    (if left { t } else { -t }).rem_euclid(TAU)
                };
                let (t, all) = (turn(q), turn(to));
                // Just before the start is just before, not once around.
                let t = if t > (all + TAU) / 2.0 { t - TAU } else { t };
                t / all.max(1e-12)
            }
        }
    }

    /// A few places on it.
    fn places(&self) -> Vec<Vec2> {
        (0..=8)
            .map(|k| {
                let t = f64::from(k) / 8.0;
                match *self {
                    Piece::Line(a, b) => a + (b - a) * t,
                    Piece::Arc {
                        c,
                        r,
                        from,
                        to,
                        left,
                    } => {
                        let start = (from - c).angle();
                        let turn = (to - c).angle() - start;
                        let turn = (if left { turn } else { -turn }).rem_euclid(TAU);
                        let at = start + if left { turn * t } else { -turn * t };
                        c + Vec2::new(at.cos(), at.sin()) * r
                    }
                }
            })
            .collect()
    }
}

/// Copies the curves `of` at `size`, on the side of them `toward` is on. With
/// `chain` the curves that follow them come along.
pub(super) fn offset(
    d: &mut Draft,
    of: &[String],
    size: &Size,
    toward: P2,
    chain: bool,
) -> Result<(), Fault> {
    let far = size.is;
    if !(far.is_finite() && far > ONE) {
        return Err(Fault::input(format!(
            "a distance is more than zero, not {far}"
        )));
    }
    let Some(first) = of.first() else {
        return Err(Fault::input("pick what to offset"));
    };
    for id in of {
        match d.own(id)?.geometry {
            Geometry::Line { .. } | Geometry::Arc { .. } | Geometry::Circle { .. } => {}
            ref other => {
                return Err(Fault::unsupported(format!(
                    "`{id}` is a {}: only lines, arcs and circles are offset, because no other curve stays what it is",
                    other.kind()
                )));
            }
        }
    }
    let toward = vec2(toward);
    if let Geometry::Circle { center, radius } = d.own(first)?.geometry.clone() {
        if of.len() > 1 {
            return Err(Fault::input("offset a circle by itself"));
        }
        return circle(d, first, &center, radius, size, toward);
    }
    let (row, closed) = follow(d, of, chain)?;
    let left = side(d, &row, toward)?;
    let far = if left { far } else { -far };
    let kept = fitting(d, &row, closed, far)?;
    let pieces: Vec<Piece> = (kept.iter())
        .map(|s| aside(d, s, far))
        .collect::<Option<_>>()
        .ok_or_else(too_far)?;
    let n = pieces.len();

    // Where each copy begins, and where the last one ends.
    let mut joints: Vec<Vec2> = Vec::new();
    joints.push(if closed {
        joint(&pieces[n - 1], &pieces[0])?
    } else {
        pieces[0].ends().0
    });
    for w in pieces.windows(2) {
        joints.push(joint(&w[0], &w[1])?);
    }
    joints.push(if closed {
        joints[0]
    } else {
        pieces[n - 1].ends().1
    });
    let mut made: Vec<Piece> = Vec::new();
    for (k, p) in pieces.iter().enumerate() {
        let (a, b) = (joints[k], joints[k + 1]);
        made.push(match *p {
            Piece::Line(from, to) => {
                if (b - a).dot(to - from) <= ONE * from.dist(to) {
                    return Err(too_far());
                }
                Piece::Line(a, b)
            }
            Piece::Arc { c, r, left, .. } => Piece::Arc {
                c,
                r,
                from: a,
                to: b,
                left,
            },
        });
    }
    // Curves that bend back on themselves can come nearer elsewhere.
    let sources: Vec<Piece> = row.iter().filter_map(|s| aside(d, s, 0.0)).collect();
    for q in made.iter().flat_map(Piece::places) {
        let near = sources.iter().map(|s| nearest(s, q).0.dist(q));
        if near.fold(f64::INFINITY, f64::min) < far.abs() - 1e-5 {
            return Err(too_far());
        }
    }
    write(d, &kept, closed, &made, size)
}

fn too_far() -> Fault {
    Fault::input("that is further than the shape has room for: the copies would cross")
}

/// Draws the copies and what holds them.
fn write(
    d: &mut Draft,
    row: &[Step],
    closed: bool,
    made: &[Piece],
    size: &Size,
) -> Result<(), Fault> {
    let n = made.len();
    let mut nodes: Vec<String> = made.iter().map(|p| d.add_point(p.ends().0)).collect();
    nodes.push(if closed {
        nodes[0].clone()
    } else {
        d.add_point(made[n - 1].ends().1)
    });
    let mut new: Vec<String> = Vec::new();
    for (k, p) in made.iter().enumerate() {
        let (from, to) = (nodes[k].clone(), nodes[k + 1].clone());
        let e = d.own(&row[k].0)?;
        let construction = e.construction;
        let g = match (&e.geometry, p) {
            (Geometry::Arc { center, .. }, Piece::Arc { left, .. }) => {
                let (start, end) = if *left { (from, to) } else { (to, from) };
                Geometry::Arc {
                    center: center.clone(),
                    start,
                    end,
                }
            }
            _ => Geometry::Line {
                start: from,
                end: to,
            },
        };
        new.push(d.add(g, construction));
    }

    // Copies whose sources are held tangent are held tangent too, and a row of
    // those needs its distance once.
    let mut of_row: Vec<usize> = (0..n).collect();
    let pairs = (0..n).filter_map(|k| {
        let next = if k + 1 < n { k + 1 } else { 0 };
        (next != k && (next > 0 || closed)).then_some((k, next))
    });
    for (k, next) in pairs.collect::<Vec<_>>() {
        let (a, b) = (&row[k].0, &row[next].0);
        let held = |c: &rw_part::document::sketch::Constraint| {
            c.kind == "tangent" && c.of.contains(a) && c.of.contains(b)
        };
        if d.sketch.constraints.iter().any(held) {
            d.rule("tangent", &[&new[k], &new[next]]);
            let (from, to) = (of_row[next], of_row[k]);
            for o in &mut of_row {
                if *o == from {
                    *o = to;
                }
            }
        } else if let (Piece::Line(a, b), Piece::Line(p, q)) = (made[k], made[next])
            && (b - a).cross(q - p).abs() < 1e-9 * a.dist(b) * p.dist(q)
        {
            // Two lines of one line: nothing says where on it they meet.
            across(d, &row[k], &nodes[next], false)?;
        }
    }
    let line = |k: &usize| matches!(made[*k], Piece::Line(..));
    let mut sized: BTreeSet<usize> = BTreeSet::new();
    for k in (0..n).filter(line).chain((0..n).filter(|k| !line(k))) {
        let (source, copy) = (&row[k].0, &new[k]);
        if line(&k) {
            d.rule("parallel", &[copy, source]);
        }
        if !sized.insert(of_row[k]) {
            continue;
        }
        if line(&k) {
            d.size("distance", &[copy, source], size)?;
        } else {
            let open = !closed && (k == 0 || k + 1 == n);
            let at = if open && k > 0 {
                nodes[n].clone()
            } else {
                nodes[k].clone()
            };
            spoke(d, source, copy, open.then_some(at), size)?;
        }
    }
    if !closed {
        for (k, node, first) in [(0, 0, true), (n - 1, n, false)] {
            across(d, &row[k], &nodes[node], first)?;
        }
    }
    Ok(())
}

/// Holds the end `node` of a copy square to the end of its source: the one the
/// row comes from when `first`.
fn across(d: &mut Draft, (source, forward): &Step, node: &str, first: bool) -> Result<(), Fault> {
    let Some([start, end]) = d.ends(source) else {
        return Ok(());
    };
    let from = if *forward == first { start } else { end };
    let there = |e: &rw_part::document::sketch::Entity| match &e.geometry {
        Geometry::Line { start, end } => [start, end] == [&from, node],
        _ => false,
    };
    if d.sketch.entities.iter().any(there) {
        // The spoke that has the distance.
        return Ok(());
    }
    let l = d.add_line(&from, node, true);
    match d.own(source)?.geometry.clone() {
        Geometry::Arc { center, .. } => d.rule("coincident", &[&center, &l]),
        _ => d.rule("perpendicular", &[&l, source]),
    }
    Ok(())
}

/// Holds the round `copy` at `size` from the round `source`, along a line from
/// their middle. It ends on `node`, or on a point of its own.
fn spoke(
    d: &mut Draft,
    source: &str,
    copy: &str,
    node: Option<String>,
    size: &Size,
) -> Result<(), Fault> {
    let (Geometry::Arc { center, .. }, Some([start, end])) =
        (d.own(source)?.geometry.clone(), d.ends(source))
    else {
        return Ok(());
    };
    let middle = d.place(&center)?;
    let r = match &d.own(copy)?.geometry {
        Geometry::Arc { start, .. } => d.place(start)?.dist(middle),
        _ => return Ok(()),
    };
    let out = |p: Vec2| middle + (p - middle) * (r / p.dist(middle).max(1e-12));
    let (from, to) = match node {
        Some(node) => {
            let at = d.place(&node)?;
            let of = |p: &String| d.at(p).map_or(f64::INFINITY, |p| out(p).dist(at));
            (if of(&start) <= of(&end) { start } else { end }, node)
        }
        None => {
            let at = out(d.place(&start)?);
            let p = d.add_point(at);
            d.rule("coincident", &[&p, copy]);
            (start, p)
        }
    };
    let l = d.add_line(&from, &to, true);
    d.rule("coincident", &[&center, &l]);
    d.size("length", &[&l], size)
}

fn circle(
    d: &mut Draft,
    id: &str,
    center: &str,
    r: f64,
    size: &Size,
    toward: Vec2,
) -> Result<(), Fault> {
    let c = d.place(center)?;
    let new = if toward.dist(c) >= r {
        r + size.is
    } else {
        r - size.is
    };
    if new <= ONE {
        return Err(too_far());
    }
    let construction = d.own(id)?.construction;
    let copy = Geometry::Circle {
        center: center.to_owned(),
        radius: new,
    };
    let copy = d.add(copy, construction);
    // From one circle to the other, along x through the middle.
    let a = d.add_point(c + Vec2::X * r);
    let b = d.add_point(c + Vec2::X * new);
    let l = d.add_line(&a, &b, true);
    d.rule("coincident", &[&a, id]);
    d.rule("coincident", &[&b, &copy]);
    d.rule("horizontal", &[&l]);
    d.rule("coincident", &[center, &l]);
    d.size("length", &[&l], size)
}

/// The row of curves through `of`, and whether it comes back to its start.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs:chain_with
fn follow(d: &Draft, of: &[String], chain: bool) -> Result<(Vec<Step>, bool), Fault> {
    let pool: Vec<&String> = (d.sketch.entities.iter())
        .filter(|e| {
            let curve = matches!(e.geometry, Geometry::Line { .. } | Geometry::Arc { .. });
            curve && (of.contains(&e.id) || (chain && !e.construction))
        })
        .map(|e| &e.id)
        .collect();
    // Ends in one place are one joint, whatever holds them there.
    let mut joints: Vec<Vec2> = Vec::new();
    let mut ends: BTreeMap<&String, [usize; 2]> = BTreeMap::new();
    for id in &pool {
        let Some(e) = d.ends(id) else { continue };
        let at = [d.place(&e[0])?, d.place(&e[1])?].map(|p| {
            let known = joints.iter().position(|j| j.dist(p) < ONE);
            known.unwrap_or_else(|| {
                joints.push(p);
                joints.len() - 1
            })
        });
        ends.insert(id, at);
    }
    let first = &of[0];
    let Some(&[start, end]) = ends.get(first) else {
        return Err(Fault::input(format!("`{first}` is no line or arc")));
    };
    let next = |from: &String, at: usize, used: &[Step]| -> Option<Step> {
        let mut others: Vec<&&String> = (pool.iter())
            .filter(|c| **c != from && ends[*c].contains(&at))
            .collect();
        if others.len() > 1 {
            others.retain(|c| of.contains(*c));
        }
        let [only] = others.as_slice() else {
            return None;
        };
        let fresh = !used.iter().any(|(u, _)| u == **only);
        fresh.then(|| ((***only).clone(), ends[*only][0] == at))
    };
    let mut row: Vec<Step> = vec![(first.clone(), true)];
    let mut at = end;
    while let Some((id, forward)) = next(&row[row.len() - 1].0, at, &row) {
        at = ends[&id][usize::from(forward)];
        row.push((id, forward));
        if row.len() > MOST {
            return Err(Fault::input(format!(
                "more than {MOST} curves follow each other"
            )));
        }
    }
    let closed = row.len() > 1 && at == start;
    if !closed {
        let mut at = start;
        while let Some((id, onward)) = next(&row[0].0, at, &row) {
            // Going back along it, it ends where the row goes on.
            let forward = !onward;
            at = ends[&id][usize::from(!forward)];
            row.insert(0, (id, forward));
            if row.len() > MOST {
                return Err(Fault::input(format!(
                    "more than {MOST} curves follow each other"
                )));
            }
        }
    }
    if let Some(apart) = of.iter().find(|id| !row.iter().any(|(r, _)| r == *id)) {
        return Err(Fault::input(format!(
            "`{apart}` does not follow on from `{first}`: offset them one after the other"
        )));
    }
    Ok((row, closed))
}

/// Whether `q` is on the left of the row.
fn side(d: &Draft, row: &[Step], q: Vec2) -> Result<bool, Fault> {
    // At a corner two curves are as near. The one `q` is further beside is the
    // one that says which side it is on.
    let mut best: Option<(f64, f64)> = None;
    for s in row {
        let Some(p) = aside(d, s, 0.0) else { continue };
        let (at, way) = nearest(&p, q);
        let away = q.dist(at);
        let across = way.cross(q - at) / away.max(1e-12);
        let nearer = best
            .is_none_or(|(b, was)| away < b - ONE || (away < b + ONE && across.abs() > was.abs()));
        if nearer {
            best = Some((away, across));
        }
    }
    match best {
        Some((away, across)) if away > ONE && across.abs() > 1e-9 => Ok(across > 0.0),
        _ => Err(Fault::input(
            "pick beside the curves, on the side the copy goes",
        )),
    }
}

/// The place on `p` nearest `q`, and the way the row runs there.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs:Walked::nearest
fn nearest(p: &Piece, q: Vec2) -> (Vec2, Vec2) {
    match *p {
        Piece::Line(a, b) => {
            let t = p.along(q).clamp(0.0, 1.0);
            (a + (b - a) * t, (b - a).normalized().unwrap_or(Vec2::X))
        }
        Piece::Arc {
            c,
            r,
            from,
            to,
            left,
        } => {
            let on = (0.0..=1.0).contains(&p.along(q)) && q.dist(c) > 0.0;
            let at = if on {
                c + (q - c) * (r / q.dist(c))
            } else if q.dist(from) <= q.dist(to) {
                from
            } else {
                to
            };
            let way = (at - c).perp() / r;
            (at, if left { way } else { -way })
        }
    }
}

/// A curve of the row moved `far` to the left; `None` for an arc with no radius
/// left.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs:offset_piece
fn aside(d: &Draft, (id, forward): &Step, far: f64) -> Option<Piece> {
    let [start, end] = d.ends(id)?;
    let (mut p, mut q) = (d.at(&start)?, d.at(&end)?);
    if !forward {
        std::mem::swap(&mut p, &mut q);
    }
    match &d.sketch.entity(id)?.geometry {
        Geometry::Arc { center, .. } => {
            let c = d.at(center)?;
            // Along an arc the middle is on the left, against it on the right.
            let r = c.dist(p) + if *forward { -far } else { far };
            let out = |p: Vec2| c + (p - c) * (r / p.dist(c));
            (r > ONE).then(|| Piece::Arc {
                c,
                r,
                from: out(p),
                to: out(q),
                left: *forward,
            })
        }
        _ => {
            let n = (q - p).normalized()?.perp() * far;
            Some(Piece::Line(p + n, q + n))
        }
    }
}

/// Where the end of `x` and the start of `y` meet.
fn joint(x: &Piece, y: &Piece) -> Result<Vec2, Fault> {
    meet(x, y).ok_or_else(|| {
        Fault::unsupported(
            "two of the copies would not meet: round that corner of the sketch first",
        )
    })
}

fn meet(x: &Piece, y: &Piece) -> Option<Vec2> {
    let (e, s) = (x.ends().1, y.ends().0);
    if e.dist(s) < ONE {
        return Some(e);
    }
    let (a, b) = (x.under(), y.under());
    let mut found = intersections(&a, &b);
    if found.is_empty() {
        found = touches_by_corner(&a, x.ends().0, (e, s), &b, y.ends().1, ONE);
    }
    let near = (e + s) * 0.5;
    (found.into_iter()).min_by(|p, q| p.dist(near).total_cmp(&q.dist(near)))
}

/// The row without the curves a copy at `far` has no room for: arcs with no radius
/// left whose neighbours meet, and lines their neighbours pass over.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs:without_overrun_lines
fn fitting(d: &Draft, row: &[Step], closed: bool, far: f64) -> Result<Vec<Step>, Fault> {
    let least = if closed { 3 } else { 2 };
    let mut row = row.to_vec();
    loop {
        let n = row.len();
        let pieces: Vec<Option<Piece>> = row.iter().map(|s| aside(d, s, far)).collect();
        let whole = pieces.iter().all(Option::is_some);
        let beside = |k: usize| {
            let before = if k > 0 {
                Some(k - 1)
            } else {
                closed.then_some(n - 1)
            };
            let after = if k + 1 < n {
                Some(k + 1)
            } else {
                closed.then_some(0)
            };
            before.zip(after).filter(|(i, j)| i != j)
        };
        let joins = |i: usize, j: usize| meet(pieces[i].as_ref()?, pieces[j].as_ref()?);
        let gone = (0..n).find(|&k| {
            let Some((i, j)) = beside(k) else {
                return false;
            };
            match pieces[k] {
                None => joins(i, j).is_some_and(|q| {
                    // Each of them reaches the other before it ends.
                    let within = |p: usize| {
                        pieces[p].is_some_and(|p| (-1e-9..=1.0 + 1e-9).contains(&p.along(q)))
                    };
                    within(i) && within(j)
                }),
                Some(Piece::Line(a, b)) if whole => {
                    let ends = joins(i, k).zip(joins(k, j));
                    ends.is_some_and(|(p, q)| (q - p).dot(b - a) <= ONE * a.dist(b))
                        && joins(i, j).is_some()
                }
                Some(_) => false,
            }
        });
        match gone {
            Some(k) if n > least => {
                row.remove(k);
            }
            _ if whole => return Ok(row),
            _ => return Err(too_far()),
        }
    }
}
