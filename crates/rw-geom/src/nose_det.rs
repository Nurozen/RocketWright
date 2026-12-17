//! Nose-cone and transition shapes r(xi) for part export: the deterministic
//! twins of [`crate::nose`].
//!
//! `nose.rs` evaluates the power and Haack series with the platform's `powf`,
//! `acos` and `sin`, whose last bits differ between targets. An exported
//! file is compared byte for byte across targets, so the typed meridians
//! take the same equations from here, written with [`crate::det`]. The
//! display and mass paths keep `nose.rs`, and their output does not change;
//! the two agree to a few parts in 1e16.
//!
//! Coordinates are the tip coordinates of `nose.rs`: xi runs from 0 at the
//! narrow end to `len` at the base, and r rises from 0 to `base`.
//!
//! Beside the radii this module gives what a typed contour needs and a
//! polyline does not: the circle an ogive lies on ([`ogive_arc`]) and the
//! direction of each curve ([`shape_tangent`]), from which the inner wall of
//! a shell is offset.

use rw_model::NoseShape;

use crate::det;
use crate::segments::Point2;

/// Below this an ogive's shape parameter is the cone's (`nose.rs` draws the
/// same line).
const OGIVE_CONE: f64 = 1.0e-6;

/// Default shape parameter when the model gives none (or a non-finite one):
/// tangent ogive, 1/2 power, full parabola, Von Karman. The same table as
/// [`crate::nose::default_param`].
/// cite: n/a parameter defaults, no physics
#[must_use]
pub fn default_param(shape: NoseShape) -> f64 {
    match shape {
        NoseShape::Ogive | NoseShape::Parabolic => 1.0,
        NoseShape::Power => 0.5,
        NoseShape::Conical | NoseShape::Ellipsoid | NoseShape::Haack => 0.0,
    }
}

/// The shape parameter the equations use: the model's value, or the shape's
/// default when it is not finite, held to `[0, 1]` for the ogive, parabolic
/// and power series as their radius functions hold it.
/// cite: n/a parameter defaults and limits, no physics
#[must_use]
pub fn effective_param(shape: NoseShape, param: f64) -> f64 {
    let p = if param.is_finite() {
        param
    } else {
        default_param(shape)
    };
    match shape {
        NoseShape::Ogive | NoseShape::Parabolic | NoseShape::Power => p.clamp(0.0, 1.0),
        NoseShape::Conical | NoseShape::Ellipsoid | NoseShape::Haack => p,
    }
}

fn unit(xi: f64, len: f64) -> f64 {
    if len <= 0.0 {
        return 1.0;
    }
    (xi / len).clamp(0.0, 1.0)
}

/// Conical profile r = r_1 xi / l_n.
/// cite: niskanen-2009 eq A.1 p 110
#[must_use]
pub fn conical_radius(len: f64, base: f64, xi: f64) -> f64 {
    base * unit(xi, len)
}

/// The circle a secant or tangent ogive lies on, in tip coordinates: its
/// centre `[xi, r]` and its radius rho from (A.4). The centre is at
/// `xi = len / kappa`, at or aft of the base, and below the axis. The
/// profile is the arc of it from the tip `[0, 0]` to the base `[len, base]`.
///
/// `None` where `ogive_radius` draws the cone instead: kappa under 1e-6, or
/// no length or base radius.
/// cite: niskanen-2009 eq A.4 p 111
#[must_use]
pub fn ogive_arc(len: f64, base: f64, kappa: f64) -> Option<(Point2, f64)> {
    let k = kappa.clamp(0.0, 1.0);
    // Negated comparisons also turn away NaN.
    if !(k >= OGIVE_CONE && len > 0.0 && base > 0.0) {
        return None;
    }
    let kr = k * base;
    let rho2 =
        (len * len + base * base) * ((2.0 - k) * len * (2.0 - k) * len + kr * kr) / (4.0 * kr * kr);
    let c = len / k;
    Some(([c, -det::sqrt((rho2 - c * c).max(0.0))], det::sqrt(rho2)))
}

/// Secant/tangent ogive: rho from (A.4), r(xi) from (A.5); kappa in (0, 1].
/// kappa near 0 is the cone (A.3).
/// cite: niskanen-2009 eq A.5 p 111
#[must_use]
pub fn ogive_radius(len: f64, base: f64, kappa: f64, xi: f64) -> f64 {
    let k = kappa.clamp(0.0, 1.0);
    if k < OGIVE_CONE || len <= 0.0 || base <= 0.0 {
        return conical_radius(len, base, xi);
    }
    let xi = xi.clamp(0.0, len);
    let kr = k * base;
    let rho2 =
        (len * len + base * base) * ((2.0 - k) * len * (2.0 - k) * len + kr * kr) / (4.0 * kr * kr);
    let c = len / k;
    let r = det::sqrt((rho2 - (c - xi) * (c - xi)).max(0.0)) - det::sqrt((rho2 - c * c).max(0.0));
    r.max(0.0)
}

