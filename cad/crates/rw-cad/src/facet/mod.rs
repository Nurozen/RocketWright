//! A body as triangles, for files people print from and for the screen.
//!
//! The kernel meshes a cylinder in cells about as long as they are wide, and
//! halves the knots of its own spline for a circle, so a plain bore becomes tens
//! of thousands of triangles and a round hole gets facets of two sizes. No
//! setting of it changes either. Here the faces whose surface is known by a few
//! numbers are cut from that surface and the face's outline: the edges are
//! divided first, once for the two faces that share each, so the result closes;
//! then each face is filled from the corners of its outline, with more inside
//! only where the surface is curved both ways. A spline is cut the same way, in
//! coordinates that count its facets; one that cannot be keeps the kernel's
//! triangles and so do the edges round it.

pub mod fill;
mod near;
pub mod net;
pub mod surface;

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use fill::P2;
use surface::{Steps, Surface};

use crate::vector::{V3, add, cross, dist, dot, foot, len, scale, sub, unit};

/// What an edge runs along.
#[derive(Clone, Copy, Debug)]
pub enum Curve {
    Line,
    /// `span` radians counter-clockwise about `axis`.
    Circle {
        center: V3,
        axis: V3,
        span: f64,
    },
    Other,
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub curve: Curve,
    /// From the start to the end, much closer to the curve than the tolerance;
    /// beside a face with triangles of its own, its corners there.
    pub points: Vec<V3>,
    /// The body's corners at the two ends.
    pub ends: [usize; 2],
    pub faces: [usize; 2],
}

/// A face and what is already known of its triangles.
#[derive(Clone, Debug)]
pub enum Face {
    /// `outward`: the surface's normal points out of the body. `tip`: which of
    /// the surface's tips the face reaches.
    Known {
        surface: Surface,
        outward: bool,
        tip: Option<usize>,
    },
    /// The kernel's: its triangles by their corners, and the normals there.
    Given {
        points: Vec<V3>,
        normals: Vec<V3>,
        triangles: Vec<[usize; 3]>,
    },
}

/// A closed body, each edge between two different faces: the seam of a round
/// face is no edge.
#[derive(Clone, Debug, Default)]
pub struct Solid {
    pub vertices: Vec<V3>,
    pub edges: Vec<Edge>,
    pub faces: Vec<Face>,
}

/// The triangles of one body, corners shared by all of its faces.
#[derive(Clone, Debug, Default)]
pub struct Facets {
    pub points: Vec<V3>,
    /// For each face its triangles, counter-clockwise from outside.
    pub faces: Vec<Vec<[usize; 3]>>,
    /// For each face the normals at the corners it uses.
    pub normals: Vec<BTreeMap<usize, V3>>,
    /// For each edge its corners from the start to the end.
    pub edges: Vec<Vec<usize>>,
    /// About how much more than the body they hold: on faces with corners
    /// inside, and on the rest.
    pub over: [f64; 2],
}

/// What is under all the triangles, more than 0 when they face out.
pub fn volume(points: &[V3], faces: &[Vec<[usize; 3]>]) -> f64 {
    let six = faces.iter().flatten().map(|t| {
        let [a, b, c] = t.map(|i| points[i]);
        dot(a, cross(b, c))
    });
    six.sum::<f64>() / 6.0
}

impl Facets {
    pub fn volume(&self) -> f64 {
        volume(&self.points, &self.faces)
    }

    /// Whether every side of a triangle is that of one other, the other way
    /// round.
    pub fn closed(&self) -> bool {
        let mut open: BTreeMap<[usize; 2], i32> = BTreeMap::new();
        for [a, b, c] in self.faces.iter().flatten() {
            for [p, q] in [[a, b], [b, c], [c, a]] {
                let (way, n) = if p < q { ([*p, *q], 1) } else { ([*q, *p], -1) };
                let seen = open.entry(way).or_insert(0);
                // Two of one way make a side that four triangles meet in.
                if *seen == n || (*seen == 2) {
                    return false;
                }
                *seen = if *seen == 0 { n } else { 2 };
            }
        }
        open.values().all(|n| *n == 2)
    }
}

/// The tolerances a body is cut with, one try after another, until its volume
/// is right.
#[derive(Clone, Debug)]
pub struct Pace {
    most: f64,
    /// For [`facets`]: its `chord` and its `fine`.
    next: [f64; 2],
    left: usize,
}

impl Pace {
    /// `most` is the part of the volume that may be wrong.
    pub fn new(chord: f64, most: f64) -> Pace {
        Pace {
            most,
            next: [chord; 2],
            left: 10,
        }
    }

    /// What to try now; `None` when the last was right or nothing helps.
    pub fn next(&mut self) -> Option<[f64; 2]> {
        self.left = self.left.checked_sub(1)?;
        Some(self.next)
    }

    /// How the last try went, and the volume it should have held.
    pub fn found(&mut self, facets: Option<&Facets>, exact: f64) {
        let Some(facets) = facets else {
            self.next = self.next.map(|c| c / 2.0);
            return;
        };
        if (facets.volume() / exact - 1.0).abs() <= self.most {
            self.left = 0;
            return;
        }
        // What is wrong shrinks with the tolerance; the faces that make most of
        // it take a finer one.
        let wrong = facets.over.map(|v| (v / exact).abs());
        let worst = usize::from(wrong[1] >= wrong[0]);
        let room = 0.95 * self.most - wrong[1 - worst];
        self.next[worst] *= (room / wrong[worst]).clamp(0.1, 0.9);
        self.next[1] = self.next[1].min(self.next[0]);
    }
}

