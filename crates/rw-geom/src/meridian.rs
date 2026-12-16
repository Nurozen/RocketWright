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
//!   ([`crate::nose_det::ogive_arc`]), and so is an ellipsoid as long as its
//!   radius change (a quarter circle); every other shape is sampled on the
//!   curve, as finely as the tolerance asks;
//! - the cavity of a shell is the offset of that same segment by the wall
//!   thickness, measured normal to the wall: a parallel line, a concentric
//!   arc, or samples of the offset curve. Where it passes the axis the tip
//!   is solid. Its ends come in two forms ([`Cavity`]): the plain offset,
//!   carried on to an end plane it stops short of (a line straight on, an
//!   arc along its circle, a sampled curve along its end tangent), and the
//!   model's cavity (`profile.rs`), held at its radius up to that plane. The
//!   caller chooses (`rw_solid`'s producers: the plain offset unless it
//!   leaves the model's volume by more than R3.4 allows, or opens or closes
//!   an end the model's cavity does not, [`model_openings`]). Whether a
//!   thin wall leaves a cavity at all, where its offset ends on the axis,
//!   is the model's answer at the part's own station;
//! - the wall ends where the model's radius function ends. A secant or
//!   tangent ogive shorter than its radius change (a tangent one with
//!   `len < rise`) has its circle's centre on the wrong side for (A.5) to
//!   reach the stated base: the model draws the arc from the tip to the
//!   radius (A.5) gives at the base plane, and so does this;
//! - a shoulder is a tube on the end plane, with its bore and its cap; a
//!   tank's cavity is the model's own smaller capsule.
//!
//! One contour per connected region. A shoulder that shares no width of the
//! end plane with the wall it sits on (a gap, or the wall's inner edge
//! exactly on the shoulder's outer edge) is a region of its own, and the
//! contours come back fore to aft. Nothing is added to join them.
//!
//! Determinism: `+ - * /`, comparisons and [`crate::det`] only.

use rw_model::{EndCap, EvalShape, EvalShoulder, NoseShape};

use crate::det;
use crate::nose_det::{effective_param, ellipsoid_radius, ogive_arc, shape_radius, shape_tangent};
use crate::sample::{Refine, Samples, sample};
use crate::segments::{Contour2, ContourError, Point2, Seg2};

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

/// Why one region of a meridian section is not a contour.
#[derive(Debug, Clone, PartialEq)]
pub enum RegionFault {
    /// The closed path fails [`Contour2::validate`].
    Contour(ContourError),
    /// The path runs clockwise or encloses no area.
    NoArea,
    /// A segment of the path has no end point.
    NoEnd,
}

/// A meridian that could not be built: one of its regions does not close
/// into a counter-clockwise contour of positive area. No region of the part
/// is given, so a caller never exports what is left of it.
#[derive(Debug, Clone, PartialEq)]
pub struct MeridianError {
    /// The region, counted from 1, fore to aft.
    pub region: usize,
    /// How many regions the section has.
    pub regions: usize,
    pub fault: RegionFault,
}

impl std::fmt::Display for MeridianError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "region {} of {} of the section ",
            self.region, self.regions
        )?;
        match &self.fault {
            RegionFault::Contour(e) => write!(f, "does not close: {e}"),
            RegionFault::NoArea => f.write_str("encloses no area"),
            RegionFault::NoEnd => f.write_str("has a segment with no end point"),
        }
    }
}

impl std::error::Error for MeridianError {}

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
    /// otherwise, and lines that run straight on are made one. An error
    /// when what is left is not a valid counter-clockwise path of positive
    /// area.
    fn closed(mut self) -> Result<Contour2, RegionFault> {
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
                self.segs[n - 2].end().ok_or(RegionFault::NoEnd)?
            } else {
                start
            };
            match self.segs.last_mut().ok_or(RegionFault::NoEnd)? {
                Seg2::Line { to } => {
                    if same(before, start) {
                        // The line would have no length left.
                        self.segs.pop();
                        continue;
                    }
                    *to = start;
                }
                Seg2::Arc { to, .. } => *to = start,
                Seg2::Sampled { points, .. } => {
                    *points.last_mut().ok_or(RegionFault::NoEnd)? = start;
                }
            }
            break;
        }
        // Lines that continue each other become one line.
        let mut out: Vec<Seg2> = Vec::with_capacity(self.segs.len());
        let mut from = start; // where the last segment of `out` starts
        let mut at = start;
        for seg in self.segs {
            let to = seg.end().ok_or(RegionFault::NoEnd)?;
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
            let before = out[out.len() - 2].end().ok_or(RegionFault::NoEnd)?;
            if cross(before, start, *first) == 0.0 {
                out.pop();
                start = before;
            }
        }
        let contour = Contour2::Path { start, segs: out };
        contour.validate(ARC_TOL).map_err(RegionFault::Contour)?;
        if twice_area(&contour) > 0.0 {
            Ok(contour)
        } else {
            Err(RegionFault::NoArea)
        }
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
    fn closed(self) -> Result<Contour2, RegionFault> {
        let mut path = self.lower;
        path.extend(self.upper.reversed());
        path.closed()
    }
}

