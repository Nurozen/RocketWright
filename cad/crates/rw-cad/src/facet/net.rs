//! A spline surface, with two coordinates that count facets.
//!
//! The surface's own two numbers say nothing about how much it curves: a wing's
//! nose takes as much of them as its flat side. Here each is stretched so that
//! equal steps are equally far off the surface, which gives a spline even
//! facets where it is evenly round, wide ones where it is flat, and none across
//! a direction that is straight.

use std::f64::consts::TAU;

use super::fill::P2;
use super::near::Near;
use super::surface::BOTH;
use crate::vector::{V3, add, cross, dist, dot, len, scale, sub, unit};

/// How many places are looked at between two knots.
const LOOKS: usize = 8;

/// More rows than any face has.
const MOST_ROWS: usize = 10_000;

/// Past so many corners it is not worth counting them exactly.
const MOST_CORNERS: f64 = 1e6;

/// Closer than this two points of a surface are one, in mm.
const ONE: f64 = 1e-6;

/// The surface at a place, with its first and second derivatives.
#[derive(Clone, Copy, Debug)]
pub struct Local {
    pub at: V3,
    u: V3,
    v: V3,
    uu: V3,
    uv: V3,
    vv: V3,
}

impl Local {
    pub fn normal(&self) -> Option<V3> {
        let n = cross(self.u, self.v);
        (len(n) > 1e-9 * len(self.u).max(len(self.v)).powi(2)).then(|| unit(n))?
    }
}

/// One of the surface's numbers and what it is stretched to.
#[derive(Clone, Debug)]
struct Axis {
    from: Vec<f64>,
    to: Vec<f64>,
}

impl Axis {
    fn map(from: &[f64], to: &[f64], t: f64) -> f64 {
        let i = from.partition_point(|a| *a <= t).clamp(1, from.len() - 1);
        let k = (t - from[i - 1]) / (from[i] - from[i - 1]);
        to[i - 1] + k * (to[i] - to[i - 1])
    }

    fn end(&self) -> f64 {
        self.to[self.to.len() - 1]
    }
}

/// A tensor-product spline, rational or not.
#[derive(Clone, Debug)]
pub struct Net {
    knots: [Vec<f64>; 2],
    /// `x w, y w, z w, w`, the first number along the outer list.
    points: Vec<Vec<[f64; 4]>>,
    axes: [Axis; 2],
    /// Places all over it, to start a search from.
    seen: Vec<(P2, V3)>,
    near: Near,
    /// It closes in its first number.
    pub closed: bool,
    /// It is a point at the least and at the greatest second number.
    pub tips: [bool; 2],
    /// Whether it is straight along each of its numbers.
    straight: [bool; 2],
    /// How far a cell one step wide each way is off by being twisted, at most in
    /// each piece of the first number and in each of the second (between two of
    /// [`Axis::to`]). A square drawn into a circle is twisted at its corners and
    /// hardly at all between them.
    twists: [Vec<f64>; 2],
    /// A step in mm, about the middle of what it is anywhere.
    size: P2,
}

/// Splines of a higher degree than this less one are left to the kernel.
const ORDER: usize = 26;

type Values = [f64; ORDER];

