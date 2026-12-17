//! Typed contours to polygons at a chord tolerance (R3.2, R3.3).
//!
//! Every vertex lies on the true curve, so a polygon is inscribed and a
//! stated dimension is exact at its vertices and never exceeded:
//! - a line contributes its end point;
//! - an arc is split into equal steps, as many as its share of
//!   `circle_segments(radius, tol)` rounded up, with its end points kept
//!   exactly as given. Where that count is at its cap of 1024 the arc takes
//!   the uncapped share, so a long, flat arc (an ogive) still holds the
//!   tolerance;
//! - a full circle takes `circle_segments(r, tol)` vertices, built one
//!   quarter at a time so the four axis points are exact;
//! - a sampled segment keeps a subset of its own points, chosen by
//!   Douglas-Peucker reduction so that no dropped point is further from the
//!   kept polyline than the tolerance less the segment's own `max_dev`. No
//!   point is moved or invented.
//!
//! All trigonometry here is `rw_geom::det`'s, so the same contour gives the
//! same vertices on every target.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use rw_geom::det;
use rw_geom::segments::{MAX_CIRCLE_SEGMENTS, circle_segments};

use crate::error::{SolidError, SolidErrorKind};
use crate::tree::{Contour2, Point2, Region2, Seg2};

/// How far an arc's end points may sit from its stated radius, millimetres.
/// Tree lengths are rounded to 1e-6 mm, which can leave an end point a few
/// times that off the circle.
pub const ARC_END_TOL_MM: f64 = 1.0e-5;

/// Most steps one arc may take. No real part comes near it; it stops a
/// malformed tree from asking for a mesh that cannot be held.
const MAX_ARC_STEPS: f64 = 4_000_000.0;

/// The contour as a closed polygon (the last vertex joins the first; the
/// start point is not repeated), counter-clockwise, sampled at `tol_mm`.
/// A full circle takes `circle_segments(r, tol_mm)` vertices, the first on
/// +x of its centre. A path keeps its start point first.
/// cite: n/a inscribed polygon of a typed contour, no physics
pub fn contour_polygon(contour: &Contour2, tol_mm: f64) -> Result<Vec<Point2>, SolidError> {
    check_tolerance(tol_mm)?;
    contour
        .validate(ARC_END_TOL_MM)
        .map_err(|e| invalid(e.to_string()))?;
    let mut polygon = match contour {
        Contour2::Circle { center, r } => circle_points(*center, *r, circle_segments(*r, tol_mm)),
        Contour2::Path { start, segs } => {
            let mut points = vec![*start];
            let mut at = *start;
            for seg in segs {
                for p in segment_points(at, seg, tol_mm)? {
                    // A sampled segment may repeat a point; a polygon may not.
                    if p != at {
                        points.push(p);
                        at = p;
                    }
                }
            }
            // The path is closed: its last point is its start again.
            points.pop();
            points
        }
    };
    if polygon.len() < 3 {
        return Err(invalid("the contour has fewer than three distinct points"));
    }
    let area2 = signed_area2(&polygon);
    if area2 == 0.0 || !area2.is_finite() {
        return Err(invalid("the contour encloses no area"));
    }
    if area2 < 0.0 {
        polygon[1..].reverse();
    }
    Ok(polygon)
}

/// The region as polygons for the kernel: the outer contour
/// counter-clockwise first, then each hole clockwise.
/// cite: n/a inscribed polygons of a typed region, no physics
pub fn region_polygons(region: &Region2, tol_mm: f64) -> Result<Vec<Vec<Point2>>, SolidError> {
    let mut polygons = Vec::with_capacity(1 + region.holes.len());
    polygons.push(contour_polygon(&region.outer, tol_mm)?);
    for hole in &region.holes {
        let mut polygon = contour_polygon(hole, tol_mm)?;
        polygon[1..].reverse();
        polygons.push(polygon);
    }
    Ok(polygons)
}

