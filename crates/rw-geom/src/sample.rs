//! Sampling a curve to points on it, for [`Seg2::Sampled`].
//!
//! The display and mass paths sample every curve at a fixed count
//! ([`crate::profile::sample_curve`], 40 spans along a nose). Part export
//! needs the count to follow the tolerance instead, so [`sample_adaptive`]
//! halves a span of the curve's parameter until the curve stays within a
//! given distance of the chord over it. [`sample_fixed`] keeps the fixed
//! count for comparing a typed contour with the display's polyline, station
//! for station.
//!
//! Every point is the curve's own value at its parameter: nothing is moved
//! or interpolated, so the polyline is inscribed. The result is plain data
//! (points, their parameters and a deviation bound) and holds no function.
//!
//! Determinism: the samplers use `+ - * /`, comparisons and
//! [`crate::det`] only. A curve handed to them must do the same.

use crate::det;
use crate::segments::{Point2, Seg2};

/// How finely a curve is sampled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Refine {
    /// Until the polyline is within this distance of the curve, in the
    /// curve's length unit ([`sample_adaptive`]).
    Tol(f64),
    /// This many equal spans of the parameter ([`sample_fixed`]): the
    /// display's stations when the count is the display's.
    Count(usize),
}

/// Points on a curve with the parameter of each, both ends included.
#[derive(Debug, Clone, PartialEq)]
pub struct Samples {
    /// Points on the curve, in order.
    pub points: Vec<Point2>,
    /// The curve parameter of each point, strictly increasing.
    pub params: Vec<f64>,
    /// Upper bound on the distance between the curve and the polyline
    /// through `points`: twice the largest distance measured at the quarter
    /// points of a span.
    pub max_dev: f64,
}

impl Samples {
    /// The samples as a typed segment.
    /// cite: n/a conversion between two plain data types, no physics
    #[must_use]
    pub fn into_seg(self) -> Seg2 {
        Seg2::Sampled {
            points: self.points,
            params: self.params,
            max_dev: self.max_dev,
        }
    }
}

/// Spans the parameter range is cut into before any span is tested. More
/// than one, so a curve that happens to cross its end-to-end chord at the
/// test points is still seen.
const BASE_SPANS: usize = 8;

/// Most halvings of one base span: a curve that cannot be brought inside the
/// tolerance (a corner, a tolerance of zero) stops here, and `max_dev`
/// reports what was reached.
const MAX_DEPTH: u32 = 14;

/// The finest tolerance [`sample_adaptive`] refines to, in the curve's
/// length unit: for metres, the nanometre an exported part is rounded to.
pub const MIN_TOL: f64 = 1.0e-9;

/// The measured deviation is doubled to give the bound: the three test
/// points of a span can miss its furthest point, by a quarter of the height
/// on a parabola-like span and by more where the curvature changes along it.
const BOUND_FACTOR: f64 = 2.0;

/// Distance from `p` to the chord from `a` to `b` (the segment, not the line
/// through it).
/// cite: n/a distance from a point to a line segment, elementary geometry
#[must_use]
pub fn chord_distance(p: Point2, a: Point2, b: Point2) -> f64 {
    let (ux, uy) = (b[0] - a[0], b[1] - a[1]);
    let (wx, wy) = (p[0] - a[0], p[1] - a[1]);
    let uu = ux * ux + uy * uy;
    let s = if uu > 0.0 {
        ((wx * ux + wy * uy) / uu).clamp(0.0, 1.0)
    } else {
        0.0
    };
    det::hypot(wx - s * ux, wy - s * uy)
}

/// One sample: a parameter and the curve's point there.
type Sample = (f64, Point2);

/// Largest distance from the chord `a b` of the curve at a quarter, a half
/// and three quarters of the span, and the sample at the half.
fn span_deviation(curve: &impl Fn(f64) -> Point2, a: Sample, b: Sample) -> (f64, Sample) {
    let at = |w: f64| {
        let t = a.0 + w * (b.0 - a.0);
        (t, curve(t))
    };
    let mid = (0.5 * (a.0 + b.0), curve(0.5 * (a.0 + b.0)));
    let d = [at(0.25).1, mid.1, at(0.75).1]
        .iter()
        .map(|p| chord_distance(*p, a.1, b.1))
        .fold(0.0, f64::max);
    (d, mid)
}