/// The functions of a knot vector that are not zero at `t`, `degree` and one of
/// them, those before them left out, with their first and second derivatives.
fn functions(knots: &[f64], degree: usize, t: f64) -> (usize, [[f64; 3]; ORDER]) {
    let last = knots.len() - degree - 2;
    let span = knots.partition_point(|k| *k <= t).saturating_sub(1);
    let span = span.clamp(degree, last);
    let share = |over: f64, under: f64| if under > 0.0 { over / under } else { 0.0 };
    // Function i of the degree before, i counted from `span` less that degree.
    let of = |low: &Values, i: usize| match i.checked_sub(1) {
        Some(i) => low[i],
        None => 0.0,
    };
    // Of each degree up, the value of function `span - q + i`, and of the two
    // degrees before.
    let mut all: [Values; 3] = [[0.0; ORDER]; 3];
    all[0][0] = 1.0;
    for q in 1..=degree {
        let low = all[0];
        let mut next = [0.0; ORDER];
        for (i, n) in next.iter_mut().enumerate().take(q + 1) {
            let k = span + i - q;
            *n = of(&low, i) * share(t - knots[k], knots[k + q] - knots[k])
                + low[i] * share(knots[k + q + 1] - t, knots[k + q + 1] - knots[k + 1]);
        }
        all = [next, low, all[1]];
    }
    // The derivative of degree q from what is one degree less.
    let slope = |q: usize, low: &Values| {
        let mut out = [0.0; ORDER];
        for (i, o) in out.iter_mut().enumerate().take(q + 1) {
            let k = span + i - q;
            let q_ = q as f64;
            *o = of(low, i) * share(q_, knots[k + q] - knots[k])
                - low[i] * share(q_, knots[k + q + 1] - knots[k + 1]);
        }
        out
    };
    let (mut first, mut second) = ([0.0; ORDER], [0.0; ORDER]);
    if degree >= 1 {
        first = slope(degree, &all[1]);
    }
    if degree >= 2 {
        second = slope(degree, &slope(degree - 1, &all[2]));
    }
    let mut out = [[0.0; 3]; ORDER];
    for (i, o) in out.iter_mut().enumerate().take(degree + 1) {
        *o = [all[0][i], first[i], second[i]];
    }
    (span - degree, out)
}

fn evaluate(knots: &[Vec<f64>; 2], points: &[Vec<[f64; 4]>], [u, v]: P2) -> Local {
    let degree = [
        knots[0].len() - points.len() - 1,
        knots[1].len() - points[0].len() - 1,
    ];
    let (i0, a) = functions(&knots[0], degree[0], u);
    let (j0, b) = functions(&knots[1], degree[1], v);
    // S, Su, Sv, Suu, Suv, Svv with their weights.
    let mut h = [[0.0; 4]; 6];
    for (i, a) in a.iter().enumerate().take(degree[0] + 1) {
        for (j, b) in b.iter().enumerate().take(degree[1] + 1) {
            let p = points[i0 + i][j0 + j];
            for (h, k) in h.iter_mut().zip([
                a[0] * b[0],
                a[1] * b[0],
                a[0] * b[1],
                a[2] * b[0],
                a[1] * b[1],
                a[0] * b[2],
            ]) {
                for (h, p) in h.iter_mut().zip(p) {
                    *h += k * p;
                }
            }
        }
    }
    let w = h[0][3];
    let xyz = |k: usize| [h[k][0], h[k][1], h[k][2]];
    let less = |a: V3, all: &[(V3, f64)]| {
        let rest = all.iter().fold(a, |a, (p, k)| sub(a, scale(*p, *k)));
        scale(rest, 1.0 / w)
    };
    let at = scale(xyz(0), 1.0 / w);
    let du = less(xyz(1), &[(at, h[1][3])]);
    let dv = less(xyz(2), &[(at, h[2][3])]);
    Local {
        at,
        u: du,
        v: dv,
        uu: less(xyz(3), &[(at, h[3][3]), (du, 2.0 * h[1][3])]),
        uv: less(xyz(4), &[(at, h[4][3]), (du, h[2][3]), (dv, h[1][3])]),
        vv: less(xyz(5), &[(at, h[5][3]), (dv, 2.0 * h[2][3])]),
    }
}

/// The ends of the pieces of a knot vector, each cut into a few.
fn looks(knots: &[f64], degree: usize) -> Vec<f64> {
    let inner = &knots[degree..knots.len() - degree];
    let mut out = vec![inner[0]];
    for w in inner.windows(2) {
        if w[1] - w[0] > 1e-12 * (inner[inner.len() - 1] - inner[0]) {
            out.extend((1..=LOOKS).map(|k| w[0] + (w[1] - w[0]) * k as f64 / LOOKS as f64));
        }
    }
    out
}

