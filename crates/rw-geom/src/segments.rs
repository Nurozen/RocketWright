//! Typed 2D contours: the geometry a part is exported from.
//!
//! A meridian profile, a fin outline or a fin section is a closed chain of
//! typed segments, not a polygon. A line stays a line and a circular arc keeps
//! its centre and radius, so a mesh backend can sample them at any chord
//! tolerance and a B-rep backend can write exact planes, cylinders and
//! surfaces of revolution. Every other curve (a Haack nose, an airfoil side,
//! an ellipse) is a [`Seg2::Sampled`]: dense points on the curve plus a bound
//! on how far the curve strays from the polyline through them. A sampled
//! segment is plain data, never a function, so a contour serialises with
//! `serde` and evaluates to the same bytes on every target.
//!
//! Lengths here are metres, like the rest of this crate. Nothing in a contour
//! depends on the unit, so `rw-solid` holds the same types in millimetres.
//!
//! Conventions, shared by every producer and backend:
//! - A contour is closed and simple (it does not cross itself). Its direction
//!   is not fixed here; a backend orients it before use.
//! - A [`Contour2::Path`] starts at `start`; each segment runs from where the
//!   previous one ended, and the last segment ends exactly at `start` (the
//!   same `f64` bits, not "within a tolerance").
//! - [`Seg2::Arc`] sweeps strictly between 0 and a full turn. A full circle is
//!   [`Contour2::Circle`].
//! - [`Seg2::Sampled`] lists both of its end points: `points[0]` is where the
//!   previous segment ended and the last point is where the next one starts.
//!
//! These types are not part of `schema/`: they carry `serde` derives only.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::det;

/// A point `[x, y]` in a contour's plane.
pub type Point2 = [f64; 2];

/// One typed segment of a [`Contour2::Path`]. Its start is the end of the
/// segment before it (or the path's `start`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seg2 {
    /// A straight line to `to`.
    Line { to: Point2 },
    /// A circular arc to `to` about `center`. `ccw` is the sense of travel:
    /// true turns from +x towards +y. The sweep is more than 0 and less than a
    /// full turn. `radius` is kept so a backend never has to recover it from
    /// rounded end points.
    Arc {
        to: Point2,
        center: Point2,
        radius: f64,
        ccw: bool,
    },
    /// Any other curve, as points on it.
    Sampled {
        /// Points on the curve in order, both ends included (at least two).
        points: Vec<Point2>,
        /// The curve parameter of each point, strictly increasing, one per
        /// point. Sections of one loft share these values, and a spline fit
        /// uses them as its knots' parameters.
        params: Vec<f64>,
        /// Upper bound on the distance between the true curve and the
        /// polyline through `points`, in the contour's length unit.
        max_dev: f64,
    },
}

impl Seg2 {
    /// Where the segment ends, or `None` for a sampled segment with no points
    /// (which [`Contour2::validate`] rejects).
    /// cite: n/a accessor, no physics
    #[must_use]
    pub fn end(&self) -> Option<Point2> {
        match self {
            Seg2::Line { to } | Seg2::Arc { to, .. } => Some(*to),
            Seg2::Sampled { points, .. } => points.last().copied(),
        }
    }
}

/// A closed curve in the plane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Contour2 {
    /// A full circle, kept as one so a writer can emit a `CIRCLE` entity or a
    /// cylinder face.
    Circle { center: Point2, r: f64 },
    /// A closed chain of segments from `start` back to `start`.
    Path { start: Point2, segs: Vec<Seg2> },
}

/// A plane region: one outer contour and the holes inside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Region2 {
    pub outer: Contour2,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Contour2>,
}

/// Why a contour is not a valid closed chain. `seg` is the index of the
/// offending segment in [`Contour2::Path`]'s `segs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContourError {
    /// A path with no segments.
    Empty,
    /// A coordinate, radius, parameter or deviation bound is NaN or infinite.
    NotFinite { seg: usize },
    /// A line or arc that ends where it starts.
    ZeroLength { seg: usize },
    /// An arc whose radius is not positive, or whose start or end is further
    /// than the tolerance from `radius` away from `center`.
    ArcRadius { seg: usize },
    /// A sampled segment with fewer than two points, a `params` list of
    /// another length or not strictly increasing, or a negative `max_dev`.
    SampledShape { seg: usize },
    /// A sampled segment whose first point is not the end of the segment
    /// before it.
    SampledStart { seg: usize },
    /// The last segment does not end exactly at `start`.
    Open,
    /// A circle whose radius is not positive and finite, or whose centre is
    /// not finite.
    CircleRadius,
}

