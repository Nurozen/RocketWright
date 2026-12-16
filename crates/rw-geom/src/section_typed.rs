//! Typed fin sections and span stations: what a shaped fin is lofted from.
//!
//! [`crate::section`] says how thick a fin is along its chord, for mass. The
//! functions here are its typed twins for part export: the same thickness
//! rule ([`section_thickness_det`]), drawn as a closed [`Contour2`] of one
//! chordwise section ([`section_contour`]), and the heights along the span at
//! which a fin needs a section ([`span_stations`]). A producer lofts through
//! the sections; between two stations the surface is ruled between points of
//! equal parameter.
//!
//! Every station of one fin has the same segment list and the same sample
//! parameters ([`SectionParams`]), so segment `k` of one section faces
//! segment `k` of the next and a B-rep backend fits each side of the fin as
//! one surface.
//!
//! The section plane. A section is drawn in `[u, v]`: `u` along the chord
//! from the leading edge at `u = 0` to the trailing edge at `u = chord`, and
//! `v` across the thickness, centred on `v = 0`. Every contour runs
//! counter-clockwise (`u` towards `v`). Lengths are metres.
//!
//! The sections, by `FinCrossSection`:
//! - `square`: a rectangle, four lines.
//! - `wedge`: a triangle from the leading edge to a blunt trailing edge of
//!   the full thickness, three lines.
//! - `airfoil`: a trailing-edge line, the upper side back to the leading
//!   edge and the lower side out again. Each side is one sampled curve whose
//!   parameter is the square root of the chord fraction, in which the NACA
//!   four-digit form is a polynomial with no vertical tangent at the nose.
//! - `rounded`: two flats and two half-round edges of radius half the
//!   thickness (line, arc, line, arc). Where the chord is not above the
//!   thickness there is no flat left: the section is then an ellipse of the
//!   chord by the thickness. A fin that has such a station anywhere draws
//!   every station as six sampled pieces, so the lists still match: on each
//!   side a leading piece, a middle piece and a trailing piece. Where the
//!   section has a flat these are the quarter cap, the flat and the quarter
//!   cap, so every place the curvature jumps (cap to flat) is the end of a
//!   piece and never inside one: a B-rep backend fits one smooth spline per
//!   piece. Where it has none (a flat shorter than a tenth of the tolerance
//!   is drawn by the ellipse rule, within a twentieth of the tolerance of
//!   the stadium) the ellipse is cut a little short of a quarter turn from
//!   each end, so the middle piece is never a point. The cut is the same at
//!   every station of a fin: a loft joins sample to sample, and between two
//!   ellipses cut alike its band is the ellipse rule at every height, and
//!   next to a section with a flat its caps run within a small share of the
//!   tolerance of the quarter circles (see [`narrow_cut`]).
//!
//! Pointed ends. A section with no chord is a line, not a section, so a
//! planform that comes to a point (a delta fin's tip, every elliptical fin's
//! tip) is cut a little short of it along the span: a tenth of the tolerance,
//! and never more than half the height of the band it is in. The span is
//! short by that much and the fin ends in a face that narrow.
//!
//! Determinism: `+ - * /`, comparisons, and [`crate::det`] for everything
//! else, so the same fin gives the same bits on every target.

use std::f64::consts::{FRAC_PI_2, PI};

use rw_model::{EvalShape, FinCrossSection};

use crate::det;
use crate::sample::sample_adaptive;
use crate::section::NACA_THICKNESS_COEFFS;
use crate::segments::{Contour2, Point2, Seg2};

/// Lengths closer than this are one length: 1e-9 m is the 1e-6 mm grid an
/// exported part is rounded to.
const MERGE: f64 = 1.0e-9;

/// The share of the tolerance a curved planform's stations may stray from
/// it by between them. A mesh backend lofting through the stations keeps the
/// other three quarters for its sections and the twist of its bands.
pub const PLANFORM_SHARE: f64 = 0.25;

/// The share of the tolerance a pointed end is cut back by along the span.
const POINT_CUT: f64 = 0.1;

/// The chord a cut-back end keeps at least, metres, where the band is tall
/// enough to give it: a hundred steps of the 1e-6 mm grid.
const MIN_CUT_CHORD: f64 = 1.0e-7;

/// The share of the tolerance below which a rounded section's flat is too
/// short to be its own piece: the section is drawn by the ellipse rule
/// instead, which moves it by at most half the flat.
const MIN_FLAT_SHARE: f64 = 0.1;

/// The share of the tolerance a loft band between a section with a flat and
/// an ellipse-rule section may stray by, through the ellipse being cut short
/// of a quarter turn (see [`narrow_cut`]).
const NARROW_SHARE: f64 = 0.2;

/// Fewest steps in a quarter turn: R3.2's floor of 32 segments a turn.
pub const MIN_QUARTER_STEPS: usize = 8;

/// Most steps in a quarter turn. No real fin comes near it.
pub const MAX_QUARTER_STEPS: usize = 4096;

/// Thickness of a section over its nominal `thickness` at chord fraction
/// `xi` from the leading edge: the twin of
/// [`crate::section::section_thickness`], with the same value to the last
/// bit (a square root is exact under IEEE 754), taken through
/// [`crate::det`]. 1 for `square` and `rounded`, `xi` for a wedge, the NACA
/// four-digit form for an airfoil (1.0003 at 30 % chord, 0.021 at the
/// trailing edge).
/// cite: naca-report-460 eq yt p 6
#[must_use]
pub fn section_thickness_det(section: FinCrossSection, xi: f64) -> f64 {
    let x = xi.clamp(0.0, 1.0);
    match section {
        FinCrossSection::Square | FinCrossSection::Rounded => 1.0,
        FinCrossSection::Wedge => x,
        FinCrossSection::Airfoil => {
            let [a0, a1, a2, a3, a4] = NACA_THICKNESS_COEFFS;
            10.0 * (a0 * det::sqrt(x) + x * (a1 + x * (a2 + x * (a3 + x * a4))))
        }
    }
}

/// Equal steps a quarter turn of radius `r` is cut into so that no chord is
/// further than `tol` from the arc: a quarter of
/// [`crate::segments::circle_segments`] below that function's cap, at least
/// [`MIN_QUARTER_STEPS`] and at most [`MAX_QUARTER_STEPS`]. An ellipse
/// sampled at equal steps of its parameter holds the same tolerance when `r`
/// is its larger semi-axis, since it is a circle of that radius squeezed
/// along one axis.
/// cite: n/a sagitta of a chord, `s = r (1 - cos(a / 2))`, elementary geometry
#[must_use]
pub fn quarter_steps(r: f64, tol: f64) -> usize {
    if !(r.is_finite() && tol.is_finite() && r > 0.0 && tol > 0.0) {
        return MIN_QUARTER_STEPS;
    }
    let half_chord_ratio = det::sqrt(tol / (2.0 * r));
    if half_chord_ratio >= 1.0 {
        return MIN_QUARTER_STEPS;
    }
    // Half the angle a chord of sagitta `tol` subtends, formed as
    // `circle_segments` forms it.
    let half_angle = 2.0 * det::asin(half_chord_ratio);
    let exact = PI / (4.0 * half_angle);
    if exact >= MAX_QUARTER_STEPS as f64 {
        return MAX_QUARTER_STEPS;
    }
    // `exact` is below the cap here, so the cast cannot truncate.
    (exact.ceil() as usize).clamp(MIN_QUARTER_STEPS, MAX_QUARTER_STEPS)
}

