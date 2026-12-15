//! Typed meridians of the shaped bodies of revolution: nose cones,
//! transitions and tanks. They are the typed siblings of
//! [`crate::profile::nose_profile`], [`crate::profile::transition_profile`]
//! and [`crate::profile::tank_profile`], which stay as they are for display
//! and mass.
//!
//! A meridian here is the section of the part's material by a half-plane
//! through its axis, as closed [`Contour2`] paths in `[x, r]`: `x` along the
//! axis, +aft, from the fore end of the shaped length, and `r` the radius.
//! A fore shoulder lies at `x < 0`. Each path runs counter-clockwise: aft
//! along the cavity or the axis, out across the aft end, and back along the
//! outer wall. Lengths are metres.
//!
//! What is typed:
//! - a conical wall is one line; a tangent or secant ogive one circular arc
//!   ([`crate::nose_det::ogive_arc`]); every other shape is sampled on the
//!   curve, as finely as the tolerance asks;
//! - the cavity of a shell is the offset of that same segment by the wall
//!   thickness, measured normal to the wall: a parallel line, a concentric
//!   arc, or samples of the offset curve. Where the offset stops short of an
//!   end plane it is carried on to it (a line straight on, an arc along its
//!   circle, a sampled curve along its end tangent), or, where that cannot
//!   reach the plane above the axis, held at its radius. Where it passes the
//!   axis the tip is solid. The display's cavity is the offset of a polyline
//!   held at its end radius instead, so the two differ by a sliver at an end
//!   the wall does not meet squarely;
//! - a shoulder is a tube on the end plane, with its bore and its cap; a
//!   tank's cavity is the model's own smaller capsule.
//!
//! One contour per connected region. A shoulder that shares no width of the
//! end plane with the wall it sits on (a gap, or the wall's inner edge
//! exactly on the shoulder's outer edge) is a region of its own, and the
//! contours come back fore to aft. Nothing is added to join them.
//!
//! Determinism: `+ - * /`, comparisons and [`crate::det`] only.

use rw_model::{EndCap, EvalShoulder, NoseShape};

use crate::det;
use crate::nose_det::{effective_param, ellipsoid_radius, ogive_arc, shape_radius, shape_tangent};
use crate::sample::{Refine, Samples, sample};
use crate::segments::{Contour2, Point2, Seg2};

/// Points closer than this on both axes are one point: the nanometre an
/// exported part is rounded to (the same grid as `contours.rs`). Two radii
/// of an end plane closer than this do not overlap.
const MERGE: f64 = 1.0e-9;

/// How far an arc's ends may sit from its circle once neighbours within
/// [`MERGE`] have been drawn together.
const ARC_TOL: f64 = 4.0 * MERGE;

/// A sampled curve is refined to this fraction of the tolerance asked for,
/// so a mesh backend has the rest of it to thin the samples with.
const SAMPLE_SHARE: f64 = 0.5;

/// Steps of the first search along an offset curve for where it leaves the
/// axis or an end plane; each find is then closed in by bisection.
const SCAN: usize = 256;

/// Halvings of a bracket: past the last bit of any parameter in 0..1.
const BISECTIONS: u32 = 64;

/// An offset point this much nearer than the wall thickness to an end of the
/// wall lies inside the wall's own corner there (as a fraction of the
/// thickness; the slack keeps rounding from deciding).
const INSIDE: f64 = 1.0 - 1.0e-9;

fn merged(a: Point2, b: Point2) -> bool {
    (a[0] - b[0]).abs() <= MERGE && (a[1] - b[1]).abs() <= MERGE
}

fn same(a: Point2, b: Point2) -> bool {
    a[0] == b[0] && a[1] == b[1]
}

fn dist(a: Point2, b: Point2) -> f64 {
    det::hypot(a[0] - b[0], a[1] - b[1])
}