/// How many corners inside faces a body may still get. To count them keeps the
/// answer the same on every machine, which a clock would not.
#[derive(Clone, Debug)]
pub struct Work {
    /// In this try, and in all of them.
    once: usize,
    all: usize,
    too_much: bool,
}

impl Work {
    /// A spring of 30 turns, or a ball 200 mm wide, takes about 30,000 at 0.02 mm.
    const ONCE: usize = 60_000;
    const ALL: usize = 4 * Work::ONCE;

    pub fn new() -> Work {
        Work {
            once: Work::ONCE,
            all: Work::ALL,
            too_much: false,
        }
    }

    /// Whether the last try had to stop for it.
    pub fn too_much(&self) -> bool {
        self.too_much
    }

    fn begin(&mut self) {
        (self.once, self.too_much) = (Work::ONCE, false);
    }

    fn take(&mut self, corners: usize) -> Option<()> {
        let left = self.once.min(self.all).checked_sub(corners);
        self.too_much = left.is_none();
        left?;
        self.once -= corners;
        self.all -= corners;
        Some(())
    }
}

/// How finely a face divides its outline, worked out once.
struct Known<'a> {
    surface: &'a Surface,
    steps: Steps,
}

/// Cuts `solid` into triangles no farther than `chord` from it. Its walls that
/// are straight one way are cut as finely as `fine` asks: the corners of a
/// round pin all lie on it, so its triangles hold less than it does, and to hold
/// enough they have to be closer than the tolerance alone asks for. A face with
/// corners inside does without, because those can be moved.
///
/// `None` when a face cannot be filled: two edges nearer to each other than the
/// tolerance can cross once they are straight pieces, and then a finer one may
/// do; or when it is more `work` than there may be.
pub fn facets(solid: &Solid, chord: f64, fine: f64, work: &mut Work) -> Option<Facets> {
    work.begin();
    let known: Vec<Option<Known<'_>>> = (solid.faces.iter().enumerate())
        .map(|(f, face)| match face {
            Face::Known { surface, .. } => {
                let far = farthest(solid, f, surface);
                let mut steps = Steps::new(surface, chord, far);
                if !steps.inside {
                    steps = Steps::new(surface, fine, far);
                }
                Some(Known { surface, steps })
            }
            Face::Given { .. } => None,
        })
        .collect();
    let mut out = Facets {
        points: solid.vertices.clone(),
        ..Facets::default()
    };
    let cut = |e: &Edge, least: usize| {
        let beside = e.faces.map(|f| known.get(f)?.as_ref());
        match beside {
            [Some(a), Some(b)] => {
                let inside = a.steps.inside || b.steps.inside;
                divide(e, &[a, b], if inside { chord } else { fine }, least)
            }
            _ => Some(e.points.get(1..e.points.len().checked_sub(1)?)?.to_vec()),
        }
    };
    let mut inner = Vec::with_capacity(solid.edges.len());
    for e in &solid.edges {
        inner.push(cut(e, 1)?);
    }
    // Two rims of one round wall get as many corners each, or its facets would
    // be of two widths. A rim can be that of two walls.
    for _ in 0..8 {
        let mut same = true;
        for f in 0..solid.faces.len() {
            let wall = known.get(f)?.as_ref().map(|k| k.surface);
            if !matches!(wall, Some(Surface::Cylinder(..) | Surface::Cone(..))) {
                continue;
            }
            let rim = |e: &&Edge| {
                let round = matches!(e.curve, Curve::Circle { .. }) && e.ends[0] == e.ends[1];
                round && e.faces.contains(&f)
            };
            let rims = || solid.edges.iter().enumerate().filter(|(_, e)| rim(e));
            let most = rims().map(|(i, _)| inner[i].len()).max().unwrap_or(0);
            let fewer: Vec<usize> = (rims().map(|(i, _)| i))
                .filter(|i| inner[*i].len() < most)
                .collect();
            for i in fewer {
                inner[i] = cut(&solid.edges[i], most + 1)?;
                same = false;
            }
        }
        if same {
            break;
        }
    }
    for (e, inner) in solid.edges.iter().zip(inner) {
        let first = out.points.len();
        out.points.extend(inner);
        let mut all = vec![e.ends[0]];
        all.extend(first..out.points.len());
        all.push(e.ends[1]);
        out.edges.push(all);
    }
    for (f, face) in solid.faces.iter().enumerate() {
        let edges = || (solid.edges.iter().zip(&out.edges)).filter(|(e, _)| e.faces.contains(&f));
        let (triangles, normals) = match face {
            Face::Known {
                surface,
                outward,
                tip,
            } => {
                let steps = &known.get(f)?.as_ref()?.steps;
                let outline: Vec<&[usize]> = edges().map(|(_, n)| n.as_slice()).collect();
                let mut own = Filler {
                    surface,
                    steps,
                    chord,
                    points: &mut out.points,
                    over: 0.0,
                    normals: BTreeMap::new(),
                    work: &mut *work,
                };
                let mut triangles = own.face(&outline, *tip)?;
                let found = std::mem::take(&mut own.normals);
                let over = if *outward { own.over } else { -own.over };
                out.over[usize::from(!steps.inside)] += over;
                if *outward == surface.mirrored() {
                    triangles.iter_mut().for_each(|t| t.swap(1, 2));
                }
                let side = if *outward { 1.0 } else { -1.0 };
                let used = triangles.iter().flatten();
                let normal = |i: usize| {
                    let found = found.get(&i).copied().flatten();
                    found.unwrap_or_else(|| surface.normal(out.points[i]))
                };
                let normals = used.map(|i| (*i, scale(normal(*i), side)));
                let normals = normals.collect();
                (triangles, normals)
            }
            Face::Given {
                points,
                normals,
                triangles,
            } => {
                let near: Vec<usize> = edges().flat_map(|(_, n)| n.iter().copied()).collect();
                join(points, normals, triangles, &near, &mut out.points)?
            }
        };
        out.faces.push(triangles);
        out.normals.push(normals);
    }
    Some(out)
}