/// The largest distance between an arc of radius `r` and its chord when a
/// quarter turn is cut into `n` equal steps: `r (1 - cos(pi / 4n))`, formed
/// as `2 r sin^2(pi / 8n)` so a small angle keeps its digits.
fn quarter_sagitta(r: f64, n: usize) -> f64 {
    let s = det::sin(PI / (8.0 * n as f64));
    2.0 * r * s * s
}

/// What every station of one fin shares: the section kind and the sample
/// parameters of its curved segments.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionParams {
    pub kind: FinCrossSection,
    /// The fin's nominal thickness, metres.
    pub thickness: f64,
    /// The chord the samples were refined for, metres: the fin's largest.
    pub max_chord: f64,
    /// Sample parameters, strictly increasing from 0 to 1. For an airfoil,
    /// the square root of the chord fraction. For a rounded section with
    /// sampled caps, the fraction of each of the six pieces. Empty
    /// otherwise.
    pub samples: Vec<f64>,
    /// Upper bound on the distance between a sampled curve and the polyline
    /// through its samples at `max_chord`, metres; it is no larger at a
    /// smaller chord.
    pub max_dev: f64,
    /// `rounded` only: the half-round edges are sampled, not arcs, because
    /// the fin has a station whose flat would be shorter than `min_flat`.
    pub sampled_caps: bool,
    /// `rounded` only: the shortest flat a station is drawn with, metres. A
    /// station whose chord leaves less is drawn by the ellipse rule.
    pub min_flat: f64,
}

/// [`section_params_between`] for a fin whose chord is `max_chord` at every
/// station that matters: the parameters of a fin that keeps its section's
/// plain form. A `rounded` section gets true arcs, which only a station
/// whose chord is above the thickness can be drawn with.
/// cite: n/a sample parameters of a typed section, no physics
#[must_use]
pub fn section_params(
    kind: FinCrossSection,
    max_chord: f64,
    thickness: f64,
    tol: f64,
) -> SectionParams {
    section_params_between(kind, max_chord, max_chord, thickness, tol)
}

/// The parameters every station of one fin shares, for a fin whose chord
/// runs from `min_chord` to `max_chord` over its stations. `tol` is the
/// chord tolerance, metres: a sampled curve is refined until its `max_dev`
/// at `max_chord` is at most half of it, which leaves a mesh backend the
/// other half to thin the samples with.
///
/// A `rounded` fin whose smallest chord leaves a flat shorter than a tenth
/// of `tol` gets sampled pieces at every station (see the module notes),
/// each sampled at the same even count of equal steps, so its two ends are
/// fit points of a spline fitted through alternate samples.
/// cite: n/a sample parameters of a typed section, no physics
#[must_use]
pub fn section_params_between(
    kind: FinCrossSection,
    min_chord: f64,
    max_chord: f64,
    thickness: f64,
    tol: f64,
) -> SectionParams {
    let mut params = SectionParams {
        kind,
        thickness,
        max_chord,
        samples: Vec::new(),
        max_dev: 0.0,
        sampled_caps: false,
        min_flat: MIN_FLAT_SHARE * clean_tol(tol),
    };
    if !(max_chord.is_finite() && max_chord > 0.0 && thickness.is_finite() && thickness > 0.0) {
        return params;
    }
    match kind {
        FinCrossSection::Square | FinCrossSection::Wedge => {}
        FinCrossSection::Airfoil => {
            let side = sample_adaptive(
                |u| airfoil_point(u, max_chord, thickness),
                0.0,
                1.0,
                0.5 * tol,
            );
            params.samples = side.params;
            params.max_dev = side.max_dev;
        }
        FinCrossSection::Rounded => {
            if !above(min_chord, thickness + params.min_flat) {
                // The largest semi-axis any piece is sampled on: the
                // thickness's half, or the chord's half where a flat
                // shorter than `min_flat` is drawn by the ellipse rule.
                let r = 0.5 * (thickness + params.min_flat);
                // The sampling and the ellipse rule's departure from a
                // stadium with a flat that short share half the tolerance.
                let mut n = quarter_steps(r, 0.5 * (tol - params.min_flat));
                n += n % 2;
                params.samples = (0..=n).map(|k| k as f64 / n as f64).collect();
                params.max_dev = quarter_sagitta(r, n) + 0.5 * params.min_flat;
                params.sampled_caps = true;
            }
        }
    }
    params
}

/// The point of an airfoil's upper side at `u`, the square root of the chord
/// fraction: `[chord u^2, thickness tau(u^2) / 2]`.
fn airfoil_point(u: f64, chord: f64, thickness: f64) -> Point2 {
    let xi = u * u;
    [
        chord * xi,
        0.5 * thickness * section_thickness_det(FinCrossSection::Airfoil, xi),
    ]
}

fn closed_lines(points: &[Point2]) -> Contour2 {
    let start = points[0];
    let segs = points[1..]
        .iter()
        .map(|to| Seg2::Line { to: *to })
        .chain(std::iter::once(Seg2::Line { to: start }))
        .collect();
    Contour2::Path { start, segs }
}

/// One chordwise section of a fin of `kind` whose local chord is `chord` and
/// whose nominal thickness is `thickness`, in the section plane (see the
/// module notes), with the sample parameters `params` shares among the
/// stations of the fin.
///
/// The thickness at chord fraction `xi` is `thickness` times
/// [`section_thickness_det`], so the profile scales with the chord while the
/// maximum thickness stays `thickness` (1.0003 of it for an airfoil).
///
/// `None` when `params` is for another kind or another thickness, when the
/// chord or the thickness is not positive and finite, when an airfoil or a
/// sampled cap has no samples, and for a `rounded` section with true arcs
/// whose chord leaves a flat no longer than `params.min_flat` (such a fin
/// needs [`section_params_between`]).
/// cite: naca-report-460 eq yt p 6
#[must_use]
pub fn section_contour(
    kind: FinCrossSection,
    chord: f64,
    thickness: f64,
    params: &SectionParams,
) -> Option<Contour2> {
    if kind != params.kind || thickness != params.thickness {
        return None;
    }
    if !(chord.is_finite() && chord > 0.0 && thickness.is_finite() && thickness > 0.0) {
        return None;
    }
    let h = 0.5 * thickness;
    match kind {
        FinCrossSection::Square => Some(closed_lines(&[
            [0.0, -h],
            [chord, -h],
            [chord, h],
            [0.0, h],
        ])),
        FinCrossSection::Wedge => Some(closed_lines(&[[0.0, 0.0], [chord, -h], [chord, h]])),
        FinCrossSection::Airfoil => airfoil_contour(chord, thickness, params),
        FinCrossSection::Rounded if params.sampled_caps => {
            sampled_rounded_contour(chord, thickness, params)
        }
        FinCrossSection::Rounded => {
            if !above(chord, thickness + params.min_flat) {
                return None;
            }
            let arc = |to: Point2, center: Point2| Seg2::Arc {
                to,
                center,
                radius: h,
                ccw: true,
            };
            Some(Contour2::Path {
                start: [h, -h],
                segs: vec![
                    Seg2::Line {
                        to: [chord - h, -h],
                    },
                    arc([chord - h, h], [chord - h, 0.0]),
                    Seg2::Line { to: [h, h] },
                    arc([h, -h], [h, 0.0]),
                ],
            })
        }
    }
}

/// True when `samples` runs strictly upwards from exactly 0 to exactly 1.
fn unit_samples(samples: &[f64]) -> bool {
    samples.len() >= 2
        && samples[0] == 0.0
        && samples[samples.len() - 1] == 1.0
        && samples.windows(2).all(|w| w[1] > w[0])
}

