//! The surfaces that are known by a few numbers, each with two coordinates of
//! its own: across and along, on which a face is an outline in a plane.

use std::f64::consts::{FRAC_PI_4, PI, TAU};
use std::sync::Arc;

use libm::{acos, atan2, cos, sin, tan};

use super::fill::P2;
use super::net::Net;
use crate::place::Frame;
use crate::vector::{V3, add, cross, dist, dot, len, scale, sub, unit};

/// How much of the tolerance the two directions of a surface curved both ways
/// may take together. It is more than all of it because corners inside such a
/// face are then moved off the surface, to where the facets have as much of it
/// on one side as on the other (`Filler::centred`).
pub const BOTH: f64 = 1.2;

/// What one of the two directions may take.
const SHARE: f64 = BOTH / 2.0;

/// What a face lies on. Seen from the side `normal` points to, the first
/// coordinate runs counter-clockwise to the second, unless it is `mirrored`.
#[derive(Clone, Debug)]
pub enum Surface {
    Plane(Frame),
    /// The angle about z, and the height along it.
    Cylinder(Frame, f64),
    /// The angle about z and the height above the tip, which z runs away from,
    /// with the tangent of the half angle.
    Cone(Frame, f64),
    /// Seen from the point opposite z (a stereographic projection), which keeps
    /// circles round, so that good triangles there are good ones here.
    Sphere(Frame, f64),
    /// The angle about z and the angle round the tube from the outside; the
    /// other way round when `tube_first`, for a face that goes all the way round
    /// the tube, such as a pipe's bend. The second one is not less than `cut`.
    /// The ring's radius is negative on the inner part of a ring thinner than
    /// its tube, such as the side of a pointed nose. With a `seam` the face goes
    /// all the way round both, and is opened along the circle at `cut`.
    Torus {
        frame: Frame,
        major: f64,
        minor: f64,
        cut: f64,
        tube_first: bool,
        seam: bool,
    },
    /// A spline, in steps of its own ([`Net`]).
    Net(Arc<Net>),
}

/// The angle a flat facet may span on a circle of radius `r` and stay within
/// `chord` of it; an eighth of a turn at most.
pub fn span(r: f64, chord: f64) -> f64 {
    (2.0 * acos((1.0 - chord / r).max(0.0))).min(FRAC_PI_4)
}

/// `a` moved by whole turns to at least `from`.
fn after(a: f64, from: f64) -> f64 {
    let turns = ((from - a) / TAU).ceil();
    a + turns * TAU
}

impl Surface {
    /// The length of the circle the first coordinate runs on.
    pub fn around(&self) -> Option<f64> {
        match self {
            Surface::Plane(_) | Surface::Sphere(..) => None,
            Surface::Net(n) => n.around(),
            _ => Some(TAU),
        }
    }

    pub fn mirrored(&self) -> bool {
        matches!(
            self,
            Surface::Torus {
                tube_first: true,
                ..
            }
        )
    }

    /// The part of `p` along z, the distance from z, and the direction there.
    fn about(f: &Frame, p: V3) -> (f64, f64, V3) {
        let d = sub(p, f.origin);
        let h = dot(d, f.z);
        let out = sub(d, scale(f.z, h));
        (h, len(out), unit(out).unwrap_or(f.x))
    }

    pub fn flat(&self, p: V3) -> P2 {
        let positive = |a: f64| if a < 0.0 { a + TAU } else { a };
        let angle = |f: &Frame| {
            let d = sub(p, f.origin);
            positive(atan2(dot(d, f.y), dot(d, f.x)))
        };
        match self {
            Surface::Plane(f) => f.drop(p),
            Surface::Net(n) => n.nearest(p),
            Surface::Cylinder(f, _) | Surface::Cone(f, _) => [angle(f), f.height(p)],
            Surface::Sphere(f, r) => {
                let d = sub(p, f.origin);
                let k = 1.0 / (r + dot(d, f.z));
                [dot(d, f.x) * k, dot(d, f.y) * k]
            }
            Surface::Torus {
                frame,
                major,
                cut,
                tube_first,
                ..
            } => {
                let (h, out, _) = Surface::about(frame, p);
                let (ring, tube) = (angle(frame), positive(atan2(h, out - major)));
                if *tube_first {
                    [tube, after(ring, *cut)]
                } else {
                    [ring, after(tube, *cut)]
                }
            }
        }
    }