/// The points of one segment that starts at `from`, without `from` itself and
/// ending with the segment's end point, sampled at `tol_mm`. A revolve and a
/// loft use this directly so that each segment's vertices stay grouped.
/// cite: n/a inscribed polyline of one typed segment, no physics
pub fn segment_points(from: Point2, seg: &Seg2, tol_mm: f64) -> Result<Vec<Point2>, SolidError> {
    check_tolerance(tol_mm)?;
    match seg {
        Seg2::Line { to } => Ok(vec![*to]),
        Seg2::Arc {
            to,
            center,
            radius,
            ccw,
        } => arc_points(from, *to, *center, *radius, *ccw, tol_mm),
        Seg2::Sampled {
            points, max_dev, ..
        } => {
            if points.first() != Some(&from) {
                return Err(invalid(
                    "a sampled segment does not start where the segment before it ends",
                ));
            }
            let keep = decimate(points, *max_dev, tol_mm)?;
            Ok(keep[1..].iter().map(|i| points[*i]).collect())
        }
    }
}

/// Indexes of the points of a sampled segment to keep, in order, first and
/// last always included, so that the polyline through them stays within
/// `tol_mm` of the true curve given that the full list is within `max_dev`:
/// no dropped point is further than `tol_mm - max_dev` from the kept
/// polyline. A list that is already no better than the tolerance
/// (`max_dev >= tol_mm`) is kept whole. Stations of one loft call this once
/// and share the answer.
/// cite: n/a polyline reduction to a subset of its points (Douglas and Peucker 1973), no physics
pub fn decimate(points: &[Point2], max_dev: f64, tol_mm: f64) -> Result<Vec<usize>, SolidError> {
    check_tolerance(tol_mm)?;
    if points.len() < 2 {
        return Err(invalid("a sampled segment needs two or more points"));
    }
    if !(max_dev.is_finite() && max_dev >= 0.0) {
        return Err(invalid(
            "a sampled segment needs a deviation bound of zero or more",
        ));
    }
    if points.iter().flatten().any(|v| !v.is_finite()) {
        return Err(invalid(
            "a sampled segment holds a point that is not finite",
        ));
    }
    let budget = tol_mm - max_dev;
    if budget <= 0.0 {
        return Ok((0..points.len()).collect());
    }
    let budget2 = budget * budget;
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    // Each span is split at its furthest point until every point is within
    // the budget of the chord over it. An explicit stack, so a long list
    // cannot overflow the call stack; ties go to the lower index, so the
    // answer is the same everywhere.
    let mut spans = vec![(0, points.len() - 1)];
    while let Some((lo, hi)) = spans.pop() {
        let mut worst = budget2;
        let mut split = None;
        for i in lo + 1..hi {
            let d2 = dist2_to_chord(points[i], points[lo], points[hi]);
            if d2 > worst {
                worst = d2;
                split = Some(i);
            }
        }
        if let Some(i) = split {
            keep[i] = true;
            spans.push((lo, i));
            spans.push((i, hi));
        }
    }
    Ok((0..points.len()).filter(|i| keep[*i]).collect())
}

/// Squared distance from `p` to the chord from `a` to `b` (the segment, not
/// the line through it).
fn dist2_to_chord(p: Point2, a: Point2, b: Point2) -> f64 {
    let (ux, uy) = (b[0] - a[0], b[1] - a[1]);
    let (vx, vy) = (p[0] - a[0], p[1] - a[1]);
    let len2 = ux * ux + uy * uy;
    let along = ux * vx + uy * vy;
    if len2 <= 0.0 || along <= 0.0 {
        vx * vx + vy * vy
    } else if along >= len2 {
        let (wx, wy) = (p[0] - b[0], p[1] - b[1]);
        wx * wx + wy * wy
    } else {
        let cross = ux * vy - uy * vx;
        cross * cross / len2
    }
}

