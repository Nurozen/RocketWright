//! Rounds and chamfers of a sketch's corners.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs

use std::f64::consts::{PI, TAU};

use rw_part::document::draw::Size;
use rw_part::document::sketch::{Geometry, ORIGIN};
use solidcraft_kernel::api::Vec2;
use solidcraft_sketch::{Shape, intersections};

use super::{Draft, ONE, on};
use crate::fault::Fault;
use crate::sketch::P2;
use crate::vector::{Flat, vec2};

/// A corner two curves make.
struct Corner {
    /// The point both end on.
    point: String,
    at: Vec2,
    /// The other end of each.
    far: [Vec2; 2],
}

/// The corner of the curves `of`, the one nearer `near` when there are two.
fn corner(d: &mut Draft, of: [&str; 2], near: Option<P2>) -> Result<Corner, Fault> {
    if of[0] == of[1] {
        return Err(Fault::input("a corner needs two curves"));
    }
    let mut ends = Vec::new();
    for id in of {
        d.own(id)?;
        let e = d
            .ends(id)
            .ok_or_else(|| Fault::input(format!("`{id}` is no line or arc: it makes no corner")))?;
        ends.push(e);
    }
    let mut met = Vec::new();
    for a in &ends[0] {
        for b in &ends[1] {
            let (p, q) = (d.place(a)?, d.place(b)?);
            if p.dist(q) < ONE {
                met.push((a.clone(), b.clone(), p));
            }
        }
    }
    let near = near.map(vec2);
    if met.len() > 1 && near.is_none() {
        let what = format!("`{}` and `{}` meet at both ends: say which", of[0], of[1]);
        return Err(Fault::input(what));
    }
    let away = |p: Vec2| near.map_or(0.0, |n| n.dist(p));
    let Some((a, b, at)) = (met.into_iter()).min_by(|x, y| away(x.2).total_cmp(&away(y.2))) else {
        return Err(Fault::input(format!(
            "`{}` and `{}` do not meet: trim or extend them to a corner first",
            of[0], of[1]
        )));
    };
    let far = [(0, &a), (1, &b)].map(|(i, p)| {
        let other = ends[i].iter().find(|e| *e != p);
        other.and_then(|o| d.at(o)).unwrap_or(at)
    });
    let point = d.weld(&a, &b);
    Ok(Corner { point, at, far })
}

impl Draft {
    /// Makes the points `a` and `b`, which lie on one another, one point.
    fn weld(&mut self, a: &str, b: &str) -> String {
        // One that is not of the sketch's own making stays.
        let (keep, go) = if b == ORIGIN || self.sketch.entity(b).is_none() {
            (b, a)
        } else {
            (a, b)
        };
        if keep == go {
            return keep.to_owned();
        }
        let swap = |p: &mut String| {
            if p == go {
                keep.clone_into(p);
            }
        };
        for e in &mut self.sketch.entities {
            match &mut e.geometry {
                Geometry::Point { .. } | Geometry::Projected { .. } => {}
                Geometry::Line { start, end } => [start, end].into_iter().for_each(swap),
                Geometry::Circle { center, .. } => swap(center),
                Geometry::Arc { center, start, end } => {
                    [center, start, end].into_iter().for_each(swap);
                }
                Geometry::Ellipse { center, major, .. } => {
                    [center, major].into_iter().for_each(swap);
                }
                Geometry::Spline { through, .. } => through.iter_mut().for_each(swap),
                Geometry::Text { at, .. } => swap(at),
            }
        }
        let rules = self.sketch.constraints.iter_mut().map(|c| &mut c.of);
        let sizes = self.sketch.dimensions.iter_mut().map(|x| &mut x.of);
        for of in rules.chain(sizes) {
            of.iter_mut().for_each(swap);
        }
        (self.sketch.constraints).retain(|c| !matches!(c.of.as_slice(), [a, b, ..] if a == b));
        self.forget(go);
        keep.to_owned()
    }