/// The distance from the axis of the farthest point of face `f`'s outline.
fn farthest(solid: &Solid, f: usize, surface: &Surface) -> f64 {
    let Surface::Cone(frame, _) = surface else {
        return 0.0;
    };
    let own = solid.edges.iter().filter(|e| e.faces.contains(&f));
    let points = own.flat_map(|e| &e.points);
    points
        .map(|p| dist(*p, foot(*p, frame.origin, frame.z)))
        .fold(0.0, f64::max)
}

/// The corners an edge gets between its ends, evenly spaced: as few as both
/// faces and the tolerance allow. A circle is cut in `least` pieces or more.
fn divide(e: &Edge, beside: &[&Known<'_>; 2], chord: f64, least: usize) -> Option<Vec<V3>> {
    let (start, end) = (*e.points.first()?, *e.points.last()?);
    let whole = e.ends[0] == e.ends[1];
    let steps = |a: V3, b: V3| {
        let each = beside.map(|k| k.steps.between(k.surface, a, b));
        each.into_iter().fold(0.0, f64::max)
    };
    // From a guess up, until every piece is short enough.
    let settle = |mut n: usize, round: usize, at: &dyn Fn(usize) -> (Vec<V3>, f64)| {
        while n < 100_000 {
            let (inner, most) = at(n);
            if most <= 1.0 + 1e-6 {
                return Some(inner);
            }
            let more = (n as f64 * most.min(4.0)).ceil() as usize;
            n = more.max(n + 1).next_multiple_of(round);
        }
        None
    };
    match e.curve {
        Curve::Line => settle(1, 1, &|n| {
            let on = |k: usize| add(start, scale(sub(end, start), k as f64 / n as f64));
            let all: Vec<V3> = (0..=n).map(on).collect();
            let most = (all.windows(2)).fold(0.0_f64, |m, w| m.max(steps(w[0], w[1])));
            (all[1..n].to_vec(), most)
        }),
        Curve::Circle { center, axis, span } => {
            let r = dist(start, center);
            let round = if whole { 4 } else { 1 };
            let own = (span / surface::span(r, chord) - 1e-9).ceil() as usize;
            let arm = sub(start, center);
            let side = cross(axis, arm);
            let turned = |k: f64| {
                let (sin, cos) = libm::sincos(span * k);
                add(center, add(scale(arm, cos), scale(side, sin)))
            };
            settle(own.max(least).next_multiple_of(round), round, &|n| {
                let inner: Vec<V3> = (1..n).map(|k| turned(k as f64 / n as f64)).collect();
                // Every piece is a copy of the first, but not to its faces.
                let mut most = 0.0_f64;
                let mut from = start;
                for p in inner.iter().chain([&end]) {
                    most = most.max(steps(from, *p));
                    from = *p;
                }
                (inner, most)
            })
        }
        Curve::Other => {
            // Short where a face is round and long where it is flat.
            let long = |w: &[V3]| dist(w[0], w[1]);
            let length: f64 = e.points.windows(2).map(long).sum();
            let each = e.points.windows(2).map(|w| steps(w[0], w[1]));
            let each: Vec<f64> = each.collect();
            let even = 0.05 * each.iter().sum::<f64>().max(1.0) / length;
            let mut along = vec![0.0];
            for (w, n) in e.points.windows(2).zip(each) {
                along.push(along.last()? + n + even * long(w));
            }
            let total = *along.last()?;
            let on_both = |mut p: V3| {
                for _ in 0..40 {
                    let before = p;
                    p = beside.iter().fold(p, |p, k| k.surface.onto(p));
                    if dist(before, p) < 1e-13 {
                        break;
                    }
                }
                p
            };
            let least = if whole { 4 } else { 1 };
            settle(least, 1, &|n| {
                let mut inner = Vec::with_capacity(n);
                let mut most = 0.0_f64;
                let mut from = (0, start);
                for k in 1..=n {
                    let s = total * k as f64 / n as f64;
                    let i = along.partition_point(|a| *a < s).clamp(1, along.len() - 1);
                    let to = if k == n {
                        end
                    } else {
                        let t = (s - along[i - 1]) / (along[i] - along[i - 1]);
                        let (a, b) = (e.points[i - 1], e.points[i]);
                        on_both(add(a, scale(sub(b, a), t)))
                    };
                    most = most.max(steps(from.1, to));
                    for p in &e.points[from.0..i] {
                        // The distance grows with the square of the length.
                        most = most.max((off_segment(*p, from.1, to) / chord).sqrt());
                    }
                    if k < n {
                        inner.push(to);
                    }
                    from = (i, to);
                }
                (inner, most)
            })
        }
    }
}

fn wider(most: f64, off: &f64) -> f64 {
    most.max(off.abs())
}

fn off_segment(p: V3, a: V3, b: V3) -> f64 {
    let d = sub(b, a);
    let l = dot(d, d);
    let t = if l > 0.0 {
        (dot(sub(p, a), d) / l).clamp(0.0, 1.0)
    } else {
        0.0
    };
    dist(p, add(a, scale(d, t)))
}

/// With so many corners inside a face a sweep over all of them is not tried.
const MANY: usize = 5_000;

/// A place in the plane of a face: a corner of the body's, by its number.
type Spot = (P2, usize);

struct Filler<'a> {
    surface: &'a Surface,
    steps: &'a Steps,
    chord: f64,
    points: &'a mut Vec<V3>,
    /// About what the face's triangles hold more than it does, on the side its
    /// normal points to.
    over: f64,
    /// The normal at each corner of a spline, where it has one place: to look for
    /// the place again takes longer than all the rest.
    normals: BTreeMap<usize, Option<V3>>,
    work: &'a mut Work,
}

