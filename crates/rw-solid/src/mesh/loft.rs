//! Lofts as closed meshes. The kernel has no loft, so the mesh backend
//! builds one itself: every section is sampled to the same vertex list
//! (matching segments, shared sample parameters), neighbouring sections are
//! joined by a ruled band between corresponding vertices, and the first and
//! last sections are capped. The result goes to the kernel as an imported
//! mesh.
//!
//! How each segment is sampled, the same way in every section so that
//! vertex `i` of one faces vertex `i` of the next:
//! - a line gives its end point;
//! - an arc takes the most steps any section's arc needs at the section
//!   share of the tolerance (below);
//! - a sampled segment keeps a subset of its points, the same indexes in
//!   every section, chosen so that every section's polyline stays within the
//!   section share less that section's own `max_dev`. The points that reach
//!   furthest along either axis of a section are always kept, so the mesh is
//!   exactly as large as the tree says;
//! - full circles take the count of the largest.
//!
//! A point of a triangle can be off the model's surface three ways at
//! once: by the producer's span stations (a curved planform is a chord
//! between two of them; `rw_geom::section_typed::PLANFORM_SHARE` of the
//! tolerance), by the chord of a section's polyline, and by a band's twist.
//! So the tolerance is shared: the sections take [`SECTION_SHARE`] of it and
//! the twist the rest, [`TWIST_SHARE`] at most. A sampled segment whose own
//! `max_dev` is above the section share keeps every point and leaves the
//! twist that much less (C7).
//!
//! A band between two sections whose chords differ is twisted: its true
//! surface is ruled, and two flat triangles stand off from it by a quarter
//! of the twist's part along the surface normal at the quad's centre. Where
//! that is more than half the tolerance the band is cut into equal steps
//! along the span, with vertices on the ruled lines, as many as the band's
//! worst quad asks for. The surface normal turns along the span (a tapered
//! wedge or a fin near a pointed tip steepens towards the tip), so every
//! step is then measured again by its own quads and halved until each one
//! holds the bound (C7). A loft that would need more than
//! [`MAX_LOFT_ROWS`] rows is a typed error, never a coarser mesh.
//!
//! Points that coincide in a section (the two ends of a flat that has no
//! length) are one vertex, and the triangles that would have no area are
//! left out.
//!
//! All arithmetic is `+ - * /`, square roots and `rw_geom::det`, so a loft
//! is the same mesh on every target.

use std::f64::consts::{FRAC_PI_2, TAU};

use rw_geom::det;
use rw_geom::section_typed::PLANFORM_SHARE;
use rw_geom::segments::circle_segments;

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::RawMesh;
use crate::mesh::check::signed_volume;
use crate::mesh::sample::{ARC_END_TOL_MM, segment_points, signed_area2};
use crate::tree::{Contour2, LoftSection, Point2, Seg2, apply, is_rigid};

/// How far a section's frame may be from exactly rigid.
const RIGID_TOL: f64 = 1.0e-9;

/// Most rows of vertices a loft may have, its sections and every step
/// between them counted. A loft that needs more to hold the tolerance is an
/// [`SolidErrorKind::Unsupported`] error.
pub const MAX_LOFT_ROWS: usize = 1 << 14;

/// The share of the tolerance a section's polyline may stray from its true
/// outline by: half, which is what `rw-geom` leaves a mesh backend to thin
/// its samples with.
const SECTION_SHARE: f64 = 0.5;

/// The share of the tolerance a flat triangle may stand off from the ruled
/// surface of a twisted band, at most: what the sections and the producer's
/// stations leave.
const TWIST_SHARE: f64 = 1.0 - SECTION_SHARE - PLANFORM_SHARE;