    /// An equal length and a middle describe the whole side, not what the corner
    /// leaves of it: a construction line from corner to corner keeps them.
    fn keep_side(&mut self, line: &str) {
        let of_side = |kind: &str, of: &[String]| match kind {
            "equal" => of.iter().any(|o| o == line),
            "midpoint" => of[1] == line,
            _ => false,
        };
        let any = |c: &rw_part::document::sketch::Constraint| of_side(c.kind, &c.of);
        let Some([a, b]) = self.ends(line).filter(|_| self.is_line(line)) else {
            return;
        };
        if !self.sketch.constraints.iter().any(any) {
            return;
        }
        let side = self.add_line(&a, &b, true);
        for c in &mut self.sketch.constraints {
            if of_side(c.kind, &c.of) {
                for o in &mut c.of {
                    if o == line {
                        o.clone_from(&side);
                    }
                }
            }
        }
    }

    /// Lets go of a corner's point, or keeps it where the two sides would still
    /// meet when anything is measured to it or held on it.
    fn keep_corner(&mut self, c: &Corner, of: [&str; 2], always: bool) {
        let p = &c.point;
        for x in &mut self.sketch.dimensions {
            if x.kind != "length" || !of.contains(&x.of[0].as_str()) {
                continue;
            }
            let line = self.sketch.entities.iter().find(|e| e.id == x.of[0]);
            let Some(Geometry::Line { start, end }) = line.map(|e| &e.geometry) else {
                continue;
            };
            // The new end is the one the corner was at.
            let near = |q: &String| {
                let at = self.sketch.entities.iter().find(|e| e.id == *q);
                match at.map(|e| &e.geometry) {
                    Some(Geometry::Point { at }) => vec2(*at).dist(c.at),
                    _ => f64::INFINITY,
                }
            };
            let other = if near(start) < near(end) { end } else { start };
            x.kind = "distance";
            x.along = "shortest";
            x.of = vec![p.clone(), other.clone()];
        }
        let rules = self.sketch.constraints.iter().map(|c| &c.of);
        let sizes = self.sketch.dimensions.iter().map(|x| &x.of);
        let named = rules.chain(sizes).any(|of| of.contains(p));
        let foreign = self.sketch.entity(p).is_none();
        if !(always || named || foreign || !self.users(p).is_empty()) {
            self.forget(p);
            return;
        }
        for id in of {
            self.rule("coincident", &[p, id]);
        }
    }

    /// Between two construction lines the new curve is one too: it would else be
    /// an outline where the sketch has none.
    fn only_guides(&self, of: [&str; 2]) -> bool {
        (of.iter()).all(|id| self.sketch.entity(id).is_some_and(|e| e.construction))
    }

    /// Puts a new curve into the shape both `of` belong to.
    fn join_shape(&mut self, of: [&str; 2], new: &str) {
        for s in &mut self.sketch.shapes {
            if of.iter().all(|o| s.members.iter().any(|m| m == o)) {
                s.members.push(new.to_owned());
            }
        }
    }
}

/// Rounds the corner of two lines or arcs.
pub(super) fn fillet(
    d: &mut Draft,
    of: [&str; 2],
    near: Option<P2>,
    radius: &Size,
) -> Result<(), Fault> {
    let r = positive(radius)?;
    let c = corner(d, of, near)?;
    let shapes = of.map(|id| d.shape(id));
    let [Some(sa), Some(sb)] = shapes else {
        return Err(Fault::input("only lines and arcs make a corner"));
    };
    let (mut smooth, mut short) = (false, false);
    let mut best: Option<(f64, Vec2, [Vec2; 2])> = None;
    for a in beside(&sa, r) {
        for b in beside(&sb, r) {
            for middle in intersections(&a, &b) {
                let t = [sa.project(middle), sb.project(middle)];
                if on(&sa, t[0]).is_none() || on(&sb, t[1]).is_none() {
                    continue;
                }
                if t.iter().any(|t| t.dist(c.at) < ONE) {
                    smooth = true;
                    continue;
                }
                // Nothing would be left of that side.
                if (0..2).any(|i| t[i].dist(c.far[i]) < ONE) {
                    short = true;
                    continue;
                }
                let away = t[0].dist(c.at) + t[1].dist(c.at);
                if best.is_none_or(|b| away < b.0) {
                    best = Some((away, middle, t));
                }
            }
        }
    }
    let Some((_, middle, t)) = best else {
        return Err(Fault::input(if smooth && !short {
            "the curves go smoothly into each other there: there is no corner to round".into()
        } else {
            match (sa, sb) {
                (Shape::Line { .. }, Shape::Line { .. }) => {
                    let half = angle(&c) / 2.0;
                    let least = c.far[0].dist(c.at).min(c.far[1].dist(c.at));
                    let most = least * half.tan();
                    format!("the corner has no room for a radius of {r} mm: less than {most:.4} mm")
                }
                _ => format!("the corner has no room for a radius of {r} mm"),
            }
        }));
    };
    let ends = cut_back(d, &c, of, t);
    let center = d.add_point(middle);
    let left = (t[0] - middle).cross(t[1] - middle) > 0.0;
    let (start, end) = if left { (0, 1) } else { (1, 0) };
    let arc = d.add(
        Geometry::Arc {
            center,
            start: ends[start].clone(),
            end: ends[end].clone(),
        },
        d.only_guides(of),
    );
    for id in of {
        d.rule("tangent", &[id, &arc]);
    }
    d.keep_corner(&c, of, false);
    d.size("radius", &[&arc], radius)?;
    d.join_shape(of, &arc);
    Ok(())
}