/// Appends the samples of the span after `a` up to and including `b`.
fn refine_span(
    curve: &impl Fn(f64) -> Point2,
    a: Sample,
    b: Sample,
    depth: u32,
    tol: f64,
    out: &mut Samples,
) {
    let (d, mid) = span_deviation(curve, a, b);
    if d > tol && depth < MAX_DEPTH && a.0 < mid.0 && mid.0 < b.0 {
        refine_span(curve, a, mid, depth + 1, tol, out);
        refine_span(curve, mid, b, depth + 1, tol, out);
    } else {
        out.max_dev = out.max_dev.max(BOUND_FACTOR * d);
        out.points.push(b.1);
        out.params.push(b.0);
    }
}

/// Samples `curve` over the parameters `t0..t1` so that the curve stays
/// within `tol` of the polyline through the samples: each span is halved
/// until the curve at a quarter, a half and three quarters of it is no
/// further than `tol / 2` from its chord, and `max_dev` is twice the largest
/// distance left. The first point is `curve(t0)` and the last `curve(t1)`.
///
/// A tolerance under [`MIN_TOL`] (or NaN) is taken as [`MIN_TOL`]. A span is
/// halved at most 14 times; where that is not enough `max_dev` exceeds
/// `tol`. The range is not checked: `t1 <= t0` gives the two end samples.
/// cite: n/a recursive bisection of the parameter against the chord height, no physics
#[must_use]
pub fn sample_adaptive(curve: impl Fn(f64) -> Point2, t0: f64, t1: f64, tol: f64) -> Samples {
    let test = 0.5 * tol.max(MIN_TOL);
    let first = (t0, curve(t0));
    let mut out = Samples {
        points: vec![first.1],
        params: vec![t0],
        max_dev: 0.0,
    };
    let mut a = first;
    for k in 1..=BASE_SPANS {
        let t = if k == BASE_SPANS {
            t1
        } else {
            t0 + (t1 - t0) * (k as f64 / BASE_SPANS as f64)
        };
        let b = (t, curve(t));
        if k == BASE_SPANS || a.0 < b.0 {
            refine_span(&curve, a, b, 0, test, &mut out);
            a = b;
        }
    }
    out
}

/// Samples `curve` at `n` equal spans of the parameter `t0..t1` (at least
/// one): the parameters are `t0 + (t1 - t0) (k / n)`, with `t1` itself last.
/// `max_dev` is twice the largest distance of the curve at a quarter, a half
/// and three quarters of a span from that span's chord.
/// cite: n/a uniform sampling of a parameter range, no physics
#[must_use]
pub fn sample_fixed(curve: impl Fn(f64) -> Point2, t0: f64, t1: f64, n: usize) -> Samples {
    let n = n.max(1);
    let first = (t0, curve(t0));
    let mut out = Samples {
        points: vec![first.1],
        params: vec![t0],
        max_dev: 0.0,
    };
    let mut a = first;
    for k in 1..=n {
        let t = if k == n {
            t1
        } else {
            t0 + (t1 - t0) * (k as f64 / n as f64)
        };
        let b = (t, curve(t));
        let (d, _) = span_deviation(&curve, a, b);
        out.max_dev = out.max_dev.max(BOUND_FACTOR * d);
        out.points.push(b.1);
        out.params.push(b.0);
        a = b;
    }
    out
}

