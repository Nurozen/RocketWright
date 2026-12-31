//! Copies in a mirror line, in rows and around a point.
//!
//! What is copied and where to is upstream's. Upstream keeps the copies of a
//! pattern in place by a relation of its own; here constraints do. A copy moved
//! along is as far from the one before it, and as directed, as the first. A copy
//! turned around has equal spokes from the middle. Every other point of a copy
//! is held by a line it shares with a point that is, or by lines drawn for it.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs:copy_through
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_pattern.rs

use std::collections::BTreeMap;

use rw_part::document::draw::Size;
use rw_part::document::sketch::{Geometry, ORIGIN, X_AXIS, Y_AXIS};
use rw_part::worker::PatternRow;
use solidcraft_kernel::api::Vec2;

use super::{Draft, ONE, points_of};
use crate::fault::Fault;
use crate::vector::Flat;

/// The most copies of one pattern, and the most curves they have together.
const MOST_COPIES: u32 = 200;
const MOST_CURVES: usize = 2000;
/// The least sine between two lengths that place a point.
const APART: f64 = 0.2;
/// The cosine and the sine of 45 degrees.
const HALFWAY: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// What is copied: curves, and every point they or the pick itself name.
struct Picked {
    curves: Vec<String>,
    points: Vec<String>,
}

/// The copy of each point and of each curve.
#[derive(Clone, Default)]
struct Copy {
    points: BTreeMap<String, String>,
    curves: BTreeMap<String, String>,
}

fn picked(d: &Draft, of: &[String]) -> Result<Picked, Fault> {
    let mut out = Picked {
        curves: Vec::new(),
        points: Vec::new(),
    };
    for id in of {
        let e = (d.sketch.entity(id))
            .ok_or_else(|| Fault::input(format!("there is no `{id}` to copy")))?;
        match &e.geometry {
            Geometry::Point { .. } => put(&mut out.points, id),
            Geometry::Text { .. } => {
                return Err(Fault::unsupported(format!(
                    "`{id}` is a text: write it again where the copy goes"
                )));
            }
            Geometry::Projected { .. } => {
                return Err(Fault::input(format!(
                    "`{id}` follows an edge outside the sketch: it has no copies here"
                )));
            }
            _ => put(&mut out.curves, id),
        }
    }
    for id in &out.curves {
        let e = d.own(id)?;
        for p in points_of(&e.geometry) {
            put(&mut out.points, p);
        }
    }
    if out.points.is_empty() {
        return Err(Fault::input("pick what to copy"));
    }
    Ok(out)
}

fn put(list: &mut Vec<String>, id: &str) {
    if !list.iter().any(|l| l == id) {
        list.push(id.to_owned());
    }
}

/// Copies `what` through `f`. A point that `stays` is shared. A mirror `flips`
/// which way an arc turns.
fn copy(
    d: &mut Draft,
    what: &Picked,
    f: &dyn Fn(Vec2) -> Vec2,
    stays: &dyn Fn(Vec2) -> bool,
    flips: bool,
) -> Result<Copy, Fault> {
    if d.sketch.entities.len() > 20 * MOST_CURVES {
        return Err(Fault::input("the sketch would have too many curves"));
    }
    let mut out = Copy::default();
    for p in &what.points {
        let at = d.place(p)?;
        let new = if stays(at) {
            p.clone()
        } else {
            d.add_point(f(at))
        };
        out.points.insert(p.clone(), new);
    }
    for id in &what.curves {
        let e = d.own(id)?.clone();
        let to = |p: &String| out.points[p].clone();
        let g = match &e.geometry {
            Geometry::Line { start, end } => Geometry::Line {
                start: to(start),
                end: to(end),
            },
            Geometry::Circle { center, radius } => Geometry::Circle {
                center: to(center),
                radius: *radius,
            },
            Geometry::Arc { center, start, end } => {
                let (start, end) = if flips { (end, start) } else { (start, end) };
                Geometry::Arc {
                    center: to(center),
                    start: to(start),
                    end: to(end),
                }
            }
            Geometry::Ellipse {
                center,
                major,
                minor_radius,
            } => Geometry::Ellipse {
                center: to(center),
                major: to(major),
                minor_radius: *minor_radius,
            },
            Geometry::Spline { through, closed } => Geometry::Spline {
                through: through.iter().map(to).collect(),
                closed: *closed,
            },
            _ => continue,
        };
        let new = d.add(g, e.construction);
        match e.geometry {
            Geometry::Circle { .. } => d.rule("equal", &[id, &new]),
            Geometry::Ellipse { .. } => same_width(d, id, &new),
            _ => {}
        }
        out.curves.insert(id.clone(), new);
    }
    Ok(out)
}