/// The closed, outward-wound mesh of a loft through `sections`, sampled at
/// `tol_mm`. Fewer than two sections, sections whose segment lists do not
/// match or do not all run the same way round, a section that encloses no
/// area, and a frame that is not a rotation and a shift are errors.
/// cite: n/a ruled surface between corresponding points of planar sections, no physics
pub fn loft_mesh(sections: &[LoftSection], tol_mm: f64) -> Result<RawMesh, SolidError> {
    if !(tol_mm.is_finite() && tol_mm > 0.0) {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            format!("the chord tolerance must be positive, not {tol_mm} mm"),
        ));
    }
    if sections.len() < 2 {
        return Err(invalid("a loft needs two or more sections"));
    }
    for section in sections {
        if !is_rigid(&section.frame, RIGID_TOL) {
            return Err(invalid(
                "the frame of a loft section is not a rotation and a shift",
            ));
        }
        section
            .contour
            .validate(ARC_END_TOL_MM)
            .map_err(|e| invalid(format!("a loft section is not a closed outline: {e}")))?;
    }
    let (mut rings, section_dev) = section_rings(sections, SECTION_SHARE * tol_mm)?;
    // What the sections leave of the tolerance for the twist.
    let twist_budget = ((1.0 - PLANFORM_SHARE) * tol_mm - section_dev).min(TWIST_SHARE * tol_mm);
    if twist_budget.is_nan() || twist_budget <= 0.0 {
        return Err(invalid(
            "a loft section is sampled no closer than the tolerance, which leaves nothing for its bands",
        ));
    }
    let count = rings[0].len();
    if count < 3 {
        return Err(invalid("a loft section has fewer than three points"));
    }
    // Every section counter-clockwise in its own plane.
    let mut clockwise = None;
    for ring in &rings {
        let area2 = signed_area2(ring);
        if area2 == 0.0 || !area2.is_finite() {
            return Err(invalid("a loft section encloses no area"));
        }
        if *clockwise.get_or_insert(area2 < 0.0) != (area2 < 0.0) {
            return Err(invalid(
                "the sections of a loft do not all run the same way round",
            ));
        }
    }
    if clockwise == Some(true) {
        rings.iter_mut().for_each(|ring| ring.reverse());
    }

    // The rows of vertices: each section, and between two sections the
    // steps a twisted band is cut into.
    let section_rows: Vec<Row> = sections
        .iter()
        .zip(&rings)
        .map(|(section, ring)| Row {
            points: ring
                .iter()
                .map(|p| apply(&section.frame, [p[0], p[1], 0.0]))
                .collect(),
            joined: (0..count)
                .map(|i| ring[i] == ring[(i + 1) % count])
                .collect(),
        })
        .collect();
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut ids: Vec<Vec<u32>> = Vec::with_capacity(section_rows.len());
    let mut rows = section_rows.len();
    for (k, row) in section_rows.iter().enumerate() {
        if k > 0 {
            let before = &section_rows[k - 1];
            let steps = span_steps(before, row, twist_budget, &mut rows)?;
            for f in &steps[1..steps.len() - 1] {
                ids.push(between(before, row, *f).vertices(&mut positions)?);
            }
        }
        ids.push(row.vertices(&mut positions)?);
    }

    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let mut push = |t: [u32; 3]| {
        if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
            triangles.push(t);
        }
    };
    for pair in ids.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        for i in 0..count {
            let j = (i + 1) % count;
            push([a[i], a[j], b[j]]);
            push([a[i], b[j], b[i]]);
        }
    }
    // The caps: the first section seen from below, the last from above.
    for [a, b, c] in cap(&rings[0], &ids[0])? {
        push([a, c, b]);
    }
    for t in cap(&rings[rings.len() - 1], &ids[ids.len() - 1])? {
        push(t);
    }
    // Sections stacked against their own normals give the mesh inside out.
    let volume = signed_volume(&positions, &triangles);
    if volume == 0.0 || !volume.is_finite() {
        return Err(invalid("the loft encloses no volume"));
    }
    if volume < 0.0 {
        for t in &mut triangles {
            t.swap(1, 2);
        }
    }
    Ok((positions, triangles))
}

/// One ring of vertices of the mesh.
struct Row {
    points: Vec<[f64; 3]>,
    /// `joined[i]`: point `i` and the next one round are one vertex.
    joined: Vec<bool>,
}

impl Row {
    /// Adds the row's vertices to `positions` and returns the vertex of
    /// each point. Points joined to the one before share its vertex.
    fn vertices(&self, positions: &mut Vec<[f64; 3]>) -> Result<Vec<u32>, SolidError> {
        let n = self.points.len();
        // Start where a run of joined points starts, so a run that wraps
        // round the end of the list is still one vertex.
        let Some(start) = (0..n).find(|i| !self.joined[(i + n - 1) % n]) else {
            return Err(invalid("a loft section is a single point"));
        };
        let mut ids = vec![0_u32; n];
        for k in 0..n {
            let i = (start + k) % n;
            if k == 0 || !self.joined[(i + n - 1) % n] {
                positions.push(self.points[i]);
            }
            ids[i] = u32::try_from(positions.len() - 1)
                .map_err(|_| invalid("a loft has too many vertices"))?;
        }
        Ok(ids)
    }
}