impl Filler<'_> {
    /// The triangles of a face with these edges, by the numbers of their
    /// corners, counter-clockwise in the plane of the face.
    fn face(&mut self, outline: &[&[usize]], tip: Option<usize>) -> Option<Vec<[usize; 3]>> {
        if outline.is_empty() {
            return self.whole();
        }
        let around = self.surface.around();
        let tips = self.surface.tips();
        let tip = tip.map(|t| tips.get(t).copied()).unwrap_or_default();
        let mut spots: Vec<Spot> = Vec::new();
        let mut sides: Vec<[usize; 2]> = Vec::new();
        // The corners of an edge that runs at one height: columns to keep to.
        let mut row: Vec<f64> = Vec::new();
        let mut place: BTreeMap<usize, usize> = BTreeMap::new();
        let mut at_tip: Vec<(usize, f64)> = Vec::new();
        let tip_point = tip.map(|v| self.surface.at([0.0, v]));
        for edge in outline {
            let flat: Vec<P2> = edge
                .iter()
                .map(|i| self.surface.flat(self.points[*i]))
                .collect();
            let height = |p: &P2| (p[1] - flat[0][1]).abs() < 1e-7;
            if edge.len() > row.len() && flat.iter().all(height) {
                row = flat.iter().map(|p| p[0]).collect();
            }
            let mut own = Vec::with_capacity(edge.len());
            for (k, i) in edge.iter().enumerate() {
                let is_tip = tip_point.is_some_and(|t| dist(t, self.points[*i]) < 1e-6);
                if is_tip {
                    // The tip has every angle; here it has that of the edge.
                    let beside = if k == 0 { 1 } else { k - 1 };
                    let u = flat.get(beside)?[0];
                    spots.push(([u, tip?], *i));
                    at_tip.push((spots.len() - 1, u));
                    own.push(spots.len() - 1);
                } else {
                    own.push(*place.entry(*i).or_insert_with(|| {
                        spots.push((flat[k], *i));
                        spots.len() - 1
                    }));
                }
            }
            sides.extend(own.windows(2).map(|w| [w[0], w[1]]));
        }
        if let Surface::Torus {
            cut, seam: true, ..
        } = self.surface
        {
            // The circle it is opened along, once at each end: one row of
            // corners in two places.
            let n = (TAU / self.steps.most[0] / 4.0 - 1e-9).ceil() as usize * 4;
            let first = self.points.len();
            let places: Vec<P2> = (0..n).map(|i| [TAU * i as f64 / n as f64, *cut]).collect();
            self.points
                .extend(places.iter().map(|p| self.surface.at(*p)));
            for v in [*cut, cut + TAU] {
                let start = spots.len();
                spots.extend((places.iter().zip(first..)).map(|(p, i)| ([p[0], v], i)));
                sides.extend((0..n).map(|i| [start + i, start + (i + 1) % n]));
            }
            row = places.iter().map(|p| p[0]).collect();
        }
        level(&mut spots, around);
        if let Some(v) = tip {
            self.close_tip(&mut spots, &mut sides, &at_tip, v, tip_point?)?;
        }
        let on_outline = spots.len();
        if self.steps.inside {
            let flat: Vec<P2> = spots.iter().map(|s| s.0).collect();
            for p in surface::grid(self.surface, self.steps, self.chord, &flat, &row) {
                if fill::inside(&flat, &sides, around, p) && self.clear(&flat, &sides, p) {
                    self.work.take(1)?;
                    self.points.push(self.surface.at(p));
                    spots.push((p, self.points.len() - 1));
                }
            }
        }
        // What [`fill::grow`] made, to go on from with more corners.
        let mut grown: Option<(usize, Vec<[usize; 3]>)> = None;
        for _ in 0..8 {
            level(&mut spots, around);
            let flat: Vec<P2> = spots.iter().map(|s| s.0).collect();
            let mut found = self.filled(&flat, &sides, on_outline, &mut grown)?;
            if let (Surface::Net(_), true) = (self.surface, self.steps.inside) {
                self.lean(&spots, &sides, &mut found);
            }
            let mut more = Vec::new();
            if self.steps.inside {
                let moved = self.centred(&spots, &found, &spots[on_outline..]);
                more = self.too_far(&spots, &found, &moved);
                if more.is_empty() {
                    for (i, p) in moved {
                        self.points[i] = p;
                    }
                }
            }
            if more.is_empty() {
                if let (Surface::Net(_), false) = (self.surface, self.steps.inside) {
                    self.balance(&spots, &sides, &mut found);
                }
                self.over += self.held(&spots, &found);
                if let Surface::Net(_) = self.surface {
                    for (p, i) in &spots {
                        let normal = self.surface.normal_at(*p);
                        let only = self.normals.insert(*i, Some(normal)).is_none();
                        if !only {
                            self.normals.insert(*i, None);
                        }
                    }
                }
                let of = found.into_iter().map(|t| t.map(|i| spots[i].1));
                // The corners at a tip are one point.
                let of = of.filter(|[a, b, c]| a != b && b != c && c != a);
                return Some(of.collect());
            }
            self.work.take(more.len())?;
            for p in more {
                self.points.push(self.surface.at(p));
                spots.push((p, self.points.len() - 1));
            }
        }
        None
    }

    /// The triangles of the region between `sides` with the corners from `inner`
    /// on inside it.
    fn filled(
        &self,
        flat: &[P2],
        sides: &[[usize; 2]],
        inner: usize,
        grown: &mut Option<(usize, Vec<[usize; 3]>)>,
    ) -> Option<Vec<[usize; 3]>> {
        let (around, weigh) = (self.surface.around(), self.steps.weigh);
        if grown.is_none() {
            let many = flat.len() - inner > MANY;
            let mut found = match many {
                true => Vec::new(),
                false => fill::fill(flat, sides, around, weigh)?,
            };
            // Flips could make a facet of a round wall wider than it may be, and
            // there is nothing to gain: length costs nothing there.
            if !self.steps.inside && !matches!(self.surface, Surface::Plane(_)) {
                return Some(found);
            }
            let few = match flat.len() > inner {
                true => 100_000 + 4 * found.len(),
                // No corners inside to go on from.
                false => 400 * found.len(),
            };
            let done = !many && fill::improve(flat, sides, around, weigh, &mut found, few);
            if done || flat.len() == inner {
                return Some(found);
            }
            let outline = fill::fill(&flat[..inner], sides, around, weigh)?;
            *grown = Some((inner, outline));
        }
        let (from, found) = grown.take()?;
        let found = fill::grow(flat, from, sides, around, weigh, found)?;
        *grown = Some((flat.len(), found.clone()));
        Some(found)
    }

    /// Whether a facet looks the way the surface does there. One with two
    /// corners in one place looks no way and is well.
    fn looks_out(&self, spots: &[Spot], t: &[usize; 3]) -> bool {
        let [a, b, c] = t.map(|i| self.points[spots[i].1]);
        let own = cross(sub(b, a), sub(c, a));
        let out = dot(own, self.surface.normal_at(self.middle(spots, t)));
        if self.surface.mirrored() {
            out <= 0.0
        } else {
            out >= 0.0
        }
    }

    /// Turns the side two facets share wherever the other diagonal is nearer to the
    /// surface: on a twisted one that is one of the two in every cell.
    fn lean(&self, spots: &[Spot], sides: &[[usize; 2]], found: &mut [[usize; 3]]) {
        let flat: Vec<P2> = spots.iter().map(|s| s.0).collect();
        let none = BTreeMap::new();
        let far = |t: &[usize; 3]| self.middles(spots, t, &none).iter().fold(0.0, wider);
        let around = self.surface.around();
        fill::flip(&flat, sides, around, [1.0; 2], found, |[a, b, c, d], _| {
            let now = far(&[a, b, c]).max(far(&[b, a, d]));
            let then = [[a, d, c], [d, b, c]];
            // Nearer to the surface a facet can be folded over.
            far(&then[0]).max(far(&then[1])) < now - 1e-3 * self.chord
                && then.iter().all(|t| self.looks_out(spots, t))
        });
    }

    /// Where the corners `free` go so that the facets have as much of the
    /// surface above them as below: they hold what the face holds, with facets
    /// as large as the tolerance allows and not a few times smaller. Every one
    /// goes the same way off the surface, less than the tolerance.
    fn centred(&self, spots: &[Spot], found: &[[usize; 3]], free: &[Spot]) -> BTreeMap<usize, V3> {
        let free: BTreeMap<usize, P2> = free.iter().map(|(p, i)| (*i, *p)).collect();
        let mut reach = 0.0;
        for t in found {
            let area = self.area(spots, t);
            let n = t.iter().filter(|i| free.contains_key(&spots[**i].1));
            reach += area * n.count() as f64 / 3.0;
        }
        if reach <= 0.0 {
            return BTreeMap::new();
        }
        let by = (-self.held(spots, found) / reach).clamp(-0.9 * self.chord, 0.9 * self.chord);
        let to = |(i, p): (usize, P2)| {
            let n = self.surface.normal_at(p);
            (i, add(self.points[i], scale(n, by)))
        };
        free.into_iter().map(to).collect()
    }

    fn area(&self, spots: &[Spot], t: &[usize; 3]) -> f64 {
        let [a, b, c] = t.map(|i| self.points[spots[i].1]);
        len(cross(sub(b, a), sub(c, a))) / 2.0
    }

    /// What is between the triangles and the surface, more than 0 where it is
    /// under them.
    fn held(&self, spots: &[Spot], found: &[[usize; 3]]) -> f64 {
        if matches!(self.surface, Surface::Plane(_)) {
            return 0.0;
        }
        let none = BTreeMap::new();
        let each = found.iter().map(|t| {
            // Exact for what is off by a square of the distance.
            let off = self.middles(spots, t, &none);
            self.area(spots, t) * off[..3].iter().sum::<f64>() / 3.0
        });
        each.sum()
    }

    /// Of a strip that is twisted, every facet cut one way is above it and every
    /// one cut the other way below: turns sides until the two make up for each
    /// other, one here and one there.
    fn balance(&self, spots: &[Spot], sides: &[[usize; 2]], found: &mut [[usize; 3]]) {
        let flat: Vec<P2> = spots.iter().map(|s| s.0).collect();
        let around = self.surface.around();
        let none = BTreeMap::new();
        let far = |t: &[usize; 3]| self.middles(spots, t, &none)[..3].iter().fold(0.0, wider);
        let most = found.iter().map(far).fold(0.0_f64, f64::max) * (1.0 + 1e-6);
        // First as if every side had half of what turning it changes, then for
        // what is over in all.
        for mut over in [None, Some(self.held(spots, found))] {
            let mut sum = 0.0;
            fill::flip(&flat, sides, around, [1.0; 2], found, |four, _| {
                let [a, b, c, d] = four.map(|i| self.points[spots[i].1]);
                let more = dot(sub(b, a), cross(sub(c, a), sub(d, a))) / 6.0;
                let [_, _, c, d] = four;
                let turned = [[c, d, four[0]], [d, c, four[1]]];
                if turned
                    .iter()
                    .any(|t| far(t) > most || !self.looks_out(spots, t))
                {
                    return false;
                }
                let (now, then) = match over {
                    Some(over) => (over, over + more),
                    None => (sum - more / 2.0, sum + more / 2.0),
                };
                let turned = then.abs() < now.abs() * (1.0 - 1e-6);
                let left = if turned { then } else { now };
                match &mut over {
                    Some(over) => *over = left,
                    None => sum = left,
                }
                turned
            });
        }
    }

    /// The places of a facet's corners, all on the same turn of the surface.
    fn places(&self, spots: &[Spot], t: &[usize; 3]) -> [P2; 3] {
        let around = self.surface.around();
        let from = spots[t[0]].0;
        t.map(|i| {
            let p = spots[i].0;
            let d = p[0] - from[0];
            let d = match around {
                Some(t) if d > t / 2.0 => d - t,
                Some(t) if d < -t / 2.0 => d + t,
                _ => d,
            };
            [from[0] + d, p[1]]
        })
    }

    fn middle(&self, spots: &[Spot], t: &[usize; 3]) -> P2 {
        let [a, b, c] = self.places(spots, t);
        [0, 1].map(|k| (a[k] + b[k] + c[k]) / 3.0)
    }

    /// How far a facet is from the surface at the middle of each side and in its
    /// own, with some of the corners `moved`.
    fn middles(&self, spots: &[Spot], t: &[usize; 3], moved: &BTreeMap<usize, V3>) -> [f64; 4] {
        let near = self.places(spots, t);
        let at = t.map(|i| {
            let i = spots[i].1;
            moved.get(&i).copied().unwrap_or(self.points[i])
        });
        let mean = |of: &[usize]| {
            let k = 1.0 / of.len() as f64;
            let p = of.iter().fold([0.0; 3], |p, i| add(p, at[*i]));
            let q = of
                .iter()
                .fold([0.0; 2], |q, i| [q[0] + near[*i][0], q[1] + near[*i][1]]);
            self.surface.off_at(scale(p, k), q.map(|c| c * k))
        };
        [
            mean(&[0, 1]),
            mean(&[1, 2]),
            mean(&[2, 0]),
            mean(&[0, 1, 2]),
        ]
    }

    /// Where the region is open towards the tip, its outline is closed along
    /// it, with a corner under every corner of the rest.
    fn close_tip(
        &mut self,
        spots: &mut Vec<Spot>,
        sides: &mut Vec<[usize; 2]>,
        at_tip: &[(usize, f64)],
        v: f64,
        tip: V3,
    ) -> Option<()> {
        let flat: Vec<P2> = spots.iter().map(|s| s.0).collect();
        let mut u: Vec<f64> = flat.iter().map(|p| p[0]).collect();
        u.sort_by(f64::total_cmp);
        u.dedup();
        let turn = self.surface.around()?;
        let known = at_tip.first().map(|(i, _)| spots[*i].1);
        let number = known.unwrap_or_else(|| {
            (self.points.iter())
                .position(|p| dist(*p, tip) < 1e-6)
                .unwrap_or_else(|| {
                    self.points.push(tip);
                    self.points.len() - 1
                })
        });
        let open_to = sides.clone();
        let mut made: BTreeMap<u64, usize> = BTreeMap::new();
        for (i, _) in at_tip {
            made.insert(spots[*i].0[0].to_bits(), *i);
        }
        let mut under = |u: f64, spots: &mut Vec<Spot>| {
            *made.entry(u.to_bits()).or_insert_with(|| {
                spots.push(([u, v], number));
                spots.len() - 1
            })
        };
        for (k, a) in u.iter().enumerate() {
            let b = u.get(k + 1).copied().unwrap_or(*u.first()? + turn);
            let middle = (a + b) / 2.0;
            let middle = if middle >= turn {
                middle - turn
            } else {
                middle
            };
            // Open where a line from far above meets an odd number of sides.
            if b - a > 1e-9 && fill::inside(&flat, &open_to, Some(turn), [middle, f64::MAX]) {
                let back = if b >= turn { *u.first()? } else { b };
                let ends = [under(*a, spots), under(back, spots)];
                sides.push(ends);
            }
        }
        Some(())
    }

    /// Whether `p` keeps its distance from the outline.
    fn clear(&self, flat: &[P2], sides: &[[usize; 2]], p: P2) -> bool {
        if let Surface::Sphere(_, r) = self.surface {
            let here = self.surface.at(p);
            let near = 0.5 * self.steps.most[0] * r;
            return sides.iter().all(|[a, b]| {
                let [a, b] = [a, b].map(|i| self.surface.at(flat[*i]));
                off_segment(here, a, b) > near
            });
        }
        let around = self.surface.around();
        sides.iter().all(|[a, b]| {
            let near = |i: usize| {
                let across = flat[i][0] - p[0];
                let across = match around {
                    Some(t) if across > t / 2.0 => across - t,
                    Some(t) if across < -t / 2.0 => across + t,
                    _ => across,
                };
                let [w, h] = self.steps.weigh;
                [across * w, (flat[i][1] - p[1]) * h, 0.0]
            };
            off_segment([0.0; 3], near(*a), near(*b)) > 0.45
        })
    }

    /// Places for more corners, in the facets that are farther from the surface
    /// than they may be once the corners are `moved`.
    fn too_far(
        &self,
        spots: &[Spot],
        found: &[[usize; 3]],
        moved: &BTreeMap<usize, V3>,
    ) -> Vec<P2> {
        let around = self.surface.around();
        let mut out = Vec::new();
        for t in found {
            let off = self.middles(spots, t, moved);
            let far = off.iter().fold(0.0_f64, |m, d| m.max(d.abs()));
            // A little over: next to the outline a grid is never quite even,
            // and each new corner there costs several facets.
            if far <= 1.0 * self.chord {
                continue;
            }
            let from = spots[t[0]].0;
            let near = |i: usize| {
                let d = spots[i].0[0] - from[0];
                match around {
                    Some(t) if d > t / 2.0 => d - t,
                    Some(t) if d < -t / 2.0 => d + t,
                    _ => d,
                }
            };
            let across = (near(t[1]) + near(t[2])) / 3.0 + from[0];
            let across = around.map_or(across, |t| across.rem_euclid(t));
            let along = t.iter().map(|i| spots[*i].0[1]).sum::<f64>() / 3.0;
            out.push([across, along]);
        }
        out
    }

    /// A surface with no edge at all: a ball or a ring.
    fn whole(&mut self) -> Option<Vec<[usize; 3]>> {
        match self.surface {
            Surface::Sphere(frame, r) => {
                let n = (TAU / self.steps.most[0] / 4.0 - 1e-9).ceil() * 4.0;
                let first = self.points.len();
                let on = |k: usize| {
                    let (sin, cos) = libm::sincos(TAU * k as f64 / n);
                    let out = add(scale(frame.x, cos), scale(frame.y, sin));
                    add(frame.origin, scale(out, *r))
                };
                self.points.extend((0..n as usize).map(on));
                let mut rim: Vec<usize> = (first..self.points.len()).collect();
                rim.push(first);
                let mut out = self.face(&[&rim], None)?;
                // The other half is seen from the other side.
                let mut under = *frame;
                under.y = scale(frame.y, -1.0);
                under.z = scale(frame.z, -1.0);
                let mut other = Filler {
                    surface: &Surface::Sphere(under, *r),
                    steps: self.steps,
                    chord: self.chord,
                    points: self.points,
                    over: 0.0,
                    normals: BTreeMap::new(),
                    work: self.work,
                };
                out.extend(other.face(&[&rim], None)?);
                self.over += other.over;
                Some(out)
            }
            Surface::Torus { .. } => {
                let [n, m] = (self.steps.most).map(|s| (TAU / s / 4.0 - 1e-9).ceil() as usize * 4);
                self.work.take(n * m)?;
                let mut spots: Vec<Spot> = Vec::with_capacity(n * m);
                for j in 0..m {
                    for i in 0..n {
                        let part = |k: usize, of: usize| TAU * k as f64 / of as f64;
                        let p = [part(i, n), part(j, m)];
                        self.points.push(self.surface.at(p));
                        spots.push((p, self.points.len() - 1));
                    }
                }
                let at = |i: usize, j: usize| j % m * n + i % n;
                let cells = (0..m).flat_map(|j| (0..n).map(move |i| (i, j)));
                let cut = cells.flat_map(|(i, j)| {
                    let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                    [[a, b, c], [a, c, d]]
                });
                let cut: Vec<[usize; 3]> = cut.collect();
                for (i, p) in self.centred(&spots, &cut, &spots) {
                    self.points[i] = p;
                }
                self.over += self.held(&spots, &cut);
                Some(cut.into_iter().map(|t| t.map(|i| spots[i].1)).collect())
            }
            _ => None,
        }
    }
}