/// The deviation bound of a sampled curve at `chord`: the bound at the chord
/// the samples were refined for, grown in proportion for a longer chord.
fn dev_at(chord: f64, params: &SectionParams) -> f64 {
    if chord > params.max_chord {
        params.max_dev * (chord / params.max_chord)
    } else {
        params.max_dev
    }
}

fn airfoil_contour(chord: f64, thickness: f64, params: &SectionParams) -> Option<Contour2> {
    if !unit_samples(&params.samples) {
        return None;
    }
    let n = params.samples.len();
    let max_dev = dev_at(chord, params);
    let side: Vec<Point2> = params
        .samples
        .iter()
        .map(|u| airfoil_point(*u, chord, thickness))
        .collect();
    let te = side[n - 1][1];
    if !above(te, 0.0) {
        return None;
    }
    // The upper side from the trailing edge back to the leading edge, and
    // the lower side out again. Both end on the leading edge at `[0, 0]`.
    let mut upper: Vec<Point2> = side.iter().rev().copied().collect();
    upper[n - 1] = [0.0, 0.0];
    let mut lower: Vec<Point2> = side.iter().map(|p| [p[0], -p[1]]).collect();
    lower[0] = [0.0, 0.0];
    Some(Contour2::Path {
        start: [chord, -te],
        segs: vec![
            Seg2::Line { to: [chord, te] },
            Seg2::Sampled {
                points: upper,
                // 1 - u runs upwards as u runs down; the samples are
                // distinct, so these are too.
                params: params.samples.iter().rev().map(|u| 1.0 - u).collect(),
                max_dev,
            },
            Seg2::Sampled {
                points: lower,
                params: params.samples.clone(),
                max_dev,
            },
        ],
    })
}

/// A rounded section as six sampled pieces: the lower side from the leading
/// edge to the trailing edge, then the upper side back. Each side is a
/// leading piece, a middle piece and a trailing piece, all sampled at the
/// shared `params.samples`.
///
/// With a flat of at least `params.min_flat`, the pieces are the quarter
/// circle of radius half the thickness, the flat (straight, its samples
/// evenly along it) and the other quarter circle. With a shorter one, the
/// section is the ellipse of the chord by the thickness, cut at
/// [`narrow_cut`] from each end. Every piece is smooth; the curvature jumps
/// only where pieces meet.
fn sampled_rounded_contour(chord: f64, thickness: f64, params: &SectionParams) -> Option<Contour2> {
    if !unit_samples(&params.samples) {
        return None;
    }
    let n = params.samples.len() - 1;
    let r = 0.5 * thickness;
    let flat = chord - thickness;
    let wide = above(flat, params.min_flat);
    // A point of the lower side at the ellipse parameter `psi` from the
    // leading edge (0) to the trailing edge (pi), for the ellipse rule, and
    // of a cap of radius `r` for a section with a flat.
    let a = 0.5 * chord;
    let on_ellipse = |psi: f64| -> Point2 {
        let (sin, cos) = det::sin_cos(psi);
        [a * (1.0 - cos), -r * sin]
    };
    let on_cap = |psi: f64| -> Point2 {
        let (sin, cos) = det::sin_cos(psi);
        [r * (1.0 - cos), -r * sin]
    };
    // The three pieces of the lower side, each from its first sample to its
    // last, with the stated corners exactly at the joins.
    let cut = narrow_cut(thickness, params.min_flat);
    let lead_end: Point2 = if wide { [r, -r] } else { on_ellipse(cut) };
    let trail_start: Point2 = if wide {
        [chord - r, -r]
    } else {
        [chord - lead_end[0], lead_end[1]]
    };
    let piece = |k: usize, s: f64, which: usize| -> Point2 {
        // The ends of every piece are put exactly where the pieces meet.
        if k == 0 {
            return [[0.0, 0.0], lead_end, trail_start][which];
        }
        if k == n {
            return [lead_end, trail_start, [chord, 0.0]][which];
        }
        match (which, wide) {
            (0, true) => on_cap(FRAC_PI_2 * s),
            (1, true) => [r + s * flat, -r],
            (2, true) => {
                let p = on_cap(FRAC_PI_2 * (1.0 - s));
                [chord - p[0], p[1]]
            }
            (0, false) => on_ellipse(cut * s),
            (1, false) => on_ellipse(cut + s * (PI - 2.0 * cut)),
            _ => on_ellipse(PI - cut * (1.0 - s)),
        }
    };
    let lower: Vec<Vec<Point2>> = (0..3)
        .map(|which| {
            params
                .samples
                .iter()
                .enumerate()
                .map(|(k, s)| piece(k, *s, which))
                .map(|p| [p[0], p[1] + 0.0])
                .collect()
        })
        .collect();
    // The upper side is the lower one mirrored about the chord line and run
    // backwards: the trailing piece first.
    let upper: Vec<Vec<Point2>> = lower
        .iter()
        .rev()
        .map(|pts| pts.iter().rev().map(|p| [p[0], -p[1] + 0.0]).collect())
        .collect();
    let max_dev = params.max_dev;
    let segs = lower
        .into_iter()
        .chain(upper)
        .map(|points| Seg2::Sampled {
            points,
            params: params.samples.clone(),
            max_dev,
        })
        .collect();
    Some(Contour2::Path {
        start: [0.0, 0.0],
        segs,
    })
}

/// Where an ellipse-rule section is cut into its three pieces, from each
/// end, as an angle `cut` of the ellipse's parameter, a little short of a
/// quarter turn: the middle piece's ends sit `share tol` above the widest
/// point (`r (1 - sin cut)`), and it spans `cos cut` of the chord.
///
/// The cut is one angle for every station of a fin, so a band between two
/// ellipse-rule stations is the ellipse rule at every height. A band
/// between a section with a flat (quarter caps, flat at `-r`) and one
/// without joins the flat's samples to the middle piece's, at most
/// `share tol` above the flat, and the cap's sample at `pi/2 s` to the
/// ellipse's at `cut s`: an angle at most `pi/2 - cut` apart on circles of
/// radius `r` where the ellipse is widest, which strays a quarter of that
/// (`r (pi/2 - cut)^2 / 8`). `tol` is ten `min_flat`s ([`MIN_FLAT_SHARE`]).
/// A larger share would make the narrowest section's middle piece longer,
/// at the cost of that band; the cut is never short of an eighth of a turn.
fn narrow_cut(thickness: f64, min_flat: f64) -> f64 {
    let r = 0.5 * thickness;
    let tol = min_flat / MIN_FLAT_SHARE;
    det::asin((1.0 - NARROW_SHARE * tol / r).max(det::sqrt(0.5)))
}

/// One station of a fin: a height along the span and the chord there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpanStation {
    /// Height above the root, metres.
    pub y: f64,
    /// Leading edge, metres aft of the root leading edge.
    pub x_le: f64,
    /// Chord, metres; always positive.
    pub chord: f64,
}

/// The stations a fin is lofted through.
#[derive(Debug, Clone, PartialEq)]
pub struct SpanStations {
    /// Root to tip, at least two. Within a run (see `breaks`) `y` is
    /// strictly increasing; across a break it does not decrease.
    pub stations: Vec<SpanStation>,
    /// Indexes into `stations` at which a new loft starts, increasing; empty
    /// unless the outline is stepped (its leading or trailing edge jumps at
    /// some height). No one ruled surface passes a step, so the fin is one
    /// loft below it and another above it, each ending in the section its
    /// own side of the step has there; the two share the part of that plane
    /// both sections cover.
    pub breaks: Vec<usize>,
    /// The outline the lofts must be cut down to, counter-clockwise, in the
    /// frame of [`crate::contours::fin_outline`]; empty when the lofts
    /// through the stations are the planform already. It is filled for a
    /// freeform planform that is notched (a chordwise line crosses its
    /// outline more than twice). The stations then follow the envelope of
    /// the outline, the whole extent of each chordwise line, which is the
    /// chord the model takes the section over
    /// ([`crate::section::profile_moments`]).
    pub planform: Vec<Point2>,
}

