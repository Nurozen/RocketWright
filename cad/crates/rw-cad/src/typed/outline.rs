//! The wires of a program as the kernel's profiles, and what a profile must
//! weigh once it is swept.

use rw_part::worker::{ProgramPoint as P, ProgramSeg};
use solidcraft_kernel::api::{Loop2, Seg2, Vec2};

use super::program::{Path, Wire};
use super::spline::{DEGREE, Samples, control, fit};
use crate::vector::vec2;

/// A wire's pieces in order, and the segment of the program each is from.
#[derive(Clone, Debug)]
pub struct Traced {
    pub pieces: Vec<Seg2>,
    pub from: Vec<usize>,
    /// Where the pieces of one spline meet.
    joints: Vec<P>,
}

fn p(v: Vec2) -> P {
    [v.x, v.y]
}

/// The circle through three points: its centre, or nothing when they are on a
/// line.
fn centre(a: P, b: P, c: P) -> Option<P> {
    let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]]);
    let d = 2.0 * (u[0] * v[1] - u[1] * v[0]);
    let (uu, vv) = (u[0] * u[0] + u[1] * u[1], v[0] * v[0] + v[1] * v[1]);
    let x = (v[1] * uu - u[1] * vv) / d;
    let y = (u[0] * vv - v[0] * uu) / d;
    (x.is_finite() && y.is_finite()).then_some([a[0] + x, a[1] + y])
}

/// The arc from `a` through `m` to `b`. The program's own centre is rounded and
/// its ends are off that circle by as much, which the kernel would see as a gap.
fn arc(a: P, m: P, b: P, ccw: bool) -> Result<Seg2, String> {
    let c = centre(a, m, b).ok_or("an arc whose points lie on a line")?;
    let angle = |q: P| (q[1] - c[1]).atan2(q[0] - c[0]);
    let turn = std::f64::consts::TAU;
    let start = angle(a);
    let mut sweep = (angle(b) - start).rem_euclid(turn);
    if !ccw {
        sweep -= turn;
    }
    Ok(Seg2::Arc {
        center: vec2(c),
        radius: (a[0] - c[0]).hypot(a[1] - c[1]),
        start,
        sweep,
    })
}

fn samples(seg: &ProgramSeg) -> Result<Option<(Samples, bool)>, String> {
    let ProgramSeg::Spline {
        fit,
        params,
        check,
        check_params,
        tol,
        dev,
        reversed,
    } = seg
    else {
        return Ok(None);
    };
    let s = Samples::new((fit, params), (check, check_params), (*tol, *dev))?;
    Ok(Some((s, *reversed)))
}

fn whole(points: &[P]) -> Seg2 {
    let mut p = [vec2([0.0; 2]); DEGREE + 1];
    for (to, from) in p.iter_mut().zip(points) {
        *to = vec2(*from);
    }
    match points {
        [a, b, c, d] => Seg2::Cubic {
            p0: vec2(*a),
            p1: vec2(*b),
            p2: vec2(*c),
            p3: vec2(*d),
        },
        _ => Seg2::Bezier {
            n: points.len() as u8 - 1,
            p,
        },
    }
}