/// [`sample_adaptive`] or [`sample_fixed`], as `refine` asks.
/// cite: n/a dispatch between the two samplers, no physics
#[must_use]
pub fn sample(curve: impl Fn(f64) -> Point2, t0: f64, t1: f64, refine: Refine) -> Samples {
    match refine {
        Refine::Tol(tol) => sample_adaptive(curve, t0, t1, tol),
        Refine::Count(n) => sample_fixed(curve, t0, t1, n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Largest distance of the curve from the polyline, looked for at 32
    /// places in every span.
    fn true_deviation(curve: impl Fn(f64) -> Point2, s: &Samples) -> f64 {
        let mut worst = 0.0_f64;
        for (p, t) in s.points.windows(2).zip(s.params.windows(2)) {
            for k in 1..32 {
                let u = t[0] + (t[1] - t[0]) * f64::from(k) / 32.0;
                worst = worst.max(chord_distance(curve(u), p[0], p[1]));
            }
        }
        worst
    }

    fn quarter_circle(t: f64) -> Point2 {
        [det::cos(t), det::sin(t)]
    }

    /// `y = sqrt(x)` with `x = t^2`: vertical at the origin, like a blunt nose.
    fn root(t: f64) -> Point2 {
        [t * t, t]
    }

    /// `y = x^0.3` in `x` itself: a vertical tangent the parameter does not
    /// take out.
    fn steep(t: f64) -> Point2 {
        [t, det::pow(t, 0.3)]
    }

    #[test]
    fn sample_adaptive_holds_its_bound() {
        type Curve = fn(f64) -> Point2;
        let curves: [(&str, Curve, f64); 3] = [
            (
                "quarter circle",
                quarter_circle,
                std::f64::consts::FRAC_PI_2,
            ),
            ("root", root, 1.0),
            ("steep", steep, 1.0),
        ];
        for (name, curve, t1) in curves {
            for tol in [1.0e-2, 1.0e-3, 1.0e-4, 1.0e-5] {
                let s = sample_adaptive(curve, 0.0, t1, tol);
                assert_eq!(s.points.len(), s.params.len(), "{name}");
                assert!(s.params.windows(2).all(|w| w[1] > w[0]), "{name}");
                assert_eq!(s.points[0], curve(0.0), "{name}");
                assert_eq!(*s.points.last().unwrap(), curve(t1), "{name}");
                assert!(s.max_dev <= tol, "{name} at {tol}: bound {}", s.max_dev);
                let seen = true_deviation(curve, &s);
                assert!(
                    seen <= s.max_dev,
                    "{name} at {tol}: {seen} over the bound {}",
                    s.max_dev
                );
                // Every point is the curve's own value at its parameter.
                for (p, t) in s.points.iter().zip(&s.params) {
                    assert_eq!(*p, curve(*t), "{name}");
                }
            }
        }
    }

    #[test]
    fn sample_adaptive_follows_the_tolerance() {
        // The chord height of a circle goes with the square of the step, so
        // a tolerance 100 times finer takes about 10 times the points.
        let n = |tol: f64| {
            sample_adaptive(quarter_circle, 0.0, std::f64::consts::FRAC_PI_2, tol)
                .points
                .len()
        };
        let (coarse, fine) = (n(1.0e-3), n(1.0e-5));
        assert!((9..=65).contains(&coarse), "{coarse}");
        assert!(fine >= 4 * coarse && fine <= 16 * coarse, "{coarse} {fine}");
    }

    #[test]
    fn sample_adaptive_leaves_a_straight_line_alone() {
        let s = sample_adaptive(|t| [2.0 * t, 1.0 - t], 0.0, 1.0, 1.0e-6);
        assert_eq!(s.points.len(), BASE_SPANS + 1);
        assert!(s.max_dev < 1.0e-15);
    }

    #[test]
    fn sample_adaptive_stops_at_a_corner_and_says_so() {
        // A corner between two samples never comes inside a tolerance of
        // zero; the depth limit ends the search and the bound stays honest.
        let corner = |t: f64| [t, (t - 1.0 / 3.0).abs()];
        let s = sample_adaptive(corner, 0.0, 1.0, 0.0);
        assert!(s.points.len() < BASE_SPANS * (MAX_DEPTH as usize) * 4);
        assert!(true_deviation(corner, &s) <= s.max_dev);
        // NaN is taken as the finest tolerance, not as "anything goes".
        let nan = sample_adaptive(quarter_circle, 0.0, 1.0, f64::NAN);
        assert!(nan.max_dev <= MIN_TOL);
    }

    #[test]
    fn sample_fixed_gives_the_display_stations() {
        let s = sample_fixed(root, 0.0, 1.0, 40);
        assert_eq!(s.points.len(), 41);
        for (k, (p, t)) in s.points.iter().zip(&s.params).enumerate() {
            let u = k as f64 / 40.0;
            assert_eq!(*t, u);
            assert_eq!(*p, [u * u, u]);
        }
        assert!(true_deviation(root, &s) <= s.max_dev);
        assert_eq!(sample_fixed(root, 0.0, 1.0, 0).points.len(), 2);
        assert_eq!(sample(root, 0.0, 1.0, Refine::Count(40)), s);
        assert_eq!(
            sample(root, 0.0, 1.0, Refine::Tol(1.0e-4)),
            sample_adaptive(root, 0.0, 1.0, 1.0e-4)
        );
    }

    #[test]
    fn chord_distance_is_to_the_segment() {
        let (a, b) = ([0.0, 0.0], [2.0, 0.0]);
        assert_eq!(chord_distance([1.0, 0.5], a, b), 0.5);
        assert_eq!(chord_distance([-3.0, 4.0], a, b), 5.0);
        assert_eq!(chord_distance([5.0, 4.0], a, b), 5.0);
        assert_eq!(chord_distance([3.0, 4.0], a, a), 5.0);
        let seg = Samples {
            points: vec![a, b],
            params: vec![0.0, 1.0],
            max_dev: 0.0,
        }
        .into_seg();
        assert_eq!(seg.end(), Some(b));
    }
}
