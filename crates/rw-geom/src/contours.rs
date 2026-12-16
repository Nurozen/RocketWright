//! Typed contours of components: what a part is exported from.
//!
//! These are the typed twins of the display and mass profiles. Where
//! `profile.rs` and `fins.rs` give polylines for the viewport and for mass,
//! the functions here give closed [`Contour2`] chains whose lines stay lines,
//! so a mesh backend samples them at its own tolerance and a B-rep backend
//! writes exact planes and cylinders. The older functions and their output
//! are untouched.
//!
//! Frames. Lengths are metres.
//! - A meridian ([`tube_contour`], [`component_contours`]) is the section of
//!   a solid of revolution by a half-plane through its axis: `x` runs along
//!   the axis, +aft, and `y` is the radius, never negative. A contour that
//!   reaches `y = 0` has an edge or a point on the axis.
//!   [`component_contours`] puts the component's fore end at `x = 0`: a nose
//!   cone's tip, and the fore end of a transition's shaped length, so a fore
//!   shoulder lies at `x < 0`. A rail button's axis is its own, standing out
//!   from the body, with `x = 0` at its foot.
//! - A fin outline ([`fin_outline`]) lies in the fin's own plane: `x` along
//!   the root chord from the root leading edge, +aft, and `y` along the span
//!   from the root at `y = 0`; the tab is below the root, at `y < 0`.
//!
//! Every contour here is counter-clockwise (x towards y) and passes
//! [`Contour2::validate`].
//!
//! Determinism: this file uses `+ - * /` and comparisons, which IEEE 754
//! fixes on every target, and [`crate::det`] for the sines of an elliptical
//! fin's edge. It hands the shaped bodies to [`crate::meridian`], which
//! takes whatever else it needs from [`crate::det`] too, never from the
//! platform's `sin`, `cos`, `acos` or `powf`.

use rw_model::{EvalComponent, EvalFinCommon, EvalShape};

use crate::det;
use crate::meridian::{
    Cavity, MeridianError, model_outer, model_radius_at, nose_meridian, tank_meridian,
    transition_meridian,
};
use crate::sample::Refine;
use crate::section_typed::{above, quarter_steps};
use crate::segments::{Contour2, Point2, Seg2};

/// Points closer than this on both axes are one point: 1e-9 m is the
/// 1e-6 mm grid an exported part is rounded to, so two corners this close
/// would land on one grid point and leave a line of no length. It also takes
/// up the last-bit noise of sums like `offset + length` against a chord.
const MERGE: f64 = 1.0e-9;

/// Meridian of a tube, or of a solid cylinder when `id` is 0, between the
/// stations `x0` and `x0 + len`: the rectangle from the bore radius to the
/// outer radius, as four lines. It is the typed twin of
/// [`crate::profile::tube_profile`] and clamps the same way (a bore wider
/// than the tube is held at the outer radius, a negative one at 0).
///
/// `None` when the tube has no material: no length, no outer diameter, a
/// bore as wide as the tube (each to within a nanometre), or a value that is
/// not finite.
/// cite: amcp-706-280 tab 6-1 p 104
#[must_use]
pub fn tube_contour(x0: f64, len: f64, od: f64, id: f64) -> Option<Contour2> {
    if !(x0.is_finite() && len.is_finite() && od.is_finite() && id.is_finite()) {
        return None;
    }
    let ro = 0.5 * od.max(0.0);
    let ri = (0.5 * id).clamp(0.0, ro);
    let x1 = x0 + len;
    closed_polygon(&[[x0, ri], [x1, ri], [x1, ro], [x0, ro]])
}

/// The meridian section of one component as closed contours, one per
/// connected region of the section, fore to aft. The fore end is at `x = 0`
/// and `y` is the radius about the part's own axis (for a launch lug or a
/// tube fin, the axis of that tube). A caller revolves each contour on its
/// own and never unions them: two regions are two separate bodies.
///
/// Two regions are what a nose cone or transition gives when a shoulder
/// shares no width of the end plane with the wall it stands on: a gap
/// between them, or the wall's inner edge exactly on the shoulder's outer
/// edge. A rail button whose neck has no diameter is two discs.
///
/// `tol` is the chord tolerance, in metres. Lines and arcs are exact and
/// ignore it. A sampled curve (every nose and transition shape but the cone
/// and the ogive, and a tank's ellipsoidal head) is refined until its
/// `max_dev` is at most half of `tol`, which leaves a mesh backend the other
/// half to thin the samples with.
///
/// `cavity` is the form of a shelled nose's or transition's cavity ends
/// ([`Cavity`]); every other kind ignores it. `station` is the body-frame
/// station of the part's fore end (`EvalComponent::x_fore`), where the
/// model works out whether a nose's or transition's wall leaves a cavity;
/// the contours stay at `x = 0` whatever it is.
///
/// Answered: `nose_cone`, `transition` and `tank` (see [`crate::meridian`]),
/// `body_tube`, `inner_tube`, `coupler`, `centering_ring`, `bulkhead`,
/// `engine_block`, `launch_lug`, one tube of a `tube_fin_set` and
/// `rail_button` ([`contours_supported`] is true for these). For them an
/// empty result means the part has no material. Every other kind gives an
/// empty list: kinds that are not solids of revolution (planar fins, see
/// [`fin_outline`]) or have no shape of their own.
///
/// Errors: a region of a nose, transition or tank section that does not
/// close ([`MeridianError`]). Then no region is given: a caller never
/// exports part of a part.
/// cite: n/a dispatch to the typed contour of each kind (shapes cite their equations)
pub fn component_contours(
    shape: &EvalShape,
    tol: f64,
    cavity: Cavity,
    station: f64,
) -> Result<Vec<Contour2>, MeridianError> {
    Ok(match shape {
        EvalShape::BodyTube { length, od, id }
        | EvalShape::InnerTube { length, od, id, .. }
        | EvalShape::Coupler { length, od, id }
        | EvalShape::CenteringRing { length, od, id }
        | EvalShape::EngineBlock { length, od, id }
        | EvalShape::LaunchLug { length, od, id }
        | EvalShape::TubeFinSet { length, od, id, .. } => {
            tube_contour(0.0, *length, *od, *id).into_iter().collect()
        }
        EvalShape::Bulkhead { length, od } => {
            tube_contour(0.0, *length, *od, 0.0).into_iter().collect()
        }
        EvalShape::NoseCone {
            shape,
            shape_param,
            length,
            od,
            thickness,
            shoulder,
        } => nose_meridian(
            *shape,
            *shape_param,
            *length,
            *od,
            *thickness,
            shoulder.as_ref(),
            Refine::Tol(tol),
            cavity,
            station,
        )?,
        EvalShape::Transition {
            shape,
            shape_param,
            length,
            fore_od,
            aft_od,
            thickness,
            fore_shoulder,
            aft_shoulder,
        } => transition_meridian(
            *shape,
            *shape_param,
            *length,
            *fore_od,
            *aft_od,
            *thickness,
            fore_shoulder.as_ref(),
            aft_shoulder.as_ref(),
            Refine::Tol(tol),
            cavity,
            station,
        )?,
        EvalShape::Tank {
            length,
            od,
            wall,
            end_cap,
            ..
        } => tank_meridian(*length, *od, *wall, *end_cap, Refine::Tol(tol))?,
        EvalShape::RailButton {
            od,
            id,
            height,
            base_height,
            flange_height,
        } => rail_button_contours(*od, *id, *height, *base_height, *flange_height),
        // Not solids of revolution, or no exportable shape. Each arm is
        // listed, with no wildcard, so a new kind must be placed here by
        // hand.
        EvalShape::TrapezoidalFinSet { .. }
        | EvalShape::EllipticalFinSet { .. }
        | EvalShape::FreeformFinSet { .. }
        | EvalShape::Parachute { .. }
        | EvalShape::Streamer { .. }
        | EvalShape::ShockCord { .. }
        | EvalShape::MassComponent { .. } => Vec::new(),
    })
}