impl Net {
    /// `None` for one that closes both ways or whose lists do not fit.
    pub fn new(u: &[f64], v: &[f64], points: Vec<Vec<[f64; 4]>>) -> Option<Net> {
        let columns = points.first()?.len();
        let fits = |knots: &[f64], n: usize| {
            n >= 2 && knots.len() > n + 1 && knots.len() <= (2 * n).min(n + ORDER)
        };
        if !points.iter().all(|r| r.len() == columns)
            || !fits(u, points.len())
            || !fits(v, columns)
            || points.iter().flatten().any(|p| p[3] <= 0.0)
        {
            return None;
        }
        let turn = |p: &Vec<Vec<[f64; 4]>>| -> Vec<Vec<[f64; 4]>> {
            (0..p[0].len())
                .map(|j| p.iter().map(|r| r[j]).collect())
                .collect()
        };
        let place = |p: &[f64; 4]| scale([p[0], p[1], p[2]], 1.0 / p[3]);
        let same = |a: &[[f64; 4]], b: &[[f64; 4]]| {
            a.iter().zip(b).all(|(p, q)| dist(place(p), place(q)) < ONE)
        };
        let point = |r: &[[f64; 4]]| r.iter().all(|p| dist(place(p), place(&r[0])) < ONE);
        let ends = |p: &[Vec<[f64; 4]>]| (p[0].clone(), p[p.len() - 1].clone());
        let across = turn(&points);
        let shape = |p: &[Vec<[f64; 4]>]| {
            let (first, last) = ends(p);
            (same(&first, &last), [point(&first), point(&last)])
        };
        let ((close_u, tip_u), (close_v, tip_v)) = (shape(&points), shape(&across));
        // The one that closes comes first, and points are at the ends of the
        // other.
        let swap = close_v || tip_u[0] || tip_u[1];
        if (close_u && close_v) || (swap && (close_u || tip_v[0] || tip_v[1])) {
            return None;
        }
        let (knots, points, closed, tips) = if swap {
            ([v.to_vec(), u.to_vec()], across, close_v, tip_u)
        } else {
            ([u.to_vec(), v.to_vec()], points, close_u, tip_v)
        };
        Self::measured(knots, points, closed, tips)
    }