    pub fn at(&self, [u, v]: P2) -> V3 {
        let ring_at = |f: &Frame, a: f64, r: f64, h: f64| {
            let across = add(scale(f.x, r * cos(a)), scale(f.y, r * sin(a)));
            add(add(f.origin, across), scale(f.z, h))
        };
        let ring = |f: &Frame, r: f64, h: f64| ring_at(f, u, r, h);
        match self {
            Surface::Plane(f) => f.at([u, v]),
            Surface::Net(n) => n.local([u, v]).at,
            Surface::Cylinder(f, r) => ring(f, *r, v),
            Surface::Cone(f, t) => ring(f, v * t, v),
            Surface::Sphere(f, r) => {
                let k = 2.0 / (1.0 + u * u + v * v);
                let d = add(
                    add(scale(f.x, u * k), scale(f.y, v * k)),
                    scale(f.z, k - 1.0),
                );
                add(f.origin, scale(d, *r))
            }
            Surface::Torus {
                frame,
                major,
                minor,
                tube_first,
                ..
            } => {
                let (a, w) = if *tube_first { (v, u) } else { (u, v) };
                ring_at(frame, a, major + minor * cos(w), minor * sin(w))
            }
        }
    }

    /// The unit normal at the point of the surface nearest `p`, away from the
    /// axis or centre.
    pub fn normal(&self, p: V3) -> V3 {
        match self {
            Surface::Plane(f) => f.z,
            Surface::Net(n) => n.normal_at(n.nearest(p)),
            Surface::Cylinder(f, _) => Surface::about(f, p).2,
            Surface::Cone(f, t) => {
                let out = Surface::about(f, p).2;
                unit(sub(out, scale(f.z, *t))).unwrap_or(out)
            }
            Surface::Sphere(f, _) => unit(sub(p, f.origin)).unwrap_or(f.z),
            Surface::Torus { frame, major, .. } => {
                let (h, out, way) = Surface::about(frame, p);
                let d = add(scale(way, out - major), scale(frame.z, h));
                unit(d).unwrap_or(way)
            }
        }
    }

    /// How far `p` is from the surface, more than 0 on the side of the normal.
    pub fn off(&self, p: V3) -> f64 {
        match self {
            Surface::Plane(f) => f.height(p),
            Surface::Net(n) => {
                let at = n.nearest(p);
                dot(sub(p, n.local(at).at), n.normal_at(at))
            }
            Surface::Cylinder(f, r) => Surface::about(f, p).1 - r,
            Surface::Cone(f, t) => {
                let (h, out, _) = Surface::about(f, p);
                (out - h * t) / (1.0 + t * t).sqrt()
            }
            Surface::Sphere(f, r) => len(sub(p, f.origin)) - r,
            Surface::Torus {
                frame,
                major,
                minor,
                ..
            } => {
                let (h, out, _) = Surface::about(frame, p);
                (out - major).hypot(h) - minor
            }
        }
    }

    /// The normal at the place `p`.
    pub fn normal_at(&self, p: P2) -> V3 {
        match self {
            Surface::Net(n) => n.normal_at(p),
            _ => self.normal(self.at(p)),
        }
    }

    /// [`Self::off`] of a point that is about over the place `at`.
    pub fn off_at(&self, p: V3, at: P2) -> f64 {
        match self {
            Surface::Net(n) => {
                let here = n.local(at);
                let normal = here.normal().unwrap_or_else(|| n.normal_at(at));
                dot(sub(p, here.at), normal)
            }
            _ => self.off(p),
        }
    }