/// An ellipse's width has no `equal`. Its copy takes the dimension it has.
fn same_width(d: &mut Draft, id: &str, new: &str) {
    let has = (d.sketch.dimensions.iter())
        .find(|x| x.kind == "radius" && !x.is_driven() && x.of == [id])
        .cloned();
    let Some(mut x) = has else {
        d.notes.push(format!(
            "`{new}` is as wide as `{id}` only now: give both a dimension"
        ));
        return;
    };
    let v = d.sizes.get(&x.id).copied();
    x.id = d.take_id("dimensions", "radius");
    x.name = String::new();
    x.of = vec![new.to_owned()];
    if let Some(v) = v {
        d.sizes.insert(x.id.clone(), v);
    }
    d.sketch.dimensions.push(x);
}

/// Where a line of the sketch or one of its axes runs.
fn direction(d: &Draft, line: &str) -> Result<(Vec2, Vec2), Fault> {
    let (a, b) = match line {
        X_AXIS => (Vec2::ZERO, Vec2::X),
        Y_AXIS => (Vec2::ZERO, Vec2::Y),
        _ => match d.shape(line) {
            Some(solidcraft_sketch::Shape::Line { a, b }) => (a, b),
            _ => return Err(Fault::input(format!("`{line}` is no line of the sketch"))),
        },
    };
    let u = (b - a).normalized();
    let u = u.ok_or_else(|| Fault::input(format!("`{line}` has no length")))?;
    Ok((a, u))
}

/// Copies `of` to the other side of `line`.
pub(super) fn mirror(d: &mut Draft, of: &[String], line: &str) -> Result<(), Fault> {
    let (a, u) = direction(d, line)?;
    let of: Vec<String> = of.iter().filter(|id| *id != line).cloned().collect();
    let what = picked(d, &of)?;
    let on_line = |q: Vec2| u.cross(q - a).abs() < ONE;
    let other = |q: Vec2| {
        let foot = a + u * (q - a).dot(u);
        foot * 2.0 - q
    };
    let made = copy(d, &what, &other, &on_line, true)?;
    let ends = d.ends(line);
    let mut held: Vec<String> = Vec::new();
    for p in &what.points {
        let q = &made.points[p];
        if p == q {
            // It is on both sides as long as it stays on the line.
            if p != ORIGIN && !ends.as_ref().is_some_and(|e| e.contains(p)) {
                d.rule("coincident", &[p, line]);
            }
        } else if let Some(n) = arc_gives(d, &what, &held, p) {
            let l = d.add_line(p, q, true);
            if n.dot(u).abs() <= HALFWAY {
                d.rule("perpendicular", &[&l, line]);
            } else {
                let middle = d.add_point((d.place(p)? + d.place(q)?) * 0.5);
                d.rule("midpoint", &[&middle, &l]);
                d.rule("coincident", &[&middle, line]);
            }
        } else {
            d.rule("symmetric", &[p, q, line]);
        }
        held.push(p.clone());
    }
    Ok(())
}

/// An arc holds the last of its three points on a circle, or its middle between
/// its ends: a copy of that point needs one constraint and not two. The
/// direction in which the arc holds `p` when the others are `held`.
fn arc_gives(d: &Draft, what: &Picked, held: &[String], p: &String) -> Option<Vec2> {
    what.curves.iter().find_map(|c| {
        let Geometry::Arc { center, start, end } = &d.sketch.entity(c)?.geometry else {
            return None;
        };
        let others = [center, start, end];
        if !others.contains(&p) || others.iter().any(|o| *o != p && !held.contains(o)) {
            return None;
        }
        let across = if p == center {
            d.at(end)? - d.at(start)?
        } else {
            d.at(p)? - d.at(center)?
        };
        across.normalized()
    })
}