impl SpanStations {
    /// The stations of each loft, root to tip: one run, and one more per
    /// break.
    /// cite: n/a slices of the station list, no physics
    #[must_use]
    pub fn runs(&self) -> Vec<&[SpanStation]> {
        let mut runs = Vec::with_capacity(self.breaks.len() + 1);
        let mut from = 0;
        for at in self.breaks.iter().copied().chain([self.stations.len()]) {
            if at > from && at <= self.stations.len() {
                runs.push(&self.stations[from..at]);
                from = at;
            }
        }
        runs
    }
}

/// `a > b`. Its negation also holds for a value that is not a number, so
/// one test turns away what is too small and what is not a length at all.
pub(crate) fn above(a: f64, b: f64) -> bool {
    a > b
}

fn clean_tol(tol: f64) -> f64 {
    if tol.is_finite() && tol > MERGE {
        tol
    } else {
        MERGE
    }
}

/// How far a pointed end is cut back along the span, in a band `height`
/// tall whose other end has the chord `far_chord`.
fn point_cut(tol: f64, height: f64, far_chord: f64) -> f64 {
    let by_chord = if far_chord > 0.0 {
        height * (MIN_CUT_CHORD / far_chord)
    } else {
        0.0
    };
    (POINT_CUT * clean_tol(tol)).max(by_chord).min(0.5 * height)
}

/// The heights along the span at which a fin needs a section, root to tip,
/// with the leading edge and chord at each: two for a trapezoid, one per
/// span sample for an elliptical fin (equal steps of the ellipse's
/// parameter, as many as hold the chord tolerance `tol`, metres), and one
/// per corner height of a freeform outline. Between two stations the leading
/// and trailing edges are straight. A `rounded` fin gets one more wherever
/// its chord passes through its thickness, where its section changes rule.
///
/// A pointed end is cut short (see the module notes), so every chord is
/// positive.
///
/// `None` for a shape that is not a planar fin set, and for a fin with no
/// span, no area, a negative chord or a value that is not finite.
/// cite: n/a span stations of a planform outline, no physics
#[must_use]
pub fn span_stations(planform: &EvalShape, tol: f64) -> Option<SpanStations> {
    let (fins, stations) = match planform {
        EvalShape::TrapezoidalFinSet {
            fins,
            root_chord,
            tip_chord,
            span,
            sweep,
        } => (
            fins,
            trapezoid_stations(*root_chord, *tip_chord, *span, *sweep, tol)?,
        ),
        EvalShape::EllipticalFinSet {
            fins,
            root_chord,
            span,
        } => (fins, elliptical_stations(*root_chord, *span, tol)?),
        EvalShape::FreeformFinSet { fins, points } => (fins, freeform_stations(points, tol)?),
        _ => return None,
    };
    if fins.cross_section == FinCrossSection::Rounded {
        Some(with_crossings(stations, fins.thickness))
    } else {
        Some(stations)
    }
}

/// `stations` with one more wherever the chord passes through `thickness`
/// between two neighbours. A rounded section changes its rule there (flats
/// and half-round edges above, an ellipse below), and a ruled surface
/// follows the rule on both sides only when it has a station at the change.
fn with_crossings(given: SpanStations, thickness: f64) -> SpanStations {
    if !(thickness.is_finite() && thickness > MERGE) {
        return given;
    }
    let mut out = SpanStations {
        stations: Vec::with_capacity(given.stations.len() + 2),
        breaks: Vec::with_capacity(given.breaks.len()),
        planform: given.planform,
    };
    for (k, b) in given.stations.iter().enumerate() {
        if given.breaks.contains(&k) {
            out.breaks.push(out.stations.len());
        } else if k > 0 {
            let a = &given.stations[k - 1];
            let (over_a, over_b) = (a.chord - thickness, b.chord - thickness);
            if (over_a > MERGE && over_b < -MERGE) || (over_a < -MERGE && over_b > MERGE) {
                let f = over_a / (a.chord - b.chord);
                let y = a.y + (b.y - a.y) * f;
                if y > a.y && y < b.y {
                    out.stations.push(SpanStation {
                        y,
                        x_le: a.x_le + (b.x_le - a.x_le) * f,
                        chord: thickness,
                    });
                }
            }
        }
        out.stations.push(*b);
    }
    out
}

fn plain(stations: Vec<SpanStation>) -> Option<SpanStations> {
    (stations.len() >= 2).then_some(SpanStations {
        stations,
        breaks: Vec::new(),
        planform: Vec::new(),
    })
}

fn trapezoid_stations(
    root_chord: f64,
    tip_chord: f64,
    span: f64,
    sweep: f64,
    tol: f64,
) -> Option<SpanStations> {
    // A negated comparison also turns away NaN.
    if !(root_chord >= 0.0
        && tip_chord >= 0.0
        && root_chord.is_finite()
        && tip_chord.is_finite()
        && span.is_finite()
        && span > MERGE
        && sweep.is_finite())
    {
        return None;
    }
    if root_chord <= MERGE && tip_chord <= MERGE {
        return None;
    }
    // The edges are straight from root to tip; a pointed end is cut back
    // along them.
    let at = |y: f64| {
        let f = y / span;
        SpanStation {
            y,
            x_le: sweep * f,
            chord: root_chord + (tip_chord - root_chord) * f,
        }
    };
    let root = if root_chord > MERGE {
        SpanStation {
            y: 0.0,
            x_le: 0.0,
            chord: root_chord,
        }
    } else {
        at(point_cut(tol, span, tip_chord))
    };
    let tip = if tip_chord > MERGE {
        SpanStation {
            y: span,
            x_le: sweep,
            chord: tip_chord,
        }
    } else {
        at(span - point_cut(tol, span, root_chord))
    };
    plain(vec![root, tip])
}

fn elliptical_stations(root_chord: f64, span: f64, tol: f64) -> Option<SpanStations> {
    if !(root_chord.is_finite() && span.is_finite() && root_chord > MERGE && span > MERGE) {
        return None;
    }
    // The ruled surface between two stations is a chord of the planform's
    // curve, and a loft through the stations samples the sections and the
    // twist of its bands with the rest of the tolerance: the stations take
    // a quarter of it (C7).
    let n = quarter_steps(
        (0.5 * root_chord).max(span),
        clean_tol(PLANFORM_SHARE * tol),
    );
    // The tip has no chord: the last station is on the ellipse a little
    // below it.
    let cut = (POINT_CUT * clean_tol(tol)).min(0.5 * span);
    let y_end = span - cut;
    let q = y_end / span;
    let end_chord = root_chord * det::sqrt((1.0 - q) * (1.0 + q));
    let mut stations = Vec::with_capacity(n + 1);
    for k in 0..n {
        let (sin, cos) = if k == 0 {
            (0.0, 1.0)
        } else {
            det::sin_cos(FRAC_PI_2 * (k as f64 / n as f64))
        };
        let (y, chord) = (span * sin, root_chord * cos);
        if y >= y_end || chord <= end_chord {
            break;
        }
        stations.push(SpanStation {
            y,
            x_le: 0.5 * (root_chord - chord),
            chord,
        });
    }
    if !above(end_chord, 0.0) {
        return None;
    }
    stations.push(SpanStation {
        y: y_end,
        x_le: 0.5 * (root_chord - end_chord),
        chord: end_chord,
    });
    plain(stations)
}

