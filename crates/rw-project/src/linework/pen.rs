//! Collects the curves of a file, as what a sketch can hold.

use std::f64::consts::{PI, TAU};

/// A place, x and y.
pub type P2 = [f64; 2];

/// How near a spline keeps to the curve it stands for, mm. One that is small
/// keeps nearer: [`OF_SIZE`].
pub const NEAR: f64 = 0.01;
/// The same as part of the size of the curve.
const OF_SIZE: f64 = 1e-3;
/// A Bézier this near to an arc of a quarter turn or more, as part of its
/// radius, was drawn as one: the usual quarter of a circle is 2.7e-4 off. That
/// goes down with the sixth power of the angle ([`drawn_as_round`]).
const ROUND: f64 = 5e-4;
/// Two stretches that meet at less than this go on smoothly (the sine of the
/// angle).
const SMOOTH: f64 = 0.01;
/// The most pieces one stretch of a curve is cut into.
const PIECES: usize = 64;

/// More curves than this are a map or a scan: no solver moves them and nobody
/// draws on them.
pub const MOST: usize = 1500;
/// The most places all splines together go through.
pub const MOST_POINTS: usize = 6000;
/// The most things of a file that are looked at, blocks in blocks counted each
/// time they are placed.
const MOST_LOOKS: usize = 1_000_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Curve {
    Line(P2, P2),
    Circle {
        center: P2,
        radius: f64,
    },
    /// Counter-clockwise from `start` to `end`.
    Arc {
        center: P2,
        start: P2,
        end: P2,
    },
    Ellipse {
        center: P2,
        /// An end of the long axis.
        major: P2,
        /// Half the short one.
        minor: f64,
    },
    Spline {
        through: Vec<P2>,
        closed: bool,
    },
}

impl Curve {
    /// Places along it, close enough together to say how large it is.
    pub fn run(&self) -> Vec<P2> {
        let turn = |c: P2, u: P2, v: P2, from: f64, by: f64| -> Vec<P2> {
            (0..=72)
                .map(|i| {
                    let (s, k) = (from + by * f64::from(i) / 72.0).sin_cos();
                    add(c, add(mul(u, k), mul(v, s)))
                })
                .collect()
        };
        match self {
            Curve::Line(a, b) => vec![*a, *b],
            Curve::Circle { center, radius } => {
                turn(*center, [*radius, 0.0], [0.0, *radius], 0.0, TAU)
            }
            Curve::Arc { center, start, end } => {
                let (u, w) = (sub(*start, *center), sub(*end, *center));
                let by = cross(u, w).atan2(dot(u, w)).rem_euclid(TAU);
                turn(*center, u, [-u[1], u[0]], 0.0, by)
            }
            Curve::Ellipse {
                center,
                major,
                minor,
            } => {
                let u = sub(*major, *center);
                let v = mul([-u[1], u[0]], minor / len(u));
                turn(*center, u, v, 0.0, TAU)
            }
            Curve::Spline { through, closed } => (spline_through(through, *closed).iter())
                .flat_map(|c| [0.0, 0.25, 0.5, 0.75, 1.0].map(|t| at(c, t)))
                .collect(),
        }
    }

    /// The same one, `by` from where it is.
    pub fn shift(&mut self, by: P2) {
        let all: Vec<&mut P2> = match self {
            Curve::Line(a, b) => vec![a, b],
            Curve::Circle { center, .. } => vec![center],
            Curve::Arc { center, start, end } => vec![center, start, end],
            Curve::Ellipse { center, major, .. } => vec![center, major],
            Curve::Spline { through, .. } => through.iter_mut().collect(),
        };
        for p in all {
            *p = add(*p, by);
        }
    }
}

/// `[a b c d e f]` as SVG writes it: x' = a x + c y + e, y' = b x + d y + f.
pub type Affine = [f64; 6];
pub const STAY: Affine = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

pub fn on(m: &Affine, [x, y]: P2) -> P2 {
    [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]
}

/// First `b`, then `a`.
pub fn after(a: &Affine, b: &Affine) -> Affine {
    let [x, y] = on(a, [b[4], b[5]]);
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        x,
        y,
    ]
}

/// A cubic Bézier.
pub type Cubic = [P2; 4];

/// A curve over 0 to 1.
pub type Stretch<'a> = Box<dyn Fn(f64) -> P2 + 'a>;

/// One and several of what a person calls something that is left out.
pub type Called = (&'static str, &'static str);

/// Every length it is given is in mm by the transform that is given with it.
#[derive(Debug, Default)]
pub struct Pen {
    pub curves: Vec<Curve>,
    pub off: f64,
    missed: Vec<(Called, usize)>,
    points: usize,
    looks: usize,
}