fn counted(count: u32) -> Result<u32, Fault> {
    if (1..=MOST_COPIES).contains(&count) {
        Ok(count)
    } else {
        let what = format!("a pattern has 1 to {MOST_COPIES} copies, not {count}");
        Err(Fault::input(what))
    }
}

fn room(what: &Picked, copies: u32) -> Result<(), Fault> {
    if copies < 2 {
        return Err(Fault::input("a pattern needs a second copy"));
    }
    if what.curves.len().max(1) * copies as usize > MOST_CURVES {
        let most = format!("a pattern makes {MOST_CURVES} curves at most");
        return Err(Fault::input(most));
    }
    Ok(())
}

/// One direction of a row pattern while it is drawn.
struct Way<'a> {
    row: &'a PatternRow,
    /// From one copy to the next.
    by: Vec2,
    /// The line from the first copy to the second.
    first: Option<String>,
}

impl<'a> Way<'a> {
    fn new(d: &Draft, row: &'a PatternRow) -> Result<Way<'a>, Fault> {
        let (_, u) = direction(d, &row.line)?;
        let by = row.spacing.is;
        if !(by.is_finite() && by > ONE) {
            return Err(Fault::input(format!(
                "a spacing is more than zero, not {by}"
            )));
        }
        Ok(Way {
            row,
            by: u * if row.reversed { -by } else { by },
            first: None,
        })
    }

    /// The line from the point `p` of one copy to the same of the next.
    fn step(&mut self, d: &mut Draft, p: &str, q: &str) -> Result<String, Fault> {
        let l = d.add_line(p, q, true);
        match self.row.line.as_str() {
            X_AXIS => d.rule("horizontal", &[&l]),
            Y_AXIS => d.rule("vertical", &[&l]),
            line => d.rule("parallel", &[&l, line]),
        }
        match &self.first {
            Some(first) => d.rule("equal", &[&l, first]),
            None => {
                d.size("length", &[&l], &self.row.spacing)?;
                self.first = Some(l.clone());
            }
        }
        Ok(l)
    }
}

/// Copies `of` in a row, and that row again across it.
pub(super) fn linear(
    d: &mut Draft,
    of: &[String],
    along: &PatternRow,
    across: Option<&PatternRow>,
) -> Result<(), Fault> {
    let what = picked(d, of)?;
    let columns = counted(along.count)?;
    let rows = across.map_or(Ok(1), |r| counted(r.count))?;
    room(&what, columns * rows)?;
    let mut ways = vec![Way::new(d, along)?];
    if let Some(r) = across {
        ways.push(Way::new(d, r)?);
        if ways[0].by.cross(ways[1].by).abs() < 1e-6 * ways[0].by.len() * ways[1].by.len() {
            return Err(Fault::input("the two directions of the pattern are one"));
        }
    }
    let first = Copy {
        points: what.points.iter().map(|p| (p.clone(), p.clone())).collect(),
        curves: what.curves.iter().map(|c| (c.clone(), c.clone())).collect(),
    };
    let mut row = vec![first];
    for i in 1..columns {
        let by = ways[0].by * f64::from(i);
        let new = copy(d, &what, &|p| p + by, &|_| false, false)?;
        carried(d, &what, &row[row.len() - 1], &new, &mut ways[0])?;
        row.push(new);
    }
    for j in 1..rows {
        for (i, before) in (0..columns).zip(&mut row) {
            let by = ways[0].by * f64::from(i) + ways[1].by * f64::from(j);
            let new = copy(d, &what, &|p| p + by, &|_| false, false)?;
            carried(d, &what, before, &new, &mut ways[1])?;
            *before = new;
        }
    }
    Ok(())
}

/// Holds the copy `new` one step from the copy `before`.
fn carried(
    d: &mut Draft,
    what: &Picked,
    before: &Copy,
    new: &Copy,
    way: &mut Way<'_>,
) -> Result<(), Fault> {
    let start = leader(d, what, None)?;
    let step = way.step(d, &before.points[&start], &new.points[&start])?;
    let mut held = vec![start];
    while let Some((p, line)) = next_line(d, what, &held).or_else(|| loose(what, &held)) {
        let ([a, b], new, old) = match &line {
            Some(l) => {
                let ends = d.ends(l).unwrap_or_else(|| [p.clone(), p.clone()]);
                (ends, new.curves[l].clone(), before.curves[l].clone())
            }
            None => {
                let l = d.add_line(&before.points[&p], &new.points[&p], true);
                let ends = [before.points[&p].clone(), new.points[&p].clone()];
                (ends, l, step.clone())
            }
        };
        let along = (d.place(&b)? - d.place(&a)?).normalized();
        let given = arc_gives(d, what, &held, &p).zip(along);
        // Which of the two the arc says already.
        let has = given.map(|(n, u)| n.dot(u).abs() < HALFWAY);
        if has != Some(true) {
            d.rule("parallel", &[&new, &old]);
        }
        if has != Some(false) {
            d.rule("equal", &[&new, &old]);
        }
        held.push(p);
    }
    Ok(())
}

/// The point a copy is placed by: the middle of something round, else the first,
/// but never the one at `not`.
fn leader(d: &Draft, what: &Picked, not: Option<Vec2>) -> Result<String, Fault> {
    let free = |p: &&String| not.is_none_or(|c| d.at(p).is_some_and(|q| q.dist(c) > ONE));
    let round = what
        .curves
        .iter()
        .filter_map(|c| match &d.sketch.entity(c)?.geometry {
            Geometry::Circle { center, .. } => Some(center),
            _ => None,
        });
    (round.chain(&what.points).find(free).cloned())
        .ok_or_else(|| Fault::input("there is nothing to copy away from that point"))
}

/// A line of what is copied from a point that is `held` to one that is not.
fn next_line(d: &Draft, what: &Picked, held: &[String]) -> Option<(String, Option<String>)> {
    what.curves.iter().filter(|c| d.is_line(c)).find_map(|c| {
        let [a, b] = d.ends(c)?;
        let p = match (held.contains(&a), held.contains(&b)) {
            (true, false) => b,
            (false, true) => a,
            _ => return None,
        };
        Some((p, Some(c.clone())))
    })
}

fn loose(what: &Picked, held: &[String]) -> Option<(String, Option<String>)> {
    let p = what.points.iter().find(|p| !held.contains(p))?;
    Some((p.clone(), None))
}

/// Copies `of` around the point `center`.
pub(super) fn circular(
    d: &mut Draft,
    of: &[String],
    center: &str,
    count: u32,
    step: &Size,
    clockwise: bool,
) -> Result<(), Fault> {
    let what = picked(d, of)?;
    let count = counted(count)?;
    room(&what, count)?;
    if !(step.is.is_finite() && step.is > 1e-6 && step.is <= 180.0) {
        return Err(Fault::input(format!(
            "from one copy to the next is more than 0 and at most 180 deg, not {}",
            step.is
        )));
    }
    if step.is * f64::from(count - 1) > 360.0 - 1e-6 {
        return Err(Fault::input("the last copies would lie on the first"));
    }
    let c = d.place(center)?;
    let start = leader(d, &what, Some(c))?;
    let mut spokes = Spokes {
        center: center.to_owned(),
        c,
        step,
        clockwise,
        first: BTreeMap::new(),
        last: BTreeMap::new(),
        braces: BTreeMap::new(),
    };
    for i in 1..count {
        let turn = step.is * f64::from(i) * if clockwise { -1.0 } else { 1.0 };
        let turned = |p: Vec2| {
            let q = crate::vector::turned([p.x - c.x, p.y - c.y, 0.0], crate::vector::Z, turn);
            Vec2::new(c.x + q[0], c.y + q[1])
        };
        let new = copy(d, &what, &turned, &|p| p.dist(c) < ONE, false)?;
        // What lies on the middle is there for every copy.
        let mut held: Vec<String> = (what.points.iter())
            .filter(|p| new.points[*p] == **p)
            .cloned()
            .collect();
        for p in held.iter().filter(|p| *p != center) {
            d.rule("coincident", &[p, center]);
        }
        let mut next = Some(start.clone());
        while let Some(p) = next.take() {
            if (step.is - 180.0).abs() < 1e-9 {
                spokes.across(d, &what, &held, &p, &new)?;
            } else {
                spokes.turn(d, &what, &held, &p, &new)?;
            }
            held.push(p);
            next = what.points.iter().find(|p| !held.contains(p)).cloned();
        }
    }
    Ok(())
}

/// The construction lines that hold the copies around a point.
struct Spokes<'a> {
    center: String,
    c: Vec2,
    step: &'a Size,
    clockwise: bool,
    /// From the middle to each point of what is copied, and of the last copy
    /// that has an angle.
    first: BTreeMap<String, String>,
    last: BTreeMap<String, String>,
    /// Between two points of what is copied.
    braces: BTreeMap<(String, String), String>,
}