/// The strip of a planform between two neighbouring corner heights: the
/// extent of the outline just above `ya` and just below `yb`. Between them
/// both ends of the extent are straight.
#[derive(Debug, Clone, Copy)]
struct Band {
    ya: f64,
    yb: f64,
    lo_a: f64,
    hi_a: f64,
    lo_b: f64,
    hi_b: f64,
    /// Edges of the outline that cross the band.
    crossings: usize,
}

impl Band {
    fn height(&self) -> f64 {
        self.yb - self.ya
    }

    /// The station at height `y` inside the band.
    fn at(&self, y: f64) -> SpanStation {
        let f = (y - self.ya) / self.height();
        let lo = self.lo_a + (self.lo_b - self.lo_a) * f;
        let hi = self.hi_a + (self.hi_b - self.hi_a) * f;
        SpanStation {
            y,
            x_le: lo,
            chord: hi - lo,
        }
    }

    /// The station at the band's lower edge, cut back when it is a point.
    fn bottom_station(&self, tol: f64) -> SpanStation {
        let chord = self.hi_a - self.lo_a;
        if chord > MERGE {
            SpanStation {
                y: self.ya,
                x_le: self.lo_a,
                chord,
            }
        } else {
            self.at(self.ya + point_cut(tol, self.height(), self.hi_b - self.lo_b))
        }
    }

    /// The station at the band's upper edge, cut back when it is a point.
    fn top_station(&self, tol: f64) -> SpanStation {
        let chord = self.hi_b - self.lo_b;
        if chord > MERGE {
            SpanStation {
                y: self.yb,
                x_le: self.lo_b,
                chord,
            }
        } else {
            self.at(self.yb - point_cut(tol, self.height(), self.hi_a - self.lo_a))
        }
    }
}

/// The outline without repeated points, counter-clockwise. `None` when
/// fewer than three corners remain, a value is not finite, a corner is
/// below the root line, or the outline has no area.
fn clean_outline(points: &[Point2]) -> Option<Vec<Point2>> {
    if !points
        .iter()
        .all(|p| p[0].is_finite() && p[1].is_finite() && p[1] >= -MERGE)
    {
        return None;
    }
    let near = |a: Point2, b: Point2| (a[0] - b[0]).abs() <= MERGE && (a[1] - b[1]).abs() <= MERGE;
    let mut poly: Vec<Point2> = Vec::with_capacity(points.len());
    for p in points {
        if !poly.last().is_some_and(|l| near(*l, *p)) {
            poly.push(*p);
        }
    }
    while poly.len() > 1 && near(poly[0], poly[poly.len() - 1]) {
        poly.pop();
    }
    let n = poly.len();
    if n < 3 {
        return None;
    }
    let twice_area: f64 = (0..n)
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    if !twice_area.is_finite() || twice_area == 0.0 {
        return None;
    }
    if twice_area < 0.0 {
        poly.reverse();
    }
    Some(poly)
}

/// Index of the height in `levels` (sorted) nearest to `y`.
fn level_of(levels: &[f64], y: f64) -> usize {
    let above = levels.partition_point(|l| *l < y);
    if above == 0 {
        0
    } else if above == levels.len() || y - levels[above - 1] <= levels[above] - y {
        above - 1
    } else {
        above
    }
}

fn freeform_bands(poly: &[Point2]) -> Option<Vec<Band>> {
    let mut levels: Vec<f64> = poly.iter().map(|p| p[1]).collect();
    levels.sort_by(f64::total_cmp);
    levels.dedup_by(|later, kept| *later - *kept <= MERGE);
    if levels.len() < 2 {
        return None;
    }
    let level: Vec<usize> = poly.iter().map(|p| level_of(&levels, p[1])).collect();
    let n = poly.len();
    let mut bands = Vec::with_capacity(levels.len() - 1);
    for w in 0..levels.len() - 1 {
        let mut band = Band {
            ya: levels[w],
            yb: levels[w + 1],
            lo_a: f64::INFINITY,
            hi_a: f64::NEG_INFINITY,
            lo_b: f64::INFINITY,
            hi_b: f64::NEG_INFINITY,
            crossings: 0,
        };
        for i in 0..n {
            let j = (i + 1) % n;
            // `p` is the edge's lower end.
            let (p, q, lp, lq) = if level[i] <= level[j] {
                (poly[i], poly[j], level[i], level[j])
            } else {
                (poly[j], poly[i], level[j], level[i])
            };
            if !(lp <= w && lq > w) {
                continue;
            }
            // A corner on the band's edge gives its own x; a longer edge is
            // cut at the band's height.
            let at = |y: f64, at_level: usize| {
                if lp == at_level {
                    p[0]
                } else if lq == at_level {
                    q[0]
                } else {
                    p[0] + (q[0] - p[0]) * ((y - p[1]) / (q[1] - p[1]))
                }
            };
            let (xa, xb) = (at(band.ya, w), at(band.yb, w + 1));
            band.lo_a = band.lo_a.min(xa);
            band.hi_a = band.hi_a.max(xa);
            band.lo_b = band.lo_b.min(xb);
            band.hi_b = band.hi_b.max(xb);
            band.crossings += 1;
        }
        if band.crossings < 2 {
            return None;
        }
        bands.push(band);
    }
    Some(bands)
}

/// A station, whether it may be dropped when it lies on the straight run
/// between its neighbours, and whether a new loft starts at it.
type Marked = (SpanStation, bool, bool);

fn freeform_stations(points: &[Point2], tol: f64) -> Option<SpanStations> {
    let poly = clean_outline(points)?;
    let bands = freeform_bands(&poly)?;
    let notched = bands.iter().any(|b| b.crossings > 2);
    let first = bands[0];
    let last = bands[bands.len() - 1];
    let mut marked: Vec<Marked> = vec![(first.bottom_station(tol), false, false)];
    for pair in bands.windows(2) {
        let (below, above) = (pair[0], pair[1]);
        let same =
            (below.lo_b - above.lo_a).abs() <= MERGE && (below.hi_b - above.hi_a).abs() <= MERGE;
        if same {
            let chord = above.hi_a - above.lo_a;
            marked.push((
                SpanStation {
                    y: above.ya,
                    x_le: above.lo_a,
                    chord,
                },
                true,
                false,
            ));
            continue;
        }
        // A step: the edge jumps here. The loft below ends in its own
        // extent at this height and a new one starts in the extent above.
        marked.push((below.top_station(tol), false, false));
        marked.push((above.bottom_station(tol), false, true));
    }
    marked.push((last.top_station(tol), false, false));

    // Drop a station that sits on the straight run between the one kept
    // before it and the one after it: a corner height of a notch, where the
    // envelope does not turn. Its neighbours are in its own run, because a
    // station at a step is never dropped.
    let mut stations: Vec<SpanStation> = Vec::with_capacity(marked.len());
    let mut breaks: Vec<usize> = Vec::new();
    for (k, (station, droppable, starts)) in marked.iter().enumerate() {
        if *droppable
            && let (Some(prev), Some((next, _, _))) = (stations.last(), marked.get(k + 1))
            && on_run(prev, station, next)
        {
            continue;
        }
        if *starts {
            breaks.push(stations.len());
        }
        stations.push(*station);
    }
    if stations.iter().any(|s| !above(s.chord, 0.0)) {
        return None;
    }
    let mut out = plain(stations)?;
    out.breaks = breaks;
    if out
        .runs()
        .iter()
        .any(|run| run.len() < 2 || run.windows(2).any(|w| !above(w[1].y, w[0].y)))
    {
        return None;
    }
    if notched {
        out.planform = poly;
    }
    Some(out)
}