    pub fn onto(&self, p: V3) -> V3 {
        match self {
            Surface::Net(n) => n.local(n.nearest(p)).at,
            _ => sub(p, scale(self.normal(p), self.off(p))),
        }
    }

    /// The heights at which all of the first coordinate is one point: the tip of
    /// a cone, the points of a ring that closes on its axis.
    pub fn tips(&self) -> Vec<f64> {
        match self {
            Surface::Cone(..) => vec![0.0],
            Surface::Net(n) => n.tips(),
            Surface::Torus {
                major,
                minor,
                cut,
                tube_first: false,
                ..
            } if major.abs() < *minor => {
                let a = acos(-major / minor);
                vec![after(a, *cut), after(-a, *cut)]
            }
            _ => Vec::new(),
        }
    }
}

/// How far apart the corners of a face may be, for facets within the tolerance.
#[derive(Clone, Copy, Debug)]
pub struct Steps {
    /// In the first coordinate, and in the second; of a sphere the first is an
    /// angle at its centre in any direction.
    pub most: P2,
    /// Turns the coordinates into about millimetres.
    pub weigh: P2,
    /// The face needs corners inside its outline.
    pub inside: bool,
}

impl Steps {
    /// Of a face no part of which is farther than `far` from the axis.
    ///
    /// On a surface curved both ways a facet's longest side goes across both, so
    /// each may take only its share.
    pub fn new(s: &Surface, chord: f64, far: f64) -> Steps {
        let free = f64::INFINITY;
        let (most, weigh, inside) = match s {
            Surface::Plane(_) => ([free; 2], [1.0; 2], false),
            Surface::Cylinder(_, r) => ([span(*r, chord), free], [*r, 1.0], false),
            Surface::Cone(_, t) => ([span(far, chord), free], [far, (1.0 + t * t).sqrt()], false),
            Surface::Sphere(_, r) => ([span(*r, SHARE * chord), free], [*r; 2], true),
            Surface::Torus {
                major,
                minor,
                tube_first,
                ..
            } => {
                let each = SHARE * chord;
                let mut most = [span(major + minor, each), span(*minor, each)];
                if *tube_first {
                    most.swap(0, 1);
                }
                // Cells of the grid count as squares, whatever their shape.
                (most, most.map(|m| 1.0 / m), true)
            }
            Surface::Net(n) => {
                let (most, inside) = n.steps(chord);
                let weigh = if inside {
                    most.map(|m| 1.0 / m)
                } else {
                    n.size()
                };
                (most, weigh, inside)
            }
        };
        Steps {
            most,
            weigh,
            inside,
        }
    }

    /// How many steps it takes from `a` to `b`, as a fraction.
    pub fn between(&self, s: &Surface, a: V3, b: V3) -> f64 {
        if let Surface::Sphere(f, _) = s {
            let (a, b) = (sub(a, f.origin), sub(b, f.origin));
            return atan2(len(cross(a, b)), dot(a, b)) / self.most[0];
        }
        if matches!(s, Surface::Plane(_)) {
            return 0.0;
        }
        // At its tip a surface has every angle about the axis.
        let at_tip = |p: V3| match s {
            Surface::Cone(f, _) | Surface::Torus { frame: f, .. } => Surface::about(f, p).1 < 1e-6,
            Surface::Net(_) => (s.tips().iter()).any(|v| dist(s.at([0.0, *v]), p) < 1e-6),
            _ => false,
        };
        let any = at_tip(a) || at_tip(b);
        let (a, b) = (s.flat(a), s.flat(b));
        if matches!(s, Surface::Net(_)) {
            let across = (a[0] - b[0]).abs();
            let across = s.around().map_or(across, |t| across.min(t - across));
            let across = if any { 0.0 } else { across / self.most[0] };
            return across.max((a[1] - b[1]).abs() / self.most[1]);
        }
        let round = |d: f64| {
            let d = d.abs() % TAU;
            d.min(TAU - d)
        };
        let share = |of: usize| round(a[of] - b[of]) / self.most[of];
        let ring = usize::from(matches!(
            s,
            Surface::Torus {
                tube_first: true,
                ..
            }
        ));
        let across = if any { 0.0 } else { share(ring) };
        match s {
            Surface::Torus { .. } => across.max(share(1 - ring)),
            _ => across,
        }
    }
}