impl Spokes<'_> {
    fn first(&mut self, d: &mut Draft, p: &str) -> String {
        let new = || d.add_line(&self.center, p, true);
        self.first.entry(p.to_owned()).or_insert_with(new).clone()
    }

    /// Holds the copy of `p` on the other side of the middle.
    fn across(
        &mut self,
        d: &mut Draft,
        what: &Picked,
        held: &[String],
        p: &String,
        new: &Copy,
    ) -> Result<(), Fault> {
        let q = &new.points[p];
        let along = (d.place(p)? - self.c).normalized();
        match arc_gives(d, what, held, p).zip(along) {
            Some((n, u)) if n.dot(u).abs() < HALFWAY => {
                let first = self.first(d, p);
                let to = d.add_line(&self.center, q, true);
                d.rule("equal", &[&to, &first]);
            }
            Some(_) => {
                let l = d.add_line(p, q, true);
                d.rule("coincident", &[&self.center, &l]);
            }
            None => {
                let l = d.add_line(p, q, true);
                d.rule("midpoint", &[&self.center, &l]);
            }
        }
        Ok(())
    }

    /// Holds the copy of `p` a step further around.
    fn turn(
        &mut self,
        d: &mut Draft,
        what: &Picked,
        held: &[String],
        p: &String,
        new: &Copy,
    ) -> Result<(), Fault> {
        let q = &new.points[p];
        let (at, c) = (d.place(p)?, self.c);
        let given = arc_gives(d, what, held, p);
        let places = |from: Vec2, n: Vec2| (at - from).cross(n).abs() > 0.5 * at.dist(from);
        let round = given.is_none_or(|n| places(c, n));
        let mut spoke = None;
        if round {
            let first = self.first(d, p);
            let to = d.add_line(&self.center, q, true);
            d.rule("equal", &[&to, &first]);
            if given.is_some() {
                return Ok(());
            }
            spoke = Some(to);
        }
        // From a point that is held, when that says something else.
        let good = |o: &&String| {
            let Some(o) = d.at(o).filter(|o| o.dist(c) > ONE) else {
                return false;
            };
            match given {
                Some(n) => places(o, n),
                None => (o - at).cross(c - at).abs() > APART * o.dist(at) * c.dist(at),
            }
        };
        let line = |o: &String| {
            let joins = |l: &&String| {
                d.is_line(l) && d.ends(l).is_some_and(|e| e.contains(o) && e.contains(p))
            };
            what.curves.iter().find(joins).cloned()
        };
        let all: Vec<&String> = held.iter().filter(good).collect();
        let drawn = all.iter().find(|o| line(o).is_some());
        if let Some(o) = drawn.or(all.first()).map(|o| (*o).clone()) {
            let (own, copy) = if let Some(l) = line(&o) {
                (l.clone(), new.curves[&l].clone())
            } else {
                let brace = || d.add_line(&o, p, true);
                let between = (o.clone(), p.clone());
                let own = self.braces.entry(between).or_insert_with(brace).clone();
                (own, d.add_line(&new.points[&o], q, true))
            };
            d.rule("equal", &[&copy, &own]);
            return Ok(());
        }
        let first = self.first(d, p);
        let to = spoke.unwrap_or_else(|| d.add_line(&self.center, q, true));
        let last = self.last.insert(p.clone(), to.clone()).unwrap_or(first);
        let of: [&str; 2] = if self.clockwise {
            [&to, &last]
        } else {
            [&last, &to]
        };
        d.size("angle", &of, self.step)
    }
}