/// Elliptical (half-ellipsoid) profile r = r_1 sqrt(1 - (1 - xi/l_n)^2).
/// cite: niskanen-2009 eq A.6 p 111
#[must_use]
pub fn ellipsoid_radius(len: f64, base: f64, xi: f64) -> f64 {
    let u = unit(xi, len);
    base * det::sqrt((1.0 - (1.0 - u) * (1.0 - u)).max(0.0))
}

/// Parabolic series r = r_1 (xi/l_n)(2 - kappa xi/l_n)/(2 - kappa), kappa in [0, 1].
/// cite: niskanen-2009 eq A.7 p 112
#[must_use]
pub fn parabolic_radius(len: f64, base: f64, kappa: f64, xi: f64) -> f64 {
    let k = kappa.clamp(0.0, 1.0);
    let u = unit(xi, len);
    base * u * (2.0 - k * u) / (2.0 - k)
}

/// Power series r = r_1 (xi/l_n)^kappa, kappa in [0, 1] (kappa = 0 is a
/// blunt cylinder).
/// cite: niskanen-2009 eq A.8 p 112
#[must_use]
pub fn power_radius(len: f64, base: f64, kappa: f64, xi: f64) -> f64 {
    let k = kappa.clamp(0.0, 1.0);
    let u = unit(xi, len);
    if k == 0.0 {
        return base;
    }
    base * det::pow(u, k)
}

/// `theta` of the Haack series at `u = xi / l_n` (A.10) and the bracket
/// `theta - sin(2 theta)/2 + C sin^3 theta` of (A.9), held at zero or more.
fn haack_terms(c: f64, u: f64) -> (f64, f64) {
    let theta = det::acos((1.0 - 2.0 * u).clamp(-1.0, 1.0));
    let s = det::sin(theta);
    let v = theta - 0.5 * det::sin(2.0 * theta) + c * s * s * s;
    (theta, v.max(0.0))
}

/// Haack series r = (r_1/sqrt pi) sqrt(theta - sin(2 theta)/2 + C sin^3 theta),
/// theta = acos(1 - 2 xi/l_n) (A.10). C = 0 is Von Karman, C = 1/3 LV-Haack.
/// cite: niskanen-2009 eq A.9 p 113
#[must_use]
pub fn haack_radius(len: f64, base: f64, c: f64, xi: f64) -> f64 {
    let (_, v) = haack_terms(c, unit(xi, len));
    base / det::sqrt(std::f64::consts::PI) * det::sqrt(v)
}

/// Radius of `shape` at xi from the tip (dispatch over the six shapes).
/// cite: niskanen-2009 sec A.1 p 110-113
#[must_use]
pub fn shape_radius(shape: NoseShape, param: f64, len: f64, base: f64, xi: f64) -> f64 {
    let p = if param.is_finite() {
        param
    } else {
        default_param(shape)
    };
    match shape {
        NoseShape::Conical => conical_radius(len, base, xi),
        NoseShape::Ogive => ogive_radius(len, base, p, xi),
        NoseShape::Ellipsoid => ellipsoid_radius(len, base, xi),
        NoseShape::Parabolic => parabolic_radius(len, base, p, xi),
        NoseShape::Power => power_radius(len, base, p, xi),
        NoseShape::Haack => haack_radius(len, base, p, xi),
    }
}