impl Pen {
    /// Something a sketch cannot take.
    pub fn leave(&mut self, what: Called) {
        match self.missed.iter_mut().find(|(w, _)| *w == what) {
            Some((_, n)) => *n += 1,
            None => self.missed.push((what, 1)),
        }
    }

    pub fn left(&self) -> Vec<String> {
        let words = |((one, many), n): &(Called, usize)| match n {
            1 => format!("1 {one}"),
            n => format!("{n} {many}"),
        };
        self.missed.iter().map(words).collect()
    }

    /// Says that what comes next has `n` numbers to read. One thing can hold all
    /// of a file, and a block can be placed without end.
    pub fn weigh(&mut self, n: usize) {
        self.looks = self.looks.saturating_add(n / 8);
    }

    /// Whether `n` more places for splines are too many. It is asked before
    /// they are worked out, and [`Pen::look`] refuses the file afterwards.
    fn too_many(&mut self, n: usize) -> bool {
        let over = self.points.saturating_add(n) > MOST_POINTS;
        if over {
            self.points = MOST_POINTS + 1;
        }
        over
    }

    /// Asked before each thing of the file, so that one that says it has a
    /// thousand million copies of something is not waited for.
    ///
    /// # Errors
    /// It is more than a sketch takes.
    pub fn look(&mut self) -> Result<(), String> {
        self.looks += 1;
        let most = match () {
            () if self.curves.len() > MOST => format!("more than {MOST} curves"),
            () if self.points > MOST_POINTS => {
                format!("freeform curves through more than {MOST_POINTS} points")
            }
            () if self.looks > MOST_LOOKS => {
                format!(
                    "more than {MOST_LOOKS} things, those of a block counted each time it is placed"
                )
            }
            () => return Ok(()),
        };
        Err(format!(
            "it has {most}, which is the most a sketch takes from a file: save the part of it that is needed"
        ))
    }

    pub fn line(&mut self, a: P2, b: P2) {
        let far = dist(a, b);
        if far.is_finite() && far > 1e-9 * (len(a) + len(b) + 1.0) {
            self.curves.push(Curve::Line(a, b));
        }
    }

    pub fn run(&mut self, points: &[P2], closed: bool) {
        for w in points.windows(2) {
            self.line(w[0], w[1]);
        }
        if let ([first, .., last], true) = (points, closed && points.len() > 2) {
            self.line(*last, *first);
        }
    }

    /// About `center` with the half axes `u` and `v`, from the angle `from` on
    /// by `by`, as `u` goes to `v`. By the transform it can be a circle or an
    /// ellipse, whichever it was.
    pub fn round(&mut self, m: &Affine, center: P2, [u, v]: [P2; 2], from: f64, by: f64) {
        let c = on(m, center);
        let linear = [m[0], m[1], m[2], m[3], 0.0, 0.0];
        let (u, v) = (on(&linear, u), on(&linear, v));
        let [p, q] = axes(u, v);
        let place = move |t: f64| add(c, add(mul(u, t.cos()), mul(v, t.sin())));
        let whole = (by.abs() - TAU).abs() < 1e-9;
        let (a, b) = (len(p), len(q));
        if !(a.is_finite() && b.is_finite() && len(c).is_finite()) {
            return;
        }
        if a < 1e-9 || b < 1e-9 {
            // Seen from its edge.
            return self.line(place(from), place(from + by));
        }
        let circle = (a - b).abs() <= 1e-6 * a.max(b);
        match (circle, whole) {
            (true, true) => self.curves.push(Curve::Circle {
                center: c,
                radius: f64::midpoint(a, b),
            }),
            (false, true) => self.curves.push(Curve::Ellipse {
                center: c,
                major: add(c, p),
                minor: b,
            }),
            (true, false) => {
                let (s, e) = (place(from), place(from + by));
                let left = (cross(u, v) > 0.0) == (by > 0.0);
                let (start, end) = if left { (s, e) } else { (e, s) };
                let center = c;
                self.curves.push(Curve::Arc { center, start, end });
            }
            (false, false) => self.smooth(&[Box::new(move |t| place(from + by * t))]),
        }
    }