    fn measured(
        knots: [Vec<f64>; 2],
        points: Vec<Vec<[f64; 4]>>,
        closed: bool,
        tips: [bool; 2],
    ) -> Option<Net> {
        let degree = [
            knots[0].len() - points.len() - 1,
            knots[1].len() - points[0].len() - 1,
        ];
        let from = [0, 1].map(|k| looks(&knots[k], degree[k]));
        let mut seen = Vec::with_capacity(from[0].len() * from[1].len());
        let mut round = [vec![0.0_f64; from[0].len()], vec![0.0_f64; from[1].len()]];
        let mut twists = Vec::new();
        let mut size = [0.0; 2];
        for (i, u) in from[0].iter().enumerate() {
            for (j, v) in from[1].iter().enumerate() {
                let l = evaluate(&knots, &points, [*u, *v]);
                if l.at.iter().any(|c| !c.is_finite()) {
                    return None;
                }
                seen.push(([*u, *v], l.at));
                size[0] += len(l.u);
                size[1] += len(l.v);
                let Some(n) = l.normal() else { continue };
                let bend = [dot(n, l.uu), dot(n, l.vv)].map(|k| (k.abs() / 8.0).sqrt());
                round[0][i] = round[0][i].max(bend[0]);
                round[1][j] = round[1][j].max(bend[1]);
                twists.push((i, j, dot(n, l.uv).abs() / 4.0));
            }
        }
        let mut straight = [false; 2];
        let mut axes = Vec::new();
        for k in [0, 1] {
            let from = &from[k];
            let cell = |i: usize| round[k][i - 1].max(round[k][i]);
            let whole: f64 = (1..from.len())
                .map(|i| cell(i) * (from[i] - from[i - 1]))
                .sum();
            // All of it in one step would be off by less than a nanometre.
            straight[k] = whole < 1e-3;
            let long = from[from.len() - 1] - from[0];
            let most = round[k].iter().copied().fold(0.0, f64::max);
            let mut to = vec![0.0];
            for i in 1..from.len() {
                let wide = from[i] - from[i - 1];
                let step = if straight[k] {
                    wide / long
                } else {
                    wide * cell(i).max(0.02 * most)
                };
                to.push(to[i - 1] + step);
            }
            size[k] *= long / seen.len() as f64 / to[to.len() - 1];
            axes.push(Axis {
                from: from.clone(),
                to,
            });
        }
        let axes: [Axis; 2] = axes.try_into().ok()?;
        // Steps of the stretched numbers for each of the surface's own.
        let rate = |k: usize, i: usize| {
            let a: &Axis = &axes[k];
            let i = i.max(1);
            (a.to[i] - a.to[i - 1]) / (a.from[i] - a.from[i - 1])
        };
        let mut worst = [0, 1].map(|k| vec![0.0_f64; from[k].len() - 1]);
        for (i, j, t) in twists {
            let t = t / rate(0, i) / rate(1, j);
            for (worst, at) in worst.iter_mut().zip([i, j]) {
                // The end of one piece and the start of the next.
                for piece in [at.checked_sub(1), Some(at)].into_iter().flatten() {
                    if let Some(w) = worst.get_mut(piece) {
                        *w = w.max(t);
                    }
                }
            }
        }
        Some(Net {
            knots,
            points,
            axes,
            near: Near::new(seen.iter().map(|(_, at)| *at)),
            seen,
            closed,
            tips,
            straight,
            twists: worst,
            size,
        })
    }

    /// Points all over the surface with its normals there.
    pub fn sample(&self) -> Vec<(V3, V3)> {
        let of = |(p, _): &(P2, V3)| {
            let l = evaluate(&self.knots, &self.points, *p);
            Some((l.at, l.normal()?))
        };
        self.seen.iter().filter_map(of).collect()
    }

    /// The length of the first number, where it closes.
    pub fn around(&self) -> Option<f64> {
        self.closed.then(|| self.axes[0].end())
    }

    pub fn tips(&self) -> Vec<f64> {
        let ends = [0.0, self.axes[1].end()];
        (0..2).filter(|k| self.tips[*k]).map(|k| ends[k]).collect()
    }

    fn own(&self, p: P2) -> P2 {
        let [u, v] = p;
        let u = self.around().map_or(u, |turn| u.rem_euclid(turn));
        [
            Axis::map(&self.axes[0].to, &self.axes[0].from, u),
            Axis::map(&self.axes[1].to, &self.axes[1].from, v),
        ]
    }

    pub fn local(&self, p: P2) -> Local {
        evaluate(&self.knots, &self.points, self.own(p))
    }