/// Unit vector `[d xi, d r]` along the profile of `shape` at xi, pointing
/// from the tip towards the base: the derivative of [`shape_radius`], in a
/// form that stays finite where the slope does not. A blunt tip (ellipsoid,
/// power series under 1, Haack) has the direction `[0, 1]` at xi = 0.
/// `len` and `base` must be positive.
///
/// With u = xi / l_n the directions, before they are scaled to length 1, are
/// - conical: `[l_n, r_1]`;
/// - ogive: `[r + sqrt(rho^2 - c^2), c - xi]`, at right angles to the radius
///   of its circle (A.4, A.5), with `c = l_n / kappa`;
/// - ellipsoid, with `u = w^2`: `[2 l_n w, r_1 (2 - 2 w^2) / sqrt(2 - w^2)]`;
/// - parabolic: `[l_n, r_1 (2 - 2 kappa u) / (2 - kappa)]`;
/// - power: `[l_n u^(1 - kappa), kappa r_1]`;
/// - Haack, with `V` the bracket of (A.9):
///   `[l_n sqrt(V), (r_1 / sqrt pi) sin(theta) (2 + 3 C cos(theta))]`.
///
/// cite: niskanen-2009 sec A.1 p 110-113
#[must_use]
pub fn shape_tangent(shape: NoseShape, param: f64, len: f64, base: f64, xi: f64) -> Point2 {
    let p = effective_param(shape, param);
    let u = unit(xi, len);
    let cone = [len, base];
    let raw = match shape {
        NoseShape::Conical => cone,
        NoseShape::Ogive => match ogive_arc(len, base, p) {
            Some((center, _)) => [
                ogive_radius(len, base, p, xi) - center[1],
                center[0] - xi.clamp(0.0, len),
            ],
            None => cone,
        },
        NoseShape::Ellipsoid => {
            let w = det::sqrt(u);
            [
                2.0 * len * w,
                base * (2.0 - 2.0 * w * w) / det::sqrt(2.0 - w * w),
            ]
        }
        NoseShape::Parabolic => [len, base * (2.0 - 2.0 * p * u) / (2.0 - p)],
        NoseShape::Power => {
            if p == 0.0 {
                // The blunt cylinder: a wall along the axis.
                [1.0, 0.0]
            } else {
                [len * det::pow(u, 1.0 - p), p * base]
            }
        }
        NoseShape::Haack => {
            let (theta, v) = haack_terms(p, u);
            [
                len * det::sqrt(v),
                base / det::sqrt(std::f64::consts::PI)
                    * det::sin(theta)
                    * (2.0 + 3.0 * p * det::cos(theta)),
            ]
        }
    };
    let l = det::hypot(raw[0], raw[1]);
    if l > 0.0 && l.is_finite() {
        [raw[0] / l, raw[1] / l]
    } else {
        // Both parts vanish only at a blunt tip, where the wall stands
        // straight up from the axis.
        [0.0, 1.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nose;

    const ALL: [NoseShape; 6] = [
        NoseShape::Conical,
        NoseShape::Ogive,
        NoseShape::Ellipsoid,
        NoseShape::Power,
        NoseShape::Parabolic,
        NoseShape::Haack,
    ];
    const PARAMS: [f64; 8] = [0.0, 0.25, 1.0 / 3.0, 0.5, 0.75, 1.0, f64::NAN, 1.0e-7];

    #[test]
    fn twins_agree_with_the_display_shapes() {
        let (len, base) = (0.18, 0.049);
        for shape in ALL {
            assert_eq!(default_param(shape), nose::default_param(shape));
            for p in PARAMS {
                for k in 0..=400 {
                    let xi = len * f64::from(k) / 400.0;
                    let (a, b) = (
                        shape_radius(shape, p, len, base, xi),
                        nose::shape_radius(shape, p, len, base, xi),
                    );
                    assert!(
                        (a - b).abs() <= 1.0e-15,
                        "{shape:?} {p} at {xi}: {a} vs {b}"
                    );
                }
            }
        }
        // Outside the profile and on a profile of no length, too.
        for shape in ALL {
            for (len, xi) in [(0.18, -0.01), (0.18, 0.5), (0.0, 0.1), (-1.0, 0.1)] {
                let (a, b) = (
                    shape_radius(shape, 0.5, len, base, xi),
                    nose::shape_radius(shape, 0.5, len, base, xi),
                );
                assert!((a - b).abs() <= 1.0e-15, "{shape:?} len {len} at {xi}");
            }
        }
    }

    #[test]
    fn ogive_arc_passes_through_tip_and_base() {
        for (len, base) in [(0.18, 0.049), (0.15, 0.027), (0.05, 0.05), (0.06, 0.019)] {
            for kappa in [1.0, 0.75, 0.3, 0.01, 1.0e-5] {
                let (c, rho) = ogive_arc(len, base, kappa).expect("an arc");
                assert!(c[0] >= len && c[1] <= 0.0, "{kappa}: centre {c:?}");
                let off = |p: Point2| (det::hypot(p[0] - c[0], p[1] - c[1]) - rho).abs() / rho;
                assert!(off([0.0, 0.0]) < 1.0e-15, "{kappa}: tip");
                assert!(off([len, base]) < 1.0e-13, "{kappa}: base");
                // Every station of the radius function lies on it.
                for k in 0..=20 {
                    let xi = len * f64::from(k) / 20.0;
                    let r = ogive_radius(len, base, kappa, xi);
                    assert!(off([xi, r]) < 1.0e-12, "{kappa} at {xi}");
                }
            }
        }
        // The tangent ogive: rho = (R^2 + L^2) / (2 R), centre in the base
        // plane, rho - R below the axis (the kit nose: 355.112 mm).
        let (c, rho) = ogive_arc(0.18, 0.049, 1.0).expect("an arc");
        let want = (0.049 * 0.049 + 0.18 * 0.18) / (2.0 * 0.049);
        assert!((rho - want).abs() < 1.0e-15);
        assert_eq!(c[0], 0.18);
        assert!((c[1] + (want - 0.049)).abs() < 1.0e-15);
        for none in [
            ogive_arc(0.18, 0.049, 0.0),
            ogive_arc(0.18, 0.049, 9.0e-7),
            ogive_arc(0.0, 0.049, 1.0),
            ogive_arc(0.18, 0.0, 1.0),
            ogive_arc(f64::NAN, 0.049, 1.0),
            ogive_arc(0.18, 0.049, f64::NAN),
        ] {
            assert_eq!(none, None);
        }
    }

    #[test]
    fn tangent_is_the_slope_of_the_radius() {
        let (len, base) = (0.18, 0.049);
        for shape in ALL {
            for p in [0.0, 0.25, 1.0 / 3.0, 0.5, 0.75, 1.0] {
                if shape == NoseShape::Power && p == 0.0 {
                    assert_eq!(shape_tangent(shape, p, len, base, 0.05), [1.0, 0.0]);
                    continue;
                }
                for k in 1..40 {
                    let xi = len * f64::from(k) / 40.0;
                    let h = 1.0e-7;
                    let slope = (shape_radius(shape, p, len, base, xi + h)
                        - shape_radius(shape, p, len, base, xi - h))
                        / (2.0 * h);
                    let t = shape_tangent(shape, p, len, base, xi);
                    assert!((det::hypot(t[0], t[1]) - 1.0).abs() < 1.0e-14);
                    assert!(t[0] > 0.0, "{shape:?} {p} at {xi}: {t:?}");
                    assert!(
                        (t[1] / t[0] - slope).abs() < 1.0e-6 * (1.0 + slope.abs()),
                        "{shape:?} {p} at {xi}: {} vs {slope}",
                        t[1] / t[0]
                    );
                }
            }
        }
    }

    #[test]
    fn tangent_at_the_ends() {
        let (len, base) = (0.18, 0.049);
        // Blunt tips stand straight up.
        for (shape, p) in [
            (NoseShape::Ellipsoid, 0.0),
            (NoseShape::Power, 0.5),
            (NoseShape::Power, 0.75),
            (NoseShape::Haack, 0.0),
            (NoseShape::Haack, 1.0 / 3.0),
        ] {
            assert_eq!(
                shape_tangent(shape, p, len, base, 0.0),
                [0.0, 1.0],
                "{shape:?} {p}"
            );
        }
        // Tangent bases run along the axis.
        for (shape, p) in [
            (NoseShape::Ogive, 1.0),
            (NoseShape::Ellipsoid, 0.0),
            (NoseShape::Parabolic, 1.0),
            (NoseShape::Haack, 0.0),
        ] {
            let t = shape_tangent(shape, p, len, base, len);
            assert!(
                (t[0] - 1.0).abs() < 1.0e-12 && t[1].abs() < 1.0e-7,
                "{shape:?}: {t:?}"
            );
        }
        // A pointed tip leaves at its own angle.
        let t = shape_tangent(NoseShape::Conical, 0.0, len, base, 0.0);
        assert!((t[1] / t[0] - base / len).abs() < 1.0e-15);
        let t = shape_tangent(NoseShape::Parabolic, 1.0, len, base, 0.0);
        assert!((t[1] / t[0] - 2.0 * base / len).abs() < 1.0e-15);
    }

    #[test]
    fn effective_param_follows_the_radius_functions() {
        assert_eq!(effective_param(NoseShape::Ogive, f64::NAN), 1.0);
        assert_eq!(effective_param(NoseShape::Ogive, 3.0), 1.0);
        assert_eq!(effective_param(NoseShape::Power, -1.0), 0.0);
        assert_eq!(effective_param(NoseShape::Power, f64::INFINITY), 0.5);
        assert_eq!(effective_param(NoseShape::Parabolic, 0.4), 0.4);
        // The Haack constant is not limited.
        assert_eq!(effective_param(NoseShape::Haack, 1.5), 1.5);
        assert_eq!(effective_param(NoseShape::Haack, f64::NAN), 0.0);
    }
}