/// Gives places that differ only by rounding one value, so that corners that
/// are meant to be in a line are, and the start of the circle is not its end.
fn level(spots: &mut [Spot], around: Option<f64>) {
    for axis in 0..2 {
        let turn = around.filter(|_| axis == 0);
        let near = 1e-9 * if turn.is_some() { 1.0 } else { 10.0 };
        if let Some(t) = turn {
            for s in spots.iter_mut().filter(|s| s.0[0] > t - near) {
                s.0[0] = 0.0;
            }
        }
        let mut order: Vec<usize> = (0..spots.len()).collect();
        order.sort_by(|a, b| spots[*a].0[axis].total_cmp(&spots[*b].0[axis]));
        for w in order.windows(2) {
            let before = spots[w[0]].0[axis];
            if spots[w[1]].0[axis] - before < near {
                spots[w[1]].0[axis] = before;
            }
        }
    }
}

type Joined = (Vec<[usize; 3]>, BTreeMap<usize, V3>);

/// Puts the kernel's triangles of a face on the corners of its edges, `near`.
fn join(
    points: &[V3],
    normals: &[V3],
    triangles: &[[usize; 3]],
    near: &[usize],
    all: &mut Vec<V3>,
) -> Option<Joined> {
    // Sides of one triangle only are on the outline.
    let mut count: BTreeMap<[usize; 2], u32> = BTreeMap::new();
    // Corners at one place are one corner, wherever the face was cut open.
    let mut at: BTreeMap<[u64; 3], usize> = BTreeMap::new();
    let one: Vec<usize> = (points.iter().enumerate())
        .map(|(i, p)| *at.entry(p.map(|c| (c + 0.0).to_bits())).or_insert(i))
        .collect();
    for t in triangles {
        let [a, b, c] = t.map(|i| one[i]);
        for (p, q) in [(a, b), (b, c), (c, a)] {
            *count.entry([p.min(q), p.max(q)]).or_default() += 1;
        }
    }
    let mut number: BTreeMap<usize, usize> = BTreeMap::new();
    for i in count.iter().filter(|(_, n)| **n == 1).flat_map(|(s, _)| *s) {
        let away = |k: &usize| dist(all[*k], points[i]);
        let best = near.iter().min_by(|a, b| away(a).total_cmp(&away(b)))?;
        if away(best) > 1e-5 {
            return None;
        }
        number.insert(i, *best);
    }
    let mut out_normals = BTreeMap::new();
    let mut out = Vec::with_capacity(triangles.len());
    for t in triangles {
        let of = t.map(|i| {
            let n = *number.entry(one[i]).or_insert_with(|| {
                all.push(points[i]);
                all.len() - 1
            });
            out_normals.entry(n).or_insert(normals[i]);
            n
        });
        if of[0] != of[1] && of[1] != of[2] && of[2] != of[0] {
            out.push(of);
        }
    }
    Some((out, out_normals))
}