    /// Where the point of the surface nearest `p` is.
    pub fn nearest(&self, p: V3) -> P2 {
        let away = |q: &V3| {
            let d = sub(*q, p);
            dot(d, d)
        };
        let ends = [0, 1].map(|k| {
            (
                self.axes[k].from[0],
                self.axes[k].from[self.axes[k].from.len() - 1],
            )
        });
        let mut best = match self.near.nearest(p) {
            Some((i, d)) => (self.seen[i].0, d),
            None => ([ends[0].0, ends[1].0], f64::INFINITY),
        };
        let mut at = best.0;
        for _ in 0..40 {
            let l = evaluate(&self.knots, &self.points, at);
            let r = sub(l.at, p);
            let g = [dot(r, l.u), dot(r, l.v)];
            // Newton's step, and Gauss's where that would not go down.
            let tries = [1.0, 0.0].map(|k| {
                let a = dot(l.u, l.u) + k * dot(r, l.uu);
                let b = dot(l.u, l.v) + k * dot(r, l.uv);
                let c = dot(l.v, l.v) + k * dot(r, l.vv);
                (a, b, c, a * c - b * b)
            });
            let good =
                |(a, _, c, d): &(f64, f64, f64, f64)| *a > 0.0 && *c > 0.0 && *d > 1e-14 * a * c;
            let step = match tries.into_iter().find(good) {
                Some((a, b, c, d)) => [(b * g[1] - c * g[0]) / d, (b * g[0] - a * g[1]) / d],
                None => {
                    let of = |g: f64, l: V3| {
                        if dot(l, l) > 1e-18 {
                            -g / dot(l, l)
                        } else {
                            0.0
                        }
                    };
                    [of(g[0], l.u), of(g[1], l.v)]
                }
            };
            let mut next = [at[0] + step[0], at[1] + step[1]];
            for k in [0, 1] {
                let (low, high) = ends[k];
                next[k] = if k == 0 && self.closed {
                    low + (next[0] - low).rem_euclid(high - low)
                } else {
                    next[k].clamp(low, high)
                };
            }
            let d = away(&evaluate(&self.knots, &self.points, next).at);
            let moved = [0, 1].map(|k| (next[k] - at[k]).abs() / (ends[k].1 - ends[k].0));
            if d <= best.1 {
                best = (next, d);
            }
            at = next;
            if moved[0].max(moved[1]) < 1e-14 {
                break;
            }
        }
        let [u, v] = best.0;
        [
            Axis::map(&self.axes[0].from, &self.axes[0].to, u),
            Axis::map(&self.axes[1].from, &self.axes[1].to, v),
        ]
    }

    pub fn normal_at(&self, p: P2) -> V3 {
        let end = self.axes[1].end();
        // At its point a surface has no normal; a little beside it has.
        for k in [0.0, 1e-6, 1e-4, 1e-2] {
            let beside = [p[0], p[1] + k * (end / 2.0 - p[1])];
            if let Some(n) = self.local(beside).normal() {
                return n;
            }
        }
        [0.0, 0.0, 1.0]
    }

    /// The most a cell is twisted anywhere.
    fn twist(&self) -> f64 {
        self.twists[0].iter().copied().fold(0.0, f64::max)
    }

    /// The whole surface as `n` strips, side by side along its number `k`: in how
    /// many cells each line between two of them has to be cut, for the strips on
    /// both sides of it. `all` is [`BOTH`] times the tolerance.
    pub fn lines(&self, k: usize, n: usize, all: f64) -> Vec<usize> {
        let ends = [0, 1].map(|k| self.axes[k].end());
        let wide = ends[k] / n as f64;
        (1..n)
            .map(|i| self.cells(k, wide * i as f64, wide, all))
            .collect()
    }

    /// In how many cells a line across the surface has to be cut, where its number
    /// `k` is `at`, beside strips this `wide`. A twist is as much above the surface
    /// as below, which moving the corners does not help: it gets the tolerance
    /// alone.
    pub fn cells(&self, k: usize, at: f64, wide: f64, all: f64) -> usize {
        let to = &self.axes[k].to;
        let first = to.partition_point(|t| *t <= at - wide).saturating_sub(1);
        let last = to.partition_point(|t| *t < at + wide).min(to.len() - 1);
        let near = &self.twists[k][first.min(last - 1)..last];
        let twist = BOTH * wide * near.iter().copied().fold(0.0, f64::max);
        let bend = |k: usize| if self.straight[k] { 0.0 } else { 1.0 };
        let left = (all - bend(k) * wide * wide).max(0.25 * all);
        let long = if self.straight[1 - k] {
            left / twist.max(1e-12)
        } else {
            2.0 * left / (twist + (twist * twist + 4.0 * left).sqrt())
        };
        let long = long.max(self.leaning(k, wide, twist / wide / BOTH, all / BOTH));
        (self.axes[1 - k].end() / long - 1e-9).ceil().max(1.0) as usize
    }