    /// Smooth stretches one after another: they become one spline.
    pub fn smooth(&mut self, all: &[Stretch<'_>]) {
        let (Some(one), Some(end)) = (all.first(), all.last()) else {
            return;
        };
        if self.too_many(2 * all.len()) {
            return;
        }
        let (first, last) = (one(0.0), end(1.0));
        let (out, back) = (sub(one(1e-4), first), sub(last, end(1.0 - 1e-4)));
        let closed = all.len() > 1
            && dist(first, last) < 1e-9 * (len(first) + 1.0)
            && dot(out, back) > 0.0
            && cross(out, back).abs() < SMOOTH * len(out) * len(back);
        let size = (all.iter())
            .flat_map(|f| [0.25, 0.5, 0.75, 1.0].map(|t| dist(f(t), first)))
            .fold(0.0, f64::max);
        if !size.is_finite() || size < 1e-9 {
            return;
        }
        let near = NEAR.min(OF_SIZE * size);
        // Every stretch is cut finer until the spline keeps to it.
        let mut cuts = vec![2_usize; all.len()];
        loop {
            let places: Vec<Vec<f64>> = (cuts.iter().enumerate())
                .map(|(i, n)| {
                    let (starts, ends) = (!closed && i == 0, !closed && i + 1 == all.len());
                    places(*n, starts, ends)
                })
                .collect();
            let mut through: Vec<P2> = (all.iter().zip(&places))
                .flat_map(|(f, p)| p[..p.len() - 1].iter().map(|t| f(*t)))
                .collect();
            if !closed {
                through.push(last);
            }
            if self.too_many(through.len()) {
                return;
            }
            let mut made = spline_through(&through, closed).into_iter();
            let (mut off, mut finer) = (0.0_f64, false);
            for ((f, p), n) in all.iter().zip(&places).zip(&mut cuts) {
                let mut here = 0.0_f64;
                for (w, c) in p.windows(2).zip(made.by_ref()) {
                    // Half way between two places it is about as far off as it
                    // gets.
                    for t in [0.3, 0.5, 0.7] {
                        here = here.max(away(&c, f(w[0] + (w[1] - w[0]) * t), t));
                    }
                }
                if here > near && *n < PIECES {
                    *n = (*n * 13).div_ceil(10).max(*n + 1);
                    finer = true;
                }
                off = off.max(here);
            }
            if !finer {
                self.off = self.off.max(off);
                self.points += through.len();
                self.curves.push(Curve::Spline { through, closed });
                return;
            }
        }
    }

    /// Goes through `through`, as a file says.
    pub fn spline(&mut self, through: Vec<P2>) {
        self.points += through.len();
        let closed = false;
        self.curves.push(Curve::Spline { through, closed });
    }

    /// Béziers end to end: straight ones as lines, those of a circle as arcs,
    /// and the others as splines that stop only at a corner.
    pub fn beziers(&mut self, all: &[Cubic]) {
        let mut run: Vec<Cubic> = Vec::new();
        let mut arc: Option<Round> = None;
        for c in all {
            if !c.iter().all(|p| len(*p).is_finite()) {
                continue;
            }
            let chord = sub(c[3], c[0]);
            let l = len(chord);
            let bow = [c[1], c[2]].map(|p| match l < 1e-12 {
                true => dist(p, c[0]),
                false => cross(chord, sub(p, c[0])).abs() / l,
            });
            let bow = bow[0].max(bow[1]);
            if bow <= 1e-6 * l.max(bow) {
                self.end(&mut run, &mut arc);
                self.line(c[0], c[3]);
                continue;
            }
            if let Some(now) = round_of(c) {
                self.off = self.off.max(now.off);
                // It has to lie on the arc it goes on with as near as on its
                // own.
                let goes_on = arc.as_ref().is_some_and(|a| {
                    a.left == now.left
                        && dist(a.to, c[0]) < 1e-6 * now.radius
                        && a.by + now.by < TAU + 1e-3
                        && off_round(c, a.center, a.radius) <= 2.0 * now.may
                });
                match &mut arc {
                    Some(a) if goes_on => {
                        a.to = now.to;
                        a.by += now.by;
                    }
                    _ => {
                        self.end(&mut run, &mut arc);
                        arc = Some(now);
                    }
                }
                continue;
            }
            if arc.is_some() || run.last().is_some_and(|b| corner(b, c)) {
                self.end(&mut run, &mut arc);
            }
            run.push(*c);
        }
        self.end(&mut run, &mut arc);
    }

    fn end(&mut self, run: &mut Vec<Cubic>, arc: &mut Option<Round>) {
        let all: Vec<Stretch<'_>> = (run.iter())
            .map(|c| -> Stretch<'_> { Box::new(move |t| at(c, t)) })
            .collect();
        self.smooth(&all);
        drop(all);
        run.clear();
        let Some(a) = arc.take() else { return };
        let (center, radius) = (a.center, a.radius);
        self.curves.push(match a.by > TAU - 1e-3 {
            true => Curve::Circle { center, radius },
            false => {
                let (start, end) = if a.left {
                    (a.from, a.to)
                } else {
                    (a.to, a.from)
                };
                Curve::Arc { center, start, end }
            }
        });
    }
}

/// Where a stretch in `n` pieces is taken. A spline runs out straight at a free
/// end, and more places just there keep it from cutting across the curve.
fn places(n: usize, starts: bool, ends: bool) -> Vec<f64> {
    let one = 1.0 / n as f64;
    let mut all = vec![0.0];
    if starts {
        all.extend([0.12 * one, 0.45 * one]);
    }
    all.extend((1..n).map(|k| k as f64 * one));
    if ends {
        all.extend([1.0 - 0.45 * one, 1.0 - 0.12 * one]);
    }
    all.push(1.0);
    all
}

/// An arc that Béziers were drawn for.
struct Round {
    center: P2,
    radius: f64,
    /// It turns left on its way from `from` to `to`.
    left: bool,
    from: P2,
    to: P2,
    by: f64,
    off: f64,
    /// How far off it could be.
    may: f64,
}

/// How far a Bézier is from a circle.
fn off_round(c: &Cubic, center: P2, radius: f64) -> f64 {
    [0.1, 0.2, 0.3, 0.5, 0.7, 0.8, 0.9, 1.0]
        .map(|t| (dist(at(c, t), center) - radius).abs())
        .into_iter()
        .fold(0.0, f64::max)
}

/// How far from an arc a Bézier can be that was drawn for one of this radius and
/// turn. What is as near as any spline has to keep may be one too, such as an
/// arc of a few degrees in a file with few decimals.
fn drawn_as_round(radius: f64, by: f64, size: f64) -> f64 {
    let quarters = (by / (PI / 2.0)).min(1.0);
    (ROUND * radius * quarters.powi(6)).max(NEAR.min(OF_SIZE * size))
}

fn round_of(c: &Cubic) -> Option<Round> {
    // One that turns one way and then the other.
    let chord = sub(c[3], c[0]);
    let [p, q] = [c[1], c[2]].map(|p| cross(chord, sub(p, c[0])));
    if p * q < 0.0 {
        return None;
    }
    let mid = at(c, 0.5);
    // The circle through three places.
    let (ab, ac) = (sub(mid, c[0]), sub(c[3], c[0]));
    let d = 2.0 * cross(ab, ac);
    if d.abs() < 1e-9 * (len(ab) * len(ac) + 1e-9) {
        return None;
    }
    let (bb, cc) = (dot(ab, ab), dot(ac, ac));
    let to = [(ac[1] * bb - ab[1] * cc) / d, (ab[0] * cc - ac[0] * bb) / d];
    let (center, radius) = (add(c[0], to), len(to));
    let off = off_round(c, center, radius);
    let left = cross(ab, ac) > 0.0;
    let (u, w) = (sub(c[0], center), sub(c[3], center));
    let by = cross(u, w).atan2(dot(u, w)) * if left { 1.0 } else { -1.0 };
    let by = by.rem_euclid(TAU);
    let may = drawn_as_round(radius, by, len(ab).max(len(ac)));
    (off <= may).then_some(Round {
        center,
        radius,
        left,
        from: c[0],
        to: c[3],
        by,
        off,
        may,
    })
}

/// Which way `c` goes at its start, or at its end.
fn slope(c: &Cubic, end: bool) -> P2 {
    let mut c = *c;
    if end {
        c.reverse();
    }
    let other = (c[1..].iter()).find(|x| dist(**x, c[0]) > 1e-9 * (len(c[0]) + 1.0));
    let way = sub(*other.unwrap_or(&c[0]), c[0]);
    if end { mul(way, -1.0) } else { way }
}

fn corner(a: &Cubic, b: &Cubic) -> bool {
    let (u, v) = (slope(a, true), slope(b, false));
    dist(a[3], b[0]) > 1e-6 * (len(a[3]) + 1.0)
        || dot(u, v) <= 0.0
        || cross(u, v).abs() > SMOOTH * len(u) * len(v)
}

/// The half axes, square to each other and the long one first, of the ellipse
/// that `u` and `v` are paired half diameters of.
fn axes(u: P2, v: P2) -> [P2; 2] {
    let t = (2.0 * dot(u, v)).atan2(dot(u, u) - dot(v, v)) / 2.0;
    [t, t + PI / 2.0].map(|a| add(mul(u, a.cos()), mul(v, a.sin())))
}

/// How far `p` is from `c`, near `t` of it.
fn away(c: &Cubic, p: P2, t: f64) -> f64 {
    let (mut a, mut b) = ((t - 0.3).max(0.0), (t + 0.3).min(1.0));
    for _ in 0..24 {
        let (s, e) = (a + (b - a) / 3.0, b - (b - a) / 3.0);
        match dist(at(c, s), p) < dist(at(c, e), p) {
            true => b = e,
            false => a = s,
        }
    }
    dist(at(c, f64::midpoint(a, b)), p)
}

/// The smooth curve through points, as the CAD worker draws it: cubic, its bend
/// going on through every point, each stretch as long in the parameter as the
/// straight line between its ends, and not bent at an open end.
fn spline_through(points: &[P2], closed: bool) -> Vec<Cubic> {
    let n = points.len();
    if n < 2 {
        return Vec::new();
    }
    let round = closed && n > 2;
    let h: Vec<f64> = (0..n)
        .map(|i| dist(points[(i + 1) % n], points[i]).max(1e-9))
        .collect();
    let [x, y] = [0, 1].map(|k| {
        let v: Vec<f64> = points.iter().map(|p| p[k]).collect();
        slopes(&v, &h, round)
    });
    (0..if round { n } else { n - 1 })
        .map(|i| {
            let j = (i + 1) % n;
            let (a, b, k) = (points[i], points[j], h[i] / 3.0);
            [
                a,
                add(a, mul([x[i], y[i]], k)),
                sub(b, mul([x[j], y[j]], k)),
                b,
            ]
        })
        .collect()
}

/// The slopes at the points, for one coordinate.
fn slopes(v: &[f64], h: &[f64], closed: bool) -> Vec<f64> {
    let n = v.len();
    let rise = |i: usize| (v[(i + 1) % n] - v[i]) / h[i];
    let before = |i: usize| (i + n - 1) % n;
    let inside = |i: usize| {
        let (a, b) = (h[before(i)], h[i]);
        [
            b,
            2.0 * (a + b),
            a,
            3.0 * (b * rise(before(i)) + a * rise(i)),
        ]
    };
    if !closed {
        let rows: Vec<[f64; 4]> = (0..n)
            .map(|i| match i {
                0 => [0.0, 2.0, 1.0, 3.0 * rise(0)],
                i if i == n - 1 => [1.0, 2.0, 0.0, 3.0 * rise(n - 2)],
                i => inside(i),
            })
            .collect();
        return band(&rows);
    }
    // Round and round: the band with its two corners, which one more solution
    // takes out.
    let mut rows: Vec<[f64; 4]> = (0..n).map(inside).collect();
    let (low, high) = (rows[0][0], rows[n - 1][2]);
    let g = -rows[0][1];
    rows[0][1] -= g;
    rows[n - 1][1] -= low * high / g;
    let x = band(&rows);
    for (i, r) in rows.iter_mut().enumerate() {
        r[3] = match i {
            0 => g,
            i if i == n - 1 => high,
            _ => 0.0,
        };
    }
    let z = band(&rows);
    let k = (x[0] + low * x[n - 1] / g) / (1.0 + z[0] + low * z[n - 1] / g);
    x.iter().zip(z).map(|(a, z)| a - k * z).collect()
}

/// Solves a band of three: each row is what is before, on and after the
/// diagonal, and what they come to.
fn band(rows: &[[f64; 4]]) -> Vec<f64> {
    let mut c = Vec::with_capacity(rows.len());
    let mut d: Vec<f64> = Vec::with_capacity(rows.len());
    for (i, [low, mid, high, to]) in rows.iter().enumerate() {
        let (was_c, was_d) = match i {
            0 => (0.0, 0.0),
            i => (c[i - 1], d[i - 1]),
        };
        let m = mid - low * was_c;
        c.push(high / m);
        d.push((to - low * was_d) / m);
    }
    for i in (0..rows.len().saturating_sub(1)).rev() {
        d[i] -= c[i] * d[i + 1];
    }
    d
}

/// The place at `t` of `c`.
pub fn at(c: &Cubic, t: f64) -> P2 {
    let between = |a: P2, b: P2| add(a, mul(sub(b, a), t));
    let (p, q, r) = (
        between(c[0], c[1]),
        between(c[1], c[2]),
        between(c[2], c[3]),
    );
    between(between(p, q), between(q, r))
}

pub fn add(a: P2, b: P2) -> P2 {
    [a[0] + b[0], a[1] + b[1]]
}

pub fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub fn mul(a: P2, k: f64) -> P2 {
    [a[0] * k, a[1] * k]
}

fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

pub fn len(a: P2) -> f64 {
    a[0].hypot(a[1])
}

pub fn dist(a: P2, b: P2) -> f64 {
    len(sub(a, b))
}