/// Joins pieces that follow each other fore to aft into connected regions
/// and closes each. Two neighbours are one region when the radii they cover
/// in their common plane overlap by more than [`MERGE`]. A region that does
/// not close fails the whole section: none is left out.
fn assemble(pieces: Vec<Piece>) -> Result<Vec<Contour2>, MeridianError> {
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
    let count = regions.len();
    regions
        .into_iter()
        .enumerate()
        .map(|(k, piece)| {
            piece.closed().map_err(|fault| MeridianError {
                region: k + 1,
                regions: count,
                fault,
            })
        })
        .collect()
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

/// How the cavity of a shelled nose or transition meets the end planes the
/// offset of its wall stops short of (see the module text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cavity {
    /// The analytic offset, its end segments carried on to the end planes:
    /// a conical wall's cavity is one cone, an ogive's one concentric arc.
    Offset,
    /// The model's cavity (`profile.rs`): the offset held at its radius
    /// from where it stops up to the end plane, as mass and the display
    /// have it. A conical wall's cavity gains a cylinder at its narrow end.
    Model,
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
    /// The narrow end is the fore one: the part is not flipped once built.
    tip_fore: bool,
    cavity: Cavity,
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
                    if {
                        let drop = self.aft()[1] - self.r0;
                        (self.len * self.len + drop * drop) / (8.0 * rho) >= MERGE
                    } =>
                {
                    WallKind::Arc([c[0], self.r0 + c[1]], rho)
                }
                _ => WallKind::Line,
            },
            // An ellipse whose axes are equal is a circle: a quarter of it,
            // centred on the base plane at the narrow radius (A.6), so that
            // a backend can sweep it into a sphere or torus exactly.
            NoseShape::Ellipsoid if (self.len - self.rise).abs() <= MERGE => {
                WallKind::Arc([self.len, self.r0], self.len)
            }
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

    /// The wall's aft end: where the model's radius function ends. That is
    /// the stated radius, to within [`MERGE`], except on an ogive too short
    /// for its radius change (see the module text), which ends below it.
    fn aft(&self) -> Point2 {
        let stated = self.r0 + self.rise;
        let r = self.radius(self.len);
        [
            self.len,
            if (r - stated).abs() <= MERGE {
                stated
            } else {
                r
            },
        ]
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
        match (self.kind(), self.cavity) {
            (WallKind::Line, Cavity::Model) => self.line_cavity(t),
            (WallKind::Line, Cavity::Offset) => self.line_offset(t),
            (WallKind::Arc(center, radius), Cavity::Model) => self.arc_cavity(t, center, radius),
            (WallKind::Arc(center, radius), Cavity::Offset) => self.arc_offset(t, center, radius),
            (WallKind::Curve, Cavity::Model) => self.curve_cavity(t, refine),
            (WallKind::Curve, Cavity::Offset) => self.curve_offset(t, refine),
        }
    }

    /// The line parallel to a straight wall, `t` inside it, carried on
    /// straight to the fore plane where it reaches it above the axis: one
    /// line from end plane to end plane on an ordinary frustum.
    fn line_offset(&self, t: f64) -> Option<Chain> {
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

    /// The arc concentric with an ogive wall, `t` inside it, carried along
    /// its circle to the fore plane where it gets there above the axis.
    /// `None` where the circle does not reach the aft plane; the model's
    /// form ([`Self::arc_cavity`]) answers that wall.
    fn arc_offset(&self, t: f64, center: Point2, radius: f64) -> Option<Chain> {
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
    /// that bounds the cavity (after the axis, or past the corner at the
    /// wall's fore end), carried along its end tangents to the end planes.
    fn curve_offset(&self, t: f64, refine: Refine) -> Option<Chain> {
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

    /// The line parallel to a straight wall, `t` inside it, as the model
    /// holds it: from the axis where it crosses it (a solid tip), or held at
    /// the radius of the wall's fore end moved `t` along the normal up to
    /// the fore plane; cut at the aft plane.
    fn line_cavity(&self, t: f64) -> Option<Chain> {
        let (a, b) = (self.fore(), self.aft());
        let (dx, dr) = (self.len, b[1] - a[1]);
        let h = det::hypot(dx, dr);
        // The wall's fore end moved `t` along the inward normal; the line
        // runs from there at the wall's slope.
        let s = [t * dr / h, a[1] - t * dx / h];
        if s[0] >= self.len {
            // The offset starts past the aft plane: the model holds its
            // radius over the whole length.
            return (s[1] > MERGE).then(|| {
                let mut chain = Chain::new([0.0, s[1]]);
                chain.line([self.len, s[1]]);
                chain
            });
        }
        let r_aft = s[1] + (self.len - s[0]) * dr / dx;
        if r_aft <= MERGE {
            return None;
        }
        let mut chain;
        if s[1] <= 0.0 {
            // The line meets the axis: a solid tip.
            chain = Chain::new([0.0, 0.0]);
            chain.line([s[0] - s[1] * dx / dr, 0.0]);
        } else {
            chain = Chain::new([0.0, s[1]]);
            chain.line(s);
        }
        chain.line([self.len, r_aft]);
        Some(chain)
    }

    /// The arc concentric with an ogive wall, `t` inside it, as the model
    /// holds it: from the axis where it crosses it (a solid tip), or held at
    /// the radius of the wall's fore end drawn `t` towards the centre up to
    /// the fore plane; cut at the aft plane.
    fn arc_cavity(&self, t: f64, center: Point2, radius: f64) -> Option<Chain> {
        let rho = radius - t;
        let [c, cy] = center;
        if rho <= 0.0 {
            return None;
        }
        // The wall's fore end drawn in towards the centre.
        let a = self.fore();
        let s = [c - c * (rho / radius), cy + (a[1] - cy) * (rho / radius)];
        if s[0] >= self.len {
            return (s[1] > MERGE).then(|| {
                let mut chain = Chain::new([0.0, s[1]]);
                chain.line([self.len, s[1]]);
                chain
            });
        }
        // The centre is at or aft of the aft plane, this far from it; `s`
        // is on the circle fore of the plane, so the circle reaches it.
        let past = c - self.len;
        let r_aft = cy + det::sqrt((rho * rho - past * past).max(0.0));
        if r_aft <= MERGE {
            return None;
        }
        let mut chain;
        if s[1] <= 0.0 {
            // The arc meets the axis: a solid tip.
            chain = Chain::new([0.0, 0.0]);
            chain.line([c - det::sqrt((rho * rho - cy * cy).max(0.0)), 0.0]);
        } else {
            chain = Chain::new([0.0, s[1]]);
            chain.line(s);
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
    /// that bounds the cavity, and held at its radius from an end of it that
    /// stops short of an end plane up to that plane, as the model holds it.
    ///
    /// Where the wall turns tighter than its thickness at a blunt narrow end
    /// the offset doubles back on itself. The model walks its offset fore to
    /// aft and keeps only points that move aft: with the narrow end fore,
    /// that bridges the loop with a line from where it starts to where the
    /// offset passes that station again; with it aft, the cavity ends where
    /// the loop starts and is held from there to the end plane.
    fn curve_cavity(&self, t: f64, refine: Refine) -> Option<Chain> {
        let q = |u: f64| self.offset(u, t);
        let b = self.aft();
        let step = |i: usize| i as f64 / SCAN as f64;
        let grid: Vec<Point2> = (0..=SCAN).map(|i| q(step(i))).collect();
        if grid[SCAN][1] <= MERGE {
            return None;
        }
        // Where the cavity begins: after the offset last lies under the
        // axis (a solid tip).
        let below = |p: Point2| p[1] <= 0.0;
        let i_axis = (0..=SCAN).rev().find(|i| below(grid[*i]));
        let on_axis = i_axis.is_some();
        let u0 = match i_axis {
            None => 0.0,
            Some(SCAN) => return None,
            Some(i) => bisect(step(i), step(i + 1), |u| below(q(u))).1,
        };
        let first = q(u0);
        if first[0] >= self.len {
            // The offset starts past the aft plane: the model holds its
            // radius over the whole length.
            return (!on_axis && first[1] > MERGE).then(|| {
                let mut chain = Chain::new([0.0, first[1]]);
                chain.line([self.len, first[1]]);
                chain
            });
        }
        // A loop at the narrow end: where it starts to come back (`u_m`, the
        // station nearest the tip) and where it has passed `first` again.
        let i_from = (0..=SCAN).find(|i| step(*i) > u0)?;
        let mut start = u0;
        let mut bridge = None;
        if !on_axis && grid[i_from][0] < first[0] {
            let i_turn = (i_from..SCAN)
                .find(|i| grid[*i + 1][0] >= grid[*i][0])
                .unwrap_or(SCAN);
            let lo = if i_turn > i_from {
                step(i_turn - 1)
            } else {
                u0
            };
            let u_m = nearest_tip(&q, lo, step((i_turn + 1).min(SCAN)));
            if self.tip_fore {
                match (i_turn..=SCAN).find(|i| grid[*i][0] > first[0]) {
                    Some(i) => {
                        let u_b = bisect(step(i - 1).max(u_m), step(i), |u| q(u)[0] <= first[0]).1;
                        bridge = Some(first);
                        start = u_b;
                    }
                    // It never comes back: the model holds the narrow
                    // radius over the whole length.
                    None => {
                        return (first[1] > MERGE).then(|| {
                            let mut chain = Chain::new([0.0, first[1]]);
                            chain.line([self.len, first[1]]);
                            chain
                        });
                    }
                }
            } else {
                start = u_m;
            }
        }
        // Where it ends: at the aft plane, or inside the corner at the
        // wall's aft end.
        let done = |p: Point2| p[0] >= self.len || dist(p, b) < INSIDE * t;
        let i_from = (0..=SCAN).find(|i| step(*i) > start)?;
        let u1 = match (i_from..=SCAN).find(|i| done(grid[*i])) {
            None => 1.0,
            Some(i) => bisect(step(i - 1).max(start), step(i), |u| !done(q(u))).0,
        };
        if u1 <= start {
            return None;
        }
        let (mut s, mut e) = (q(start), q(u1));
        if on_axis {
            s[1] = 0.0;
        }
        // Onto the aft plane when within a nanometre of it, else held at its
        // radius.
        if self.len - e[0] <= MERGE {
            e[0] = self.len;
        }
        let r_aft = e[1];
        if !(r_aft > MERGE && s[1] >= 0.0 && e[1] > 0.0) {
            return None;
        }
        let mut samples = pinned(sample(q, start, u1, curve_refine(refine)), s, e);
        let mut chain;
        if on_axis {
            chain = Chain::new([0.0, 0.0]);
            chain.line(s);
        } else if let Some(f) = bridge {
            // Held to the loop, then across it.
            chain = Chain::new([0.0, f[1]]);
            chain.line(f);
            chain.line(s);
        } else if s[0] <= MERGE {
            s[0] = 0.0;
            samples.points[0] = s;
            chain = Chain::new(s);
        } else {
            // Held at its radius back to the fore plane.
            chain = Chain::new([0.0, s[1]]);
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

/// The parameter in `lo..hi` where the offset `q` comes nearest the tip
/// plane (least `x`), by golden-section search: `q`'s `x` falls and then
/// rises over the bracket.
fn nearest_tip(q: &impl Fn(f64) -> Point2, mut lo: f64, mut hi: f64) -> f64 {
    // 1 / golden ratio.
    const G: f64 = 0.618_033_988_749_894_9;
    for _ in 0..BISECTIONS {
        let (m1, m2) = (hi - G * (hi - lo), lo + G * (hi - lo));
        if !(lo < m1 && m1 < m2 && m2 < hi) {
            break;
        }
        if q(m1)[0] <= q(m2)[0] {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    0.5 * (lo + hi)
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
/// nose); the shoulder stands on the base plane. `cavity` gives the form
/// of the cavity's ends ([`Cavity`]). `station` is the body-frame station
/// of the tip, where the model evaluates the part: it decides only what
/// the model decides from its own sums there (whether the wall leaves a
/// cavity at all, see the module text); the contours stay at `x = 0`.
///
/// One closed contour per connected region of the section, fore to aft; see
/// the module text for the segments and for the cavity. A hollow nose whose
/// shoulder meets its wall is one contour: from the tip along the axis, the
/// inner wall, the step to the shoulder bore, the bore, the shoulder's aft
/// face, the shoulder wall, the base step and the outer wall back to the
/// tip. Empty when the nose has no length or diameter, or an input is not
/// finite; an error, and no region, when a region does not close.
/// cite: niskanen-2009 sec A.1 p 110-113
#[allow(clippy::too_many_arguments)]
pub fn nose_meridian(
    shape: NoseShape,
    param: f64,
    len: f64,
    od: f64,
    thickness: f64,
    shoulder: Option<&EvalShoulder>,
    refine: Refine,
    cavity: Cavity,
    station: f64,
) -> Result<Vec<Contour2>, MeridianError> {
    let base = 0.5 * od;
    let finite =
        len.is_finite() && base.is_finite() && thickness.is_finite() && shoulder_finite(shoulder);
    if !(finite && len > MERGE && base > MERGE) {
        return Ok(Vec::new());
    }
    let wall = Wall {
        shape,
        param: effective_param(shape, param),
        len,
        r0: 0.0,
        rise: base,
        tip_fore: true,
        cavity,
    };
    let f = |xi: f64| shape_radius(shape, param, len, base, xi);
    let mut pieces = vec![wall.piece(model_wall(&f, station, len, true, thickness), refine)];
    pieces.extend(shoulder_ok(shoulder).and_then(|s| shoulder_piece(len, s)));
    assemble(pieces)
}

/// Meridian of a transition from `fore_od` at `x = 0` to `aft_od` at
/// `x = len`: the typed sibling of
/// [`crate::profile::transition_profile`]. The shape is the nose shape with
/// its tip at the narrow end, added to the smaller radius (A.7).
/// `thickness` is the wall of a shell, measured normal to the surface (0 for
/// a solid part). The fore shoulder lies at `x < 0`, the aft one past
/// `x = len`. `station` is the body-frame station of `x = 0`, as for
/// [`nose_meridian`].
///
/// One closed contour per connected region of the section, fore to aft; see
/// the module text. A conical shell without shoulders is four lines with
/// [`Cavity::Offset`] (the cavity is the one line parallel to the wall, from
/// end plane to end plane) and five with [`Cavity::Model`] (that line from
/// the plane at its wide end, then the radius it has where the wall's narrow
/// end moved along the normal lies, held to the plane at its narrow end).
/// Empty when the transition has no length or no diameter, or an input is
/// not finite; an error, and no region, when a region does not close.
/// cite: niskanen-2009 sec A.7 p 113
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
    cavity: Cavity,
    station: f64,
) -> Result<Vec<Contour2>, MeridianError> {
    let (rf, ra) = (0.5 * fore_od, 0.5 * aft_od);
    let (small, big) = (rf.min(ra), rf.max(ra));
    let finite = len.is_finite()
        && big.is_finite()
        && thickness.is_finite()
        && shoulder_finite(fore_shoulder)
        && shoulder_finite(aft_shoulder);
    if !(finite && len > MERGE && big > MERGE && small >= 0.0) {
        return Ok(Vec::new());
    }
    let wall = Wall {
        shape,
        param: effective_param(shape, param),
        len,
        r0: small,
        rise: big - small,
        tip_fore: ra >= rf,
        cavity,
    };
    let f = |xi: f64| small + shape_radius(shape, param, len, big - small, xi);
    let body = wall.piece(model_wall(&f, station, len, ra >= rf, thickness), refine);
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

/// The model's own volume of one nose cone or transition, cubic metres:
/// what `profile.rs` gives `ComponentGeometry.volume` (and so mass), worked
/// the same way step for step with [`crate::det`]'s math, so that it agrees
/// with the model to a few parts in 1e16 and is the same on every target.
/// The outer solid is the shape's curve integrated on a tip-clustered grid
/// with one Richardson step, plus the shoulders' cylinders; the cavity is
/// the offset of the 800-segment polyline of the curve (only points that
/// move aft kept, held at its end radii, a solid tip from where it crosses
/// the axis) and the shoulders' bores; the volume is their difference, never
/// below zero.
///
/// `station` is the body-frame station of the part's fore end (of its
/// shaped length), where the model works its sums; the volume is the same
/// anywhere but for the last bits, and where the offset ends on the axis
/// those decide whether the wall leaves a cavity.
///
/// `None` for any other kind, and for a part the model gives no profile.
/// cite: niskanen-2009 sec A.1 p 110-113
#[must_use]
pub fn model_volume(shape: &EvalShape, station: f64) -> Option<f64> {
    let (cav, enclosed) = model_cavity(shape, station)?;
    Some((enclosed - polyline_volume(&cav)).max(0.0))
}

/// The radius, metres, of the opening the model's cavity leaves in the
/// fore and the aft end plane of a nose cone or transition (its shoulders'
/// ends where it has them), worked as [`model_volume`] works the cavity, at
/// the part's `station`: 0 where the material closes the end (a solid tip,
/// a capped or solid shoulder, no cavity at all). A typed cavity that opens
/// or closes an end the model's does not is another part, however close
/// its volume.
///
/// `None` for any other kind.
/// cite: niskanen-2009 sec A.1 p 110-113
#[must_use]
pub fn model_openings(shape: &EvalShape, station: f64) -> Option<[f64; 2]> {
    let (cav, _) = model_cavity(shape, station)?;
    Some(match (cav.first(), cav.last()) {
        (Some(a), Some(b)) => [a[1], b[1]],
        _ => [0.0, 0.0],
    })
}

/// The model's cavity polyline of a nose cone or transition at `station`
/// (body-frame `x`, fore to aft, as `profile.rs` builds it), with the
/// volume its outer surface encloses (m^3). `None` for any other kind.
fn model_cavity(shape: &EvalShape, station: f64) -> Option<(Vec<Point2>, f64)> {
    let x0 = station;
    match shape {
        EvalShape::NoseCone {
            shape,
            shape_param,
            length,
            od,
            thickness,
            shoulder,
        } => {
            let base = 0.5 * od;
            let f = |xi: f64| shape_radius(*shape, *shape_param, *length, base, xi);
            let x1 = x0 + *length;
            let sh = shoulder_ok(shoulder.as_ref());
            let mut cav = if *thickness > 0.0 {
                let curve = model_curve(&f, x0, *length, true, MODEL_FINE);
                model_shell_cavity(&curve, *thickness, x0, x1)
            } else {
                Vec::new()
            };
            if let Some(s) = sh {
                model_aft_bore(&mut cav, x1, s);
            }
            let enclosed = model_curve_volume(&f, *length) + model_shoulder_volume(sh);
            Some((cav, enclosed))
        }
        EvalShape::Transition {
            shape,
            shape_param,
            length,
            fore_od,
            aft_od,
            thickness,
            fore_shoulder,
            aft_shoulder,
        } => {
            let (rf, ra) = (0.5 * fore_od, 0.5 * aft_od);
            let (small, big) = (rf.min(ra), rf.max(ra));
            let f = |xi: f64| small + shape_radius(*shape, *shape_param, *length, big - small, xi);
            let x1 = x0 + *length;
            let (shf, sha) = (
                shoulder_ok(fore_shoulder.as_ref()),
                shoulder_ok(aft_shoulder.as_ref()),
            );
            let mut cav = if *thickness > 0.0 {
                let curve = model_curve(&f, x0, *length, ra >= rf, MODEL_FINE);
                model_shell_cavity(&curve, *thickness, x0, x1)
            } else {
                Vec::new()
            };
            if let Some(s) = sha {
                model_aft_bore(&mut cav, x1, s);
            }
            if let Some(s) = shf {
                let mut rev: Vec<Point2> = cav.iter().rev().map(|p| [-p[0], p[1]]).collect();
                model_aft_bore(&mut rev, -x0, s);
                cav = rev.into_iter().rev().map(|p| [-p[0], p[1]]).collect();
            }
            let enclosed = model_curve_volume(&f, *length)
                + model_shoulder_volume(shf)
                + model_shoulder_volume(sha);
            Some((cav, enclosed))
        }
        _ => None,
    }
}

/// The outline `r(x)` the model draws a body part with and places parts on
/// it by: `profile.rs`'s `outer`, worked the same way with
/// [`crate::det`]'s math. `x` is metres from the component's fore end (a
/// transition's fore shoulder before it, at `x < 0`), fore to aft, with
/// vertical steps at shoulders. A nose cone and a transition are their
/// curve at 40 segments crowded towards the tip, with their shoulders; a
/// tube, coupler, ring, bulkhead or engine block its outer line; a tank its
/// capsule with 20 segments a head. Empty for any other kind, and for a
/// part with no length or diameter.
/// cite: niskanen-2009 sec A.1 p 110-113
#[must_use]
pub fn model_outer(shape: &EvalShape) -> Vec<Point2> {
    let mut outer = match shape {
        EvalShape::NoseCone {
            shape,
            shape_param,
            length,
            od,
            shoulder,
            ..
        } => {
            let base = 0.5 * od;
            let f = |xi: f64| shape_radius(*shape, *shape_param, *length, base, xi);
            let mut p = model_curve(&f, 0.0, *length, true, MODEL_OUTER);
            if let Some(s) = shoulder_ok(shoulder.as_ref()) {
                p.push([*length, 0.5 * s.od]);
                p.push([*length + s.length, 0.5 * s.od]);
            }
            p
        }
        EvalShape::Transition {
            shape,
            shape_param,
            length,
            fore_od,
            aft_od,
            fore_shoulder,
            aft_shoulder,
            ..
        } => {
            let (rf, ra) = (0.5 * fore_od, 0.5 * aft_od);
            let (small, big) = (rf.min(ra), rf.max(ra));
            let f = |xi: f64| small + shape_radius(*shape, *shape_param, *length, big - small, xi);
            let mut p = Vec::new();
            if let Some(s) = shoulder_ok(fore_shoulder.as_ref()) {
                p.push([-s.length, 0.5 * s.od]);
                p.push([0.0, 0.5 * s.od]);
            }
            p.extend(model_curve(&f, 0.0, *length, ra >= rf, MODEL_OUTER));
            if let Some(s) = shoulder_ok(aft_shoulder.as_ref()) {
                p.push([*length, 0.5 * s.od]);
                p.push([*length + s.length, 0.5 * s.od]);
            }
            p
        }
        EvalShape::BodyTube { length, od, .. }
        | EvalShape::InnerTube { length, od, .. }
        | EvalShape::Coupler { length, od, .. }
        | EvalShape::CenteringRing { length, od, .. }
        | EvalShape::EngineBlock { length, od, .. }
        | EvalShape::Bulkhead { length, od } => {
            let ro = 0.5 * od.max(0.0);
            if ro <= 0.0 || *length <= 0.0 {
                return Vec::new();
            }
            vec![[0.0, ro], [*length, ro]]
        }
        EvalShape::Tank {
            length,
            od,
            end_cap,
            ..
        } => {
            let r = 0.5 * od;
            if r <= 0.0 || *length <= 0.0 {
                return Vec::new();
            }
            let h = dome_height(*end_cap, r, *length);
            if h <= 0.0 {
                return vec![[0.0, r], [*length, r]];
            }
            let dome = |xi: f64| ellipsoid_radius(h, r, xi);
            let mut p = model_curve(&dome, 0.0, h, true, MODEL_OUTER / 2);
            let aft = model_curve(&dome, 0.0, h, false, MODEL_OUTER / 2)
                .into_iter()
                .map(|q| [q[0] + *length - h, q[1]]);
            if *length - 2.0 * h > 0.0 {
                p.extend(aft);
            } else {
                p.extend(aft.skip(1));
            }
            p
        }
        _ => Vec::new(),
    };
    outer.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-15 && (a[1] - b[1]).abs() < 1e-15);
    outer
}

/// The radius of a [`model_outer`] outline at `x`, as the model reads it:
/// along the segment that holds `x` (1e-12 m of slack), the larger radius
/// at a vertical step. `None` beyond its ends.
/// cite: n/a interpolation of a profile polyline
#[must_use]
pub fn model_radius_at(outer: &[Point2], x: f64) -> Option<f64> {
    let (first, last) = (outer.first()?, outer.last()?);
    if x < first[0] - 1e-12 || x > last[0] + 1e-12 {
        return None;
    }
    let mut best: Option<f64> = None;
    for w in outer.windows(2) {
        let (a, b) = (w[0], w[1]);
        if x >= a[0].min(b[0]) - 1e-12 && x <= a[0].max(b[0]) + 1e-12 {
            let r = if (b[0] - a[0]).abs() < 1e-15 {
                a[1].max(b[1])
            } else {
                a[1] + (x - a[0]) / (b[0] - a[0]) * (b[1] - a[1])
            };
            best = Some(best.map_or(r, |q: f64| q.max(r)));
        }
    }
    best.or(Some(first[1]))
}

/// Segments of the curve in the outline the model draws.
const MODEL_OUTER: usize = 40;

/// Segments of the polyline the model offsets for its cavity's volume.
const MODEL_FINE: usize = 800;

/// Half the segments the model integrates a shape's curve with.
const MODEL_CURVE: usize = 1024;

/// `pi dx (r0^2 + r0 r1 + r1^2) / 3` summed along a polyline `[x, r]`.
fn polyline_volume(points: &[Point2]) -> f64 {
    points
        .windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            std::f64::consts::PI * (b[0] - a[0]) * (a[1] * a[1] + a[1] * b[1] + b[1] * b[1]) / 3.0
        })
        .sum()
}

/// The enclosed volume under the curve `r(xi)`, `xi` in `0..len`: frusta on
/// `xi = len u^2` for `2N` and `N` segments, then `(4 V_2N - V_N) / 3`.
fn model_curve_volume(r: &impl Fn(f64) -> f64, len: f64) -> f64 {
    if len <= 0.0 {
        return 0.0;
    }
    let fine: Vec<Point2> = (0..=2 * MODEL_CURVE)
        .map(|k| {
            let u = k as f64 / (2 * MODEL_CURVE) as f64;
            let xi = len * u * u;
            [xi, r(xi)]
        })
        .collect();
    let coarse: Vec<Point2> = fine.iter().step_by(2).copied().collect();
    (4.0 * polyline_volume(&fine) - polyline_volume(&coarse)) / 3.0
}

/// The curve sampled at `xi = len u^2` and placed fore to aft from the
/// station `x0`, the tip fore or aft, as `profile.rs`'s `sample_curve`
/// places it.
fn model_curve(
    r: &impl Fn(f64) -> f64,
    x0: f64,
    len: f64,
    tip_fore: bool,
    n: usize,
) -> Vec<Point2> {
    let mut pts: Vec<Point2> = (0..=n)
        .map(|k| {
            let u = k as f64 / n as f64;
            let xi = len * u * u;
            let x = if tip_fore { x0 + xi } else { x0 + len - xi };
            [x, r(xi).max(0.0)]
        })
        .collect();
    if !tip_fore {
        pts.reverse();
    }
    pts
}

/// The wall `t` of a shaped part whose radius is `r(xi)`, its fore end at
/// the body-frame station `x0`, or 0 where the model leaves it no cavity:
/// where the model's offset, walked fore to aft, ends under the axis
/// ([`model_offset`] is empty). A transition that narrows aft to a point
/// (or to less than its wall, along the normal) is solid in the model
/// however thin its wall, and so in every export; the narrow end fore gives
/// a solid tip instead, which the cavity forms draw themselves.
///
/// It is worked at the part's own station, as the model works it: where
/// the offset ends on the axis to the last bit, the rounding of the
/// stations decides, and only the model's own stations decide it as the
/// model does.
fn model_wall(r: &impl Fn(f64) -> f64, x0: f64, len: f64, tip_fore: bool, t: f64) -> f64 {
    let hollow =
        t > 0.0 && !model_offset(&model_curve(r, x0, len, tip_fore, MODEL_FINE), t).is_empty();
    if hollow { t } else { 0.0 }
}

/// Each point moved `t` along the inward normal of its neighbours' chord,
/// from where the offset last crosses the axis, keeping only points that
/// move aft.
fn model_offset(c: &[Point2], t: f64) -> Vec<Point2> {
    let n = c.len();
    if n < 2 {
        return Vec::new();
    }
    let raw: Vec<Point2> = (0..n)
        .map(|i| {
            let (a, b) = (c[i.saturating_sub(1)], c[(i + 1).min(n - 1)]);
            let (dx, dr) = (b[0] - a[0], b[1] - a[1]);
            let l = det::hypot(dx, dr);
            if l == 0.0 {
                return [c[i][0], c[i][1] - t];
            }
            [c[i][0] + t * dr / l, c[i][1] - t * dx / l]
        })
        .collect();
    let mut out: Vec<Point2> = Vec::new();
    let start = match raw.iter().rposition(|p| p[1] <= 0.0) {
        Some(k) if k + 1 >= n => return Vec::new(),
        Some(k) => {
            let (a, b) = (raw[k], raw[k + 1]);
            let s = a[1] / (a[1] - b[1]);
            out.push([a[0] + s * (b[0] - a[0]), 0.0]);
            k + 1
        }
        None => 0,
    };
    for p in &raw[start..] {
        if out.last().is_none_or(|l| p[0] > l[0]) {
            out.push(*p);
        }
    }
    out
}

/// Piecewise-linear `r` at `x`, held at the end radii beyond the ends.
fn model_interp(poly: &[Point2], x: f64) -> f64 {
    match poly {
        [] => 0.0,
        [p] => p[1],
        _ => {
            if x <= poly[0][0] {
                return poly[0][1];
            }
            for w in poly.windows(2) {
                if x <= w[1][0] {
                    let dx = w[1][0] - w[0][0];
                    if dx <= 0.0 {
                        return w[1][1];
                    }
                    return w[0][1] + (x - w[0][0]) / dx * (w[1][1] - w[0][1]);
                }
            }
            poly[poly.len() - 1][1]
        }
    }
}

/// The offset of the curve, clipped to `x0..x1` and held beyond its ends.
fn model_shell_cavity(curve: &[Point2], t: f64, x0: f64, x1: f64) -> Vec<Point2> {
    let off = model_offset(curve, t);
    if off.is_empty() {
        return Vec::new();
    }
    let mut xs: Vec<f64> = Vec::new();
    if off[0][1] != 0.0 {
        xs.push(x0);
    }
    xs.extend(off.iter().map(|p| p[0]).filter(|&x| x >= x0 && x <= x1));
    xs.push(x1);
    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-15);
    xs.iter()
        .map(|&x| [x, model_interp(&off, x).max(0.0)])
        .collect()
}

/// A shoulder's bore appended to a cavity at `x_base`, closed if capped.
fn model_aft_bore(cav: &mut Vec<Point2>, x_base: f64, sh: &EvalShoulder) {
    let rs = 0.5 * sh.od;
    let bore = rs - sh.thickness;
    let end = x_base + sh.length;
    if sh.thickness <= 0.0 || bore <= 0.0 {
        if cav.last().is_some_and(|p| p[1] > 0.0) {
            cav.push([x_base, 0.0]);
        }
        return;
    }
    if cav.last().is_none_or(|p| p[1] == 0.0) {
        cav.push([x_base, 0.0]);
    }
    cav.push([x_base, bore]);
    if sh.capped {
        let xe = (end - sh.thickness).max(x_base);
        cav.push([xe, bore]);
        cav.push([xe, 0.0]);
    } else {
        cav.push([end, bore]);
    }
}

fn model_shoulder_volume(sh: Option<&EvalShoulder>) -> f64 {
    sh.map_or(0.0, |s| {
        std::f64::consts::PI * (0.5 * s.od) * (0.5 * s.od) * s.length
    })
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
pub fn tank_meridian(
    len: f64,
    od: f64,
    wall: f64,
    end_cap: EndCap,
    refine: Refine,
) -> Result<Vec<Contour2>, MeridianError> {
    let r = 0.5 * od;
    let finite = len.is_finite() && r.is_finite() && wall.is_finite();
    if !(finite && len > MERGE && r > MERGE) {
        return Ok(Vec::new());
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
        assert!(c.closed().is_err());
        let mut c = Chain::new([0.0, 0.0]);
        c.line([1.0, 0.0]);
        assert!(c.closed().is_err());
    }

    fn wall(shape: NoseShape, len: f64, r0: f64, rise: f64) -> Wall {
        Wall {
            shape,
            param: effective_param(shape, f64::NAN),
            len,
            r0,
            rise,
            tip_fore: true,
            cavity: Cavity::Model,
        }
    }

    fn offset_wall(shape: NoseShape, len: f64, r0: f64, rise: f64) -> Wall {
        Wall {
            cavity: Cavity::Offset,
            ..wall(shape, len, r0, rise)
        }
    }

    #[test]
    fn offset_cavity_carries_its_ends_on_to_the_end_planes() {
        let t = 0.0025;
        // A frustum: one line from end plane to end plane (deviation 34).
        let (len, r0, rise) = (0.06, 0.03, 0.019);
        let h = det::hypot(len, rise);
        let c = offset_wall(NoseShape::Conical, len, r0, rise)
            .cavity(t, Refine::Tol(1.0e-5))
            .expect("cavity");
        assert!(near(c.start, [0.0, r0 - t * h / len]));
        assert_eq!(c.segs.len(), 1);
        assert!(near(c.end(), [len, r0 + rise - t * h / len]));
        // A cone to a point: the same solid tip as the model's.
        let w = offset_wall(NoseShape::Conical, 0.18, 0.0, 0.049);
        let model = Wall {
            cavity: Cavity::Model,
            ..w
        };
        let (a, b) = (
            w.cavity(t, Refine::Tol(1.0e-5)).expect("cavity"),
            model.cavity(t, Refine::Tol(1.0e-5)).expect("cavity"),
        );
        assert_eq!((a.start, a.segs.len()), (b.start, b.segs.len()));
        for (p, q) in a.segs.iter().zip(&b.segs) {
            assert!(near(p.end().unwrap(), q.end().unwrap()), "{p:?} vs {q:?}");
        }
        // An ogive on a wide narrow end runs along its circle to the fore
        // plane: one arc.
        let w = offset_wall(NoseShape::Ogive, 0.06, 0.03, 0.019);
        let WallKind::Arc(center, radius) = w.kind() else {
            panic!("not an arc");
        };
        let c = w.cavity(t, Refine::Tol(1.0e-5)).expect("cavity");
        assert_eq!(c.segs.len(), 1);
        assert_eq!(c.start[0], 0.0);
        let on = (dist(c.start, center) - (radius - t)).abs();
        assert!(on < 1.0e-15, "{on}");
        // A parabola: carried back along its tangent to the fore plane.
        let w = offset_wall(NoseShape::Parabolic, 0.06, 0.03, 0.019);
        let c = w.cavity(t, Refine::Tol(1.0e-5)).expect("cavity");
        assert_eq!(c.start[0], 0.0);
        let s = c.segs[0].end().unwrap();
        assert!(near(s, w.offset(0.0, t)), "{s:?}");
        let d = w.tangent(0.0);
        assert!((cross(c.start, s, [s[0] + d[0], s[1] + d[1]])).abs() < 1.0e-15);
        assert!(near(c.end(), [0.06, 0.049 - t]));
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
        // A frustum, as the model's cavity (`profile.rs`): the wall's fore
        // end moved `t` along the normal lies aft of the fore plane, so the
        // radius there is held to the plane; the line is cut at the aft
        // plane.
        let (len, r0, rise) = (0.06, 0.03, 0.019);
        let h = det::hypot(len, rise);
        let c = wall(NoseShape::Conical, len, r0, rise)
            .line_cavity(t)
            .expect("cavity");
        let s = [t * rise / h, r0 - t * len / h];
        assert!(near(c.start, [0.0, s[1]]));
        assert_eq!(c.segs.len(), 2);
        assert!(near(c.segs[0].end().unwrap(), s));
        assert!(near(c.end(), [len, r0 + rise - t * h / len]));
        // A wall so steep and thick that its offset starts past the aft
        // plane: the model holds that radius over the whole length.
        let (len, r0, rise) = (0.001, 0.015, 0.015);
        let h = det::hypot(len, rise);
        let c = wall(NoseShape::Conical, len, r0, rise)
            .line_cavity(0.006)
            .expect("cavity");
        let s1 = r0 - 0.006 * len / h;
        assert!(near(c.start, [0.0, s1]) && near(c.end(), [len, s1]));
        assert_eq!(c.segs.len(), 1);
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
        // On a wide narrow end the wall's own end drawn in lies aft of the
        // fore plane: the model holds its radius up to the plane.
        let w = wall(NoseShape::Ogive, 0.06, 0.03, 0.019);
        let WallKind::Arc(center, radius) = w.kind() else {
            panic!("not an arc");
        };
        let c = w.cavity(t, Refine::Tol(1.0e-5)).expect("cavity");
        assert_eq!(c.segs.len(), 2);
        assert_eq!(arc_of(&c), (center, radius - t));
        let s = c.segs[0].end().unwrap();
        assert_eq!(c.start, [0.0, s[1]]);
        let on = (dist(s, center) - (radius - t)).abs();
        assert!(on < 1.0e-15, "{on}");
        // On the ray from the centre through the wall's fore end.
        assert!(cross(center, [0.0, 0.03], s).abs() < 1.0e-18);
        assert!(s[0] > 0.0 && s[1] < 0.03 && s[1] > 0.03 - t);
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
        // A parabola leaves its narrow end at an angle: the offset starts
        // aft of the fore plane and, as in the model, its radius is held up
        // to the plane; it is cut at the aft plane, which it reaches
        // squarely.
        let w = wall(NoseShape::Parabolic, 0.06, 0.03, 0.019);
        let c = w.cavity(t, Refine::Tol(1.0e-5)).expect("cavity");
        assert_eq!((c.segs.len(), sampled(&c)), (2, 1));
        let s = c.segs[0].end().unwrap();
        assert!(near(s, w.offset(0.0, t)), "{s:?}");
        assert!(s[0] > 0.0);
        assert_eq!(c.start, [0.0, s[1]]);
        assert!(near(c.end(), [0.06, 0.049 - t]));
        // A wall as thick as the part leaves nothing.
        assert!(
            wall(NoseShape::Ellipsoid, 0.1, 0.0, 0.0275)
                .cavity(0.03, Refine::Tol(1.0e-5))
                .is_none()
        );
    }

    #[test]
    fn transition_closing_to_a_point_has_the_models_cavity() {
        // The model walks its offset fore to aft and leaves no cavity
        // when the offset ends under the axis, which a transition closing
        // to a point at its aft end always does, at every wall: it is
        // solid. Closing to a point at its fore end it is a shell with a
        // solid tip, like a nose.
        let shapes = [
            (NoseShape::Conical, 0.0),
            (NoseShape::Ogive, 1.0),
            (NoseShape::Ogive, 0.5),
            (NoseShape::Ellipsoid, 0.0),
            (NoseShape::Power, 0.5),
            (NoseShape::Haack, 0.0),
            (NoseShape::Parabolic, 0.5),
        ];
        let refine = Refine::Tol(1.0e-5);
        let shoulder = EvalShoulder {
            length: 0.01,
            od: 0.016,
            thickness: 0.001,
            capped: false,
        };
        for (shape, param) in shapes {
            for (len, od) in [(0.03, 0.02), (0.06, 0.098)] {
                for t in [0.0005, 0.002, 0.008] {
                    for cavity in [Cavity::Offset, Cavity::Model] {
                        let what = format!("{shape:?} {param} {len} {od} wall {t} {cavity:?}");
                        let narrowing = |t: f64| {
                            transition_meridian(
                                shape,
                                param,
                                len,
                                od,
                                0.0,
                                t,
                                Some(&shoulder),
                                None,
                                refine,
                                cavity,
                                0.0,
                            )
                        };
                        assert_eq!(narrowing(t), narrowing(0.0), "{what}");
                        // Widening from a point: the model has a cavity, and
                        // so has the export.
                        let model = |thickness: f64| EvalShape::Transition {
                            shape,
                            shape_param: param,
                            length: len,
                            fore_od: 0.0,
                            aft_od: od,
                            thickness,
                            fore_shoulder: None,
                            aft_shoulder: None,
                        };
                        let hollow = model_volume(&model(t), 0.0).unwrap()
                            < model_volume(&model(0.0), 0.0).unwrap();
                        let widening = |t: f64| {
                            transition_meridian(
                                shape, param, len, 0.0, od, t, None, None, refine, cavity, 0.0,
                            )
                        };
                        assert_eq!(widening(t) != widening(0.0), hollow, "{what}");
                    }
                }
            }
        }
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
            assemble(vec![tube(0.0, 1.0, a.0, a.1), tube(1.0, 2.0, b.0, b.1)])
                .expect("closed")
                .len()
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
        let one =
            assemble(vec![tube(0.0, 1.0, 0.4, 0.5), tube(1.0, 2.0, 0.3, 0.45)]).expect("closed");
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
    fn a_region_that_does_not_close_fails_the_section() {
        // Two pieces apart, the second upside down (its outer wall under its
        // cavity): no contour of the first is given without the second.
        let piece = |x0: f64, x1: f64, lo: f64, hi: f64| {
            let mut lower = Chain::new([x0, lo]);
            lower.line([x1, lo]);
            let mut upper = Chain::new([x0, hi]);
            upper.line([x1, hi]);
            Piece { lower, upper }
        };
        let e = assemble(vec![piece(0.0, 1.0, 0.4, 0.5), piece(1.0, 2.0, 0.2, 0.1)])
            .expect_err("the second region runs clockwise");
        assert_eq!(
            e,
            MeridianError {
                region: 2,
                regions: 2,
                fault: RegionFault::NoArea
            }
        );
        assert_eq!(
            e.to_string(),
            "region 2 of 2 of the section encloses no area"
        );
        // An arc whose end is off its circle does not close either.
        let mut upper = Chain::new([0.0, 1.0]);
        upper.push(Seg2::Arc {
            to: [1.0, 3.0],
            center: [1.0, 0.0],
            radius: 1.0,
            ccw: false,
        });
        let mut lower = Chain::new([0.0, 0.0]);
        lower.line([1.0, 0.0]);
        let e = assemble(vec![Piece { lower, upper }]).expect_err("off its circle");
        assert!(matches!(e.fault, RegionFault::Contour(_)), "{e}");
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
        assert!(fore.closed().is_ok());
    }
}