    /// How long a cell may be across a strip this `wide` along number `k`, on a
    /// surface that is straight one way, when its two triangles share the better of
    /// its diagonals. Along that one the twist goes against the bend, which takes
    /// off what the bend adds along the other: the cell can be longer than one
    /// whose diagonal may be either. 0 on other surfaces and where a side alone is
    /// too far off.
    fn leaning(&self, k: usize, wide: f64, twist: f64, chord: f64) -> f64 {
        // Some of the tolerance is left for places that are bent less than the
        // most the stretched numbers know of.
        let (side, help) = (0.9 * chord, 0.8);
        let twist = twist * wide;
        match (self.straight[k], self.straight[1 - k]) {
            (false, true) if wide * wide <= side => (chord + help * wide * wide) / twist.max(1e-12),
            (true, false) => {
                // Shorter than the least length at which the twist is too much.
                let under = twist * twist - 4.0 * help * chord;
                let most = if under > 0.0 {
                    2.0 * chord / (twist + under.sqrt())
                } else {
                    f64::INFINITY
                };
                most.min(side.sqrt())
            }
            _ => 0.0,
        }
    }

    /// So many corners [`Net::lines`] comes to at least, with those of the
    /// outline: what it would be if nothing were twisted.
    fn fewest(&self, k: usize, lines: [usize; 2], all: f64) -> f64 {
        let own = if self.straight[0] || self.straight[1] {
            0.0
        } else {
            let wide = self.axes[k].end() / lines[k] as f64;
            let long = (all - wide * wide).max(0.25 * all).sqrt();
            let cells = (self.axes[1 - k].end() / long - 1e-6).ceil().max(1.0);
            (lines[k] - 1) as f64 * (cells - 1.0)
        };
        own + 2.0 * (lines[0] + lines[1]) as f64
    }

    /// The largest steps that keep a facet within `chord`, and whether there are
    /// corners inside.
    pub fn steps(&self, chord: f64) -> (P2, bool) {
        let whole = [self.axes[0].end(), self.axes[1].end()];
        // A cell is off by its sides' own chords and by its twist: of all the
        // steps with which these add up to the tolerance, those with the fewest
        // corners.
        let bend = self.straight.map(|s| if s { 0.0 } else { 1.0 });
        let most = self.twist();
        let mut best = ([f64::INFINITY; 2], false, f64::INFINITY);
        for rows in 1..=MOST_ROWS {
            let v = whole[1] / rows as f64;
            let widest = |inside: bool| {
                let (all, twist) = if inside {
                    (BOTH * chord, BOTH * most * v)
                } else {
                    (chord, most * v)
                };
                let left = all - bend[1] * v * v;
                if left <= 0.0 {
                    0.0
                } else if bend[0] > 0.0 {
                    // Of the two roots the one without a difference.
                    2.0 * left / (twist + (twist * twist + 4.0 * left).sqrt())
                } else {
                    left / twist.max(1e-12)
                }
            };
            let mut u = widest(rows > 1);
            if rows > 1 {
                u = u.max(self.leaning(1, v, most, chord));
            }
            if rows > 1 && u >= whole[0] {
                u = widest(false);
            }
            if u <= 0.0 {
                continue;
            }
            let columns = (whole[0] / u - 1e-9).ceil().max(1.0);
            let inside = rows > 1 && columns > 1.0;
            let mut corners = (columns + 1.0) * (rows + 1) as f64;
            if inside && corners < MOST_CORNERS {
                let lines = [columns, rows as f64].map(|n| n as usize);
                for k in [0, 1] {
                    // To count them for every number of rows takes the square of it.
                    if self.fewest(k, lines, BOTH * chord) >= best.2 {
                        continue;
                    }
                    let all = self.lines(k, lines[k], BOTH * chord);
                    let own: usize = all.iter().map(|n| n - 1).sum();
                    // Those of the outline have as many as the worst needs.
                    corners = corners.min((own + 2 * (lines[0] + lines[1])) as f64);
                }
            }
            if corners < best.2 {
                best = ([u, v], inside, corners);
            }
            if rows as f64 > best.2 {
                break;
            }
        }
        let ([u, v], inside, _) = best;
        // Past the whole surface there is nothing to divide.
        let free = |k: usize, step: f64| {
            if self.straight[k] && step >= whole[k] {
                f64::INFINITY
            } else {
                step
            }
        };
        ([free(0, u), free(1, v)], inside)
    }