impl fmt::Display for ContourError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContourError::Empty => write!(f, "the contour has no segments"),
            ContourError::NotFinite { seg } => {
                write!(f, "segment {seg} holds a value that is not finite")
            }
            ContourError::ZeroLength { seg } => write!(f, "segment {seg} has zero length"),
            ContourError::ArcRadius { seg } => write!(
                f,
                "arc segment {seg} does not start and end at its radius from its centre"
            ),
            ContourError::SampledShape { seg } => write!(
                f,
                "sampled segment {seg} needs two or more points, one increasing parameter per point and a deviation bound of zero or more"
            ),
            ContourError::SampledStart { seg } => write!(
                f,
                "sampled segment {seg} does not start where the segment before it ends"
            ),
            ContourError::Open => write!(f, "the contour does not end where it starts"),
            ContourError::CircleRadius => {
                write!(f, "the circle needs a finite centre and a positive radius")
            }
        }
    }
}

impl std::error::Error for ContourError {}

fn finite(p: Point2) -> bool {
    p[0].is_finite() && p[1].is_finite()
}

fn same(a: Point2, b: Point2) -> bool {
    a[0] == b[0] && a[1] == b[1]
}

fn dist(a: Point2, b: Point2) -> f64 {
    det::hypot(a[0] - b[0], a[1] - b[1])
}

impl Contour2 {
    /// Checks that the contour is a well-formed closed chain: finite values,
    /// no empty or zero-length segment, arcs whose end points sit at `radius`
    /// from `center` to within `tol`, sampled segments that start where the
    /// previous segment ended, and a last segment that ends exactly at
    /// `start`. `tol` is in the contour's length unit and applies to arcs
    /// only; closure is exact.
    ///
    /// It does not test for self-intersection.
    /// cite: n/a structural validation, no physics
    pub fn validate(&self, tol: f64) -> Result<(), ContourError> {
        match self {
            Contour2::Circle { center, r } => {
                if finite(*center) && r.is_finite() && *r > 0.0 {
                    Ok(())
                } else {
                    Err(ContourError::CircleRadius)
                }
            }
            Contour2::Path { start, segs } => {
                if segs.is_empty() {
                    return Err(ContourError::Empty);
                }
                if !finite(*start) {
                    return Err(ContourError::NotFinite { seg: 0 });
                }
                let mut at = *start;
                for (seg, s) in segs.iter().enumerate() {
                    at = validate_seg(seg, s, at, tol)?;
                }
                if same(at, *start) {
                    Ok(())
                } else {
                    Err(ContourError::Open)
                }
            }
        }
    }
}

/// Validates one segment that starts at `at`; returns where it ends.
fn validate_seg(seg: usize, s: &Seg2, at: Point2, tol: f64) -> Result<Point2, ContourError> {
    match s {
        Seg2::Line { to } => {
            if !finite(*to) {
                return Err(ContourError::NotFinite { seg });
            }
            if same(*to, at) {
                return Err(ContourError::ZeroLength { seg });
            }
            Ok(*to)
        }
        Seg2::Arc {
            to,
            center,
            radius,
            ccw: _,
        } => {
            if !(finite(*to) && finite(*center) && radius.is_finite()) {
                return Err(ContourError::NotFinite { seg });
            }
            if same(*to, at) {
                return Err(ContourError::ZeroLength { seg });
            }
            let off = |p: Point2| (dist(p, *center) - radius).abs();
            if *radius <= 0.0 || off(at) > tol || off(*to) > tol {
                return Err(ContourError::ArcRadius { seg });
            }
            Ok(*to)
        }
        Seg2::Sampled {
            points,
            params,
            max_dev,
        } => {
            if points.len() < 2 || params.len() != points.len() {
                return Err(ContourError::SampledShape { seg });
            }
            if !(points.iter().all(|p| finite(*p))
                && params.iter().all(|t| t.is_finite())
                && max_dev.is_finite())
            {
                return Err(ContourError::NotFinite { seg });
            }
            if *max_dev < 0.0 || params.windows(2).any(|w| w[1] <= w[0]) {
                return Err(ContourError::SampledShape { seg });
            }
            if !same(points[0], at) {
                return Err(ContourError::SampledStart { seg });
            }
            Ok(points[points.len() - 1])
        }
    }
}

impl Region2 {
    /// Validates the outer contour and every hole with
    /// [`Contour2::validate`]. It does not test that the holes lie inside the
    /// outer contour or apart from each other.
    /// cite: n/a structural validation, no physics
    pub fn validate(&self, tol: f64) -> Result<(), ContourError> {
        self.outer.validate(tol)?;
        self.holes.iter().try_for_each(|h| h.validate(tol))
    }
}