/// Steps a full turn of radius `radius` takes at `tol_mm`, for sharing out
/// to an arc: `circle_segments`, except where that is capped, where it is
/// the count the tolerance really needs.
fn turn_steps(radius: f64, tol_mm: f64) -> f64 {
    let capped = circle_segments(radius, tol_mm);
    if capped < MAX_CIRCLE_SEGMENTS {
        return f64::from(capped);
    }
    // The half angle whose sagitta is the tolerance, as `circle_segments`
    // forms it.
    let half_angle = 2.0 * det::asin(det::sqrt(tol_mm / (2.0 * radius)));
    (PI / half_angle).ceil().max(f64::from(capped))
}

/// The points of an arc after its start, ending with `to` exactly as given.
fn arc_points(
    from: Point2,
    to: Point2,
    center: Point2,
    radius: f64,
    ccw: bool,
    tol_mm: f64,
) -> Result<Vec<Point2>, SolidError> {
    let finite = [from, to, center].iter().flatten().all(|v| v.is_finite());
    if !(finite && radius.is_finite() && radius > 0.0) {
        return Err(invalid("an arc needs finite points and a positive radius"));
    }
    let start = det::atan2(from[1] - center[1], from[0] - center[0]);
    let end = det::atan2(to[1] - center[1], to[0] - center[0]);
    // The sweep, signed: more than 0 and at most a full turn either way.
    let mut sweep = end - start;
    if ccw && sweep <= 0.0 {
        sweep += TAU;
    } else if !ccw && sweep >= 0.0 {
        sweep -= TAU;
    }
    // A hair is taken off before rounding up, so a quarter arc whose sweep
    // comes out one bit over a quarter turn still takes a quarter of the
    // circle's steps and lines up with a full circle of the same radius.
    let share = sweep.abs() / TAU * turn_steps(radius, tol_mm);
    let steps = (share - 1.0e-9).ceil().max(1.0);
    if steps > MAX_ARC_STEPS {
        return Err(invalid("an arc needs too many steps at this tolerance"));
    }
    // `steps` is a whole number between 1 and MAX_ARC_STEPS.
    let n = steps as usize;
    let mut points = Vec::with_capacity(n);
    for k in 1..n {
        let (s, c) = det::sin_cos(start + sweep * (k as f64 / steps));
        points.push([center[0] + radius * c, center[1] + radius * s]);
    }
    points.push(to);
    Ok(points)
}

/// A circle as `n` vertices, counter-clockwise from +x of its centre. When
/// `n` is a multiple of 4 (it always is from `circle_segments`) one quarter
/// is computed and turned three times, so the points on the axes are exact
/// and the polygon is as wide as it is tall: exactly the diameter.
fn circle_points(center: Point2, r: f64, n: u32) -> Vec<Point2> {
    let mut points = Vec::with_capacity(n as usize);
    if n.is_multiple_of(4) {
        let quarter = n / 4;
        for q in 0..4 {
            for j in 0..quarter {
                let (s, c) = if j == 0 {
                    (0.0, 1.0)
                } else {
                    det::sin_cos(FRAC_PI_2 * (f64::from(j) / f64::from(quarter)))
                };
                let (x, y) = match q {
                    0 => (c, s),
                    1 => (-s, c),
                    2 => (-c, -s),
                    _ => (s, -c),
                };
                points.push([center[0] + r * x, center[1] + r * y]);
            }
        }
    } else {
        for k in 0..n {
            let (s, c) = det::sin_cos(TAU * (f64::from(k) / f64::from(n)));
            points.push([center[0] + r * c, center[1] + r * s]);
        }
    }
    points
}

fn check_tolerance(tol_mm: f64) -> Result<(), SolidError> {
    if tol_mm.is_finite() && tol_mm > 0.0 {
        Ok(())
    } else {
        Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            format!("the chord tolerance must be positive, not {tol_mm} mm"),
        ))
    }
}

fn invalid(message: impl Into<String>) -> SolidError {
    SolidError::new(SolidErrorKind::InvalidTree, message)
}