    /// What a cell this wide and long leaves of `all`, which is [`BOTH`] times
    /// the tolerance. That much is for what corners can be moved to make up for:
    /// a twist is as much above as below and gets the tolerance alone.
    pub fn left(&self, across: f64, along: f64, all: f64) -> f64 {
        let bend = self.straight.map(|s| if s { 0.0 } else { 1.0 });
        let sides = bend[0] * across * across + bend[1] * along * along;
        all - sides - BOTH * self.twist() * across * along
    }

    /// How long a cell this wide may be.
    pub fn along(&self, across: f64, all: f64) -> f64 {
        let left = self.left(across, 0.0, all).max(0.25 * all);
        let twist = BOTH * self.twist() * across;
        if self.straight[1] {
            left / twist.max(1e-12)
        } else {
            2.0 * left / (twist + (twist * twist + 4.0 * left).sqrt())
        }
    }

    /// How many steps of one the surface has each way.
    pub fn size_in_steps(&self) -> P2 {
        [self.axes[0].end(), self.axes[1].end()]
    }

    /// A step of one, in mm.
    pub fn size(&self) -> P2 {
        self.size
    }
}

/// Surfaces of a few numbers that a net can turn out to be.
#[derive(Clone, Copy, Debug)]
pub enum Plain {
    Plane {
        point: V3,
        normal: V3,
    },
    Cylinder {
        point: V3,
        axis: V3,
        radius: f64,
    },
    /// `axis` runs from the tip into the surface.
    Cone {
        tip: V3,
        axis: V3,
        slope: f64,
    },
    Sphere {
        center: V3,
        radius: f64,
    },
}

/// What plain surface goes through `all` of these points with these normals, to
/// a millionth of a millimetre. A loft between two circles is one: the kernel
/// keeps it as a net.
pub fn plain(all: &[(V3, V3)]) -> Option<Plain> {
    let (p0, n0) = *all.first()?;
    let far = |of: &dyn Fn(&(V3, V3)) -> f64| -> Option<(V3, V3)> {
        all.iter().max_by(|a, b| of(a).total_cmp(&of(b))).copied()
    };
    let (p1, n1) = far(&|(_, n)| dist(*n, n0))?;
    if dist(n0, n1) < 1e-9 {
        let flat = all.iter().all(|(p, _)| dot(sub(*p, p0), n0).abs() < ONE);
        return flat.then_some(Plain::Plane {
            point: p0,
            normal: n0,
        });
    }
    // Those of a cylinder and a cone all make one angle with the axis.
    let (_, n2) = far(&|(_, n)| len(cross(sub(n1, n0), sub(*n, n0))))?;
    let radius = dot(sub(p1, p0), sub(n1, n0)) / dot(sub(n1, n0), sub(n1, n0));
    if let Some(axis) = unit(cross(sub(n1, n0), sub(n2, n0)))
        && all
            .iter()
            .all(|(_, n)| (dot(*n, axis) - dot(n0, axis)).abs() < 1e-8)
    {
        let lean = dot(n0, axis);
        if lean.abs() < 1e-9 {
            let point = sub(p0, scale(n0, radius));
            let off = |p: V3| {
                let d = sub(p, point);
                len(sub(d, scale(axis, dot(d, axis)))) - radius.abs()
            };
            let fits = all.iter().all(|(p, _)| off(*p).abs() < ONE);
            return fits.then_some(Plain::Cylinder {
                point,
                axis,
                radius: radius.abs(),
            });
        }
        let tip = tip(all, n0, axis, lean, p0)?;
        // From the tip towards the surface.
        let axis = if dot(sub(p0, tip), axis) < 0.0 {
            scale(axis, -1.0)
        } else {
            axis
        };
        let slope = lean.abs() / (1.0 - lean * lean).sqrt();
        let off = |p: V3| {
            let d = sub(p, tip);
            let h = dot(d, axis);
            (len(sub(d, scale(axis, h))) - h * slope) / (1.0 + slope * slope).sqrt()
        };
        let fits = all.iter().all(|(p, _)| off(*p).abs() < ONE);
        return fits.then_some(Plain::Cone { tip, axis, slope });
    }
    let center = sub(p0, scale(n0, radius));
    let fits = (all.iter()).all(|(p, n)| dist(sub(*p, scale(*n, radius)), center) < ONE);
    fits.then_some(Plain::Sphere {
        center,
        radius: radius.abs(),
    })
}