/// True when [`component_contours`] knows the meridian of this kind, so an
/// empty list from it means "no material" and not "not answered yet".
/// cite: n/a table of the kinds with a typed meridian, no physics
#[must_use]
pub fn contours_supported(shape: &EvalShape) -> bool {
    matches!(
        shape,
        EvalShape::BodyTube { .. }
            | EvalShape::InnerTube { .. }
            | EvalShape::Coupler { .. }
            | EvalShape::CenteringRing { .. }
            | EvalShape::EngineBlock { .. }
            | EvalShape::Bulkhead { .. }
            | EvalShape::LaunchLug { .. }
            | EvalShape::TubeFinSet { .. }
            | EvalShape::NoseCone { .. }
            | EvalShape::Transition { .. }
            | EvalShape::Tank { .. }
            | EvalShape::RailButton { .. }
    )
}

/// Meridian of a rail-button spool about its own axis, which stands out from
/// the body: `x` is the height above the foot and `y` the spool's radius.
/// Base (`base_h` high, diameter `od`), neck (diameter `id`) and flange
/// (`flange_h` high, diameter `od`), with the heights and the neck held as
/// [`crate::mesh::rail_button_profile`] holds them, so the neck is never
/// longer than the button or wider than its flange. It is that profile's
/// typed twin, closed along the axis.
///
/// One contour, or two discs when the neck has no diameter and so joins
/// nothing. Empty when the button has no height or no diameter, or a value
/// is not finite.
fn rail_button_contours(
    od: f64,
    id: f64,
    height: f64,
    base_h: f64,
    flange_h: f64,
) -> Vec<Contour2> {
    if ![od, id, height, base_h, flange_h]
        .iter()
        .all(|v| v.is_finite())
    {
        return Vec::new();
    }
    let ro = 0.5 * od;
    let ri = (0.5 * id.min(od)).max(0.0);
    let h = height.max(0.0);
    let b = base_h.clamp(0.0, h);
    let f = flange_h.clamp(0.0, h - b);
    if ri <= MERGE && (h - f) - b > MERGE {
        // Base and flange with nothing between them.
        return [
            tube_contour(0.0, b, od, 0.0),
            tube_contour(h - f, f, od, 0.0),
        ]
        .into_iter()
        .flatten()
        .collect();
    }
    closed_polygon(&[
        [0.0, 0.0],
        [h, 0.0],
        [h, ro],
        [h - f, ro],
        [h - f, ri],
        [b, ri],
        [b, ro],
        [0.0, ro],
    ])
    .into_iter()
    .collect()
}

/// The outline of one flat fin, planform and tab together as one closed
/// contour, in the fin's own plane: root leading edge at the origin, chord
/// along +x, span along +y, the tab below the root. It starts at the root
/// leading edge and runs counter-clockwise: along the root (stepping down
/// round the tab), up the trailing edge, back along the tip. Corners that sit
/// on a straight run of the outline are left out, so the kit's swept fin
/// with its tab has exactly eight vertices.
///
/// A tab with no height or no length makes no tab. A tab may overhang either
/// end of the root chord. A tab end within a nanometre of an end of the root
/// chord is taken to be at it.
///
/// `tol` is the chord tolerance, in metres. A trapezoid and a freeform
/// outline are lines and ignore it. An elliptical fin's edge is one sampled
/// curve from the root trailing edge over the tip to the root leading edge,
/// at equal steps of the ellipse's parameter, refined until its `max_dev` is
/// at most half of `tol`.
///
/// A freeform outline is the model's points ([`freeform_points`]: repeated
/// points and an explicit closing point dropped), turned counter-clockwise,
/// with the root run between its first and last points; the tab's offset is
/// measured from `x = 0`, as the points are.
///
/// Answered: `trapezoidal_fin_set`, `elliptical_fin_set` and
/// `freeform_fin_set`. `None` for every other kind, and when the fin has no
/// single outline: no span, a negative chord, no area, a value that is not
/// finite, or a tab that shares no length of the root with the planform
/// (two separate pieces).
/// cite: n/a outline construction from the planform and tab parameters
#[must_use]
pub fn fin_outline(shape: &EvalShape, tol: f64) -> Option<Contour2> {
    match shape {
        EvalShape::TrapezoidalFinSet {
            fins,
            root_chord,
            tip_chord,
            span,
            sweep,
        } => trapezoid_outline(fins, *root_chord, *tip_chord, *span, *sweep),
        EvalShape::EllipticalFinSet {
            fins,
            root_chord,
            span,
        } => elliptical_outline(fins, *root_chord, *span, tol),
        EvalShape::FreeformFinSet { fins, points } => freeform_outline(fins, points),
        _ => None,
    }
}

/// Points within this height of the root line are on it, metres: the
/// model's own rule (its freeform check, RW-E061, takes a first or last
/// point within a nanometre of `y = 0` as on the root). One rule for the
/// root of every fin: [`freeform_points`], [`root_extent`] and so
/// [`fin_root`], the outline, the loft's stations, the tab, the slot, the
/// cant's pivot and the radius the fin stands at.
pub const ROOT_TOL: f64 = MERGE;