/// Twice the signed area of the triangle `a b c`.
fn cross(a: Point2, b: Point2, c: Point2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// The sampling a curve gets: the tolerance's share, or the count as given.
fn curve_refine(refine: Refine) -> Refine {
    match refine {
        Refine::Tol(tol) => Refine::Tol(SAMPLE_SHARE * tol),
        Refine::Count(n) => Refine::Count(n),
    }
}

/// The samples with their two ends put exactly on `first` and `last`: the
/// stated corner, where the curve's own value is a last bit away from it.
fn pinned(mut samples: Samples, first: Point2, last: Point2) -> Samples {
    if let Some(p) = samples.points.first_mut() {
        *p = first;
    }
    if let Some(p) = samples.points.last_mut() {
        *p = last;
    }
    samples
}

/// An open chain of typed segments from `start`.
#[derive(Debug, Clone)]
struct Chain {
    start: Point2,
    segs: Vec<Seg2>,
}

impl Chain {
    fn new(start: Point2) -> Self {
        Self {
            start,
            segs: Vec::new(),
        }
    }

    fn end(&self) -> Point2 {
        self.segs.last().and_then(Seg2::end).unwrap_or(self.start)
    }

    /// A line to `to`, unless the chain is already there.
    fn line(&mut self, to: Point2) {
        if !merged(self.end(), to) {
            self.segs.push(Seg2::Line { to });
        }
    }

    /// Appends a segment that starts at the chain's end. One that ends where
    /// it starts is left out; a sampled segment's first point becomes the
    /// chain's end exactly.
    fn push(&mut self, seg: Seg2) {
        let at = self.end();
        match seg {
            Seg2::Line { to } => self.line(to),
            Seg2::Arc { to, .. } => {
                if !merged(at, to) {
                    self.segs.push(seg);
                }
            }
            Seg2::Sampled {
                mut points,
                params,
                max_dev,
            } => {
                let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
                    return;
                };
                if points.len() < 2 || merged(at, last) {
                    return;
                }
                if merged(at, first) {
                    points[0] = at;
                } else {
                    self.segs.push(Seg2::Line { to: first });
                }
                self.segs.push(Seg2::Sampled {
                    points,
                    params,
                    max_dev,
                });
            }
        }
    }

    /// Appends another chain, with a line to its start if it begins
    /// elsewhere.
    fn extend(&mut self, other: Chain) {
        self.line(other.start);
        for seg in other.segs {
            self.push(seg);
        }
    }

    /// The same chain travelled from its end to its start.
    fn reversed(self) -> Chain {
        let mut nodes = vec![self.start];
        nodes.extend(self.segs.iter().filter_map(Seg2::end));
        let mut out = Chain::new(self.end());
        for (seg, from) in self.segs.into_iter().zip(nodes).rev() {
            out.segs.push(match seg {
                Seg2::Line { .. } => Seg2::Line { to: from },
                Seg2::Arc {
                    center,
                    radius,
                    ccw,
                    ..
                } => Seg2::Arc {
                    to: from,
                    center,
                    radius,
                    ccw: !ccw,
                },
                Seg2::Sampled {
                    mut points,
                    params,
                    max_dev,
                } => {
                    points.reverse();
                    // Parameters must still rise: count them from the far end.
                    let sum = params.first().copied().unwrap_or(0.0)
                        + params.last().copied().unwrap_or(0.0);
                    let params = params.iter().rev().map(|p| sum - p).collect();
                    Seg2::Sampled {
                        points,
                        params,
                        max_dev,
                    }
                }
            });
        }
        out
    }

    /// Every `x` replaced by `scale * x + shift`; `scale` is 1 or -1, and -1
    /// (a mirror) turns each arc the other way.
    fn mapped(self, scale: f64, shift: f64) -> Chain {
        let f = |p: Point2| [scale * p[0] + shift, p[1]];
        let flip = scale < 0.0;
        Chain {
            start: f(self.start),
            segs: self
                .segs
                .into_iter()
                .map(|seg| match seg {
                    Seg2::Line { to } => Seg2::Line { to: f(to) },
                    Seg2::Arc {
                        to,
                        center,
                        radius,
                        ccw,
                    } => Seg2::Arc {
                        to: f(to),
                        center: f(center),
                        radius,
                        ccw: ccw != flip,
                    },
                    Seg2::Sampled {
                        points,
                        params,
                        max_dev,
                    } => Seg2::Sampled {
                        points: points.into_iter().map(f).collect(),
                        params,
                        max_dev,
                    },
                })
                .collect(),
        }
    }

    /// The chain mirrored (`x` to `about - x`) and travelled the other way,
    /// so that it still runs fore to aft.
    fn flipped(self, about: f64) -> Chain {
        self.mapped(-1.0, about).reversed()
    }

    /// The chain closed back to its start as a contour: the end is drawn
    /// onto the start when it is within [`MERGE`] of it and joined by a line
    /// otherwise, and lines that run straight on are made one. `None` when
    /// what is left is not a valid counter-clockwise path of positive area.
    fn closed(mut self) -> Option<Contour2> {
        let mut start = self.start;
        loop {
            let end = self.end();
            if same(end, start) {
                break;
            }
            if !merged(end, start) {
                self.segs.push(Seg2::Line { to: start });
                break;
            }
            // Within a nanometre: the last segment ends on the start itself.
            let n = self.segs.len();
            let before = if n >= 2 {
                self.segs[n - 2].end()?
            } else {
                start
            };
            match self.segs.last_mut()? {
                Seg2::Line { to } => {
                    if same(before, start) {
                        // The line would have no length left.
                        self.segs.pop();
                        continue;
                    }
                    *to = start;
                }
                Seg2::Arc { to, .. } => *to = start,
                Seg2::Sampled { points, .. } => *points.last_mut()? = start,
            }
            break;
        }
        // Lines that continue each other become one line.
        let mut out: Vec<Seg2> = Vec::with_capacity(self.segs.len());
        let mut from = start; // where the last segment of `out` starts
        let mut at = start;
        for seg in self.segs {
            let to = seg.end()?;
            if let (Some(Seg2::Line { to: last }), Seg2::Line { .. }) = (out.last_mut(), &seg)
                && cross(from, at, to) == 0.0
            {
                *last = to;
                at = to;
                continue;
            }
            from = at;
            at = to;
            out.push(seg);
        }
        // The same across the start: a last line that the first continues.
        if out.len() > 2
            && let (Some(Seg2::Line { to: first }), Some(Seg2::Line { .. })) =
                (out.first(), out.last())
        {
            let before = out[out.len() - 2].end()?;
            if cross(before, start, *first) == 0.0 {
                out.pop();
                start = before;
            }
        }
        let contour = Contour2::Path { start, segs: out };
        (contour.validate(ARC_TOL).is_ok() && twice_area(&contour) > 0.0).then_some(contour)
    }
}