/// Corners inside a face that is curved both ways, before those that are outside
/// or too near the outline are left out. `rows` has the first coordinate of
/// the corners the outline already has on its longest row.
pub fn grid(s: &Surface, steps: &Steps, chord: f64, outline: &[P2], rows: &[f64]) -> Vec<P2> {
    match s {
        Surface::Sphere(..) => {
            let far = |p: &P2| 2.0 * libm::atan(p[0].hypot(p[1]));
            let reach = outline.iter().map(far).fold(0.0, f64::max).min(PI);
            let rings = (reach / steps.most[0]).ceil().max(1.0);
            let mut out = vec![[0.0; 2]];
            for j in 1..rings as usize {
                let a = reach * j as f64 / rings;
                let n = (TAU * sin(a) / steps.most[0]).ceil().max(3.0) as usize;
                let r = tan(a / 2.0);
                for i in 0..n {
                    // Every other ring half a step on, as in a honeycomb.
                    let t = TAU * (i as f64 + 0.5 * (j % 2) as f64) / n as f64;
                    out.push([r * cos(t), r * sin(t)]);
                }
            }
            out
        }
        Surface::Torus { .. } | Surface::Net(_) => {
            let ends = |of: usize| {
                let all = outline.iter().map(|p| p[of]);
                all.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| {
                    (l.min(v), h.max(v))
                })
            };
            let (low, high) = ends(1);
            let round = s.around().map_or_else(|| Err(ends(0)), Ok);
            let columns = columns(rows, steps.most[0], round);
            // How far apart the columns are.
            let wide = match round {
                Ok(turn) => turn / columns.len() as f64,
                Err((low, high)) => (high - low) / (columns.len() + 1) as f64,
            };
            let all = BOTH * chord;
            let flat = |r: f64, step: f64| r.max(0.0) * (1.0 - cos((step / 2.0).min(PI)));
            // What a step across takes of the tolerance in the row at `v`, and
            // how far it is then to the next.
            let taken = |v: f64, across: f64| match s {
                Surface::Torus {
                    major,
                    minor,
                    tube_first,
                    ..
                } if !tube_first => flat(major + minor * cos(v), across),
                Surface::Torus { minor, .. } => flat(*minor, across),
                Surface::Net(n) => all - n.left(across, 0.0, all),
                _ => 0.0,
            };
            let next = |across: f64, taken: f64| match s {
                Surface::Torus {
                    major,
                    minor,
                    tube_first,
                    ..
                } => {
                    let along = if *tube_first { major + minor } else { *minor };
                    span(along, all - taken)
                }
                Surface::Net(n) => n.along(across, all),
                _ => steps.most[1],
            };
            let heights = |most: f64| {
                let n = ((high - low) / most - 1e-9).ceil().max(1.0);
                (1..n as usize).map(move |j| low + (high - low) * j as f64 / n)
            };
            // Every second corner of the rim, or fewer, can be enough for a row.
            let thinned = |k: &usize| round.is_ok() && columns.len().is_multiple_of(*k);
            let mut best: Option<(usize, Vec<(f64, usize)>)> = None;
            for k in (1..=4).filter(|k| *k == 1 || thinned(k)) {
                let across = wide * k as f64;
                let most =
                    (0..=32).map(|i| taken(low + (high - low) * f64::from(i) / 32.0, across));
                let most = most.fold(0.0, f64::max);
                if k > 1 && most > 0.8 * all {
                    break;
                }
                let most = next(across, most.min(0.5 * all));
                let fits = |v: f64, k: &usize| {
                    thinned(k) && next(wide * *k as f64, taken(v, wide * *k as f64)) >= most
                };
                let rows = heights(most)
                    .map(|v| (v, (k..=4).rev().find(|k| fits(v, k)).unwrap_or(k)))
                    .collect::<Vec<_>>();
                let corners = rows.iter().map(|(_, k)| columns.len() / k).sum();
                if best.as_ref().is_none_or(|(n, _)| corners < *n) {
                    best = Some((corners, rows));
                }
            }
            // A spline that is twisted in one place more than in another: every
            // column, or every row, gets the corners it needs itself.
            if let Surface::Net(n) = s {
                let least = best.as_ref().map_or(usize::MAX, |(n, _)| *n);
                if let Some(own) = by_twist(n, &columns, wide, [low, high], round, steps, all)
                    && own.len() < least
                {
                    return own;
                }
            }
            let rows = best.map(|(_, rows)| rows).unwrap_or_default();
            let row = |(v, k): (f64, usize)| columns.iter().step_by(k).map(move |u| [*u, v]);
            rows.into_iter().flat_map(row).collect()
        }
        _ => Vec::new(),
    }
}