/// Fewest segments a full circle is ever split into (R3.2).
pub const MIN_CIRCLE_SEGMENTS: u32 = 32;
/// Most segments a full circle is ever split into (R3.2).
pub const MAX_CIRCLE_SEGMENTS: u32 = 1024;

/// Number of equal chords that approximate a full circle of radius `r` so
/// that no chord is further than `tol` from the circle: the smallest multiple
/// of 4 that is at least `pi / acos(1 - tol / r)`, held between
/// [`MIN_CIRCLE_SEGMENTS`] and [`MAX_CIRCLE_SEGMENTS`]. `r` and `tol` share
/// any one length unit.
///
/// The half angle `acos(1 - tol / r)` is evaluated as
/// `2 asin(sqrt(tol / (2 r)))`, the same angle by `1 - cos a = 2 sin^2(a / 2)`,
/// because `1 - tol / r` rounds away most of a small `tol / r`.
///
/// A radius or tolerance that is not positive and finite gives
/// [`MIN_CIRCLE_SEGMENTS`], as does a tolerance of `2 r` or more.
/// cite: n/a sagitta of a chord, `s = r (1 - cos(pi / n))`, elementary geometry
#[must_use]
pub fn circle_segments(r: f64, tol: f64) -> u32 {
    if !(r.is_finite() && tol.is_finite() && r > 0.0 && tol > 0.0) {
        return MIN_CIRCLE_SEGMENTS;
    }
    let half_chord_ratio = det::sqrt(tol / (2.0 * r));
    if half_chord_ratio >= 1.0 {
        return MIN_CIRCLE_SEGMENTS;
    }
    let half_angle = 2.0 * det::asin(half_chord_ratio);
    let exact = std::f64::consts::PI / half_angle;
    if exact >= f64::from(MAX_CIRCLE_SEGMENTS) {
        return MAX_CIRCLE_SEGMENTS;
    }
    // `exact` is below 1024 here, so the cast cannot truncate.
    let by_four = ((exact / 4.0).ceil() as u32) * 4;
    by_four.clamp(MIN_CIRCLE_SEGMENTS, MAX_CIRCLE_SEGMENTS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Contour2 {
        Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [2.0, 0.0] },
                Seg2::Line { to: [2.0, 1.0] },
                Seg2::Line { to: [0.0, 1.0] },
                Seg2::Line { to: [0.0, 0.0] },
            ],
        }
    }

    /// A stadium: two lines and two half-circle arcs of radius 0.5.
    fn stadium() -> Contour2 {
        Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [2.0, 0.0] },
                Seg2::Arc {
                    to: [2.0, 1.0],
                    center: [2.0, 0.5],
                    radius: 0.5,
                    ccw: true,
                },
                Seg2::Line { to: [0.0, 1.0] },
                Seg2::Arc {
                    to: [0.0, 0.0],
                    center: [0.0, 0.5],
                    radius: 0.5,
                    ccw: true,
                },
            ],
        }
    }

    /// A parabola cap `y = 1 - x^2` over a base line.
    fn cap() -> Contour2 {
        let n = 8;
        let params: Vec<f64> = (0..=n).map(|i| f64::from(i) / f64::from(n)).collect();
        let points: Vec<Point2> = params
            .iter()
            .map(|t| {
                let x = 1.0 - 2.0 * t;
                [x, 1.0 - x * x]
            })
            .collect();
        Contour2::Path {
            start: [-1.0, 0.0],
            segs: vec![
                Seg2::Line { to: [1.0, 0.0] },
                Seg2::Sampled {
                    points,
                    params,
                    max_dev: 0.02,
                },
            ],
        }
    }

    fn segs_of(c: &mut Contour2) -> &mut Vec<Seg2> {
        match c {
            Contour2::Path { segs, .. } => segs,
            Contour2::Circle { .. } => panic!("not a path"),
        }
    }

    #[test]
    fn circle_segments_matches_spec() {
        // R3.2 at the default 0.01 mm: the kit's 98 mm tube, its 18 mm vent
        // holes and its 10 mm launch lug.
        assert_eq!(circle_segments(49.0, 0.01), 156);
        assert_eq!(circle_segments(9.0, 0.01), 68);
        assert_eq!(circle_segments(5.0, 0.01), 52);
        // The unit cancels: the same circles in metres.
        assert_eq!(circle_segments(0.049, 1.0e-5), 156);
        assert_eq!(circle_segments(0.009, 1.0e-5), 68);
        assert_eq!(circle_segments(0.005, 1.0e-5), 52);
    }

    #[test]
    fn circle_segments_holds_its_limits() {
        assert_eq!(circle_segments(1.0, 0.01), MIN_CIRCLE_SEGMENTS);
        assert_eq!(circle_segments(1.0, 5.0), MIN_CIRCLE_SEGMENTS);
        assert_eq!(circle_segments(1.0, 2.0), MIN_CIRCLE_SEGMENTS);
        assert_eq!(circle_segments(5000.0, 0.001), MAX_CIRCLE_SEGMENTS);
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(circle_segments(bad, 0.01), MIN_CIRCLE_SEGMENTS);
            assert_eq!(circle_segments(49.0, bad), MIN_CIRCLE_SEGMENTS);
        }
    }

    #[test]
    fn circle_segments_is_a_multiple_of_four_within_tolerance() {
        for i in 1..400 {
            let r = 0.75 * f64::from(i);
            for tol in [0.001, 0.01, 0.1, 1.0] {
                let n = circle_segments(r, tol);
                assert_eq!(n % 4, 0, "r {r} tol {tol}");
                assert!((MIN_CIRCLE_SEGMENTS..=MAX_CIRCLE_SEGMENTS).contains(&n));
                let sagitta = |n: u32| r * (1.0 - det::cos(std::f64::consts::PI / f64::from(n)));
                if n < MAX_CIRCLE_SEGMENTS {
                    assert!(sagitta(n) <= tol * (1.0 + 1e-9), "r {r} tol {tol} n {n}");
                }
                // Four fewer would miss the tolerance, unless the floor set it.
                if n > MIN_CIRCLE_SEGMENTS && n < MAX_CIRCLE_SEGMENTS {
                    assert!(sagitta(n - 4) > tol, "r {r} tol {tol} n {n}");
                }
            }
        }
    }

    #[test]
    fn circle_segments_small_angle_form_survives_a_tiny_ratio() {
        // tol / r = 1e-17 vanishes from `1 - tol / r`; the count must still be
        // the cap, not a division by `acos(1) = 0`.
        assert_eq!(circle_segments(1.0e9, 1.0e-8), MAX_CIRCLE_SEGMENTS);
        // Just under the cap the direct form has lost five digits; this one
        // has not. pi / acos(1 - x) = 1000 at x = 1 - cos(pi / 1000).
        let x = 4.934_794_333_958_2e-6;
        assert_eq!(circle_segments(1.0, x * 1.001), 1000);
        assert_eq!(circle_segments(1.0, x * 0.999), 1004);
    }

    #[test]
    fn segments_valid_contours_pass() {
        assert_eq!(square().validate(1e-9), Ok(()));
        assert_eq!(stadium().validate(1e-9), Ok(()));
        assert_eq!(cap().validate(1e-9), Ok(()));
        let circle = Contour2::Circle {
            center: [1.0, -2.0],
            r: 0.5,
        };
        assert_eq!(circle.validate(1e-9), Ok(()));
        let region = Region2 {
            outer: stadium(),
            holes: vec![Contour2::Circle {
                center: [1.0, 0.5],
                r: 0.2,
            }],
        };
        assert_eq!(region.validate(1e-9), Ok(()));
    }

    #[test]
    fn segments_open_contour_is_rejected() {
        let mut c = square();
        segs_of(&mut c).pop();
        assert_eq!(c.validate(1e-9), Err(ContourError::Open));
        // Closure is exact: one ulp off is open.
        let mut c = square();
        *segs_of(&mut c).last_mut().unwrap() = Seg2::Line {
            to: [0.0, f64::MIN_POSITIVE],
        };
        assert_eq!(c.validate(1.0), Err(ContourError::Open));
    }

    #[test]
    fn segments_malformed_paths_are_rejected() {
        let empty = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![],
        };
        assert_eq!(empty.validate(1e-9), Err(ContourError::Empty));

        let mut c = square();
        segs_of(&mut c)[1] = Seg2::Line { to: [2.0, 0.0] };
        assert_eq!(c.validate(1e-9), Err(ContourError::ZeroLength { seg: 1 }));

        let mut c = square();
        segs_of(&mut c)[2] = Seg2::Line {
            to: [f64::NAN, 1.0],
        };
        assert_eq!(c.validate(1e-9), Err(ContourError::NotFinite { seg: 2 }));

        let bad_start = Contour2::Path {
            start: [f64::INFINITY, 0.0],
            segs: vec![Seg2::Line { to: [1.0, 0.0] }],
        };
        assert_eq!(
            bad_start.validate(1e-9),
            Err(ContourError::NotFinite { seg: 0 })
        );
    }

    #[test]
    fn segments_arc_must_sit_on_its_circle() {
        let with_radius = |radius: f64| {
            let mut c = stadium();
            segs_of(&mut c)[1] = Seg2::Arc {
                to: [2.0, 1.0],
                center: [2.0, 0.5],
                radius,
                ccw: true,
            };
            c
        };
        assert_eq!(
            with_radius(0.6).validate(1e-9),
            Err(ContourError::ArcRadius { seg: 1 })
        );
        // Rounded end points are fine inside the tolerance.
        assert_eq!(with_radius(0.5 + 4e-7).validate(5e-7), Ok(()));
        assert_eq!(
            with_radius(-0.5).validate(1e-9),
            Err(ContourError::ArcRadius { seg: 1 })
        );
        // A full-turn arc is a circle, not a segment.
        let full = Contour2::Path {
            start: [1.0, 0.0],
            segs: vec![Seg2::Arc {
                to: [1.0, 0.0],
                center: [0.0, 0.0],
                radius: 1.0,
                ccw: true,
            }],
        };
        assert_eq!(
            full.validate(1e-9),
            Err(ContourError::ZeroLength { seg: 0 })
        );
    }

    /// An edit of a sampled segment's points, parameters and deviation bound.
    type Edit = dyn Fn(&mut Vec<Point2>, &mut Vec<f64>, &mut f64);

    #[test]
    fn segments_sampled_shape_is_checked() {
        let edit = |f: &Edit| {
            let mut c = cap();
            if let Seg2::Sampled {
                points,
                params,
                max_dev,
            } = &mut segs_of(&mut c)[1]
            {
                f(points, params, max_dev);
            }
            c.validate(1e-9)
        };
        let shape = Err(ContourError::SampledShape { seg: 1 });
        assert_eq!(edit(&|p, _, _| p.truncate(1)), shape);
        assert_eq!(edit(&|_, t, _| t.truncate(3)), shape);
        assert_eq!(edit(&|_, t, _| t[4] = t[3]), shape);
        assert_eq!(edit(&|_, t, _| t.reverse()), shape);
        assert_eq!(edit(&|_, _, d| *d = -1e-9), shape);
        assert_eq!(
            edit(&|_, _, d| *d = f64::NAN),
            Err(ContourError::NotFinite { seg: 1 })
        );
        assert_eq!(
            edit(&|p, _, _| p[0] = [1.0, 1e-12]),
            Err(ContourError::SampledStart { seg: 1 })
        );
        assert_eq!(
            edit(&|p, _, _| p.last_mut().unwrap()[1] = 1e-12),
            Err(ContourError::Open)
        );
    }

    #[test]
    fn segments_circle_and_region_are_checked() {
        for r in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let c = Contour2::Circle {
                center: [0.0, 0.0],
                r,
            };
            assert_eq!(c.validate(1e-9), Err(ContourError::CircleRadius));
        }
        let region = Region2 {
            outer: square(),
            holes: vec![Contour2::Circle {
                center: [f64::NAN, 0.0],
                r: 0.1,
            }],
        };
        assert_eq!(region.validate(1e-9), Err(ContourError::CircleRadius));
    }

    #[test]
    fn segments_end_points() {
        assert_eq!(Seg2::Line { to: [1.0, 2.0] }.end(), Some([1.0, 2.0]));
        let empty = Seg2::Sampled {
            points: vec![],
            params: vec![],
            max_dev: 0.0,
        };
        assert_eq!(empty.end(), None);
    }

    #[test]
    fn segments_serde_shape_is_stable() {
        let region = Region2 {
            outer: stadium(),
            holes: vec![],
        };
        let json = serde_json::to_string(&region).unwrap();
        assert_eq!(
            json,
            r#"{"outer":{"path":{"start":[0.0,0.0],"segs":[{"line":{"to":[2.0,0.0]}},{"arc":{"to":[2.0,1.0],"center":[2.0,0.5],"radius":0.5,"ccw":true}},{"line":{"to":[0.0,1.0]}},{"arc":{"to":[0.0,0.0],"center":[0.0,0.5],"radius":0.5,"ccw":true}}]}}}"#
        );
        assert_eq!(serde_json::from_str::<Region2>(&json).unwrap(), region);
        let c = cap();
        let back: Contour2 = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }
}