/// Twice the signed area of the polygon through a path's corners, the
/// points of its sampled segments and the middle of each arc: enough to tell
/// which way the path runs and that it encloses something.
fn twice_area(contour: &Contour2) -> f64 {
    let Contour2::Path { start, segs } = contour else {
        return 0.0;
    };
    let mut p = vec![*start];
    let mut at = *start;
    for seg in segs {
        match seg {
            Seg2::Line { to } => p.push(*to),
            Seg2::Arc {
                to, center, radius, ..
            } => {
                // An arc here turns less than half a circle, so its middle
                // is on the ray from the centre through its chord's middle.
                let m = [
                    0.5 * (at[0] + to[0]) - center[0],
                    0.5 * (at[1] + to[1]) - center[1],
                ];
                let l = det::hypot(m[0], m[1]);
                if l > 0.0 {
                    p.push([center[0] + m[0] / l * radius, center[1] + m[1] / l * radius]);
                }
                p.push(*to);
            }
            Seg2::Sampled { points, .. } => p.extend(points.iter().skip(1)),
        }
        at = *p.last().unwrap_or(start);
    }
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// One stretch of a part between two planes across the axis: the material
/// between `lower` (the cavity wall, or the axis) and `upper` (the outer
/// wall). Both run fore to aft, start in the fore plane and end in the aft
/// plane.
#[derive(Debug, Clone)]
struct Piece {
    lower: Chain,
    upper: Chain,
}

impl Piece {
    fn solid(upper: Chain) -> Self {
        let mut lower = Chain::new([upper.start[0], 0.0]);
        lower.line([upper.end()[0], 0.0]);
        Self { lower, upper }
    }

    fn flipped(self, about: f64) -> Self {
        Self {
            lower: self.lower.flipped(about),
            upper: self.upper.flipped(about),
        }
    }

    /// The closed contour of the piece: aft along `lower`, out across the
    /// aft plane, fore along `upper`, in across the fore plane.
    fn closed(self) -> Option<Contour2> {
        let mut path = self.lower;
        path.extend(self.upper.reversed());
        path.closed()
    }
}

/// Joins pieces that follow each other fore to aft into connected regions
/// and closes each. Two neighbours are one region when the radii they cover
/// in their common plane overlap by more than [`MERGE`].
fn assemble(pieces: Vec<Piece>) -> Vec<Contour2> {
    let mut regions: Vec<Piece> = Vec::new();
    for piece in pieces {
        let joined = regions.last_mut().filter(|region| {
            let (a_lo, a_hi) = (region.lower.end()[1], region.upper.end()[1]);
            let (b_lo, b_hi) = (piece.lower.start[1], piece.upper.start[1]);
            a_hi.min(b_hi) - a_lo.max(b_lo) > MERGE
        });
        match joined {
            Some(region) => {
                region.lower.extend(piece.lower);
                region.upper.extend(piece.upper);
            }
            None => regions.push(piece),
        }
    }
    regions.into_iter().filter_map(Piece::closed).collect()
}

/// A shoulder tube standing aft of the plane `x = xb`: its wall, its bore
/// and, when capped, the disc that closes its far end. `None` when it has no
/// material.
fn shoulder_piece(xb: f64, sh: &EvalShoulder) -> Option<Piece> {
    let rs = 0.5 * sh.od;
    let xe = xb + sh.length;
    if !(sh.length > MERGE && rs > MERGE) {
        return None;
    }
    let mut upper = Chain::new([xb, rs]);
    upper.line([xe, rs]);
    let bore = rs - sh.thickness;
    // No wall thickness, or one that fills the tube, is a solid plug.
    if sh.thickness <= 0.0 || bore <= MERGE {
        return Some(Piece::solid(upper));
    }
    if rs - bore <= MERGE {
        return None;
    }
    let mut lower = Chain::new([xb, bore]);
    if sh.capped {
        let xc = (xe - sh.thickness).max(xb);
        if xc - xb <= MERGE {
            return Some(Piece::solid(upper));
        }
        lower.line([xc, bore]);
        lower.line([xc, 0.0]);
        lower.line([xe, 0.0]);
    } else {
        lower.line([xe, bore]);
    }
    Some(Piece { lower, upper })
}

/// A shoulder with a length and a diameter, as `profile.rs` asks.
fn shoulder_ok(sh: Option<&EvalShoulder>) -> Option<&EvalShoulder> {
    sh.filter(|s| s.length > 0.0 && s.od > 0.0)
}

fn shoulder_finite(sh: Option<&EvalShoulder>) -> bool {
    sh.is_none_or(|s| s.length.is_finite() && s.od.is_finite() && s.thickness.is_finite())
}

/// The shaped wall of a nose or transition in tip coordinates: `xi` from 0
/// at the narrow end to `len`, the radius rising from `r0` by `rise`.
#[derive(Debug, Clone, Copy)]
struct Wall {
    shape: NoseShape,
    /// The shape parameter as the equations use it.
    param: f64,
    len: f64,
    r0: f64,
    rise: f64,
}

/// What kind of segment a wall is.
#[derive(Debug, Clone, Copy)]
enum WallKind {
    Line,
    /// Centre and radius of the circle, in the wall's coordinates.
    Arc(Point2, f64),
    Curve,
}

impl Wall {
    fn kind(&self) -> WallKind {
        if self.rise <= MERGE {
            return WallKind::Line;
        }
        match self.shape {
            NoseShape::Conical => WallKind::Line,
            NoseShape::Ogive => match ogive_arc(self.len, self.rise, self.param) {
                // An arc that stays within a nanometre of its chord is the
                // cone to the last digit an export keeps.
                Some((c, rho))
                    if (self.len * self.len + self.rise * self.rise) / (8.0 * rho) >= MERGE =>
                {
                    WallKind::Arc([c[0], self.r0 + c[1]], rho)
                }
                _ => WallKind::Line,
            },
            // The straight members of the two series.
            NoseShape::Parabolic if self.param == 0.0 => WallKind::Line,
            NoseShape::Power if self.param == 0.0 || self.param == 1.0 => WallKind::Line,
            NoseShape::Ellipsoid | NoseShape::Parabolic | NoseShape::Power | NoseShape::Haack => {
                WallKind::Curve
            }
        }
    }

    fn radius(&self, xi: f64) -> f64 {
        self.r0 + shape_radius(self.shape, self.param, self.len, self.rise, xi)
    }

    /// The wall at the curve parameter `u` in 0..1, with `xi = len u^2` as
    /// the display samples it: stations crowd towards the tip, and a blunt
    /// tip is smooth in `u`.
    fn point(&self, u: f64) -> Point2 {
        let xi = self.len * u * u;
        [xi, self.radius(xi)]
    }

    fn tangent(&self, u: f64) -> Point2 {
        shape_tangent(
            self.shape,
            self.param,
            self.len,
            self.rise,
            self.len * u * u,
        )
    }

    /// The point a wall thickness `t` inside the wall at `u`, along the
    /// normal.
    fn offset(&self, u: f64, t: f64) -> Point2 {
        let (p, d) = (self.point(u), self.tangent(u));
        [p[0] + t * d[1], p[1] - t * d[0]]
    }

    fn fore(&self) -> Point2 {
        [0.0, self.radius(0.0)]
    }

    fn aft(&self) -> Point2 {
        [self.len, self.r0 + self.rise]
    }

    /// The outer wall, fore to aft.
    fn upper(&self, refine: Refine) -> Chain {
        let (a, b) = (self.fore(), self.aft());
        let mut chain = Chain::new(a);
        match self.kind() {
            WallKind::Line => chain.line(b),
            WallKind::Arc(center, radius) => chain.push(Seg2::Arc {
                to: b,
                center,
                radius,
                // Over the top of its circle, fore to aft.
                ccw: false,
            }),
            WallKind::Curve => {
                let s = sample(|u| self.point(u), 0.0, 1.0, curve_refine(refine));
                // The stated radii, exactly, at both ends.
                chain.push(pinned(s, a, b).into_seg());
            }
        }
        chain
    }

    /// The cavity wall of a shell of thickness `t`, from the fore plane to
    /// the aft plane; it begins with a stretch of the axis where the tip is
    /// solid. `None` when the wall leaves no cavity.
    fn cavity(&self, t: f64, refine: Refine) -> Option<Chain> {
        if t <= 0.0 {
            return None;
        }
        match self.kind() {
            WallKind::Line => self.line_cavity(t),
            WallKind::Arc(center, radius) => self.arc_cavity(t, center, radius),
            WallKind::Curve => self.curve_cavity(t, refine),
        }
    }

    /// The line parallel to a straight wall, `t` inside it.
    fn line_cavity(&self, t: f64) -> Option<Chain> {
        let (a, b) = (self.fore(), self.aft());
        let h = det::hypot(self.len, b[1] - a[1]);
        // The wall's thickness measured across the axis.
        let drop = t * h / self.len;
        let r_aft = b[1] - drop;
        if r_aft <= MERGE {
            return None;
        }
        // The wall's fore end moved `t` along the normal.
        let s = [t * (b[1] - a[1]) / h, a[1] - t * self.len / h];
        let r_fore = a[1] - drop;
        let mut chain;
        if s[1] <= 0.0 {
            // The line meets the axis: a solid tip.
            let xi = (drop - a[1]) * self.len / (b[1] - a[1]);
            chain = Chain::new([0.0, 0.0]);
            chain.line([xi, 0.0]);
        } else if r_fore >= 0.0 {
            // Straight on to the fore plane.
            chain = Chain::new([0.0, r_fore]);
        } else {
            chain = Chain::new([0.0, s[1]]);
            chain.line(s);
        }
        chain.line([self.len, r_aft]);
        Some(chain)
    }

    /// The arc concentric with an ogive wall, `t` inside it.
    fn arc_cavity(&self, t: f64, center: Point2, radius: f64) -> Option<Chain> {
        let rho = radius - t;
        let [c, cy] = center;
        // The centre is at or aft of the aft plane, this far from it.
        let past = c - self.len;
        if !(rho > 0.0 && past < rho) {
            return None;
        }
        let r_aft = cy + det::sqrt(rho * rho - past * past);
        if r_aft <= MERGE {
            return None;
        }
        // The wall's fore end drawn in towards the centre.
        let a = self.fore();
        let s = [c - c * (rho / radius), cy + (a[1] - cy) * (rho / radius)];
        let mut chain;
        if s[1] <= 0.0 {
            // The arc meets the axis: a solid tip.
            chain = Chain::new([0.0, 0.0]);
            chain.line([c - det::sqrt((rho * rho - cy * cy).max(0.0)), 0.0]);
        } else {
            // Along the circle to the fore plane, if it gets there above the
            // axis.
            let r_fore = if c <= rho {
                cy + det::sqrt(rho * rho - c * c)
            } else {
                -1.0
            };
            if r_fore >= 0.0 {
                chain = Chain::new([0.0, r_fore]);
            } else {
                chain = Chain::new([0.0, s[1]]);
                chain.line(s);
            }
        }
        chain.push(Seg2::Arc {
            to: [self.len, r_aft],
            center,
            radius: rho,
            ccw: false,
        });
        Some(chain)
    }

    /// Samples of the curve `t` inside a sampled wall, cut to the part of it
    /// that bounds the cavity.
    fn curve_cavity(&self, t: f64, refine: Refine) -> Option<Chain> {
        let q = |u: f64| self.offset(u, t);
        let (a, b) = (self.fore(), self.aft());
        let step = |i: usize| i as f64 / SCAN as f64;
        let grid: Vec<Point2> = (0..=SCAN).map(|i| q(step(i))).collect();
        if grid[SCAN][1] <= MERGE {
            return None;
        }
        // Where the cavity begins: after the offset last lies under the
        // axis (a solid tip), or inside the corner at the wall's fore end.
        let below = |p: Point2| p[1] <= 0.0;
        let near_fore = |p: Point2| dist(p, a) < INSIDE * t;
        let i_axis = (0..=SCAN).rev().find(|i| below(grid[*i]));
        let i_corner = (0..=SCAN).rev().find(|i| near_fore(grid[*i]));
        let on_axis = i_axis.is_some() && i_axis >= i_corner;
        let u0 = match i_axis.max(i_corner) {
            None => 0.0,
            Some(SCAN) => return None,
            Some(i) => {
                bisect(step(i), step(i + 1), |u| {
                    if on_axis {
                        below(q(u))
                    } else {
                        near_fore(q(u))
                    }
                })
                .1
            }
        };
        // Where it ends: at the aft plane, or inside the corner at the
        // wall's aft end.
        let done = |p: Point2| p[0] >= self.len || dist(p, b) < INSIDE * t;
        let i_from = (0..=SCAN).find(|i| step(*i) > u0)?;
        let u1 = match (i_from..=SCAN).find(|i| done(grid[*i])) {
            None => 1.0,
            Some(i) => bisect(step(i - 1).max(u0), step(i), |u| !done(q(u))).0,
        };
        if u1 <= u0 {
            return None;
        }
        let (mut s, mut e) = (q(u0), q(u1));
        if on_axis {
            s[1] = 0.0;
        }
        // Onto the aft plane when within a nanometre of it, else carried on
        // along the tangent, or held at its radius.
        let r_aft = if self.len - e[0] <= MERGE {
            e[0] = self.len;
            e[1]
        } else {
            let d = self.tangent(u1);
            let on = if d[0] > 0.0 {
                e[1] + d[1] * (self.len - e[0]) / d[0]
            } else {
                -1.0
            };
            if on >= 0.0 { on } else { e[1] }
        };
        if !(r_aft > MERGE && s[1] >= 0.0 && e[1] > 0.0) {
            return None;
        }
        let mut samples = pinned(sample(q, u0, u1, curve_refine(refine)), s, e);
        let mut chain;
        if on_axis {
            chain = Chain::new([0.0, 0.0]);
            chain.line(s);
        } else if s[0] <= MERGE {
            s[0] = 0.0;
            samples.points[0] = s;
            chain = Chain::new(s);
        } else {
            // Back along the tangent to the fore plane, or held.
            let d = self.tangent(u0);
            let on = if d[0] > 0.0 {
                s[1] - d[1] * s[0] / d[0]
            } else {
                -1.0
            };
            chain = Chain::new([0.0, if on >= 0.0 { on } else { s[1] }]);
            chain.line(s);
        }
        chain.push(samples.into_seg());
        chain.line([self.len, r_aft]);
        Some(chain)
    }

    /// The wall and its cavity as one piece, in tip coordinates.
    fn piece(&self, t: f64, refine: Refine) -> Piece {
        let upper = self.upper(refine);
        match self.cavity(t, refine) {
            Some(lower) => Piece { lower, upper },
            None => Piece::solid(upper),
        }
    }
}

/// Closes in on where `pred` turns from true (at `lo`) to false (at `hi`):
/// the last parameter found true and the first found false.
fn bisect(mut lo: f64, mut hi: f64, pred: impl Fn(f64) -> bool) -> (f64, f64) {
    for _ in 0..BISECTIONS {
        let mid = 0.5 * (lo + hi);
        if !(lo < mid && mid < hi) {
            break;
        }
        if pred(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo, hi)
}

/// Meridian of a nose cone of base diameter `od` and length `len`, tip at
/// `x = 0`: the typed sibling of [`crate::profile::nose_profile`]. `thickness`
/// is the wall of a shell, measured normal to the surface (0 for a solid
/// nose); the shoulder stands on the base plane.
///
/// One closed contour per connected region of the section, fore to aft; see
/// the module text for the segments and for the cavity. A hollow nose whose
/// shoulder meets its wall is one contour: from the tip along the axis, the
/// inner wall, the step to the shoulder bore, the bore, the shoulder's aft
/// face, the shoulder wall, the base step and the outer wall back to the
/// tip. Empty when the nose has no length or diameter, or an input is not
/// finite.
/// cite: niskanen-2009 sec A.1 p 110-113
#[must_use]
pub fn nose_meridian(
    shape: NoseShape,
    param: f64,
    len: f64,
    od: f64,
    thickness: f64,
    shoulder: Option<&EvalShoulder>,
    refine: Refine,
) -> Vec<Contour2> {
    let base = 0.5 * od;
    let finite =
        len.is_finite() && base.is_finite() && thickness.is_finite() && shoulder_finite(shoulder);
    if !(finite && len > MERGE && base > MERGE) {
        return Vec::new();
    }
    let wall = Wall {
        shape,
        param: effective_param(shape, param),
        len,
        r0: 0.0,
        rise: base,
    };
    let mut pieces = vec![wall.piece(thickness, refine)];
    pieces.extend(shoulder_ok(shoulder).and_then(|s| shoulder_piece(len, s)));
    assemble(pieces)
}

/// Meridian of a transition from `fore_od` at `x = 0` to `aft_od` at
/// `x = len`: the typed sibling of
/// [`crate::profile::transition_profile`]. The shape is the nose shape with
/// its tip at the narrow end, added to the smaller radius (A.7).
/// `thickness` is the wall of a shell, measured normal to the surface (0 for
/// a solid part). The fore shoulder lies at `x < 0`, the aft one past
/// `x = len`.
///
/// One closed contour per connected region of the section, fore to aft; see
/// the module text. A conical shell without shoulders is four lines: the
/// cavity is the one line parallel to the wall, from end plane to end plane.
/// Empty when the transition has no length or no diameter, or an input is
/// not finite.
/// cite: niskanen-2009 sec A.7 p 113
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn transition_meridian(
    shape: NoseShape,
    param: f64,
    len: f64,
    fore_od: f64,
    aft_od: f64,
    thickness: f64,
    fore_shoulder: Option<&EvalShoulder>,
    aft_shoulder: Option<&EvalShoulder>,
    refine: Refine,
) -> Vec<Contour2> {
    let (rf, ra) = (0.5 * fore_od, 0.5 * aft_od);
    let (small, big) = (rf.min(ra), rf.max(ra));
    let finite = len.is_finite()
        && big.is_finite()
        && thickness.is_finite()
        && shoulder_finite(fore_shoulder)
        && shoulder_finite(aft_shoulder);
    if !(finite && len > MERGE && big > MERGE && small >= 0.0) {
        return Vec::new();
    }
    let wall = Wall {
        shape,
        param: effective_param(shape, param),
        len,
        r0: small,
        rise: big - small,
    };
    let body = wall.piece(thickness, refine);
    let mut pieces = Vec::with_capacity(3);
    pieces.extend(
        shoulder_ok(fore_shoulder)
            .and_then(|s| shoulder_piece(0.0, s))
            .map(|p| p.flipped(0.0)),
    );
    // The tip is at the narrow end: aft when the part narrows aft.
    pieces.push(if ra >= rf { body } else { body.flipped(len) });
    pieces.extend(shoulder_ok(aft_shoulder).and_then(|s| shoulder_piece(len, s)));
    assemble(pieces)
}

/// Height of a tank head: none, the radius, or half the radius (a 2:1
/// ellipsoidal head), and never more than half the tank.
fn dome_height(end_cap: EndCap, r: f64, len: f64) -> f64 {
    let h = match end_cap {
        EndCap::Flat => 0.0,
        EndCap::Hemispherical => r,
        EndCap::Ellipsoidal => 0.5 * r,
    };
    h.min(0.5 * len).max(0.0)
}

/// A capsule's wall from `x = 0` to `x = len`: half-ellipsoid heads of
/// height `h` (A.6) on a cylinder of radius `r`. A head as high as the
/// radius is a quarter circle and comes as an arc; flat ends (`h = 0`) give
/// the cylinder's line alone.
fn capsule(len: f64, r: f64, h: f64, refine: Refine) -> Chain {
    if h <= 0.0 {
        let mut chain = Chain::new([0.0, r]);
        chain.line([len, r]);
        return chain;
    }
    let mut head = Chain::new([0.0, 0.0]);
    if h == r {
        head.push(Seg2::Arc {
            to: [h, r],
            center: [h, 0.0],
            radius: r,
            ccw: false,
        });
    } else {
        let s = sample(
            |u| {
                let xi = h * u * u;
                [xi, ellipsoid_radius(h, r, xi)]
            },
            0.0,
            1.0,
            curve_refine(refine),
        );
        head.push(pinned(s, [0.0, 0.0], [h, r]).into_seg());
    }
    let mut chain = head.clone();
    chain.line([len - h, r]);
    chain.extend(head.flipped(len));
    chain
}

/// Meridian of a propellant tank from `x = 0` to `x = len`: a cylinder of
/// diameter `od` with flat, hemispherical or 2:1 ellipsoidal heads, and the
/// model's cavity, the same shape smaller by `wall` all round. It is the
/// typed sibling of [`crate::profile::tank_profile`]. A hemispherical head
/// is an arc, an ellipsoidal one is sampled; under [`Refine::Count`] each
/// head takes half the count, as the display gives it.
///
/// One closed contour: along the axis and round the cavity, then back over
/// the outer wall. The cavity is sealed. Empty when the tank has no length
/// or diameter, or an input is not finite.
/// cite: niskanen-2009 eq A.6 p 111
#[must_use]
pub fn tank_meridian(
    len: f64,
    od: f64,
    wall: f64,
    end_cap: EndCap,
    refine: Refine,
) -> Vec<Contour2> {
    let r = 0.5 * od;
    let finite = len.is_finite() && r.is_finite() && wall.is_finite();
    if !(finite && len > MERGE && r > MERGE) {
        return Vec::new();
    }
    let refine = match refine {
        Refine::Count(n) => Refine::Count((n / 2).max(1)),
        tol => tol,
    };
    let h = dome_height(end_cap, r, len);
    let upper = capsule(len, r, h, refine);
    let (ri, li) = (r - wall, len - 2.0 * wall);
    if !(wall > 0.0 && ri > MERGE && li > MERGE) {
        return assemble(vec![Piece::solid(upper)]);
    }
    let hi = dome_height(end_cap, ri, li).min((h - wall).max(0.0));
    let mut lower = Chain::new([0.0, 0.0]);
    lower.line([wall, 0.0]);
    lower.extend(capsule(li, ri, hi, refine).mapped(1.0, wall));
    lower.line([wall + li, 0.0]);
    lower.line([len, 0.0]);
    assemble(vec![Piece { lower, upper }])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(to: Point2) -> Seg2 {
        Seg2::Line { to }
    }

    fn path(c: &Contour2) -> (Point2, &[Seg2]) {
        match c {
            Contour2::Path { start, segs } => (*start, segs),
            Contour2::Circle { .. } => panic!("not a path"),
        }
    }

    #[test]
    fn chain_reverses_and_mirrors_every_kind_of_segment() {
        let mut c = Chain::new([0.0, 0.0]);
        c.line([1.0, 0.0]);
        c.push(Seg2::Arc {
            to: [2.0, 1.0],
            center: [1.0, 1.0],
            radius: 1.0,
            ccw: true,
        });
        c.push(Seg2::Sampled {
            points: vec![[2.0, 1.0], [2.5, 2.0], [2.0, 3.0]],
            params: vec![0.0, 0.25, 1.0],
            max_dev: 0.01,
        });
        let back = c.clone().reversed();
        assert_eq!(back.start, [2.0, 3.0]);
        assert_eq!(
            back.segs,
            vec![
                Seg2::Sampled {
                    points: vec![[2.0, 3.0], [2.5, 2.0], [2.0, 1.0]],
                    params: vec![0.0, 0.75, 1.0],
                    max_dev: 0.01,
                },
                Seg2::Arc {
                    to: [1.0, 0.0],
                    center: [1.0, 1.0],
                    radius: 1.0,
                    ccw: false,
                },
                line([0.0, 0.0]),
            ]
        );
        assert_eq!(back.reversed().segs, c.segs);
        // A mirror in x = 1.5 (x to 3 - x) turns the arc the other way; the
        // flip then travels it back, so it turns as before.
        let mirror = c.clone().mapped(-1.0, 3.0);
        assert_eq!(mirror.start, [3.0, 0.0]);
        assert!(matches!(
            mirror.segs[1],
            Seg2::Arc {
                to: [1.0, 1.0],
                center: [2.0, 1.0],
                ccw: false,
                ..
            }
        ));
        let flipped = c.flipped(3.0);
        assert_eq!(flipped.start, [1.0, 3.0]);
        assert_eq!(flipped.end(), [3.0, 0.0]);
        assert!(matches!(flipped.segs[1], Seg2::Arc { ccw: true, .. }));
    }

    #[test]
    fn chain_draws_neighbours_together() {
        let mut c = Chain::new([0.0, 0.0]);
        c.line([1.0, 0.0]);
        // A second line to the same place, to the last bit or within a
        // nanometre, adds nothing.
        c.line([1.0, 0.0]);
        c.line([1.0 + 5.0e-10, 0.0]);
        assert_eq!(c.segs.len(), 1);
        // A sampled segment that starts a hair off begins at the chain's end.
        c.push(Seg2::Sampled {
            points: vec![[1.0 + 3.0e-10, 1.0e-10], [1.0, 1.0]],
            params: vec![0.0, 1.0],
            max_dev: 0.0,
        });
        assert!(matches!(&c.segs[1], Seg2::Sampled { points, .. } if points[0] == [1.0, 0.0]));
        c.line([0.0, 1.0]);
        // Closing: the last line comes back to the start exactly.
        let closed = c.closed().expect("closed");
        assert_eq!(closed.validate(0.0), Ok(()));
        let (start, segs) = path(&closed);
        assert_eq!(start, [0.0, 0.0]);
        assert_eq!(segs.len(), 4);
    }

    #[test]
    fn closing_merges_lines_that_run_straight_on() {
        // Two stretches of the axis and two of the top, as a solid nose and
        // its solid shoulder give them.
        let mut c = Chain::new([0.0, 0.0]);
        for p in [[1.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.0], [0.0, 1.0]] {
            c.line(p);
        }
        let closed = c.closed().expect("closed");
        let (start, segs) = path(&closed);
        assert_eq!(start, [0.0, 0.0]);
        assert_eq!(
            segs,
            [
                line([2.0, 0.0]),
                line([2.0, 1.0]),
                line([0.0, 1.0]),
                line([0.0, 0.0])
            ]
        );
        // Across the start as well: the start moves back to the corner.
        let mut c = Chain::new([1.0, 0.0]);
        for p in [[2.0, 0.0], [2.0, 1.0], [0.0, 1.0], [0.0, 0.0]] {
            c.line(p);
        }
        let closed = c.closed().expect("closed");
        let (start, segs) = path(&closed);
        assert_eq!(start, [0.0, 0.0]);
        assert_eq!(segs.len(), 4);
        assert_eq!(closed.validate(0.0), Ok(()));
        // Clockwise, or with no area, is not a contour.
        let mut c = Chain::new([0.0, 0.0]);
        for p in [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0]] {
            c.line(p);
        }
        assert!(c.closed().is_none());
        let mut c = Chain::new([0.0, 0.0]);
        c.line([1.0, 0.0]);
        assert!(c.closed().is_none());
    }

    fn wall(shape: NoseShape, len: f64, r0: f64, rise: f64) -> Wall {
        Wall {
            shape,
            param: effective_param(shape, f64::NAN),
            len,
            r0,
            rise,
        }
    }

    fn near(a: Point2, b: Point2) -> bool {
        (a[0] - b[0]).abs() < 1.0e-12 && (a[1] - b[1]).abs() < 1.0e-12
    }

    #[test]
    fn line_cavity_meets_the_axis_or_the_end_plane() {
        let t = 0.0025;
        // A cone to a point: the parallel line meets the axis t / sin(alpha)
        // behind the tip and the base t / cos(alpha) inside the wall.
        let (len, r) = (0.18, 0.049);
        let h = det::hypot(len, r);
        let c = wall(NoseShape::Conical, len, 0.0, r)
            .line_cavity(t)
            .expect("cavity");
        assert_eq!(c.start, [0.0, 0.0]);
        assert_eq!(c.segs.len(), 2);
        assert!(near(c.segs[0].end().unwrap(), [t * h / r, 0.0]));
        assert!(near(c.end(), [len, r - t * h / len]));
        // A frustum: one line from end plane to end plane.
        let (len, r0, rise) = (0.06, 0.03, 0.019);
        let h = det::hypot(len, rise);
        let c = wall(NoseShape::Conical, len, r0, rise)
            .line_cavity(t)
            .expect("cavity");
        assert!(near(c.start, [0.0, r0 - t * h / len]));
        assert_eq!(c.segs.len(), 1);
        assert!(near(c.end(), [len, r0 + rise - t * h / len]));
        // A steep frustum whose narrow end is about a wall thickness wide:
        // the line would pass the axis before the fore plane, so the cavity
        // keeps the radius it has where the wall's end is `t` away.
        let (len, r0, rise) = (0.06, 0.0025, 0.06);
        let h = det::hypot(len, rise);
        let c = wall(NoseShape::Conical, len, r0, rise)
            .line_cavity(t)
            .expect("cavity");
        let s = [t * rise / h, r0 - t * len / h];
        assert!(s[1] > 0.0 && r0 - t * h / len < 0.0);
        assert!(near(c.start, [0.0, s[1]]));
        assert!(near(c.segs[0].end().unwrap(), s));
        assert_eq!(c.segs.len(), 2);
        // A cylinder: the bore.
        let c = wall(NoseShape::Conical, 0.06, 0.03, 0.0)
            .line_cavity(t)
            .expect("cavity");
        assert_eq!((c.start, c.end()), ([0.0, 0.0275], [0.06, 0.0275]));
        // A wall as thick as the part leaves nothing.
        assert!(
            wall(NoseShape::Conical, 0.06, 0.0, 0.002)
                .line_cavity(t)
                .is_none()
        );
        assert!(
            wall(NoseShape::Conical, 0.06, 0.03, 0.0)
                .cavity(0.0, Refine::Tol(1.0e-5))
                .is_none()
        );
    }

    #[test]
    fn arc_cavity_meets_the_axis_the_end_plane_or_holds() {
        let t = 0.0025;
        let arc_of = |c: &Chain| match c.segs.last() {
            Some(Seg2::Arc { center, radius, .. }) => (*center, *radius),
            other => panic!("{other:?}"),
        };
        // An ogive to a point: the concentric arc meets the axis.
        let w = wall(NoseShape::Ogive, 0.18, 0.0, 0.049);
        let WallKind::Arc(center, radius) = w.kind() else {
            panic!("not an arc");
        };
        let c = w.cavity(t, Refine::Tol(1.0e-5)).expect("cavity");
        assert_eq!(c.start, [0.0, 0.0]);
        assert_eq!(c.segs.len(), 2);
        assert_eq!(arc_of(&c), (center, radius - t));
        assert_eq!(c.segs[0].end().unwrap()[1], 0.0);
        // On a wide narrow end the arc runs along its circle to the fore
        // plane: further than the wall's own end drawn in, which is `t`
        // along the normal and so behind the plane.
        let w = wall(NoseShape::Ogive, 0.06, 0.03, 0.019);
        let WallKind::Arc(center, radius) = w.kind() else {
            panic!("not an arc");
        };
        let c = w.cavity(t, Refine::Tol(1.0e-5)).expect("cavity");
        assert_eq!(c.segs.len(), 1);
        assert_eq!(arc_of(&c), (center, radius - t));
        assert_eq!(c.start[0], 0.0);
        let on = (dist(c.start, center) - (radius - t)).abs();
        assert!(on < 1.0e-15, "{on}");
        assert!(c.start[1] < 0.03 && c.start[1] > 0.03 - 2.0 * t);
        // A quarter circle stands straight up from its narrow end, so its
        // concentric arc never reaches the fore plane: the cavity keeps the
        // narrow radius up to it.
        let w = wall(NoseShape::Ogive, 0.02, 0.03, 0.02);
        let c = w.cavity(t, Refine::Tol(1.0e-5)).expect("cavity");
        assert_eq!(c.segs.len(), 2);
        assert!(near(c.start, [0.0, 0.03]));
        assert!(near(c.segs[0].end().unwrap(), [t, 0.03]));
        assert!(near(c.end(), [0.02, 0.03 + 0.02 - t]));
        // A wall thicker than the circle's radius leaves nothing.
        assert!(w.cavity(0.03, Refine::Tol(1.0e-5)).is_none());
    }

    #[test]
    fn curve_cavity_starts_and_ends_where_the_wall_allows() {
        let t = 0.0025;
        let sampled = |c: &Chain| {
            c.segs
                .iter()
                .filter(|s| matches!(s, Seg2::Sampled { .. }))
                .count()
        };
        // A blunt nose: the offset leaves the axis `t` behind the tip.
        let c = wall(NoseShape::Ellipsoid, 0.1, 0.0, 0.0275)
            .cavity(t, Refine::Tol(1.0e-5))
            .expect("cavity");
        assert_eq!(c.start, [0.0, 0.0]);
        assert!(near(c.segs[0].end().unwrap(), [t, 0.0]));
        assert!(near(c.end(), [0.1, 0.0275 - t]));
        assert_eq!((c.segs.len(), sampled(&c)), (2, 1));
        // The same wall on a wide narrow end stands straight up from it, so
        // the cavity keeps the narrow radius for the first `t`.
        let c = wall(NoseShape::Ellipsoid, 0.06, 0.03, 0.019)
            .cavity(t, Refine::Tol(1.0e-5))
            .expect("cavity");
        assert!(near(c.start, [0.0, 0.03]));
        assert!(near(c.segs[0].end().unwrap(), [t, 0.03]));
        assert!(near(c.end(), [0.06, 0.049 - t]));
        assert_eq!((c.segs.len(), sampled(&c)), (2, 1));
        // A parabola leaves its narrow end at an angle: the offset is
        // carried back along its tangent to the fore plane, and cut at the
        // aft plane, which it reaches squarely.
        let w = wall(NoseShape::Parabolic, 0.06, 0.03, 0.019);
        let c = w.cavity(t, Refine::Tol(1.0e-5)).expect("cavity");
        assert_eq!((c.segs.len(), sampled(&c)), (2, 1));
        assert_eq!(c.start[0], 0.0);
        let s = c.segs[0].end().unwrap();
        assert!(near(s, w.offset(0.0, t)), "{s:?}");
        let d = w.tangent(0.0);
        assert!((cross(c.start, s, [s[0] + d[0], s[1] + d[1]])).abs() < 1.0e-15);
        assert!(near(c.end(), [0.06, 0.049 - t]));
        // A wall as thick as the part leaves nothing.
        assert!(
            wall(NoseShape::Ellipsoid, 0.1, 0.0, 0.0275)
                .cavity(0.03, Refine::Tol(1.0e-5))
                .is_none()
        );
    }

    #[test]
    fn regions_join_only_across_shared_width() {
        let tube = |x0: f64, x1: f64, lo: f64, hi: f64| {
            let mut lower = Chain::new([x0, lo]);
            lower.line([x1, lo]);
            let mut upper = Chain::new([x0, hi]);
            upper.line([x1, hi]);
            Piece { lower, upper }
        };
        let count = |a: (f64, f64), b: (f64, f64)| {
            assemble(vec![tube(0.0, 1.0, a.0, a.1), tube(1.0, 2.0, b.0, b.1)]).len()
        };
        // Overlap, by a lot or by a little more than a nanometre.
        assert_eq!(count((0.4, 0.5), (0.3, 0.45)), 1);
        assert_eq!(count((0.4, 0.5), (0.3, 0.4 + 2.0e-9)), 1);
        // Touching in a point, just short of it, or apart.
        assert_eq!(count((0.4, 0.5), (0.3, 0.4)), 2);
        assert_eq!(count((0.4, 0.5), (0.3, 0.4 + 5.0e-10)), 2);
        assert_eq!(count((0.4, 0.5), (0.2, 0.3)), 2);
        assert_eq!(count((0.2, 0.3), (0.4, 0.5)), 2);
        // Joined, the steps in the shared plane are part of the outline.
        let one = assemble(vec![tube(0.0, 1.0, 0.4, 0.5), tube(1.0, 2.0, 0.3, 0.45)]);
        let (start, segs) = path(&one[0]);
        let mut corners = vec![start];
        corners.extend(segs.iter().filter_map(Seg2::end));
        assert_eq!(
            corners,
            vec![
                [0.0, 0.4],
                [1.0, 0.4],
                [1.0, 0.3],
                [2.0, 0.3],
                [2.0, 0.45],
                [1.0, 0.45],
                [1.0, 0.5],
                [0.0, 0.5],
                [0.0, 0.4],
            ]
        );
    }

    #[test]
    fn bisect_closes_in_from_both_sides() {
        let (lo, hi) = bisect(0.0, 1.0, |u| u * u < 0.5);
        assert!(lo * lo < 0.5 && hi * hi >= 0.5);
        assert!(hi - lo <= f64::EPSILON);
    }

    #[test]
    fn shoulder_pieces() {
        let sh = |thickness: f64, capped: bool| EvalShoulder {
            length: 0.04,
            od: 0.094,
            thickness,
            capped,
        };
        let corners = |p: &Piece| -> Vec<Point2> {
            let c = p.clone().closed().expect("closed");
            let (start, segs) = path(&c);
            let mut v = vec![start];
            v.extend(segs.iter().filter_map(Seg2::end));
            v.pop();
            v
        };
        let open = shoulder_piece(0.18, &sh(0.0015, false)).expect("open");
        assert_eq!(
            corners(&open),
            vec![
                [0.18, 0.047 - 0.0015],
                [0.18 + 0.04, 0.047 - 0.0015],
                [0.18 + 0.04, 0.047],
                [0.18, 0.047]
            ]
        );
        let capped = shoulder_piece(0.18, &sh(0.0015, true)).expect("capped");
        assert_eq!(corners(&capped).len(), 6);
        assert_eq!(capped.lower.end(), [0.18 + 0.04, 0.0]);
        // No wall thickness, or more than the radius, is a plug.
        for t in [0.0, -1.0, 0.047, 0.1] {
            let plug = shoulder_piece(0.18, &sh(t, false)).expect("plug");
            assert_eq!(plug.lower.start, [0.18, 0.0], "{t}");
            assert_eq!(corners(&plug).len(), 4, "{t}");
        }
        // A cap as thick as the shoulder is long leaves no bore.
        let all_cap = shoulder_piece(0.18, &sh(0.04, true)).expect("plug");
        assert_eq!(all_cap.lower.start, [0.18, 0.0]);
        // A fore shoulder is the same piece mirrored: cap at the fore end.
        let fore = shoulder_piece(0.0, &sh(0.0015, true))
            .expect("capped")
            .flipped(0.0);
        assert_eq!(fore.lower.start, [-0.04, 0.0]);
        assert_eq!(fore.lower.end(), [0.0, 0.047 - 0.0015]);
        assert_eq!(fore.upper.start, [-0.04, 0.047]);
        assert!(fore.closed().is_some());
    }
}