/// The wires as pieces, splines of one place in them fitted together. `beyond`
/// says of a point that no curve may go there. With `single`, a spline that one
/// piece follows to that share of its tolerance is one piece.
///
/// # Errors
/// What is wrong with a wire, or that the wires do not go together.
pub fn trace(
    wires: &[&Wire],
    beyond: &dyn Fn(P) -> bool,
    single: Option<f64>,
) -> Result<Vec<Traced>, String> {
    let empty = Traced {
        pieces: Vec::new(),
        from: Vec::new(),
        joints: Vec::new(),
    };
    let mut out = Vec::new();
    let mut open: Vec<(P, P, &[ProgramSeg])> = Vec::new();
    for w in wires {
        match &w.path {
            Path::Circle(c, r) => {
                let pieces = Loop2::circle(vec2(*c), *r).segs;
                out.push(Traced {
                    from: vec![0; pieces.len()],
                    pieces,
                    ..empty.clone()
                });
            }
            Path::Pieces(start, segs) => {
                open.push((*start, *start, segs));
                out.push(empty.clone());
            }
        }
    }
    if open.is_empty() {
        return Ok(out);
    }
    let count = open[0].2.len();
    if open.len() != wires.len() || open.iter().any(|o| o.2.len() != count) {
        return Err("sections of different kinds".to_owned());
    }
    for k in 0..count {
        let splines = (open.iter())
            .map(|o| samples(&o.2[k]))
            .collect::<Result<Option<Vec<_>>, _>>()?;
        let fitted = match splines {
            Some(all) => {
                let backwards: Vec<bool> = all.iter().map(|s| s.1).collect();
                let mut all: Vec<Samples> = all.into_iter().map(|s| s.0).collect();
                let one = single.and_then(|share| {
                    let one = all.iter().map(|s| s.single(share));
                    one.collect::<Option<Vec<Vec<P>>>>()
                });
                // Sections are joined piece by piece, so of one degree.
                let one = one.filter(|o| o.iter().all(|p| p.len() == o[0].len()));
                let pieces = match one {
                    Some(one) => one.into_iter().map(|p| vec![p]).collect(),
                    None => (fit(&mut all, beyond)?.into_iter())
                        .map(|c| c.iter().map(|p| p.to_vec()).collect())
                        .collect::<Vec<Vec<Vec<P>>>>(),
                };
                Some((pieces, backwards))
            }
            None => None,
        };
        for (i, ((_, now, segs), t)) in open.iter_mut().zip(&mut out).enumerate() {
            let mut push = |s: Seg2| {
                t.pieces.push(s);
                t.from.push(k);
            };
            *now = match &segs[k] {
                ProgramSeg::Line { to } => {
                    push(Seg2::Line {
                        a: vec2(*now),
                        b: vec2(*to),
                    });
                    *to
                }
                ProgramSeg::Arc { to, mid, ccw, .. } => {
                    push(arc(*now, *mid, *to, *ccw)?);
                    *to
                }
                ProgramSeg::Spline { .. } => {
                    let (pieces, backwards) =
                        fitted.as_ref().ok_or("sections of different kinds")?;
                    let mut pieces = pieces[i].clone();
                    if backwards[i] {
                        pieces.reverse();
                        pieces.iter_mut().for_each(|p| p.reverse());
                    }
                    for (n, q) in pieces.iter().enumerate() {
                        if n > 0 {
                            t.joints.push(q[0]);
                        }
                        push(whole(q));
                    }
                    let end = pieces.last().and_then(|p| p.last());
                    *end.ok_or("a spline without points")?
                }
            };
        }
    }
    let shut = |(start, end, _): &(P, P, &[ProgramSeg])| {
        (start[0] - end[0]).hypot(start[1] - end[1]) < 1e-6
    };
    if !open.iter().all(shut) {
        return Err("a wire that does not close".to_owned());
    }
    Ok(out)
}

impl Traced {
    pub fn outline(&self) -> Loop2 {
        Loop2 {
            segs: self.pieces.clone(),
        }
    }

    /// The other way round, as the kernel wants holes.
    #[must_use]
    pub fn turned(mut self) -> Traced {
        self.pieces.reverse();
        self.from.reverse();
        for s in &mut self.pieces {
            *s = match *s {
                Seg2::Line { a, b } => Seg2::Line { a: b, b: a },
                Seg2::Arc {
                    center,
                    radius,
                    start,
                    sweep,
                } => Seg2::Arc {
                    center,
                    radius,
                    start: start + sweep,
                    sweep: -sweep,
                },
                Seg2::Cubic { p0, p1, p2, p3 } => Seg2::Cubic {
                    p0: p3,
                    p1: p2,
                    p2: p1,
                    p3: p0,
                },
                Seg2::Bezier { n, mut p } => {
                    p[..=usize::from(n)].reverse();
                    Seg2::Bezier { n, p }
                }
                other @ Seg2::Conic { .. } => other,
            };
        }
        self
    }

    /// Whether two pieces that follow each other are one spline.
    pub fn one_curve(&self, a: &Seg2, b: &Seg2) -> bool {
        let ends = |s: &Seg2| match s {
            Seg2::Cubic { p0, p3, .. } => Some((p(*p0), p(*p3))),
            _ => None,
        };
        let (Some(a), Some(b)) = (ends(a), ends(b)) else {
            return false;
        };
        let meet = |q: P| q == b.0 || q == b.1;
        self.joints
            .iter()
            .any(|j| (*j == a.0 || *j == a.1) && meet(*j))
    }