/// True when `mid` has the leading and trailing edge that the straight run
/// from `a` to `b` has at its height.
fn on_run(a: &SpanStation, mid: &SpanStation, b: &SpanStation) -> bool {
    let f = (mid.y - a.y) / (b.y - a.y);
    let lo = a.x_le + (b.x_le - a.x_le) * f;
    let hi = (a.x_le + a.chord) + ((b.x_le + b.chord) - (a.x_le + a.chord)) * f;
    (lo - mid.x_le).abs() <= MERGE && (hi - (mid.x_le + mid.chord)).abs() <= MERGE
}

#[cfg(test)]
mod tests {
    use rw_model::EvalFinCommon;

    use super::*;
    use crate::section::section_thickness;

    const TOL: f64 = 1.0e-5;
    const ALL: [FinCrossSection; 4] = [
        FinCrossSection::Square,
        FinCrossSection::Rounded,
        FinCrossSection::Airfoil,
        FinCrossSection::Wedge,
    ];

    fn common() -> EvalFinCommon {
        EvalFinCommon {
            count: 3,
            thickness: 0.003,
            cross_section: FinCrossSection::Airfoil,
            cant: 0.0,
            fillet_radius: 0.0,
            tab: None,
        }
    }

    fn trapezoid(root: f64, tip: f64, span: f64, sweep: f64) -> EvalShape {
        EvalShape::TrapezoidalFinSet {
            fins: common(),
            root_chord: root,
            tip_chord: tip,
            span,
            sweep,
        }
    }

    fn freeform(points: &[Point2]) -> EvalShape {
        EvalShape::FreeformFinSet {
            fins: common(),
            points: points.to_vec(),
        }
    }

    /// The contour as a polygon: lines by their ends, sampled segments by
    /// every point, arcs by 64 steps.
    fn polygon(c: &Contour2) -> Vec<Point2> {
        let Contour2::Path { start, segs } = c else {
            panic!("not a path");
        };
        let mut out = vec![*start];
        let mut at = *start;
        for s in segs {
            match s {
                Seg2::Line { to } => out.push(*to),
                Seg2::Sampled { points, .. } => out.extend(points[1..].iter().copied()),
                Seg2::Arc {
                    to,
                    center,
                    radius,
                    ccw,
                } => {
                    assert!(*ccw);
                    let a0 = (at[1] - center[1]).atan2(at[0] - center[0]);
                    let mut a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                    if a1 <= a0 {
                        a1 += 2.0 * PI;
                    }
                    for k in 1..64 {
                        let a = a0 + (a1 - a0) * f64::from(k) / 64.0;
                        out.push([center[0] + radius * a.cos(), center[1] + radius * a.sin()]);
                    }
                    out.push(*to);
                }
            }
            at = s.end().unwrap();
        }
        out.pop();
        out
    }

    fn area(p: &[Point2]) -> f64 {
        let n = p.len();
        0.5 * (0..n)
            .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
            .sum::<f64>()
    }