/// The row a fraction `f` of the way from `a` to `b` along the ruled lines.
/// Two points are one vertex there only where they are in both sections.
fn between(a: &Row, b: &Row, f: f64) -> Row {
    Row {
        points: a
            .points
            .iter()
            .zip(&b.points)
            .map(|(p, q)| {
                [
                    p[0] + (q[0] - p[0]) * f,
                    p[1] + (q[1] - p[1]) * f,
                    p[2] + (q[2] - p[2]) * f,
                ]
            })
            .collect(),
        joined: a
            .joined
            .iter()
            .zip(&b.joined)
            .map(|(x, y)| *x && *y)
            .collect(),
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How far the two flat triangles of the band's quads stand off from its
/// ruled surface at most. A quad with corners `a0 a1 b1 b0` is the bilinear
/// patch through them, flat when its two edges along the sections are
/// equal; their difference is its twist `t`. Each triangle is off the patch
/// by `t / 4` at the middle of the diagonal they share, and the patch's
/// normal there is the cross product of the diagonals, so the distance is a
/// quarter of `t`'s part along that normal.
fn band_standoff(a: &Row, b: &Row) -> f64 {
    let n = a.points.len();
    let mut worst = 0.0_f64;
    for i in 0..n {
        let j = (i + 1) % n;
        let (a0, a1, b0, b1) = (a.points[i], a.points[j], b.points[i], b.points[j]);
        let twist = sub(sub(a1, a0), sub(b1, b0));
        // The normal of the quad: across its two diagonals.
        let normal = cross(sub(b1, a0), sub(b0, a1));
        let length = det::sqrt(dot(normal, normal));
        if length > 0.0 {
            worst = worst.max(0.25 * dot(twist, normal).abs() / length);
        }
    }
    worst
}

/// The fractions of the way from `a` to `b`, from 0 to 1, at which the band
/// between them has a row, so that every step holds `budget_mm`
/// ([`band_standoff`]). The band is first cut into as many equal steps as
/// its worst quad asks for; a step that still stands off further (the
/// surface turned within it) is halved until it does not. `rows` counts the
/// rows of the whole loft and grows by each row added here; past
/// [`MAX_LOFT_ROWS`] the loft is an error.
fn span_steps(a: &Row, b: &Row, budget_mm: f64, rows: &mut usize) -> Result<Vec<f64>, SolidError> {
    let too_many = || {
        SolidError::new(
            SolidErrorKind::Unsupported,
            format!(
                "the loft needs more than {MAX_LOFT_ROWS} rows along its span to stay within \
                 the tolerance: export it at a coarser tolerance"
            ),
        )
    };
    let first = (band_standoff(a, b) / budget_mm).ceil();
    let first = if first.is_finite() && first > 1.0 {
        // A whole number above 1, capped before the cast.
        first.min(MAX_LOFT_ROWS as f64) as usize
    } else {
        1
    };
    let mut out = vec![0.0];
    // Steps still to measure, the first one last so that it is taken first.
    let mut todo: Vec<(f64, f64)> = (0..first)
        .rev()
        .map(|j| (j as f64 / first as f64, (j + 1) as f64 / first as f64))
        .collect();
    while let Some((f0, f1)) = todo.pop() {
        // The ends of the band are its sections, exactly.
        let lower = (f0 > 0.0).then(|| between(a, b, f0));
        let upper = (f1 < 1.0).then(|| between(a, b, f1));
        let standoff = band_standoff(lower.as_ref().unwrap_or(a), upper.as_ref().unwrap_or(b));
        if standoff <= budget_mm {
            out.push(f1);
            if f1 < 1.0 {
                *rows += 1;
                if *rows > MAX_LOFT_ROWS {
                    return Err(too_many());
                }
            }
            continue;
        }
        let mid = 0.5 * (f0 + f1);
        if !(mid > f0 && mid < f1) || *rows + todo.len() + 2 > MAX_LOFT_ROWS {
            return Err(too_many());
        }
        todo.push((mid, f1));
        todo.push((f0, mid));
    }
    Ok(out)
}

/// Every section as a closed polygon (the start point first and not
/// repeated at the end), all with the same number of points, sampled at
/// `tol_mm`; and how far any section's polygon is from its true outline at
/// most: `tol_mm`, or more where a sampled segment's own `max_dev` is (it
/// then keeps every point), 0 for lines alone.
fn section_rings(
    sections: &[LoftSection],
    tol_mm: f64,
) -> Result<(Vec<Vec<Point2>>, f64), SolidError> {
    let mismatch = || invalid("the sections of a loft do not share one segment list");
    let mut paths: Vec<(Point2, &[Seg2])> = Vec::with_capacity(sections.len());
    let mut circles: Vec<(Point2, f64)> = Vec::new();
    for section in sections {
        match &section.contour {
            Contour2::Circle { center, r } => circles.push((*center, *r)),
            Contour2::Path { start, segs } => paths.push((*start, segs)),
        }
    }
    if paths.is_empty() {
        let n = circles
            .iter()
            .map(|(_, r)| circle_segments(*r, tol_mm))
            .max()
            .unwrap_or(0);
        let rings = circles
            .iter()
            .map(|(center, r)| circle_ring(*center, *r, n))
            .collect();
        return Ok((rings, tol_mm));
    }
    if !circles.is_empty() || paths.iter().any(|(_, segs)| segs.len() != paths[0].1.len()) {
        return Err(mismatch());
    }
    let mut dev = 0.0_f64;
    let mut rings: Vec<Vec<Point2>> = paths.iter().map(|(start, _)| vec![*start]).collect();
    let mut at: Vec<Point2> = paths.iter().map(|(start, _)| *start).collect();
    for k in 0..paths[0].1.len() {
        let segs: Vec<&Seg2> = paths.iter().map(|(_, segs)| &segs[k]).collect();
        let added: Vec<Vec<Point2>> = match segs[0] {
            Seg2::Line { .. } => segs
                .iter()
                .map(|s| match s {
                    Seg2::Line { to } => Ok(vec![*to]),
                    _ => Err(mismatch()),
                })
                .collect::<Result<_, _>>()?,
            Seg2::Arc { ccw: sense, .. } => {
                // The most steps any section's arc needs, taken by all.
                let mut steps = 1;
                for (s, from) in segs.iter().zip(&at) {
                    if !matches!(s, Seg2::Arc { ccw, .. } if ccw == sense) {
                        return Err(mismatch());
                    }
                    steps = steps.max(segment_points(*from, s, tol_mm)?.len());
                }
                dev = dev.max(tol_mm);
                segs.iter()
                    .zip(&at)
                    .map(|(s, from)| match s {
                        Seg2::Arc {
                            to,
                            center,
                            radius,
                            ccw,
                        } => arc_ring(*from, *to, *center, *radius, *ccw, steps),
                        _ => Vec::new(),
                    })
                    .collect()
            }
            Seg2::Sampled { params: shared, .. } => {
                let mut lists: Vec<(&[Point2], f64)> = Vec::with_capacity(segs.len());
                for s in &segs {
                    match s {
                        Seg2::Sampled {
                            points,
                            params,
                            max_dev,
                        } if params == shared => lists.push((points, *max_dev)),
                        _ => return Err(mismatch()),
                    }
                }
                let keep = shared_subset(&lists, tol_mm);
                dev = lists
                    .iter()
                    .fold(dev, |d, (_, max_dev)| d.max(tol_mm).max(*max_dev));
                lists
                    .iter()
                    .map(|(points, _)| keep[1..].iter().map(|i| points[*i]).collect())
                    .collect()
            }
        };
        for ((ring, at), points) in rings.iter_mut().zip(&mut at).zip(added) {
            if let Some(end) = points.last() {
                *at = *end;
            }
            ring.extend(points);
        }
    }
    // Each path is closed: its last point is its start again.
    for ring in &mut rings {
        ring.pop();
    }
    Ok((rings, dev))
}

/// A circle as `n` points, counter-clockwise from +u of its centre, one
/// quarter computed and turned three times so the points on the axes are
/// exact (`n` is a multiple of 4 from `circle_segments`).
fn circle_ring(center: Point2, r: f64, n: u32) -> Vec<Point2> {
    let quarter = (n / 4).max(1);
    let mut points = Vec::with_capacity(4 * quarter as usize);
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
    points
}

/// The points of an arc after its start in `steps` equal steps, ending with
/// `to` exactly as given.
fn arc_ring(
    from: Point2,
    to: Point2,
    center: Point2,
    radius: f64,
    ccw: bool,
    steps: usize,
) -> Vec<Point2> {
    let start = det::atan2(from[1] - center[1], from[0] - center[0]);
    let end = det::atan2(to[1] - center[1], to[0] - center[0]);
    let mut sweep = end - start;
    if ccw && sweep <= 0.0 {
        sweep += TAU;
    } else if !ccw && sweep >= 0.0 {
        sweep -= TAU;
    }
    let mut points = Vec::with_capacity(steps);
    for k in 1..steps {
        let (s, c) = det::sin_cos(start + sweep * (k as f64 / steps as f64));
        points.push([center[0] + radius * c, center[1] + radius * s]);
    }
    points.push(to);
    points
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
        let c = ux * vy - uy * vx;
        c * c / len2
    }
}

/// Indexes of the points every section keeps of one sampled segment, first
/// and last always included. `lists` is each section's points and deviation
/// bound; the lists are equally long. A span of indexes is split at the
/// point that strays furthest, as a share of its section's budget
/// (`tol_mm - max_dev`), until no point of any section is outside its
/// budget; a section with no budget left keeps every point, and so do all.
/// The points that reach furthest along either axis of any section are kept
/// too.
fn shared_subset(lists: &[(&[Point2], f64)], tol_mm: f64) -> Vec<usize> {
    let n = lists[0].0.len();
    // A budget that is not a number is no budget either.
    let spent = |max_dev: f64| (tol_mm - max_dev).is_nan() || tol_mm - max_dev <= 0.0;
    if lists.iter().any(|(_, max_dev)| spent(*max_dev)) {
        return (0..n).collect();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    for (points, _) in lists {
        for axis in 0..2 {
            let (mut low, mut high) = (0, 0);
            for (i, p) in points.iter().enumerate() {
                if p[axis] < points[low][axis] {
                    low = i;
                }
                if p[axis] > points[high][axis] {
                    high = i;
                }
            }
            keep[low] = true;
            keep[high] = true;
        }
    }
    // Split between the points kept so far. An explicit stack, so a long
    // list cannot overflow the call stack; ties go to the lower index.
    let kept: Vec<usize> = (0..n).filter(|i| keep[*i]).collect();
    let mut spans: Vec<(usize, usize)> = kept.windows(2).map(|w| (w[0], w[1])).collect();
    while let Some((lo, hi)) = spans.pop() {
        let mut worst = 1.0;
        let mut split = None;
        for i in lo + 1..hi {
            for (points, max_dev) in lists {
                let budget = tol_mm - max_dev;
                let share = dist2_to_chord(points[i], points[lo], points[hi]) / (budget * budget);
                if share > worst {
                    worst = share;
                    split = Some(i);
                }
            }
        }
        if let Some(i) = split {
            keep[i] = true;
            spans.push((lo, i));
            spans.push((i, hi));
        }
    }
    (0..n).filter(|i| keep[*i]).collect()
}

/// Twice the signed area of the triangle `a b c`.
fn turn(a: Point2, b: Point2, c: Point2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// True when `p` is inside the counter-clockwise triangle `a b c` or on its
/// edge.
fn in_triangle(p: Point2, a: Point2, b: Point2, c: Point2) -> bool {
    turn(a, b, p) >= 0.0 && turn(b, c, p) >= 0.0 && turn(c, a, p) >= 0.0
}

/// The triangles that fill a section, counter-clockwise in its plane, over
/// the vertices `ids` gives its points. `ring` is counter-clockwise. Ears
/// are cut one at a time: a corner that turns left and whose triangle holds
/// no other vertex, not even on its edge, so no triangle's side runs through
/// a vertex.
fn cap(ring: &[Point2], ids: &[u32]) -> Result<Vec<[u32; 3]>, SolidError> {
    // One entry per vertex: a run of joined points is one corner.
    let mut corners: Vec<usize> = Vec::with_capacity(ring.len());
    for i in 0..ring.len() {
        if !corners.iter().any(|c| ids[*c] == ids[i]) {
            corners.push(i);
        }
    }
    let mut triangles = Vec::with_capacity(corners.len().saturating_sub(2));
    while corners.len() > 3 {
        let n = corners.len();
        let ear = (0..n).find(|&k| {
            let (a, b, c) = (
                ring[corners[(k + n - 1) % n]],
                ring[corners[k]],
                ring[corners[(k + 1) % n]],
            );
            turn(a, b, c) > 0.0
                && (0..n)
                    .filter(|&m| m != k && m != (k + n - 1) % n && m != (k + 1) % n)
                    .all(|m| !in_triangle(ring[corners[m]], a, b, c))
        });
        let Some(k) = ear else {
            return Err(invalid(
                "a loft section cannot be filled: it crosses itself",
            ));
        };
        triangles.push([
            ids[corners[(k + n - 1) % n]],
            ids[corners[k]],
            ids[corners[(k + 1) % n]],
        ]);
        corners.remove(k);
    }
    if corners.len() == 3 {
        if turn(ring[corners[0]], ring[corners[1]], ring[corners[2]]) <= 0.0 {
            return Err(invalid(
                "a loft section cannot be filled: it crosses itself",
            ));
        }
        triangles.push([ids[corners[0]], ids[corners[1]], ids[corners[2]]]);
    }
    Ok(triangles)
}

fn invalid(message: impl Into<String>) -> SolidError {
    SolidError::new(SolidErrorKind::InvalidTree, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::check::{check_closed, part_count, surface_area};
    use crate::tree::{IDENTITY, Mat34, translation};

    const TOL: f64 = 0.01;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour2 {
        Contour2::Path {
            start: [x0, y0],
            segs: vec![
                Seg2::Line { to: [x1, y0] },
                Seg2::Line { to: [x1, y1] },
                Seg2::Line { to: [x0, y1] },
                Seg2::Line { to: [x0, y0] },
            ],
        }
    }

    fn at(z: f64, contour: Contour2) -> LoftSection {
        LoftSection {
            frame: translation([0.0, 0.0, z]),
            contour,
        }
    }

    /// The loft, checked closed and outward, with its volume.
    fn lofted(sections: &[LoftSection]) -> (RawMesh, f64) {
        let (positions, triangles) = loft_mesh(sections, TOL).unwrap_or_else(|e| panic!("{e}"));
        check_closed(&positions, &triangles).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(part_count(&positions, &triangles).unwrap(), 1);
        let volume = signed_volume(&positions, &triangles);
        ((positions, triangles), volume)
    }

    #[test]
    fn loft_of_two_equal_rectangles_is_the_prism() {
        let ((positions, triangles), volume) = lofted(&[
            at(0.0, rect(0.0, 0.0, 4.0, 3.0)),
            at(5.0, rect(0.0, 0.0, 4.0, 3.0)),
        ]);
        assert_eq!((positions.len(), triangles.len()), (8, 12));
        assert_eq!(volume, 60.0);
        assert_eq!(surface_area(&positions, &triangles), 94.0);
    }

    #[test]
    fn loft_between_two_squares_is_the_frustum() {
        // A square frustum 6 high from side 4 to side 2, centred: its faces
        // are flat, so it is exact: h (a^2 + a b + b^2) / 3 = 56.
        let (_, volume) = lofted(&[
            at(0.0, rect(-2.0, -2.0, 2.0, 2.0)),
            at(6.0, rect(-1.0, -1.0, 1.0, 1.0)),
        ]);
        assert!((volume - 56.0).abs() < 1e-12, "{volume}");
        // Three stations give the two frustums stacked.
        let (_, volume) = lofted(&[
            at(0.0, rect(-2.0, -2.0, 2.0, 2.0)),
            at(6.0, rect(-1.0, -1.0, 1.0, 1.0)),
            at(9.0, rect(-1.0, -1.0, 1.0, 1.0)),
        ]);
        assert!((volume - 68.0).abs() < 1e-12, "{volume}");
    }

    #[test]
    fn loft_is_outward_whichever_way_it_is_drawn_and_stacked() {
        let up = [
            at(0.0, rect(0.0, 0.0, 4.0, 3.0)),
            at(5.0, rect(0.0, 0.0, 4.0, 3.0)),
        ];
        let down = [up[1].clone(), up[0].clone()];
        let turned = |s: &LoftSection| LoftSection {
            frame: s.frame,
            contour: Contour2::Path {
                start: [0.0, 0.0],
                segs: vec![
                    Seg2::Line { to: [0.0, 3.0] },
                    Seg2::Line { to: [4.0, 3.0] },
                    Seg2::Line { to: [4.0, 0.0] },
                    Seg2::Line { to: [0.0, 0.0] },
                ],
            },
        };
        let clockwise = [turned(&up[0]), turned(&up[1])];
        for sections in [&up[..], &down[..], &clockwise[..]] {
            assert_eq!(lofted(sections).1, 60.0);
        }
        // One section turned and the other not.
        let e = loft_mesh(&[up[0].clone(), turned(&up[1])], TOL).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree);
        assert!(e.message.contains("same way round"), "{e}");
    }

    #[test]
    fn loft_of_circles_shares_the_count_of_the_largest() {
        let circle = |r: f64| Contour2::Circle {
            center: [0.0, 0.0],
            r,
        };
        let ((positions, _), volume) = lofted(&[at(0.0, circle(10.0)), at(20.0, circle(5.0))]);
        let n = circle_segments(10.0, SECTION_SHARE * TOL) as usize;
        assert_eq!(positions.len(), 2 * n);
        // The cone frustum, from inside: pi h (R^2 + R r + r^2) / 3.
        let exact = std::f64::consts::PI * 20.0 * 175.0 / 3.0;
        assert!(
            volume < exact && exact - volume < 2.0 * TOL * 1100.0,
            "{volume}"
        );
        // A circle and a path do not match.
        let e = loft_mesh(
            &[at(0.0, circle(1.0)), at(1.0, rect(0.0, 0.0, 1.0, 1.0))],
            TOL,
        )
        .unwrap_err();
        assert!(e.message.contains("segment list"), "{e}");
    }

    /// A stadium: flats of length `flat` and half-round ends of radius `r`.
    fn stadium(flat: f64, r: f64) -> Contour2 {
        Contour2::Path {
            start: [0.0, -r],
            segs: vec![
                Seg2::Line { to: [flat, -r] },
                Seg2::Arc {
                    to: [flat, r],
                    center: [flat, 0.0],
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
        }
    }

    #[test]
    fn loft_arcs_take_the_same_steps_in_every_section() {
        let area = |flat: f64, r: f64| 2.0 * r * flat + std::f64::consts::PI * r * r;
        // The same radius: the prism of the stadium.
        let ((positions, triangles), volume) =
            lofted(&[at(0.0, stadium(10.0, 2.0)), at(8.0, stadium(10.0, 2.0))]);
        let exact = 8.0 * area(10.0, 2.0);
        let bound = 2.0 * TOL * surface_area(&positions, &triangles);
        assert!(volume < exact && exact - volume < bound, "{volume} {exact}");
        // Two radii: the larger arc sets the count for both.
        let ((positions, _), _) =
            lofted(&[at(0.0, stadium(10.0, 8.0)), at(8.0, stadium(4.0, 2.0))]);
        let half = circle_segments(8.0, SECTION_SHARE * TOL) as usize / 2;
        assert_eq!(positions.len(), 2 * (2 * half + 2));
    }

    /// A lens: two sampled halves between `[0, 0]` and `[c, 0]`, parabolas
    /// of height `h`, each with `n + 1` points at the same parameters.
    fn lens(c: f64, h: f64, n: usize) -> Contour2 {
        let params: Vec<f64> = (0..=n).map(|k| k as f64 / n as f64).collect();
        let half = |s: f64| 4.0 * h * s * (1.0 - s);
        let lower: Vec<Point2> = params.iter().map(|s| [c * s, -half(*s) + 0.0]).collect();
        let upper: Vec<Point2> = params
            .iter()
            .map(|s| [c * (1.0 - s), half(1.0 - s)])
            .collect();
        let sampled = |points: Vec<Point2>| Seg2::Sampled {
            points,
            params: params.clone(),
            max_dev: 0.001,
        };
        Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![sampled(lower), sampled(upper)],
        }
    }

    #[test]
    fn loft_sampled_segments_keep_the_same_points_in_every_section() {
        // Two lenses of one chord: the section's height falls evenly from
        // one to the other, so the volume is the mean section area times
        // the height, from inside. A parabolic lens of chord c and
        // half-height h has area 4 c h / 3.
        let sections = [
            at(0.0, lens(40.0, 3.0, 256)),
            at(10.0, lens(40.0, 1.0, 256)),
        ];
        let ((positions, triangles), volume) = lofted(&sections);
        let exact = 10.0 * (4.0 * 40.0 * 2.0 / 3.0);
        let bound = 2.0 * TOL * surface_area(&positions, &triangles);
        assert!(volume < exact && exact - volume < bound, "{volume} {exact}");
        // Thinned: far fewer than the 512 points of a section, the same in
        // every row, and the thickest points are kept.
        let rows: std::collections::BTreeSet<u64> =
            positions.iter().map(|p| p[2].to_bits()).collect();
        assert_eq!(positions.len() % rows.len(), 0);
        let per_row = positions.len() / rows.len();
        assert!(per_row < 200, "{per_row}");
        let top = positions.iter().map(|p| p[1]).fold(0.0, f64::max);
        assert_eq!(top, 3.0);
        // Other parameters in one section: not one segment list.
        let mut other = sections[1].clone();
        if let Contour2::Path { segs, .. } = &mut other.contour
            && let Seg2::Sampled { params, .. } = &mut segs[0]
        {
            params[7] += 1.0e-4;
        }
        let e = loft_mesh(&[sections[0].clone(), other], TOL).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree);
        assert!(e.message.contains("segment list"), "{e}");
    }

    #[test]
    fn loft_twisted_band_is_cut_along_the_span() {
        // The chord halves from one section to the next, so each quad of
        // the band is twisted. The loft stays within the bound of the ruled
        // solid, whose sections are lenses of chord 40 - 2 z and half-height
        // 3: area 4 c h / 3, volume 4 (40 + 20) / 2 * 10.
        let sections = [
            at(0.0, lens(40.0, 3.0, 256)),
            at(10.0, lens(20.0, 3.0, 256)),
        ];
        let ((positions, triangles), volume) = lofted(&sections);
        let exact = 4.0 * 30.0 * 10.0;
        let bound = 2.0 * TOL * surface_area(&positions, &triangles);
        assert!((volume - exact).abs() < bound, "{volume} {exact}");
        // More rows than the two sections.
        let rows: std::collections::BTreeSet<u64> =
            positions.iter().map(|p| p[2].to_bits()).collect();
        assert!(rows.len() > 2, "{}", rows.len());
        // Every in-between vertex is on a ruled line: its height fixes its
        // chordwise scale.
        for p in &positions {
            let chord = 40.0 - 2.0 * p[2];
            assert!(p[0] >= -1e-12 && p[0] <= chord + 1e-12);
        }
    }

    #[test]
    fn loft_joins_points_that_coincide_in_a_section() {
        // A flat that has length in one section and none in the next: its
        // two ends are one vertex there.
        let shape = |flat: f64| {
            let params = vec![0.0, 1.0, 2.0, 3.0];
            let lower = vec![
                [0.0, 0.0],
                [2.0, -1.0],
                [2.0 + flat, -1.0],
                [4.0 + flat, 0.0],
            ];
            let upper = vec![[4.0 + flat, 0.0], [2.0 + flat, 1.0], [2.0, 1.0], [0.0, 0.0]];
            Contour2::Path {
                start: [0.0, 0.0],
                segs: vec![
                    Seg2::Sampled {
                        points: lower,
                        params: params.clone(),
                        max_dev: 0.0,
                    },
                    Seg2::Sampled {
                        points: upper,
                        params,
                        max_dev: 0.0,
                    },
                ],
            }
        };
        let ((positions, _), volume) = lofted(&[at(0.0, shape(6.0)), at(5.0, shape(0.0))]);
        // Six corners below, four above.
        assert_eq!(positions.len(), 10);
        // Sections of area 4 + 2 flat, linear in the height: 5 (16 + 4) / 2.
        assert!((volume - 50.0).abs() < 1e-12, "{volume}");
        // The flat gone in both sections.
        let ((positions, triangles), volume) = lofted(&[at(0.0, shape(0.0)), at(5.0, shape(0.0))]);
        assert_eq!((positions.len(), triangles.len()), (8, 12));
        assert!((volume - 20.0).abs() < 1e-12, "{volume}");
    }

    #[test]
    fn loft_refuses_what_is_not_a_loft() {
        let square = rect(0.0, 0.0, 1.0, 1.0);
        let fails = |sections: &[LoftSection]| {
            let e = loft_mesh(sections, TOL).unwrap_err();
            assert_eq!(e.kind, SolidErrorKind::InvalidTree, "{e}");
            e.message
        };
        assert!(fails(&[at(0.0, square.clone())]).contains("two or more"));
        // Another segment list.
        let triangle = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [1.0, 0.0] },
                Seg2::Line { to: [0.0, 1.0] },
                Seg2::Line { to: [0.0, 0.0] },
            ],
        };
        assert!(fails(&[at(0.0, square.clone()), at(1.0, triangle)]).contains("segment list"));
        // A frame that stretches.
        let mut stretched: Mat34 = IDENTITY;
        stretched[0][0] = 2.0;
        let bad = LoftSection {
            frame: stretched,
            contour: square.clone(),
        };
        assert!(fails(&[at(0.0, square.clone()), bad]).contains("rotation"));
        // A section with no area, and sections in one plane.
        let line = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [1.0, 0.0] },
                Seg2::Line { to: [2.0, 0.0] },
                Seg2::Line { to: [3.0, 0.0] },
                Seg2::Line { to: [0.0, 0.0] },
            ],
        };
        assert!(fails(&[at(0.0, square.clone()), at(1.0, line)]).contains("no area"));
        assert!(fails(&[at(0.0, square.clone()), at(0.0, square.clone())]).contains("no volume"));
        let e = loft_mesh(&[at(0.0, square.clone()), at(1.0, square)], 0.0).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest);
    }
}