/// A freeform fin's points as the model reads them: a point within
/// [`ROOT_TOL`] of the root line is put on it (`y = 0` exactly), a point
/// within a nanometre of the one before it is dropped, and so is a last
/// point back on the first (an outline closed explicitly). The order is the
/// model's.
/// cite: n/a polygon normalisation, no physics
#[must_use]
pub fn freeform_points(points: &[Point2]) -> Vec<Point2> {
    let mut p: Vec<Point2> = Vec::with_capacity(points.len());
    for q in points {
        let q = if q[1].abs() <= ROOT_TOL {
            [q[0], 0.0]
        } else {
            *q
        };
        if !p.last().is_some_and(|l| merged(*l, q)) {
            p.push(q);
        }
    }
    while p.len() > 1 && merged(p[0], p[p.len() - 1]) {
        p.pop();
    }
    p
}

/// The least and greatest `x` of the points of `poly` on the root (`y`
/// within [`ROOT_TOL`] of 0), or `None` when none is. The model's root of a
/// planform polygon: its middle is the pivot of the fin's cant
/// (`frames::fin_pivot_x`) and the station of the radius the fin stands at.
/// cite: n/a root chord of a planform, no physics
#[must_use]
pub fn root_extent(poly: &[Point2]) -> Option<[f64; 2]> {
    let on_root = poly.iter().filter(|p| p[1].abs() <= ROOT_TOL).map(|p| p[0]);
    let lo = on_root.clone().fold(f64::INFINITY, f64::min);
    let hi = on_root.fold(f64::NEG_INFINITY, f64::max);
    (lo <= hi).then_some([lo, hi])
}

/// The run of a fin's root along its chord, metres from the root leading
/// edge: `[0, root_chord]` for a trapezoid or an ellipse, and for a freeform
/// fin the [`root_extent`] of its points (every point on the root, not only
/// the first and last), as the model takes its root. Its middle is the
/// pivot of the fin's cant and the station at which the model finds the
/// radius the fin stands at ([`host_radius`]). One rule for the outline,
/// the fin, its tab, its slot and its merge. `None` for any other kind, or
/// a freeform fin with no point on the root.
/// cite: n/a root chord of a planform, no physics
#[must_use]
pub fn fin_root(shape: &EvalShape) -> Option<[f64; 2]> {
    match shape {
        EvalShape::TrapezoidalFinSet { root_chord, .. }
        | EvalShape::EllipticalFinSet { root_chord, .. } => Some([0.0, *root_chord]),
        EvalShape::FreeformFinSet { points, .. } => root_extent(&freeform_points(points)),
        _ => None,
    }
}

/// The outer radius, metres, of the body `c` sits on at the body-frame
/// station `x`, as the model finds it for drawing and mass: on `c`'s
/// parent's outline ([`crate::meridian::model_outer`]) when that reaches
/// `x`; else on the first nose cone, body tube or transition before `c` in
/// `components` (model order) that does; else the radius of `c`'s
/// `root_le` or `fore` anchor; else 0. A fin set stands at it at the middle
/// of its root ([`fin_root`]); a launch lug, a tube fin set and a rail
/// button at the middle of their length.
/// cite: n/a placement from the model's outline, no physics
#[must_use]
pub fn host_radius(components: &[EvalComponent], c: &EvalComponent, x: f64) -> f64 {
    let at = |p: &EvalComponent| model_radius_at(&model_outer(&p.shape), x - p.x_fore);
    let before = components
        .iter()
        .position(|p| p.id == c.id)
        .map_or(components, |k| &components[..k]);
    let parent = c
        .parent
        .as_deref()
        .and_then(|id| before.iter().find(|p| p.id == id))
        .and_then(at);
    parent
        .or_else(|| {
            before
                .iter()
                .filter(|p| {
                    matches!(
                        p.shape,
                        EvalShape::NoseCone { .. }
                            | EvalShape::BodyTube { .. }
                            | EvalShape::Transition { .. }
                    )
                })
                .find_map(at)
        })
        .or_else(|| {
            c.anchors
                .iter()
                .find(|a| a.name == "root_le" || a.name == "fore")
                .map(|a| a.r)
        })
        .unwrap_or(0.0)
}

/// The run of an outline along the root from `[x0, 0]` to `[x1, 0]`, both
/// included, stepping down round the tab when the fin has one. Points may
/// repeat where the tab starts or ends at an end of the root. `None` when
/// the tab shares no length of the root.
fn root_run(fins: &EvalFinCommon, x0: f64, x1: f64) -> Option<Vec<Point2>> {
    let mut p: Vec<Point2> = Vec::with_capacity(6);
    p.push([x0, 0.0]);
    if let Some(t) = fins
        .tab
        .as_ref()
        .filter(|t| t.height > 0.0 && t.length > 0.0)
    {
        let (mut a, mut b) = (t.offset, t.offset + t.length);
        if (a - x0).abs() <= MERGE {
            a = x0;
        }
        if (b - x1).abs() <= MERGE {
            b = x1;
        }
        // The tab hangs from the root only where the two overlap.
        let shared = b.min(x1) - a.max(x0);
        if !(a.is_finite() && b.is_finite()) || shared <= MERGE {
            return None;
        }
        p.extend([[a, 0.0], [a, -t.height], [b, -t.height], [b, 0.0]]);
    }
    p.push([x1, 0.0]);
    Some(p)
}

/// Half an ellipse on the root chord, with the tab cut into the run along
/// the root: lines along the root, then one sampled curve from the root
/// trailing edge over the tip back to the root leading edge.
fn elliptical_outline(
    fins: &EvalFinCommon,
    root_chord: f64,
    span: f64,
    tol: f64,
) -> Option<Contour2> {
    // A negated comparison also turns away NaN.
    if !(root_chord > MERGE && span > MERGE && root_chord.is_finite() && span.is_finite()) {
        return None;
    }
    // The root run without repeated points or corners on a straight run.
    // Its two ends stay.
    let mut run: Vec<Point2> = Vec::with_capacity(6);
    for q in root_run(fins, 0.0, root_chord)? {
        if !run.last().is_some_and(|l| merged(*l, q)) {
            run.push(q);
        }
    }
    loop {
        let n = run.len();
        let keep: Vec<Point2> = (0..n)
            .filter(|&i| i == 0 || i == n - 1 || cross(run[i - 1], run[i], run[i + 1]) != 0.0)
            .map(|i| run[i])
            .collect();
        if keep.len() == n {
            break;
        }
        run = keep;
    }
    if !run.iter().all(|q| q[0].is_finite() && q[1].is_finite()) || run.len() < 2 {
        return None;
    }
    let half = if tol.is_finite() && tol > 0.0 {
        0.5 * tol
    } else {
        0.0
    };
    // One quarter is computed and mirrored, so the edge is the same fore
    // and aft and its three end points are exact.
    let a = 0.5 * root_chord;
    let radius = a.max(span);
    let n = quarter_steps(radius, half);
    let quarter: Vec<(f64, f64)> = (0..=n)
        .map(|k| {
            if k == 0 {
                (0.0, 1.0)
            } else if k == n {
                (1.0, 0.0)
            } else {
                det::sin_cos(std::f64::consts::FRAC_PI_2 * (k as f64 / n as f64))
            }
        })
        .collect();
    let aft = quarter.iter().map(|(sin, cos)| [a + a * cos, span * sin]);
    let fore = quarter
        .iter()
        .rev()
        .skip(1)
        .map(|(sin, cos)| [a - a * cos, span * sin]);
    let mut points: Vec<Point2> = aft.chain(fore).collect();
    let last = points.len() - 1;
    points[0] = [root_chord, 0.0];
    points[last] = [0.0, 0.0];
    let params: Vec<f64> = (0..=2 * n).map(|k| k as f64 / (2 * n) as f64).collect();
    // The sagitta of one step on the circle the ellipse is squeezed from.
    let s = det::sin(std::f64::consts::PI / (8.0 * n as f64));
    let max_dev = 2.0 * radius * s * s;
    let start = run[0];
    let segs = run[1..]
        .iter()
        .map(|to| Seg2::Line { to: *to })
        .chain(std::iter::once(Seg2::Sampled {
            points,
            params,
            max_dev,
        }))
        .collect();
    Some(Contour2::Path { start, segs })
}