/// The fewest corners for a net between two heights with a grid that is not as
/// fine everywhere: `columns` a step `wide` apart, or rows as far apart as
/// `steps` allows, each with corners of its own.
fn by_twist(
    n: &Net,
    columns: &[f64],
    wide: f64,
    [low, high]: P2,
    round: Result<f64, (f64, f64)>,
    steps: &Steps,
    all: f64,
) -> Option<Vec<P2>> {
    // Even places between two ends, the ends left out.
    let even = |low: f64, high: f64, n: usize| {
        (1..n).map(move |j| low + (high - low) * j as f64 / n as f64)
    };
    let whole = n.size_in_steps();
    let share = |of: usize, long: f64| long / whole[of];
    let some = |cells: usize, part: f64| (cells as f64 * part - 1e-9).ceil().max(1.0) as usize;
    let up = columns.iter().flat_map(|u| {
        let cells = some(n.cells(0, *u, wide, all), share(1, high - low));
        even(low, high, cells).map(|v| [*u, v])
    });
    let up: Vec<P2> = up.collect();
    // Round a closed one a row has to begin somewhere, so only columns do there.
    let Err((left, right)) = round else {
        return Some(up);
    };
    let rows = ((high - low) / steps.most[1] - 1e-9).ceil().max(1.0) as usize;
    let tall = (high - low) / rows as f64;
    let flat = even(low, high, rows).flat_map(|v| {
        let cells = some(n.cells(1, v, tall, all), share(0, right - left));
        even(left, right, cells).map(move |u| [u, v])
    });
    let flat: Vec<P2> = flat.collect();
    Some(if flat.len() < up.len() { flat } else { up })
}

/// Places no farther apart than `most`, round a circle of length `Ok` or between
/// two `Err`: those in `given`, and even ones between where they leave a gap.
fn columns(given: &[f64], most: f64, on: Result<f64, (f64, f64)>) -> Vec<f64> {
    let mut given = given.to_vec();
    given.sort_by(f64::total_cmp);
    given.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    if let Err((low, high)) = on
        && given.is_empty()
    {
        given = vec![low, high];
    }
    let first = given.first().copied().unwrap_or(0.0);
    let mut out = Vec::new();
    for (i, a) in given.iter().enumerate() {
        let next = given.get(i + 1).copied();
        let Some(b) = next.or(on.ok().map(|turn| first + turn)) else {
            out.push(*a);
            break;
        };
        let n = ((b - a) / most - 1e-6).ceil().max(1.0);
        out.extend((0..n as usize).map(|k| a + (b - a) * k as f64 / n));
    }
    if let Ok(turn) = on {
        if out.is_empty() {
            let n = (turn / most / 4.0).ceil() * 4.0;
            out.extend((0..n as usize).map(|k| turn * k as f64 / n));
        }
        for u in &mut out {
            if *u >= turn {
                *u -= turn;
            }
        }
    }
    out
}