/// Twice the signed area of a closed polygon: positive when it runs
/// counter-clockwise.
/// cite: n/a shoelace formula, elementary geometry
#[must_use]
pub fn signed_area2(polygon: &[Point2]) -> f64 {
    let n = polygon.len();
    (0..n)
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dist(a: Point2, b: Point2) -> f64 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
    }

    /// Largest distance from the true circle to the chords of `polygon`.
    fn worst_sagitta(polygon: &[Point2], center: Point2, r: f64) -> f64 {
        let n = polygon.len();
        (0..n)
            .map(|i| {
                let (a, b) = (polygon[i], polygon[(i + 1) % n]);
                let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                r - dist(mid, center)
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn sample_signed_area_follows_direction() {
        let ccw = [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]];
        assert_eq!(signed_area2(&ccw), 4.0);
        let mut cw = ccw;
        cw.reverse();
        assert_eq!(signed_area2(&cw), -4.0);
        assert_eq!(signed_area2(&[]), 0.0);
    }

    #[test]
    fn sample_circle_is_inscribed_and_exact_on_the_axes() {
        for (r, want) in [(49.0, 156_usize), (9.0, 68), (5.0, 52), (1.0, 32)] {
            let c = [3.0, -2.0];
            let poly = contour_polygon(&Contour2::Circle { center: c, r }, 0.01).unwrap();
            assert_eq!(poly.len(), want);
            assert_eq!(poly[0], [c[0] + r, c[1]]);
            assert_eq!(poly[want / 4], [c[0], c[1] + r]);
            assert_eq!(poly[want / 2], [c[0] - r, c[1]]);
            assert_eq!(poly[3 * want / 4], [c[0], c[1] - r]);
            // Inscribed: no vertex is outside the circle, none is off it.
            for p in &poly {
                assert!((dist(*p, c) - r).abs() < 1e-13, "{p:?}");
            }
            assert!(signed_area2(&poly) > 0.0);
            let sag = worst_sagitta(&poly, c, r);
            assert!(sag <= 0.01 && sag > 0.0, "{sag}");
            // As wide as it is tall: the stated diameter, exactly.
            let xs = poly.iter().map(|p| p[0]);
            let (lo, hi) = (
                xs.clone().fold(f64::MAX, f64::min),
                xs.fold(f64::MIN, f64::max),
            );
            assert_eq!(hi - lo, 2.0 * r);
        }
    }

    #[test]
    fn sample_line_path_keeps_its_points_and_turns_counter_clockwise() {
        let cw = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [0.0, 1.0] },
                Seg2::Line { to: [2.0, 1.0] },
                Seg2::Line { to: [2.0, 0.0] },
                Seg2::Line { to: [0.0, 0.0] },
            ],
        };
        let poly = contour_polygon(&cw, 0.01).unwrap();
        // Turned, with the start still first.
        assert_eq!(poly, [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]]);
        assert_eq!(signed_area2(&poly), 4.0);
    }

    #[test]
    fn sample_arc_takes_its_share_of_the_circle() {
        // A stadium: 20 long between centres, radius 9 (68 per turn at 0.01).
        let r = 9.0;
        let stadium = Contour2::Path {
            start: [0.0, -r],
            segs: vec![
                Seg2::Line { to: [20.0, -r] },
                Seg2::Arc {
                    to: [20.0, r],
                    center: [20.0, 0.0],
                    radius: r,
                    ccw: true,
                },
                Seg2::Line { to: [0.0, r] },
                Seg2::Arc {
                    to: [0.0, -r],
                    center: [0.0, 0.0],
                    radius: r,
                    ccw: true,
                },
            ],
        };
        let poly = contour_polygon(&stadium, 0.01).unwrap();
        // Two half circles of 34 steps: 33 inner points each, plus 4 ends.
        assert_eq!(poly.len(), 2 * 33 + 4);
        assert!(poly.contains(&[20.0, r]) && poly.contains(&[0.0, -r]));
        for p in &poly {
            let c = if p[0] > 10.0 { [20.0, 0.0] } else { [0.0, 0.0] };
            let off = dist(*p, c) - r;
            assert!(off.abs() < 1e-13, "{p:?} is {off} off its arc");
        }
        // The far point of the right-hand arc reaches the stated length.
        let far = poly.iter().map(|p| p[0]).fold(f64::MIN, f64::max);
        assert!((far - 29.0).abs() < 1e-13 && far <= 29.0);

        // A quarter arc takes a quarter of the steps, either way round.
        for ccw in [true, false] {
            let (from, to) = if ccw {
                ([r, 0.0], [0.0, r])
            } else {
                ([0.0, r], [r, 0.0])
            };
            let seg = Seg2::Arc {
                to,
                center: [0.0, 0.0],
                radius: r,
                ccw,
            };
            let pts = segment_points(from, &seg, 0.01).unwrap();
            assert_eq!(pts.len(), 17);
            assert_eq!(pts[16], to);
            // Points run the right way: the first step leaves `from`.
            assert!(dist(pts[0], from) < dist(pts[1], from));
        }
        // The long way round is three quarters.
        let seg = Seg2::Arc {
            to: [0.0, r],
            center: [0.0, 0.0],
            radius: r,
            ccw: false,
        };
        assert_eq!(segment_points([r, 0.0], &seg, 0.01).unwrap().len(), 51);
    }

    #[test]
    fn sample_flat_arc_holds_the_tolerance_past_the_circle_cap() {
        // An ogive-like arc of 8 m radius: a full circle of it is capped at
        // 1024 segments (sagitta 0.038 mm), the arc is not.
        let radius = 8000.0;
        let half = 0.05_f64;
        let from = [-radius * half.sin(), radius * half.cos()];
        let to = [radius * half.sin(), radius * half.cos()];
        let seg = Seg2::Arc {
            to,
            center: [0.0, 0.0],
            radius,
            ccw: false,
        };
        let pts = segment_points(from, &seg, 0.01).unwrap();
        let mut at = from;
        let mut worst = 0.0_f64;
        for p in &pts {
            let mid = [(at[0] + p[0]) / 2.0, (at[1] + p[1]) / 2.0];
            worst = worst.max(radius - dist(mid, [0.0, 0.0]));
            at = *p;
        }
        assert!(worst <= 0.01, "sagitta {worst}");
        assert!(worst > 0.005, "sagitta {worst}: far more steps than needed");
        assert_eq!(*pts.last().unwrap(), to);
    }

    #[test]
    fn sample_decimate_keeps_a_subset_within_the_budget() {
        // A parabola y = x^2 / 100 over 0..50 mm, sampled every 0.01 mm.
        let points: Vec<Point2> = (0..=5000)
            .map(|i| {
                let x = f64::from(i) * 0.01;
                [x, x * x / 100.0]
            })
            .collect();
        let max_dev = 1.0e-6;
        let keep = decimate(&points, max_dev, 0.01).unwrap();
        assert_eq!(keep[0], 0);
        assert_eq!(*keep.last().unwrap(), 5000);
        assert!(keep.windows(2).all(|w| w[0] < w[1]));
        // Far fewer than given, and every dropped point within the budget.
        assert!(keep.len() < 80, "{}", keep.len());
        assert!(keep.len() > 10, "{}", keep.len());
        for w in keep.windows(2) {
            for i in w[0]..=w[1] {
                let d = dist2_to_chord(points[i], points[w[0]], points[w[1]]).sqrt();
                assert!(d <= 0.01 - max_dev, "point {i} is {d} off");
            }
        }
        // A tighter tolerance keeps more.
        assert!(decimate(&points, max_dev, 0.001).unwrap().len() > keep.len());
        // Data no better than the tolerance is kept whole.
        assert_eq!(decimate(&points, 0.01, 0.01).unwrap().len(), 5001);
        // A straight run collapses to its ends.
        let line: Vec<Point2> = (0..100).map(|i| [f64::from(i), 2.0]).collect();
        assert_eq!(decimate(&line, 0.0, 0.01).unwrap(), [0, 99]);
        // A spike is kept even when the ends coincide with the chord.
        let spike = [[0.0, 0.0], [1.0, 0.5], [2.0, 0.0]];
        assert_eq!(decimate(&spike, 0.0, 0.01).unwrap(), [0, 1, 2]);
    }

    #[test]
    fn sample_sampled_segment_uses_only_its_own_points() {
        let curve: Vec<Point2> = (0..=200)
            .map(|i| {
                let x = f64::from(i) * 0.1;
                [x, 10.0 + x * x / 40.0]
            })
            .collect();
        let end = *curve.last().unwrap();
        let contour = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [0.0, 10.0] },
                Seg2::Sampled {
                    points: curve.clone(),
                    params: (0..=200).map(f64::from).collect(),
                    max_dev: 1.0e-5,
                },
                Seg2::Line { to: [end[0], 0.0] },
                Seg2::Line { to: [0.0, 0.0] },
            ],
        };
        let poly = contour_polygon(&contour, 0.01).unwrap();
        assert!(poly.len() < 40, "{}", poly.len());
        assert!(signed_area2(&poly) > 0.0);
        assert_eq!(poly[0], [0.0, 0.0]);
        for p in &poly {
            let own = curve.contains(p) || *p == [0.0, 0.0] || *p == [end[0], 0.0];
            assert!(own, "{p:?} was invented");
        }
        assert!(poly.contains(&end) && poly.contains(&[0.0, 10.0]));
    }

    #[test]
    fn sample_region_turns_holes_clockwise() {
        let region = Region2 {
            outer: Contour2::Circle {
                center: [0.0, 0.0],
                r: 47.0,
            },
            holes: vec![
                Contour2::Circle {
                    center: [0.0, 0.0],
                    r: 19.0,
                },
                Contour2::Circle {
                    center: [30.0, 0.0],
                    r: 3.0,
                },
            ],
        };
        let polys = region_polygons(&region, 0.01).unwrap();
        assert_eq!(polys.len(), 3);
        assert!(signed_area2(&polys[0]) > 0.0);
        assert!(signed_area2(&polys[1]) < 0.0);
        assert!(signed_area2(&polys[2]) < 0.0);
        assert_eq!(polys[1][0], [19.0, 0.0]);
        assert_eq!(polys[2].len(), 40);
    }

    #[test]
    fn sample_refuses_malformed_input() {
        let open = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![Seg2::Line { to: [1.0, 0.0] }, Seg2::Line { to: [1.0, 1.0] }],
        };
        let e = contour_polygon(&open, 0.01).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree);
        assert!(e.message.contains("does not end where it starts"), "{e}");

        let flat = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [1.0, 0.0] },
                Seg2::Line { to: [2.0, 0.0] },
                Seg2::Line { to: [0.0, 0.0] },
            ],
        };
        let e = contour_polygon(&flat, 0.01).unwrap_err();
        assert!(e.message.contains("no area"), "{e}");

        let circle = Contour2::Circle {
            center: [0.0, 0.0],
            r: 1.0,
        };
        for tol in [0.0, -1.0, f64::NAN] {
            let e = contour_polygon(&circle, tol).unwrap_err();
            assert_eq!(e.kind, SolidErrorKind::InvalidRequest);
        }
        let off_radius = Seg2::Arc {
            to: [0.0, 1.0],
            center: [0.0, 0.0],
            radius: 1.5,
            ccw: true,
        };
        let bad = Contour2::Path {
            start: [1.0, 0.0],
            segs: vec![off_radius, Seg2::Line { to: [1.0, 0.0] }],
        };
        assert_eq!(
            contour_polygon(&bad, 0.01).unwrap_err().kind,
            SolidErrorKind::InvalidTree
        );
        assert!(decimate(&[[0.0, 0.0]], 0.0, 0.01).is_err());
        assert!(decimate(&[[0.0, 0.0], [1.0, 0.0]], -1.0, 0.01).is_err());
    }
}
