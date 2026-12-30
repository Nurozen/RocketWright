//! The surfaces that are known by a few numbers, each with two coordinates of
//! its own: across and along, on which a face is an outline in a plane.

use std::f64::consts::{FRAC_PI_4, PI, TAU};

use libm::{acos, atan2, cos, sin, tan};

use super::fill::P2;
use crate::place::Frame;
use crate::vector::{V3, add, cross, dot, len, scale, sub, unit};

/// What a face lies on. Seen from the side `normal` points to, the first
/// coordinate runs counter-clockwise to the second, unless it is `mirrored`.
#[derive(Clone, Copy, Debug)]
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
    /// its tube, such as the side of a pointed nose.
    Torus {
        frame: Frame,
        major: f64,
        minor: f64,
        cut: f64,
        tube_first: bool,
    },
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
            _ => Some(TAU),
        }
    }

    pub fn curved_twice(&self) -> bool {
        matches!(self, Surface::Sphere(..) | Surface::Torus { .. })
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

    pub fn onto(&self, p: V3) -> V3 {
        sub(p, scale(self.normal(p), self.off(p)))
    }

    /// The heights at which all of the first coordinate is one point: the tip of
    /// a cone, the points of a ring that closes on its axis.
    pub fn tips(&self) -> Vec<f64> {
        match self {
            Surface::Cone(..) => vec![0.0],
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
}

impl Steps {
    /// Of a face no part of which is farther than `far` from the axis.
    ///
    /// On a surface curved both ways a facet's longest side goes across both, so
    /// each may take half of the tolerance.
    pub fn new(s: &Surface, chord: f64, far: f64) -> Steps {
        let free = f64::INFINITY;
        match s {
            Surface::Plane(_) => Steps {
                most: [free; 2],
                weigh: [1.0; 2],
            },
            Surface::Cylinder(_, r) => Steps {
                most: [span(*r, chord), free],
                weigh: [*r, 1.0],
            },
            Surface::Cone(_, t) => Steps {
                most: [span(far, chord), free],
                weigh: [far, (1.0 + t * t).sqrt()],
            },
            Surface::Sphere(_, r) => Steps {
                most: [span(*r, chord / 2.0), free],
                weigh: [*r; 2],
            },
            Surface::Torus {
                major,
                minor,
                tube_first,
                ..
            } => {
                let mut most = [span(major + minor, chord / 2.0), span(*minor, chord / 2.0)];
                if *tube_first {
                    most.swap(0, 1);
                }
                // Cells of the grid count as squares, whatever their shape.
                Steps {
                    most,
                    weigh: most.map(|m| 1.0 / m),
                }
            }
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
            _ => false,
        };
        let any = at_tip(a) || at_tip(b);
        let (a, b) = (s.flat(a), s.flat(b));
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
        Surface::Torus {
            major,
            minor,
            tube_first,
            ..
        } => {
            let v = outline.iter().map(|p| p[1]);
            let (low, high) = v.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| {
                (l.min(v), h.max(v))
            });
            let n = ((high - low) / steps.most[1] - 1e-9).ceil().max(1.0);
            let columns = columns(rows, steps.most[0]);
            let mut out = Vec::new();
            for j in 1..n as usize {
                let v = low + (high - low) * j as f64 / n;
                // Nearer the axis there is room for fewer.
                let here = (major + minor * cos(v)).max(0.0);
                let few = [4, 2, 1].into_iter().find(|k| {
                    !tube_first
                        && columns.len().is_multiple_of(*k)
                        && *k as f64 * TAU / columns.len() as f64 <= span(here, chord / 2.0)
                });
                let few = few.unwrap_or(1);
                out.extend(columns.iter().step_by(few).map(|u| [*u, v]));
            }
            out
        }
        _ => Vec::new(),
    }
}

/// Places round a circle no farther apart than `most`: those in `given`, and
/// even ones between where they leave a gap.
fn columns(given: &[f64], most: f64) -> Vec<f64> {
    let mut given = given.to_vec();
    given.sort_by(f64::total_cmp);
    given.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let first = given.first().copied().unwrap_or(0.0);
    let mut out = Vec::new();
    for (i, a) in given.iter().enumerate() {
        let b = given.get(i + 1).copied().unwrap_or(first + TAU);
        let n = ((b - a) / most - 1e-6).ceil().max(1.0);
        out.extend((0..n as usize).map(|k| a + (b - a) * k as f64 / n));
    }
    if out.is_empty() {
        let n = (TAU / most / 4.0).ceil() * 4.0;
        out.extend((0..n as usize).map(|k| TAU * k as f64 / n));
    }
    for u in &mut out {
        if *u >= TAU {
            *u -= TAU;
        }
    }
    out
}