/// The tip of the cone whose normals lean `lean` along `axis`: every plane that
/// touches it goes through it.
fn tip(all: &[(V3, V3)], n0: V3, axis: V3, lean: f64, p0: V3) -> Option<V3> {
    let x = unit(sub(n0, scale(axis, lean)))?;
    let y = cross(axis, x);
    let (mut a, mut b) = ([[0.0; 3]; 3], [0.0; 3]);
    for (p, n) in all {
        let n = [dot(*n, x), dot(*n, y), lean];
        let d = sub(*p, p0);
        let k = n[0] * dot(d, x) + n[1] * dot(d, y) + n[2] * dot(d, axis);
        for i in 0..3 {
            b[i] += n[i] * k;
            for j in 0..3 {
                a[i][j] += n[i] * n[j];
            }
        }
    }
    let det = |m: [V3; 3]| dot(m[0], cross(m[1], m[2]));
    let whole = det(a);
    if whole.abs() < 1e-12 * (all.len() as f64).powi(3) * lean * lean {
        return None;
    }
    let [i, j, k] = [0, 1, 2].map(|c| {
        let mut m = a;
        for r in 0..3 {
            m[r][c] = b[r];
        }
        det(m) / whole
    });
    Some(add(p0, add(add(scale(x, i), scale(y, j)), scale(axis, k))))
}

/// The circle that `points`, in order, go along: its centre, its axis and how
/// far they go counter-clockwise about it.
pub fn circle(points: &[V3]) -> Option<(V3, V3, f64)> {
    let n = points.len();
    if n < 8 {
        return None;
    }
    let (a, b, c) = (points[0], points[n / 3], points[2 * n / 3]);
    let (u, v) = (sub(b, a), sub(c, a));
    let w = cross(u, v);
    let ww = dot(w, w);
    if ww < 1e-12 {
        return None;
    }
    let to = add(scale(cross(w, u), dot(v, v)), scale(cross(v, w), dot(u, u)));
    let center = add(a, scale(to, 1.0 / (2.0 * ww)));
    let (axis, r) = (unit(w)?, dist(a, center));
    let on = |p: &V3| {
        let d = sub(*p, center);
        (len(d) - r).abs() < ONE && dot(d, axis).abs() < ONE
    };
    if r > 1e6 || !points.iter().all(on) {
        return None;
    }
    let mut span = 0.0;
    for w in points.windows(2) {
        let (p, q) = (sub(w[0], center), sub(w[1], center));
        span += libm::atan2(dot(cross(p, q), axis), dot(p, q));
    }
    (span > 0.0 && span < TAU + 1e-6).then_some((center, axis, span))
}