/// A freeform planform with the tab cut into a run of its root. The
/// model's outline starts and ends on the root; a root run is a run of
/// consecutive points on the root, the first through the closing edge
/// between its last and first points. When that run is all of the fin's
/// root ([`fin_root`]), the tab, its slot and the model take its ends.
/// When the outline comes down to the root more than once, a tab must lie
/// within one uninterrupted run, whichever it is: past its ends the outline
/// goes up from the root and comes back down to it.
fn freeform_outline(fins: &EvalFinCommon, points: &[Point2]) -> Option<Contour2> {
    let mut points = freeform_points(points);
    let n = points.len();
    if n < 3 || !points.iter().all(|q| q[0].is_finite() && q[1].is_finite()) {
        return None;
    }
    if points[0][1] != 0.0 || points[n - 1][1] != 0.0 {
        return None;
    }
    let twice_area: f64 = (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    // Counter-clockwise, a root run is travelled from the leading edge to
    // the trailing edge.
    if twice_area < 0.0 {
        points.reverse();
    }
    // The run on the root through the closing edge: back from the last
    // point and on from the first while the points stay on the root.
    let on_root = |q: &Point2| q[1] == 0.0;
    let mut start = n - 1;
    while start > 1 && on_root(&points[start - 1]) {
        start -= 1;
    }
    let mut end = 0;
    while end + 1 < start && on_root(&points[end + 1]) {
        end += 1;
    }
    // The outline from the closing run's first point: that run is
    // `ring[..closing]`, the other runs follow in the rest.
    let ring: Vec<Point2> = points[start..]
        .iter()
        .chain(&points[..start])
        .copied()
        .collect();
    let closing = n - start + end + 1;
    let mut runs: Vec<(usize, usize)> = vec![(0, closing - 1)];
    let mut i = closing;
    while i < n {
        let mut j = i;
        while j + 1 < n && on_root(&ring[i]) && on_root(&ring[j + 1]) {
            j += 1;
        }
        if j > i {
            runs.push((i, j));
        }
        i = j + 1;
    }
    // Along the root a run only goes aft; one that turns back is no root.
    let goes_aft = |(a, b): (usize, usize)| ring[a..=b].windows(2).all(|w| above(w[1][0], w[0][0]));
    if !goes_aft(runs[0]) {
        return None;
    }
    let tab = fins
        .tab
        .as_ref()
        .filter(|t| t.height > 0.0 && t.length > 0.0);
    let (a, b) = match tab {
        None => runs[0],
        Some(t) => {
            let (le, te) = (ring[0], ring[closing - 1]);
            let whole = root_extent(&points).is_some_and(|[lo, hi]| lo == le[0] && hi == te[0]);
            // Written so that a value that is not a number is not within.
            let within = |&&(a, b): &&(usize, usize)| {
                t.offset >= ring[a][0] - MERGE && t.offset + t.length <= ring[b][0] + MERGE
            };
            let run = if whole {
                runs[0]
            } else {
                *runs.iter().find(within)?
            };
            if !goes_aft(run) || !above(ring[run.1][0] - ring[run.0][0], MERGE) {
                return None;
            }
            run
        }
    };
    let mut p = root_run(fins, ring[a][0], ring[b][0])?;
    p.extend_from_slice(&ring[b + 1..]);
    p.extend_from_slice(&ring[..a]);
    closed_polygon(&p)
}

/// Trapezoid planform (root LE, root TE, tip TE, tip LE) with the tab cut
/// into the run along the root.
fn trapezoid_outline(
    fins: &EvalFinCommon,
    root_chord: f64,
    tip_chord: f64,
    span: f64,
    sweep: f64,
) -> Option<Contour2> {
    // A negated comparison also turns away NaN.
    if !(root_chord >= 0.0 && tip_chord >= 0.0 && span > MERGE && sweep.is_finite()) {
        return None;
    }
    let mut p: Vec<Point2> = Vec::with_capacity(8);
    p.push([0.0, 0.0]);
    if let Some(t) = fins
        .tab
        .as_ref()
        .filter(|t| t.height > 0.0 && t.length > 0.0)
    {
        let (mut a, mut b) = (t.offset, t.offset + t.length);
        if a.abs() <= MERGE {
            a = 0.0;
        }
        if (b - root_chord).abs() <= MERGE {
            b = root_chord;
        }
        // The tab hangs from the root only where the two overlap.
        let shared = b.min(root_chord) - a.max(0.0);
        if !(a.is_finite() && b.is_finite()) || shared <= MERGE {
            return None;
        }
        // Along y = 0 to the tab, round it, and back up to y = 0. When the
        // tab starts at the root LE or ends at the root TE the repeated
        // point is dropped by `closed_polygon`.
        p.extend([[a, 0.0], [a, -t.height], [b, -t.height], [b, 0.0]]);
    }
    p.extend([[root_chord, 0.0], [sweep + tip_chord, span], [sweep, span]]);
    closed_polygon(&p)
}

/// Twice the signed area of the triangle `a b c`: positive when it turns
/// counter-clockwise, zero when the points are on one line.
fn cross(a: Point2, b: Point2, c: Point2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// True when `a` and `b` are within [`MERGE`] on both axes.
fn merged(a: Point2, b: Point2) -> bool {
    (a[0] - b[0]).abs() <= MERGE && (a[1] - b[1]).abs() <= MERGE
}

/// A closed path of lines through `points` (closed implicitly), with
/// repeated points (to within [`MERGE`]; the first of a run is kept) and
/// corners on a straight run removed. `None` unless at least three corners
/// remain, every value is finite, and the polygon is counter-clockwise with
/// a positive area.
fn closed_polygon(points: &[Point2]) -> Option<Contour2> {
    if !points.iter().all(|q| q[0].is_finite() && q[1].is_finite()) {
        return None;
    }
    let mut p: Vec<Point2> = Vec::with_capacity(points.len());
    for q in points {
        if !p.last().is_some_and(|l| merged(*l, *q)) {
            p.push(*q);
        }
    }
    while p.len() > 1 && merged(p[0], p[p.len() - 1]) {
        p.pop();
    }
    // Drop corners that turn by exactly nothing. Removing one can line up
    // its neighbours, so repeat until a pass removes none.
    loop {
        let n = p.len();
        if n < 3 {
            return None;
        }
        let keep: Vec<Point2> = (0..n)
            .filter(|&i| cross(p[(i + n - 1) % n], p[i], p[(i + 1) % n]) != 0.0)
            .map(|i| p[i])
            .collect();
        if keep.len() == n {
            break;
        }
        p = keep;
    }
    let n = p.len();
    let twice_area: f64 = (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    if !twice_area.is_finite() || twice_area <= 0.0 {
        return None;
    }
    let start = p[0];
    let segs = p[1..]
        .iter()
        .map(|to| Seg2::Line { to: *to })
        .chain(std::iter::once(Seg2::Line { to: start }))
        .collect();
    Some(Contour2::Path { start, segs })
}

#[cfg(test)]
mod tests {
    use rw_model::{EvalFinTab, FinCrossSection};

    use super::*;

    /// The corners of a path of lines, `start` first.
    fn corners(c: &Contour2) -> Vec<Point2> {
        let Contour2::Path { start, segs } = c else {
            panic!("not a path");
        };
        let mut v = vec![*start];
        for s in segs {
            let Seg2::Line { to } = s else {
                panic!("not a line");
            };
            v.push(*to);
        }
        assert_eq!(v.pop(), Some(*start), "the last line returns to start");
        v
    }

    fn area(c: &Contour2) -> f64 {
        let p = corners(c);
        let n = p.len();
        0.5 * (0..n)
            .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
            .sum::<f64>()
    }

    fn fin(tab: Option<[f64; 3]>, dims: [f64; 4]) -> EvalShape {
        EvalShape::TrapezoidalFinSet {
            fins: EvalFinCommon {
                count: 3,
                thickness: 0.003,
                cross_section: FinCrossSection::Square,
                cant: 0.0,
                fillet_radius: 0.0,
                tab: tab.map(|[height, length, offset]| EvalFinTab {
                    height,
                    length,
                    offset,
                }),
            },
            root_chord: dims[0],
            tip_chord: dims[1],
            span: dims[2],
            sweep: dims[3],
        }
    }

    /// The printable kit's `fins`: 100 mm root, 40 mm tip, 80 mm span, 50 mm
    /// sweep, tab 4 mm by 60 mm at 20 mm.
    const KIT: [f64; 4] = [0.1, 0.04, 0.08, 0.05];
    const KIT_TAB: [f64; 3] = [0.004, 0.06, 0.02];

    #[test]
    fn contours_tube_is_a_ccw_rectangle() {
        let c = tube_contour(0.25, 0.24, 0.098, 0.094).expect("tube");
        assert_eq!(c.validate(0.0), Ok(()));
        assert_eq!(
            corners(&c),
            vec![
                [0.25, 0.047],
                [0.25 + 0.24, 0.047],
                [0.25 + 0.24, 0.049],
                [0.25, 0.049]
            ]
        );
        assert!(area(&c) > 0.0, "counter-clockwise");
    }

    #[test]
    fn contours_solid_cylinder_has_an_edge_on_the_axis() {
        let c = tube_contour(0.0, 0.006, 0.094, 0.0).expect("disc");
        assert_eq!(c.validate(0.0), Ok(()));
        assert_eq!(
            corners(&c),
            vec![[0.0, 0.0], [0.006, 0.0], [0.006, 0.047], [0.0, 0.047]]
        );
    }

    #[test]
    fn contours_tube_clamps_like_tube_profile() {
        // A negative bore is no bore.
        assert_eq!(
            tube_contour(0.0, 0.1, 0.05, -0.01),
            tube_contour(0.0, 0.1, 0.05, 0.0)
        );
        // No wall, no length, no diameter, or a value that is not finite.
        assert_eq!(tube_contour(0.0, 0.1, 0.05, 0.05), None);
        assert_eq!(tube_contour(0.0, 0.1, 0.05, 0.06), None);
        assert_eq!(tube_contour(0.0, 0.0, 0.05, 0.04), None);
        assert_eq!(tube_contour(0.0, -0.1, 0.05, 0.04), None);
        assert_eq!(tube_contour(0.0, 0.1, 0.0, 0.0), None);
        assert_eq!(tube_contour(0.0, 0.1, -0.05, 0.0), None);
        assert_eq!(tube_contour(f64::NAN, 0.1, 0.05, 0.04), None);
        assert_eq!(tube_contour(0.0, f64::INFINITY, 0.05, 0.04), None);
        assert_eq!(tube_contour(0.0, 0.1, f64::NAN, 0.04), None);
        assert_eq!(tube_contour(0.0, 0.1, 0.05, f64::NAN), None);
        // A wall or a length under a nanometre would round to nothing.
        assert_eq!(tube_contour(0.0, 0.1, 0.05, 0.05 - 1.0e-9), None);
        assert_eq!(tube_contour(0.0, 5.0e-10, 0.05, 0.04), None);
    }

    #[test]
    fn contours_dispatch_answers_the_tube_kinds() {
        let (length, od, id) = (0.03, 0.094, 0.09);
        let want = vec![tube_contour(0.0, length, od, id).expect("tube")];
        let shapes = [
            EvalShape::BodyTube { length, od, id },
            EvalShape::InnerTube {
                length,
                od,
                id,
                motor_mount: true,
                overhang: 0.0,
            },
            EvalShape::Coupler { length, od, id },
            EvalShape::CenteringRing { length, od, id },
            EvalShape::EngineBlock { length, od, id },
            EvalShape::LaunchLug { length, od, id },
            EvalShape::TubeFinSet {
                count: 4,
                length,
                od,
                id,
            },
        ];
        for s in &shapes {
            assert!(contours_supported(s), "{s:?}");
            assert_eq!(
                component_contours(s, 1.0e-5, Cavity::Offset, 0.0),
                Ok(want.clone()),
                "{s:?}"
            );
        }
        let disc = EvalShape::Bulkhead { length, od };
        assert!(contours_supported(&disc));
        assert_eq!(
            component_contours(&disc, 1.0e-5, Cavity::Offset, 0.0),
            Ok(vec![tube_contour(0.0, length, od, 0.0).expect("disc")])
        );
        // A supported kind with no wall has no material.
        let no_wall = EvalShape::BodyTube { length, od, id: od };
        assert!(contours_supported(&no_wall));
        assert_eq!(
            component_contours(&no_wall, 1.0e-5, Cavity::Offset, 0.0),
            Ok(Vec::new())
        );
    }

    #[test]
    fn contours_fins_are_not_meridians() {
        let s = fin(Some(KIT_TAB), KIT);
        assert!(!contours_supported(&s));
        assert_eq!(
            component_contours(&s, 1.0e-5, Cavity::Offset, 0.0),
            Ok(Vec::new())
        );
        assert_eq!(
            fin_outline(
                &EvalShape::BodyTube {
                    length: 0.1,
                    od: 0.05,
                    id: 0.04
                },
                1.0e-5
            ),
            None
        );
    }

    #[test]
    fn kit_fin_outline_has_eight_vertices() {
        let c = fin_outline(&fin(Some(KIT_TAB), KIT), 1.0e-5).expect("outline");
        assert_eq!(c.validate(0.0), Ok(()));
        assert_eq!(
            corners(&c),
            vec![
                [0.0, 0.0],
                [0.02, 0.0],
                [0.02, -0.004],
                [0.02 + 0.06, -0.004],
                [0.02 + 0.06, 0.0],
                [0.1, 0.0],
                [0.05 + 0.04, 0.08],
                [0.05, 0.08],
            ]
        );
        // Planform (100 + 40) / 2 x 80 plus tab 60 x 4 = 5840 mm^2; at 3 mm
        // thick that is the gold part's 17,520 mm^3.
        assert!((area(&c) - 5.84e-3).abs() < 1e-15);
    }

    #[test]
    fn fin_outline_without_a_tab_is_the_planform() {
        let quad = vec![[0.0, 0.0], [0.1, 0.0], [0.05 + 0.04, 0.08], [0.05, 0.08]];
        let plain = fin_outline(&fin(None, KIT), 1.0e-5).expect("outline");
        assert_eq!(corners(&plain), quad);
        // A tab of no height or no length makes no tab.
        for tab in [[0.0, 0.06, 0.02], [0.004, 0.0, 0.02]] {
            let c = fin_outline(&fin(Some(tab), KIT), 1.0e-5).expect("outline");
            assert_eq!(corners(&c), quad, "{tab:?}");
        }
        // A pointed tip is a triangle.
        let tri = fin_outline(&fin(None, [0.1, 0.0, 0.08, 0.05]), 1.0e-5).expect("outline");
        assert_eq!(corners(&tri), vec![[0.0, 0.0], [0.1, 0.0], [0.05, 0.08]]);
    }

    #[test]
    fn fin_outline_drops_corners_on_a_straight_run() {
        // Tab flush with the root LE: the tab's fore edge starts at the LE.
        let c = fin_outline(&fin(Some([0.004, 0.06, 0.0]), KIT), 1.0e-5).expect("outline");
        assert_eq!(c.validate(0.0), Ok(()));
        assert_eq!(corners(&c).len(), 7);
        assert_eq!(corners(&c)[..2], [[0.0, 0.0], [0.0, -0.004]]);
        // The same on an unswept fin: LE and tab edge are one straight run,
        // so the root LE corner goes too.
        let c = fin_outline(
            &fin(Some([0.004, 0.06, 0.0]), [0.1, 0.1, 0.08, 0.0]),
            1.0e-5,
        )
        .expect("outline");
        assert_eq!(c.validate(0.0), Ok(()));
        assert_eq!(
            corners(&c),
            vec![
                [0.0, -0.004],
                [0.06, -0.004],
                [0.06, 0.0],
                [0.1, 0.0],
                [0.1, 0.08],
                [0.0, 0.08],
            ]
        );
        // Tab ending at the root TE.
        let c = fin_outline(&fin(Some([0.004, 0.06, 0.04]), KIT), 1.0e-5).expect("outline");
        assert_eq!(c.validate(0.0), Ok(()));
        assert_eq!(corners(&c).len(), 7);
        // The same when the sum is a last bit away from the chord.
        let chord = 0.1 + 2.0 * f64::EPSILON;
        let c = fin_outline(
            &fin(Some([0.004, 0.06, 0.04]), [chord, 0.04, 0.08, 0.05]),
            1.0e-5,
        )
        .expect("outline");
        assert_eq!(c.validate(0.0), Ok(()));
        assert_eq!(corners(&c).len(), 7);
        assert_eq!(corners(&c)[3..5], [[chord, -0.004], [chord, 0.0]]);
        // Tab as long as the root.
        let c = fin_outline(&fin(Some([0.004, 0.1, 0.0]), KIT), 1.0e-5).expect("outline");
        assert_eq!(c.validate(0.0), Ok(()));
        assert_eq!(corners(&c).len(), 6);
    }

    #[test]
    fn fin_outline_area_is_planform_plus_tab() {
        // Overhanging tabs included: the outline stays simple.
        for tab in [
            [0.004, 0.06, 0.02],
            [0.004, 0.06, -0.01],
            [0.004, 0.06, 0.07],
            [0.01, 0.2, -0.05],
        ] {
            let c = fin_outline(&fin(Some(tab), KIT), 1.0e-5).expect("outline");
            assert_eq!(c.validate(0.0), Ok(()), "{tab:?}");
            let want = 0.5 * (0.1 + 0.04) * 0.08 + tab[0] * tab[1];
            assert!((area(&c) - want).abs() < 1e-15, "{tab:?}");
        }
    }

    #[test]
    fn fin_outline_refuses_what_is_not_one_outline() {
        // A tab that shares no length of the root with the planform.
        for tab in [
            [0.004, 0.02, 0.1],
            [0.004, 0.02, 0.15],
            [0.004, 0.02, -0.02],
        ] {
            assert_eq!(fin_outline(&fin(Some(tab), KIT), 1.0e-5), None, "{tab:?}");
        }
        // No span, a negative chord, no area, a value that is not finite.
        for dims in [
            [0.1, 0.04, 0.0, 0.05],
            [0.1, 0.04, -0.08, 0.05],
            [-0.1, 0.04, 0.08, 0.05],
            [0.1, -0.04, 0.08, 0.05],
            [0.0, 0.0, 0.08, 0.05],
            [f64::NAN, 0.04, 0.08, 0.05],
            [0.1, 0.04, 0.08, f64::INFINITY],
        ] {
            assert_eq!(fin_outline(&fin(None, dims), 1.0e-5), None, "{dims:?}");
        }
        // Not a fin set at all.
        let tube = EvalShape::BodyTube {
            length: 0.2,
            od: 0.05,
            id: 0.048,
        };
        assert_eq!(fin_outline(&tube, 1.0e-5), None);
    }

    fn common(tab: Option<[f64; 3]>) -> EvalFinCommon {
        EvalFinCommon {
            count: 3,
            thickness: 0.003,
            cross_section: FinCrossSection::Square,
            cant: 0.0,
            fillet_radius: 0.0,
            tab: tab.map(|[height, length, offset]| EvalFinTab {
                height,
                length,
                offset,
            }),
        }
    }

    fn elliptical(tab: Option<[f64; 3]>, root_chord: f64, span: f64) -> EvalShape {
        EvalShape::EllipticalFinSet {
            fins: common(tab),
            root_chord,
            span,
        }
    }

    fn freeform(tab: Option<[f64; 3]>, points: &[Point2]) -> EvalShape {
        EvalShape::FreeformFinSet {
            fins: common(tab),
            points: points.to_vec(),
        }
    }

    /// The lines of a path up to its last segment, and that last segment.
    fn lines_then_last(c: &Contour2) -> (Vec<Point2>, &Seg2) {
        let Contour2::Path { start, segs } = c else {
            panic!("not a path");
        };
        let (last, lines) = segs.split_last().unwrap();
        let mut v = vec![*start];
        for s in lines {
            let Seg2::Line { to } = s else {
                panic!("not a line");
            };
            v.push(*to);
        }
        (v, last)
    }

    #[test]
    fn fin_outline_elliptical_is_the_root_and_one_sampled_edge() {
        let (c, s, tol) = (0.1, 0.08, 1.0e-5);
        let outline = fin_outline(&elliptical(None, c, s), tol).expect("outline");
        assert_eq!(outline.validate(0.0), Ok(()));
        let (root, edge) = lines_then_last(&outline);
        assert_eq!(root, [[0.0, 0.0], [c, 0.0]]);
        let Seg2::Sampled {
            points,
            params,
            max_dev,
        } = edge
        else {
            panic!("the edge is sampled");
        };
        assert!(*max_dev > 0.0 && *max_dev <= 0.5 * tol, "{max_dev}");
        assert_eq!(points.len(), params.len());
        assert_eq!(points.len() % 2, 1);
        // Root trailing edge, tip and root leading edge are exact, and the
        // edge is the same fore and aft.
        let n = points.len() - 1;
        assert_eq!(points[0], [c, 0.0]);
        assert_eq!(points[n / 2], [0.5 * c, s]);
        assert_eq!(points[n], [0.0, 0.0]);
        for k in 0..=n {
            let (p, q) = (points[k], points[n - k]);
            assert_eq!(p[1], q[1]);
            assert!((p[0] + q[0] - c).abs() < 1e-17);
            // On the ellipse.
            let on = (2.0 * p[0] / c - 1.0).powi(2) + (p[1] / s).powi(2);
            assert!((on - 1.0).abs() < 1e-12, "{k}: {on}");
        }
        // Counter-clockwise, and inscribed: just under pi/4 c s.
        let mut poly = root.clone();
        poly.extend(points[1..n].iter().copied());
        let m = poly.len();
        let a = 0.5
            * (0..m)
                .map(|i| poly[i][0] * poly[(i + 1) % m][1] - poly[(i + 1) % m][0] * poly[i][1])
                .sum::<f64>();
        let exact = std::f64::consts::FRAC_PI_4 * c * s;
        assert!(
            a < exact && exact - a < 2.0 * max_dev * (c + s),
            "{a} {exact}"
        );
    }

    #[test]
    fn fin_outline_elliptical_steps_round_its_tab() {
        let outline =
            fin_outline(&elliptical(Some([0.004, 0.06, 0.02]), 0.1, 0.08), 1.0e-5).expect("tab");
        assert_eq!(outline.validate(0.0), Ok(()));
        let (root, _) = lines_then_last(&outline);
        assert_eq!(
            root,
            [
                [0.0, 0.0],
                [0.02, 0.0],
                [0.02, -0.004],
                [0.08, -0.004],
                [0.08, 0.0],
                [0.1, 0.0]
            ]
        );
        // A tab the whole length of the root: no corner is left on the root
        // line but its two ends.
        let outline =
            fin_outline(&elliptical(Some([0.004, 0.1, 0.0]), 0.1, 0.08), 1.0e-5).expect("tab");
        assert_eq!(outline.validate(0.0), Ok(()));
        let (root, _) = lines_then_last(&outline);
        assert_eq!(root, [[0.0, 0.0], [0.0, -0.004], [0.1, -0.004], [0.1, 0.0]]);
        // No shared root, no span, no chord.
        assert_eq!(
            fin_outline(&elliptical(Some([0.004, 0.02, 0.1]), 0.1, 0.08), 1e-5),
            None
        );
        assert_eq!(fin_outline(&elliptical(None, 0.1, 0.0), 1e-5), None);
        assert_eq!(fin_outline(&elliptical(None, 0.0, 0.08), 1e-5), None);
        assert_eq!(fin_outline(&elliptical(None, f64::NAN, 0.08), 1e-5), None);
    }

    #[test]
    fn fin_outline_freeform_starts_at_the_root_leading_edge_either_way_round() {
        // Given clockwise, as the model's hint says: up the leading edge,
        // along the tip, down the trailing edge.
        let cw = [[0.0, 0.0], [0.03, 0.06], [0.07, 0.08], [0.1, 0.0]];
        let want = [[0.0, 0.0], [0.1, 0.0], [0.07, 0.08], [0.03, 0.06]];
        let outline = fin_outline(&freeform(None, &cw), 1.0e-5).expect("outline");
        assert_eq!(outline.validate(0.0), Ok(()));
        assert_eq!(corners(&outline), want);
        assert!(area(&outline) > 0.0);
        // The same fin given counter-clockwise from the root trailing edge.
        let ccw = [[0.1, 0.0], [0.07, 0.08], [0.03, 0.06], [0.0, 0.0]];
        assert_eq!(fin_outline(&freeform(None, &ccw), 1.0e-5), Some(outline));
        // With the kit's tab: eight corners, the tab under the root.
        let tabbed = fin_outline(&freeform(Some([0.004, 0.06, 0.02]), &cw), 1.0e-5).expect("tab");
        assert_eq!(
            corners(&tabbed),
            [
                [0.0, 0.0],
                [0.02, 0.0],
                [0.02, -0.004],
                [0.08, -0.004],
                [0.08, 0.0],
                [0.1, 0.0],
                [0.07, 0.08],
                [0.03, 0.06]
            ]
        );
        assert!((area(&tabbed) - area(&corners_contour(&want)) - 0.004 * 0.06).abs() < 1e-15);
        // A tab off the root, an outline off the root line, too few points.
        assert_eq!(
            fin_outline(&freeform(Some([0.004, 0.02, 0.2]), &cw), 1e-5),
            None
        );
        let floating = [[0.0, 0.01], [0.03, 0.06], [0.1, 0.01]];
        assert_eq!(fin_outline(&freeform(None, &floating), 1e-5), None);
        assert_eq!(fin_outline(&freeform(None, &cw[..2]), 1e-5), None);
    }

    fn corners_contour(p: &[Point2]) -> Contour2 {
        closed_polygon(p).expect("polygon")
    }

    #[test]
    fn fin_outline_freeform_root_is_every_point_on_it() {
        // A third point on the root, the outline coming back along it
        // from the trailing edge. The root runs 0 to 100 mm, as the model
        // takes it, and the tab at 70 to 90 mm hangs from it.
        let cw = [
            [0.0, 0.0],
            [0.01, 0.04],
            [0.04, 0.04],
            [0.1, 0.0],
            [0.05, 0.0],
        ];
        let ccw: Vec<Point2> = cw.iter().rev().copied().collect();
        let fore = [
            [0.05, 0.0],
            [0.0, 0.0],
            [0.06, 0.04],
            [0.09, 0.04],
            [0.1, 0.0],
        ];
        let tab = Some([0.004, 0.02, 0.07]);
        let b = 0.07 + 0.02;
        let want = [
            [0.0, 0.0],
            [0.07, 0.0],
            [0.07, -0.004],
            [b, -0.004],
            [b, 0.0],
            [0.1, 0.0],
            [0.04, 0.04],
            [0.01, 0.04],
        ];
        for points in [&cw[..], &ccw[..]] {
            assert_eq!(fin_root(&freeform(tab, points)), Some([0.0, 0.1]));
            let outline = fin_outline(&freeform(tab, points), 1e-5).expect("outline");
            assert_eq!(outline.validate(0.0), Ok(()));
            assert_eq!(corners(&outline), want);
        }
        let outline = fin_outline(&freeform(tab, &fore), 1e-5).expect("point by the LE");
        assert_eq!(corners(&outline)[..6], want[..6]);
        // Without a tab the outline is the planform, the extra point gone.
        let bare = fin_outline(&freeform(None, &cw), 1e-5).expect("bare");
        assert_eq!(
            corners(&bare),
            [[0.0, 0.0], [0.1, 0.0], [0.04, 0.04], [0.01, 0.04]]
        );
    }

    #[test]
    fn fin_root_within_a_nanometre_is_on_the_root() {
        // Root ends 0.0000008 mm above the root line, which the model
        // accepts. The root, the outline and the pivot put them on it.
        let lifted = [[0.0, 8e-10], [0.0, 0.04], [0.1, 0.04], [0.1, 8e-10]];
        let shape = freeform(Some([0.005, 0.06, 0.02]), &lifted);
        assert_eq!(fin_root(&shape), Some([0.0, 0.1]));
        let outline = fin_outline(&shape, 1e-5).expect("outline");
        assert!(
            corners(&outline)
                .iter()
                .all(|p| p[1] == 0.0 || p[1].abs() >= 0.004)
        );
        assert!((area(&outline) - 0.1 * 0.04 - 0.005 * 0.06).abs() < 1e-12);
        // One end lifted: the model's pivot is the middle of the root, as
        // the export's is.
        let one = [[0.0, 0.0], [0.0, 0.04], [0.1, 0.04], [0.1, 4e-10]];
        assert_eq!(fin_root(&freeform(None, &one)), Some([0.0, 0.1]));
        assert_eq!(root_extent(&one), Some([0.0, 0.1]));
        // Past a nanometre a point is off the root.
        let off = [[0.0, 0.0], [0.0, 0.04], [0.1, 0.04], [0.1, 2e-9]];
        assert_eq!(root_extent(&off), Some([0.0, 0.0]));
    }

    #[test]
    fn fin_outline_cut_to_the_root_twice_keeps_a_tab_on_one_run() {
        // An outline that comes down to the root line twice (a U cut from
        // the root up): the model's root is 0 to 100 mm. A tab under the
        // closing run is cut into it; one past that run, under the cut, is
        // no single outline.
        let u = [
            [0.0, 0.0],
            [0.0, 0.04],
            [0.1, 0.04],
            [0.1, 0.0],
            [0.07, 0.0],
            [0.07, 0.02],
            [0.03, 0.02],
            [0.03, 0.0],
        ];
        assert_eq!(fin_root(&freeform(None, &u)), Some([0.0, 0.1]));
        assert!(fin_outline(&freeform(None, &u), 1e-5).is_some());
        assert!(fin_outline(&freeform(Some([0.004, 0.02, 0.005]), &u), 1e-5).is_some());
        assert_eq!(
            fin_outline(&freeform(Some([0.004, 0.06, 0.02]), &u), 1e-5),
            None
        );
    }

    #[test]
    fn fin_outline_tab_stands_on_any_run_of_the_root() {
        // The same U cut: a tab wholly on the aft run (70 to 100 mm) is cut
        // into that run, as one on the fore run is into that one, in
        // either order of the points.
        let u = [
            [0.0, 0.0],
            [0.0, 0.04],
            [0.1, 0.04],
            [0.1, 0.0],
            [0.07, 0.0],
            [0.07, 0.02],
            [0.03, 0.02],
            [0.03, 0.0],
        ];
        let mut back = u;
        back.reverse();
        let body = 0.1 * 0.04 - 0.04 * 0.02;
        for points in [&u, &back] {
            for tab in [
                [0.004, 0.02, 0.075],
                [0.004, 0.03, 0.07],
                [0.004, 0.01, 0.0],
            ] {
                let outline = fin_outline(&freeform(Some(tab), points), 1e-5)
                    .unwrap_or_else(|| panic!("{tab:?}"));
                assert!(
                    (area(&outline) - body - tab[0] * tab[1]).abs() < 1e-12,
                    "{tab:?}"
                );
                let low: Vec<Point2> = corners(&outline)
                    .into_iter()
                    .filter(|p| p[1] < 0.0)
                    .collect();
                assert_eq!(
                    low,
                    [[tab[2], -tab[0]], [tab[2] + tab[1], -tab[0]]],
                    "{tab:?}"
                );
            }
            // Past the aft run's ends, into the cut or past the trailing
            // edge, it is no single outline.
            for tab in [[0.004, 0.02, 0.06], [0.004, 0.02, 0.09]] {
                assert_eq!(fin_outline(&freeform(Some(tab), points), 1e-5), None);
            }
        }
    }
}