    fn kinds(c: &Contour2) -> Vec<&'static str> {
        let Contour2::Path { segs, .. } = c else {
            panic!("not a path");
        };
        segs.iter()
            .map(|s| match s {
                Seg2::Line { .. } => "line",
                Seg2::Arc { .. } => "arc",
                Seg2::Sampled { .. } => "sampled",
            })
            .collect()
    }

    #[test]
    fn section_typed_thickness_is_the_mass_rule_to_the_bit() {
        for kind in ALL {
            for k in -5..=1005 {
                let xi = f64::from(k) / 1000.0;
                assert_eq!(
                    section_thickness_det(kind, xi).to_bits(),
                    section_thickness(kind, xi).to_bits(),
                    "{kind:?} at {xi}"
                );
            }
        }
    }

    #[test]
    fn section_typed_quarter_steps_follow_circle_segments() {
        use crate::segments::circle_segments;
        for (r, tol) in [(0.049, 1e-5), (0.009, 1e-5), (0.0015, 1e-5), (0.1, 1e-6)] {
            assert_eq!(quarter_steps(r, tol) * 4, circle_segments(r, tol) as usize);
        }
        assert_eq!(quarter_steps(0.0015, 1.0), MIN_QUARTER_STEPS);
        assert_eq!(quarter_steps(f64::NAN, 1e-5), MIN_QUARTER_STEPS);
        assert_eq!(quarter_steps(1.0e9, 1e-9), MAX_QUARTER_STEPS);
    }

    #[test]
    fn section_typed_airfoil_is_a_line_and_two_curves() {
        // The kit's airfoil fin at its root: 100 mm chord, 6 mm thick.
        let (c, t) = (0.1, 0.006);
        let params = section_params(FinCrossSection::Airfoil, c, t, TOL);
        assert!(params.max_dev <= 0.5 * TOL, "{}", params.max_dev);
        assert!(params.samples.len() > 20);
        let contour = section_contour(FinCrossSection::Airfoil, c, t, &params).unwrap();
        contour.validate(1e-12).unwrap();
        assert_eq!(kinds(&contour), ["line", "sampled", "sampled"]);
        let p = polygon(&contour);
        // Counter-clockwise, and the model's 0.68508 of the slab to within
        // the sampling: the polygon is inscribed, so never more.
        let a = area(&p);
        let exact = 0.685_083_333 * c * t;
        assert!(a > 0.0 && a < exact, "{a} against {exact}");
        assert!(exact - a < 2.0 * params.max_dev * 2.0 * c, "{a} {exact}");
        // 1.0003 of the thickness at its thickest (R3.3's stated exception),
        // 0.021 of it at the trailing edge, and a point at the nose.
        let top = p.iter().map(|q| q[1]).fold(0.0, f64::max);
        let bottom = p.iter().map(|q| q[1]).fold(0.0, f64::min);
        assert!((top / (0.5 * t) - 1.0003).abs() < 1e-4, "{top}");
        assert_eq!(top, -bottom);
        assert_eq!(p[0][0], c);
        assert!((p[0][1] + 0.5 * t * 0.021).abs() < 1e-15, "{}", p[0][1]);
        assert!(p.contains(&[0.0, 0.0]));
        assert_eq!(p.iter().map(|q| q[0]).fold(0.0, f64::max), c);
        assert_eq!(p.iter().map(|q| q[0]).fold(1.0, f64::min), 0.0);
    }

    #[test]
    fn section_typed_stations_share_parameters() {
        let t = 0.006;
        for kind in ALL {
            let params = section_params_between(kind, 0.04, 0.1, t, TOL);
            let root = section_contour(kind, 0.1, t, &params).unwrap();
            let tip = section_contour(kind, 0.04, t, &params).unwrap();
            root.validate(1e-12).unwrap();
            tip.validate(1e-12).unwrap();
            assert_eq!(kinds(&root), kinds(&tip), "{kind:?}");
            let (Contour2::Path { segs: a, .. }, Contour2::Path { segs: b, .. }) = (&root, &tip)
            else {
                panic!()
            };
            for (a, b) in a.iter().zip(b) {
                if let (Seg2::Sampled { params: pa, .. }, Seg2::Sampled { params: pb, .. }) = (a, b)
                {
                    assert_eq!(pa, pb, "{kind:?}");
                }
            }
            assert!(area(&polygon(&root)) > area(&polygon(&tip)));
        }
        // Parameters for another kind or thickness draw nothing.
        let params = section_params(FinCrossSection::Wedge, 0.1, t, TOL);
        assert!(section_contour(FinCrossSection::Airfoil, 0.1, t, &params).is_none());
        assert!(section_contour(FinCrossSection::Wedge, 0.1, 0.004, &params).is_none());
        assert!(section_contour(FinCrossSection::Wedge, 0.0, t, &params).is_none());
        assert!(section_contour(FinCrossSection::Wedge, f64::NAN, t, &params).is_none());
    }

    #[test]
    fn section_typed_square_and_wedge_are_lines() {
        let (c, t) = (0.06, 0.003);
        let sq = section_params(FinCrossSection::Square, c, t, TOL);
        let square = section_contour(FinCrossSection::Square, c, t, &sq).unwrap();
        assert_eq!(kinds(&square), ["line"; 4]);
        assert!((area(&polygon(&square)) - c * t).abs() < 1e-18);
        let w = section_params(FinCrossSection::Wedge, c, t, TOL);
        let wedge = section_contour(FinCrossSection::Wedge, c, t, &w).unwrap();
        assert_eq!(kinds(&wedge), ["line"; 3]);
        assert_eq!(polygon(&wedge), [[0.0, 0.0], [c, -0.5 * t], [c, 0.5 * t]]);
        assert!((area(&polygon(&wedge)) - 0.5 * c * t).abs() < 1e-18);
    }

    #[test]
    fn section_typed_rounded_keeps_arcs_while_the_chord_allows() {
        let (c, t) = (0.06, 0.003);
        let params = section_params(FinCrossSection::Rounded, c, t, TOL);
        assert!(!params.sampled_caps && params.samples.is_empty());
        let contour = section_contour(FinCrossSection::Rounded, c, t, &params).unwrap();
        contour.validate(1e-12).unwrap();
        assert_eq!(kinds(&contour), ["line", "arc", "line", "arc"]);
        // The stadium: t c - (1 - pi/4) t^2.
        let stadium = t * c - (1.0 - PI / 4.0) * t * t;
        assert!((area(&polygon(&contour)) - stadium).abs() < 1e-4 * stadium);
        // Arcs cannot draw a chord at or under the thickness.
        assert!(section_contour(FinCrossSection::Rounded, t, t, &params).is_none());
        assert!(section_contour(FinCrossSection::Rounded, 0.5 * t, t, &params).is_none());
    }

    #[test]
    fn section_typed_rounded_crossing_the_thickness_is_sampled_everywhere() {
        let t = 0.003;
        let params = section_params_between(FinCrossSection::Rounded, 0.001, 0.06, t, TOL);
        assert!(params.sampled_caps);
        // An even count, so both ends of every piece are fit points of a
        // spline through alternate samples.
        assert_eq!((params.samples.len() - 1) % 2, 0);
        assert!(params.max_dev <= 0.5 * TOL);
        assert_eq!(params.min_flat, 0.1 * TOL);
        let short = t + 0.5 * params.min_flat;
        for chord in [0.06, 0.0031, short, t, 0.002, 0.0001] {
            let contour = section_contour(FinCrossSection::Rounded, chord, t, &params).unwrap();
            contour.validate(1e-12).unwrap();
            assert_eq!(kinds(&contour), ["sampled"; 6], "{chord}");
            let wide = chord - t > params.min_flat;
            let exact = if wide {
                t * chord - (1.0 - PI / 4.0) * t * t
            } else {
                PI / 4.0 * chord * t
            };
            let a = area(&polygon(&contour));
            // Inscribed, and short by no more than the deviation bound along
            // the outline.
            let around = 2.0 * (chord + t);
            assert!(
                a < exact && exact - a < params.max_dev * around,
                "{chord}: {a} {exact}"
            );
            let Contour2::Path { segs, .. } = &contour else {
                panic!()
            };
            let piece = |k: usize| match &segs[k] {
                Seg2::Sampled { points, params, .. } => (points.clone(), params.clone()),
                other => panic!("{other:?}"),
            };
            // The lower side runs from the leading edge to the trailing
            // edge in three pieces, the upper side back in three.
            let (lead, p0) = piece(0);
            let (middle, _) = piece(1);
            let (trail, _) = piece(2);
            assert_eq!(p0, params.samples);
            assert_eq!(lead[0], [0.0, 0.0]);
            assert_eq!(trail[trail.len() - 1], [chord, 0.0]);
            assert_eq!(*lead.last().unwrap(), middle[0]);
            assert_eq!(*middle.last().unwrap(), trail[0]);
            let length = middle[middle.len() - 1][0] - middle[0][0];
            if wide {
                // The middle piece is the flat: straight, from cap to cap.
                assert!(middle.iter().all(|p| p[1] == -0.5 * t), "{chord}");
                assert!((length - (chord - t)).abs() < 1e-15, "{chord}: {length}");
            } else {
                // The ellipse's middle, a little either side of its widest:
                // never a point, and at most a share of the tolerance above
                // where a flat would be.
                let k = det::cos(narrow_cut(t, params.min_flat));
                assert!(
                    (length - k * chord).abs() < 1e-12 * chord,
                    "{chord}: {length}"
                );
                assert!(k > 0.01 && k < 0.1, "{k}");
                let lift = middle[0][1] + 0.5 * t;
                assert!((lift - NARROW_SHARE * TOL).abs() < 1e-15, "{chord}: {lift}");
            }
            // The upper side mirrors the lower one.
            let (top_lead, _) = piece(5);
            let mirrored: Vec<Point2> = lead.iter().rev().map(|p| [p[0], -p[1] + 0.0]).collect();
            assert_eq!(top_lead, mirrored, "{chord}");
        }
    }

    #[test]
    fn section_typed_trapezoid_has_two_stations() {
        let s = span_stations(&trapezoid(0.1, 0.04, 0.08, 0.05), TOL).unwrap();
        assert!(s.planform.is_empty());
        assert_eq!(
            s.stations,
            [
                SpanStation {
                    y: 0.0,
                    x_le: 0.0,
                    chord: 0.1
                },
                SpanStation {
                    y: 0.08,
                    x_le: 0.05,
                    chord: 0.04
                },
            ]
        );
        assert!(span_stations(&trapezoid(0.1, 0.04, 0.0, 0.05), TOL).is_none());
        assert!(span_stations(&trapezoid(0.0, 0.0, 0.08, 0.05), TOL).is_none());
        assert!(span_stations(&trapezoid(-0.1, 0.04, 0.08, 0.05), TOL).is_none());
        assert!(span_stations(&trapezoid(0.1, f64::NAN, 0.08, 0.05), TOL).is_none());
    }

    #[test]
    fn section_typed_pointed_tip_is_cut_a_tenth_of_the_tolerance_short() {
        let s = span_stations(&trapezoid(0.1, 0.0, 0.08, 0.05), TOL).unwrap();
        let tip = s.stations[1];
        assert!((tip.y - (0.08 - 0.1 * TOL)).abs() < 1e-15, "{}", tip.y);
        // On the straight edges of the triangle.
        assert!((tip.chord - 0.1 * (0.1 * TOL) / 0.08).abs() < 1e-15);
        assert!((tip.x_le - 0.05 * tip.y / 0.08).abs() < 1e-15);
        // A slender fin keeps a chord the grid can hold.
        let s = span_stations(&trapezoid(0.001, 0.0, 0.5, 0.0), TOL).unwrap();
        assert!(s.stations[1].chord >= MIN_CUT_CHORD * (1.0 - 1e-12));
        assert!(s.stations[1].y < 0.5);
    }

    #[test]
    fn section_typed_elliptical_stations_lie_on_the_ellipse() {
        let (c, span) = (0.1, 0.08);
        let shape = EvalShape::EllipticalFinSet {
            fins: common(),
            root_chord: c,
            span,
        };
        let s = span_stations(&shape, TOL).unwrap();
        assert!(s.planform.is_empty());
        let n = quarter_steps(span.max(0.5 * c), PLANFORM_SHARE * TOL);
        assert_eq!(s.stations.len(), n + 1);
        assert_eq!(
            s.stations[0],
            SpanStation {
                y: 0.0,
                x_le: 0.0,
                chord: c
            }
        );
        for w in s.stations.windows(2) {
            assert!(w[1].y > w[0].y && w[1].chord < w[0].chord);
        }
        for st in &s.stations {
            // (2 x / c - 1)^2 + (y / s)^2 = 1 at both edges.
            let on = |x: f64| (2.0 * x / c - 1.0).powi(2) + (st.y / span).powi(2);
            assert!((on(st.x_le) - 1.0).abs() < 1e-12);
            assert!((on(st.x_le + st.chord) - 1.0).abs() < 1e-12);
        }
        let tip = s.stations[n];
        assert!((tip.y - (span - 0.1 * TOL)).abs() < 1e-15);
        assert!(tip.chord > 1e-4 && tip.chord < 1e-3, "{}", tip.chord);
    }

    #[test]
    fn section_typed_freeform_takes_a_station_at_each_corner_height() {
        // A swept quadrilateral with its tip corners at two heights.
        let s = span_stations(
            &freeform(&[[0.0, 0.0], [0.03, 0.06], [0.07, 0.08], [0.1, 0.0]]),
            TOL,
        )
        .unwrap();
        assert!(s.planform.is_empty());
        let ys: Vec<f64> = s.stations.iter().map(|st| st.y).collect();
        assert_eq!(ys.len(), 3);
        assert_eq!((ys[0], ys[1]), (0.0, 0.06));
        // The top corner is a point: cut back.
        assert!((ys[2] - (0.08 - 0.1 * TOL)).abs() < 1e-15);
        assert_eq!(s.stations[0].chord, 0.1);
        // At 60 mm: leading edge at the corner, trailing edge on the long
        // side from (70, 80) to (100, 0).
        assert_eq!(s.stations[1].x_le, 0.03);
        let te = 0.07 + 0.03 * 0.25;
        assert!((s.stations[1].x_le + s.stations[1].chord - te).abs() < 1e-15);
        // The same outline given the other way round.
        let r = span_stations(
            &freeform(&[[0.1, 0.0], [0.07, 0.08], [0.03, 0.06], [0.0, 0.0]]),
            TOL,
        )
        .unwrap();
        assert_eq!(r, s);
        // No area, or a corner under the root line: no stations.
        assert!(span_stations(&freeform(&[[0.0, 0.0], [0.05, 0.0], [0.1, 0.0]]), TOL).is_none());
        assert!(span_stations(&freeform(&[[0.0, 0.0], [0.05, -0.01], [0.1, 0.0]]), TOL).is_none());
    }

    #[test]
    fn section_typed_notched_freeform_follows_the_envelope() {
        // section.rs's notched rectangle: 200 x 100 mm with a 100 x 50 mm
        // notch cut into the tip.
        let points = [
            [0.0, 0.0],
            [0.0, 0.1],
            [0.05, 0.1],
            [0.05, 0.05],
            [0.15, 0.05],
            [0.15, 0.1],
            [0.2, 0.1],
            [0.2, 0.0],
        ];
        let s = span_stations(&freeform(&points), TOL).unwrap();
        // The envelope is the whole rectangle: the notch's corner height
        // needs no station.
        assert_eq!(
            s.stations,
            [
                SpanStation {
                    y: 0.0,
                    x_le: 0.0,
                    chord: 0.2
                },
                SpanStation {
                    y: 0.1,
                    x_le: 0.0,
                    chord: 0.2
                },
            ]
        );
        // The outline to cut the loft down to, counter-clockwise.
        assert_eq!(s.planform.len(), 8);
        assert!(area(&s.planform) > 0.0);
        assert!((area(&s.planform) - 0.015).abs() < 1e-15);
    }

    #[test]
    fn section_typed_stepped_freeform_is_a_loft_on_each_side_of_the_step() {
        // 100 mm of chord up to 40 mm, then 50 mm of chord from x = 20 mm.
        let points = [
            [0.0, 0.0],
            [0.0, 0.04],
            [0.02, 0.04],
            [0.02, 0.08],
            [0.07, 0.08],
            [0.07, 0.04],
            [0.1, 0.04],
            [0.1, 0.0],
        ];
        let s = span_stations(&freeform(&points), TOL).unwrap();
        // No chordwise line crosses the outline more than twice: the two
        // lofts are the planform, with nothing to cut away.
        assert!(s.planform.is_empty());
        assert_eq!(s.breaks, [2]);
        let station = |y, x_le, chord| SpanStation { y, x_le, chord };
        let runs = s.runs();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0], [station(0.0, 0.0, 0.1), station(0.04, 0.0, 0.1)]);
        assert_eq!(runs[1].len(), 2);
        for (st, (y, x_le, chord)) in runs[1].iter().zip([(0.04, 0.02, 0.05), (0.08, 0.02, 0.05)]) {
            assert_eq!(st.y, y);
            assert!((st.x_le - x_le).abs() < 1e-15, "{st:?}");
            assert!((st.chord - chord).abs() < 1e-15, "{st:?}");
        }
        // A plain outline is one run.
        let plain = span_stations(&trapezoid(0.1, 0.04, 0.08, 0.05), TOL).unwrap();
        assert!(plain.breaks.is_empty());
        assert_eq!(plain.runs(), [&plain.stations[..]]);
    }

    #[test]
    fn section_typed_rounded_fin_has_a_station_where_its_chord_is_its_thickness() {
        // 20 mm of chord at the root, 2 mm at the tip, 6 mm thick over 60 mm.
        let rounded = |thickness: f64| EvalShape::TrapezoidalFinSet {
            fins: EvalFinCommon {
                cross_section: FinCrossSection::Rounded,
                thickness,
                ..common()
            },
            root_chord: 0.02,
            tip_chord: 0.002,
            span: 0.06,
            sweep: 0.009,
        };
        let s = span_stations(&rounded(0.006), TOL).unwrap();
        assert_eq!(s.stations.len(), 3);
        let mid = s.stations[1];
        assert_eq!(mid.chord, 0.006);
        assert!((mid.y - 0.06 * 14.0 / 18.0).abs() < 1e-15, "{mid:?}");
        assert!((mid.x_le - 0.009 * 14.0 / 18.0).abs() < 1e-15, "{mid:?}");
        // A chord that stays on one side of the thickness needs none.
        assert_eq!(
            span_stations(&rounded(0.001), TOL).unwrap().stations.len(),
            2
        );
        assert_eq!(
            span_stations(&rounded(0.03), TOL).unwrap().stations.len(),
            2
        );
        // Nor does any other section.
        let mut wedge = rounded(0.006);
        if let EvalShape::TrapezoidalFinSet { fins, .. } = &mut wedge {
            fins.cross_section = FinCrossSection::Wedge;
        }
        assert_eq!(span_stations(&wedge, TOL).unwrap().stations.len(), 2);
    }

    #[test]
    fn section_typed_other_kinds_have_no_stations() {
        let tube = EvalShape::BodyTube {
            length: 0.2,
            od: 0.05,
            id: 0.048,
        };
        assert!(span_stations(&tube, TOL).is_none());
    }
}