/// Where a face can be cut open along a circle: the middle of the widest gap
/// between the stretches its outline covers, each from one angle the short way
/// to another, that has none of the angles `inside` it. `None` when the face
/// goes all the way round.
pub fn opening(outline: &[[f64; 2]], inside: &[f64]) -> Option<f64> {
    let mut all: Vec<[f64; 2]> = Vec::with_capacity(outline.len());
    for [a, b] in outline {
        let step = (b - a).rem_euclid(TAU);
        let (from, long) = if step > TAU / 2.0 {
            (b, TAU - step)
        } else {
            (a, step)
        };
        let from = from.rem_euclid(TAU);
        all.push([from, from + long]);
    }
    all.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let first = all.first()?[0];
    let mut best: Option<[f64; 2]> = None;
    let mut end = f64::NEG_INFINITY;
    for [a, b] in all.iter().copied().chain([[first + TAU; 2]]) {
        // Points of flat facets lie a little past the ends of a round face.
        let third = (a - end) / 3.0;
        let within = |x: &f64| {
            let x = x.rem_euclid(TAU);
            [x, x + TAU]
                .iter()
                .any(|x| *x > end + third && *x < a - third)
        };
        let wider = best.map_or(0.02, |[from, to]| to - from);
        if end.is_finite() && a - end > wider && !inside.iter().any(within) {
            best = Some([end, a]);
        }
        end = end.max(b);
    }
    best.map(|[a, b]| (a + b) / 2.0)
}