/// Cuts the corner of two lines off, `distance` along the first and `second`, or
/// as much, along the other.
pub(super) fn chamfer(
    d: &mut Draft,
    of: [&str; 2],
    near: Option<P2>,
    distance: &Size,
    second: Option<&Size>,
) -> Result<(), Fault> {
    let sizes = [distance, second.unwrap_or(distance)];
    let away = [positive(sizes[0])?, positive(sizes[1])?];
    if let Some(id) = of.iter().find(|id| !d.is_line(id)) {
        return Err(Fault::input(format!(
            "`{id}` is no line: a chamfer is between two lines"
        )));
    }
    let c = corner(d, of, near)?;
    let turn = angle(&c);
    if !(2e-6..=PI - 2e-9).contains(&turn) {
        return Err(Fault::input(
            "the lines run the same way: they make no corner",
        ));
    }
    let mut t = [c.at; 2];
    for i in 0..2 {
        let side = c.far[i] - c.at;
        if away[i] > side.len() - ONE {
            return Err(Fault::input(format!(
                "`{}` is only {:.4} mm long there: it has no room for {} mm",
                of[i],
                side.len(),
                away[i]
            )));
        }
        t[i] = c.at + side * (away[i] / side.len());
    }
    let ends = cut_back(d, &c, of, t);
    let line = d.add_line(&ends[0], &ends[1], d.only_guides(of));
    d.keep_corner(&c, of, true);
    for i in 0..2 {
        d.size("distance", &[&c.point, &ends[i]], sizes[i])?;
    }
    d.join_shape(of, &line);
    Ok(())
}

/// Lets the two curves end at `t` instead of the corner; the new ends.
fn cut_back(d: &mut Draft, c: &Corner, of: [&str; 2], t: [Vec2; 2]) -> [String; 2] {
    for id in of {
        d.keep_side(id);
    }
    [0, 1].map(|i| {
        let p = d.add_point(t[i]);
        d.end_on(of[i], &c.point, &p);
        p
    })
}

/// The angle between the two sides, 0 to pi.
fn angle(c: &Corner) -> f64 {
    let [u, v] = c.far.map(|f| f - c.at);
    u.cross(v).atan2(u.dot(v)).abs()
}

fn positive(s: &Size) -> Result<f64, Fault> {
    if s.is.is_finite() && s.is > ONE {
        Ok(s.is)
    } else {
        Err(Fault::input(format!(
            "a size is more than zero, not {}",
            s.is
        )))
    }
}

/// The line or circle of `sh` moved aside by `r`, both ways.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs:round_corner
fn beside(sh: &Shape, r: f64) -> Vec<Shape> {
    match *sh {
        Shape::Line { a, b } => {
            let Some(u) = (b - a).normalized() else {
                return Vec::new();
            };
            let moved = |k: f64| Shape::Line {
                a: a + u.perp() * k,
                b: b + u.perp() * k,
            };
            vec![moved(r), moved(-r)]
        }
        Shape::Round { c, r: own, .. } => {
            let round = |r: f64| Shape::Round {
                c,
                r,
                start: 0.0,
                sweep: TAU,
            };
            let mut out = vec![round(own + r)];
            if own - r > ONE {
                out.push(round(own - r));
            }
            out
        }
    }
}