    /// Points along the whole wire.
    pub fn points(&self) -> impl Iterator<Item = P> + '_ {
        let along = |s| [0.0, 0.25, 0.5, 0.75].map(|t| on(s, t).0);
        self.pieces.iter().flat_map(along)
    }
}

/// The point of a piece at `t` and how it moves there.
fn on(s: &Seg2, t: f64) -> (P, P) {
    match *s {
        Seg2::Line { a, b } => (
            [a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t],
            [b.x - a.x, b.y - a.y],
        ),
        Seg2::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let (sin, cos) = (start + sweep * t).sin_cos();
            (
                [center.x + radius * cos, center.y + radius * sin],
                [-radius * sweep * sin, radius * sweep * cos],
            )
        }
        Seg2::Cubic { p0, p1, p2, p3 } => {
            let q = [p(p0), p(p1), p(p2), p(p3)];
            let u = 1.0 - t;
            let along = |c: usize| {
                let d = [0, 1, 2].map(|i| 3.0 * (q[i + 1][c] - q[i][c]));
                d[0] * u * u + 2.0 * d[1] * u * t + d[2] * t * t
            };
            (super::spline::at(&q, t), [along(0), along(1)])
        }
        Seg2::Bezier { n, p: all } => {
            let q: Vec<P> = all[..=usize::from(n)].iter().map(|v| p(*v)).collect();
            let k = f64::from(n);
            let slope = |w: &[P]| [k * (w[1][0] - w[0][0]), k * (w[1][1] - w[0][1])];
            let d: Vec<P> = q.windows(2).map(slope).collect();
            (control(&q, t), control(&d, t))
        }
        // Nothing here makes one.
        Seg2::Conic { .. } => ([f64::NAN; 2], [f64::NAN; 2]),
    }
}

/// The sum over `pieces` of `of(point, its movement)`.
fn around(pieces: usize, at: &dyn Fn(usize, f64) -> (P, P), of: &dyn Fn(P, P) -> f64) -> f64 {
    // Gauss's five points, on an eighth of a piece at a time: exact for a cubic,
    // and to the last digits for an arc.
    const NODES: [(f64, f64); 5] = [
        (0.0, 0.568_888_888_888_888_9),
        (0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (-0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (0.906_179_845_938_664, 0.236_926_885_056_189_1),
        (-0.906_179_845_938_664, 0.236_926_885_056_189_1),
    ];
    const PARTS: usize = 8;
    let mut sum = 0.0;
    for i in 0..pieces {
        for part in 0..PARTS {
            for (x, w) in NODES {
                let t = (part as f64 + 0.5 + 0.5 * x) / PARTS as f64;
                let (q, d) = at(i, t);
                sum += w / 2.0 / PARTS as f64 * of(q, d);
            }
        }
    }
    sum
}

/// The area inside, positive when it runs counter-clockwise.
pub fn area(t: &Traced) -> f64 {
    let at = |i: usize, s: f64| on(&t.pieces[i], s);
    around(t.pieces.len(), &at, &|q, d| {
        0.5 * (q[0] * d[1] - q[1] * d[0])
    })
}

/// The area half way between two sections that are joined by straight lines.
pub fn area_between(a: &Traced, b: &Traced) -> f64 {
    let at = |i: usize, s: f64| {
        let ((p, d), (q, e)) = (on(&a.pieces[i], s), on(&b.pieces[i], s));
        let half = |x: P, y: P| [0.5 * (x[0] + y[0]), 0.5 * (x[1] + y[1])];
        (half(p, q), half(d, e))
    };
    around(a.pieces.len(), &at, &|q, d| {
        0.5 * (q[0] * d[1] - q[1] * d[0])
    })
}

/// The volume swept in one turn about the line through `o` along the unit
/// vector `d`, by Pappus.
pub fn turned_volume(t: &Traced, o: P, d: P) -> f64 {
    let at = |i: usize, s: f64| on(&t.pieces[i], s);
    let r = |q: P| (q[1] - o[1]) * d[0] - (q[0] - o[0]) * d[1];
    let sum = around(t.pieces.len(), &at, &|q, e| {
        let forward = e[0] * d[0] + e[1] * d[1];
        r(q) * r(q) * forward
    });
    std::f64::consts::PI * sum.abs()
}