/// The direction from which a part of a ball can be seen whole: the one its
/// `points` turn away from the least.
pub fn towards(center: V3, outline: &[V3], points: &[V3]) -> Option<V3> {
    let way = |p: &V3| unit(sub(*p, center));
    let middle = |of: &[V3]| {
        let sum = of.iter().filter_map(way).fold([0.0; 3], add);
        unit(sum)
    };
    let mut tries: Vec<V3> = middle(points).into_iter().collect();
    // Of a ball with one hole in it, the side across from the hole.
    tries.extend(
        middle(outline)
            .into_iter()
            .flat_map(|d| [d, scale(d, -1.0)]),
    );
    for i in 0..27 {
        let d = [i % 3, i / 3 % 3, i / 9].map(|k| f64::from(k) - 1.0);
        tries.extend(unit(d));
    }
    let ways: Vec<V3> = outline.iter().chain(points).filter_map(way).collect();
    let mut best: Option<(f64, V3)> = None;
    for d in tries {
        let least = ways.iter().map(|w| dot(*w, d)).fold(1.0, f64::min);
        if best.is_none_or(|(b, _)| least > b + 1e-9) {
            best = Some((least, d));
        }
    }
    // The point straight across cannot be drawn.
    let (least, way) = best?;
    (least > -0.9999).then_some(way)
}
