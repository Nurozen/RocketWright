//! How far a shaped fin's triangles stray from the model's surface (R3.2,
//! C7): every section on tapered, swept and sharp-tipped planforms, at
//! chord tolerances from 0.005 to 0.05 mm. The fin is produced flat and
//! evaluated by the mesh backend; points spread over every side triangle
//! are measured against the model's own fin, in closed form: the planform
//! of `rw_geom::fins` (a trapezoid, a half ellipse on the root chord, the
//! freeform points) and, at each height, the section of that height's chord
//! with the thickness rule of `rw_geom::section::section_thickness`.
//!
//! The distance of a point from the surface is measured in the plane of the
//! section through it, and where that is more than half the tolerance, also
//! to the sections a little above and below (the true distance, where the
//! surface leans along the span).
//!
//! `cargo test -p rw-solid --test loft_deviation` runs the sweep at 0.01
//! and 0.05 mm, and `-- --ignored` at every tolerance; `--nocapture` prints
//! the worst point of each case (a bound: a point whose distance in its
//! section plane is within the tolerance is taken at that distance).
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use rw_geom::section::section_thickness;
use rw_model::{
    EvalFinCommon, EvalOptions, EvalShape, EvaluatedModel, FinCrossSection, SourceSet, eval,
    parse_source_with_warnings,
};
use rw_solid::mesh::{MeshOptions, evaluate};
use rw_solid::produce::{ProduceCtx, produce};

const FIN: &str = "fins_airfoil";
const THICKNESS_M: f64 = 0.006;

const SECTIONS: [FinCrossSection; 4] = [
    FinCrossSection::Square,
    FinCrossSection::Rounded,
    FinCrossSection::Airfoil,
    FinCrossSection::Wedge,
];

const TOLERANCES: [f64; 4] = [0.005, 0.01, 0.02, 0.05];

fn kit_with(shape: EvalShape) -> EvaluatedModel {
    let text = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/printable-kit/rocket.rw.toml"
    ));
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("kit source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    let mut model = eval(&set, &EvalOptions::default());
    let c = model
        .components
        .iter_mut()
        .find(|c| c.id == FIN)
        .expect(FIN);
    c.shape = shape;
    model
}

fn common(section: FinCrossSection) -> EvalFinCommon {
    EvalFinCommon {
        count: 3,
        thickness: THICKNESS_M,
        cross_section: section,
        cant: 0.0,
        fillet_radius: 0.0,
        tab: None,
    }
}

/// A planform as the model draws it, millimetres: the shape, and the
/// leading and trailing edge at a height above the root.
#[derive(Clone, Copy)]
enum Planform {
    /// Root chord, tip chord, span, sweep (metres).
    Trapezoid([f64; 4]),
    /// Root chord, span (metres).
    Elliptical([f64; 2]),
    /// Points relative to the root leading edge (metres).
    Freeform(&'static [[f64; 2]]),
}

impl Planform {
    fn shape(self, section: FinCrossSection) -> EvalShape {
        let fins = common(section);
        match self {
            Planform::Trapezoid([root_chord, tip_chord, span, sweep]) => {
                EvalShape::TrapezoidalFinSet {
                    fins,
                    root_chord,
                    tip_chord,
                    span,
                    sweep,
                }
            }
            Planform::Elliptical([root_chord, span]) => EvalShape::EllipticalFinSet {
                fins,
                root_chord,
                span,
            },
            Planform::Freeform(points) => EvalShape::FreeformFinSet {
                fins,
                points: points.to_vec(),
            },
        }
    }

    /// Leading and trailing edge at height `y`, millimetres, or `None`
    /// above the fin.
    fn edges(self, y: f64) -> Option<(f64, f64)> {
        match self {
            Planform::Trapezoid([root, tip, span, sweep]) => {
                let (root, tip, span, sweep) = (root * 1e3, tip * 1e3, span * 1e3, sweep * 1e3);
                if !(0.0..=span).contains(&y) {
                    return None;
                }
                let f = y / span;
                let le = sweep * f;
                Some((le, le + root + (tip - root) * f))
            }
            Planform::Elliptical([root, span]) => {
                let (root, span) = (root * 1e3, span * 1e3);
                if !(0.0..=span).contains(&y) {
                    return None;
                }
                let q = y / span;
                let half = 0.5 * root * (1.0 - q * q).max(0.0).sqrt();
                Some((0.5 * root - half, 0.5 * root + half))
            }
            Planform::Freeform(points) => {
                // Every crossing of the outline with the line at `y`.
                let mut xs: Vec<f64> = Vec::new();
                let n = points.len();
                for i in 0..n {
                    let (a, b) = (points[i], points[(i + 1) % n]);
                    let (a, b) = ([a[0] * 1e3, a[1] * 1e3], [b[0] * 1e3, b[1] * 1e3]);
                    let (lo, hi) = (a[1].min(b[1]), a[1].max(b[1]));
                    if hi > lo && y >= lo && y <= hi {
                        xs.push(a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]));
                    }
                }
                let le = xs.iter().copied().fold(f64::INFINITY, f64::min);
                let te = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                (le <= te).then_some((le, te))
            }
        }
    }
}

fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (ux, uy) = (b[0] - a[0], b[1] - a[1]);
    let (vx, vy) = (p[0] - a[0], p[1] - a[1]);
    let len2 = ux * ux + uy * uy;
    let t = if len2 > 0.0 {
        ((ux * vx + uy * vy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (vx - t * ux).hypot(vy - t * uy)
}

/// Least of `f` over `[lo, hi]`: a scan, then golden-section steps around
/// every sample that is no larger than its neighbours (a narrow valley
/// between two samples still has one of them at its edge).
fn least(f: impl Fn(f64) -> f64, lo: f64, hi: f64, scan: usize) -> f64 {
    if hi <= lo {
        return f(lo);
    }
    let step = (hi - lo) / scan as f64;
    let values: Vec<f64> = (0..=scan).map(|k| f(lo + step * k as f64)).collect();
    let mut best = values.iter().copied().fold(f64::MAX, f64::min);
    let g = 0.5 * (5.0_f64.sqrt() - 1.0);
    for k in 0..=scan {
        let left = k == 0 || values[k] <= values[k - 1];
        let right = k == scan || values[k] <= values[k + 1];
        if !(left && right) {
            continue;
        }
        let t = lo + step * k as f64;
        let (mut a, mut b) = ((t - step).max(lo), (t + step).min(hi));
        for _ in 0..60 {
            let (c, d) = (b - g * (b - a), a + g * (b - a));
            if f(c) < f(d) {
                b = d;
            } else {
                a = c;
            }
        }
        best = best.min(f(0.5 * (a + b)));
    }
    best
}

/// Distance in the section plane from `[x, z]` (x from the leading edge) to
/// the outline of a section of chord `c` and thickness `t`, millimetres.
fn section_dist(kind: FinCrossSection, c: f64, t: f64, p: [f64; 2]) -> f64 {
    let h = 0.5 * t;
    let p = [p[0], p[1].abs()];
    match kind {
        FinCrossSection::Square => {
            let a = [[0.0, -h], [c, -h], [c, h], [0.0, h]];
            (0..4)
                .map(|i| seg_dist(p, a[i], a[(i + 1) % 4]))
                .fold(f64::MAX, f64::min)
        }
        FinCrossSection::Wedge => seg_dist(p, [0.0, 0.0], [c, h]).min(seg_dist(p, [c, -h], [c, h])),
        FinCrossSection::Airfoil => {
            let te = h * section_thickness(kind, 1.0);
            let window = 0.5;
            let lo = ((p[0] - window).max(0.0) / c).min(1.0).sqrt();
            let hi = ((p[0] + window).max(0.0) / c).min(1.0).sqrt();
            let curve = |u: f64| {
                let xi = u * u;
                (p[0] - c * xi).hypot(p[1] - h * section_thickness(kind, xi))
            };
            let mut d = seg_dist(p, [c, -te], [c, te]).min(curve(0.0));
            if hi > lo {
                d = d.min(least(curve, lo, hi, 48));
            }
            d
        }
        FinCrossSection::Rounded if c > t => {
            if p[0] < h {
                ((p[0] - h).hypot(p[1]) - h).abs()
            } else if p[0] > c - h {
                ((p[0] - (c - h)).hypot(p[1]) - h).abs()
            } else {
                (p[1] - h)
                    .abs()
                    .min(((p[0] - h).hypot(p[1]) - h).abs())
                    .min(((p[0] - (c - h)).hypot(p[1]) - h).abs())
            }
        }
        FinCrossSection::Rounded => {
            // No flat: the ellipse of the chord by the thickness.
            let a = 0.5 * c;
            let curve = |th: f64| (p[0] - (a - a * th.cos())).hypot(p[1] - h * th.sin());
            least(curve, 0.0, std::f64::consts::PI, 720)
        }
    }
}

/// A point of one piece of the upper half of a section of chord `c` and
/// thickness `t` at the piece's parameter `p` in `[0, 1]`, `[x, z]` with x
/// from the leading edge. Every section is three pieces; one may be a
/// point. The thickness of each section kind is a function of the chord
/// fraction alone, as the model has it.
fn piece(kind: FinCrossSection, c: f64, t: f64, k: usize, p: f64) -> [f64; 2] {
    let h = 0.5 * t;
    let quarter = std::f64::consts::FRAC_PI_2;
    match (kind, k) {
        (FinCrossSection::Square, 0) => [0.0, p * h],
        (FinCrossSection::Square, 1) => [p * c, h],
        (FinCrossSection::Square, _) => [c, p * h],
        (FinCrossSection::Wedge, 0) => [0.0, 0.0],
        (FinCrossSection::Wedge, 1) => [p * c, p * h],
        (FinCrossSection::Wedge, _) => [c, p * h],
        (FinCrossSection::Airfoil, 0) => [0.0, 0.0],
        (FinCrossSection::Airfoil, 1) => {
            let xi = p * p;
            [xi * c, h * section_thickness(kind, xi)]
        }
        (FinCrossSection::Airfoil, _) => [c, p * h * section_thickness(kind, 1.0)],
        (FinCrossSection::Rounded, k) if c > t => match k {
            0 => {
                let (s, co) = (quarter * p).sin_cos();
                [h - h * co, h * s]
            }
            1 => [h + p * (c - t), h],
            _ => {
                let (s, co) = (quarter * p).sin_cos();
                [c - h + h * s, h * co]
            }
        },
        // No flat: the ellipse of the chord by the thickness.
        (FinCrossSection::Rounded, k) => {
            let a = 0.5 * c;
            let th = match k {
                0 => quarter * p,
                1 => quarter,
                _ => quarter + quarter * p,
            };
            let (s, co) = th.sin_cos();
            [a - a * co, h * s]
        }
    }
}

/// Distance from `q` to the fin's surface, millimetres, or a bound above it.
/// In the section plane through `q` first, which is never less than the
/// true distance; where that is more than the tolerance (the surface leans
/// along the span, near a pointed tip or a curved edge), the least over the
/// whole surface near `q`: over the height and each piece's parameter, by
/// compass searches from a grid.
fn surface_dist(plan: Planform, kind: FinCrossSection, t: f64, q: [f64; 3], tol: f64) -> f64 {
    let Some((le, te)) = plan.edges(q[1]) else {
        return f64::MAX;
    };
    let d = section_dist(kind, te - le, t, [q[0] - le, q[2]]);
    if d <= tol {
        return d;
    }
    let z = q[2].abs();
    let at = |k: usize, y: f64, p: f64| -> f64 {
        let Some((le, te)) = plan.edges(y) else {
            return f64::MAX;
        };
        let s = piece(kind, te - le, t, k, p.clamp(0.0, 1.0));
        let (dx, dz) = (q[0] - le - s[0], z - s[1]);
        (dx * dx + (q[1] - y) * (q[1] - y) + dz * dz).sqrt()
    };
    let mut best = d;
    // Each piece over the heights within `d` of `q` (the nearest point is
    // no further) and its whole parameter: a grid, then a compass search
    // from every grid point that is no larger than its four neighbours.
    const NY: usize = 40;
    const NP: usize = 64;
    let y_at = |i: usize| q[1] - d + 2.0 * d * i as f64 / NY as f64;
    let p_at = |j: usize| j as f64 / NP as f64;
    for k in 0..3 {
        let grid: Vec<Vec<f64>> = (0..=NY)
            .map(|i| (0..=NP).map(|j| at(k, y_at(i), p_at(j))).collect())
            .collect();
        for i in 0..=NY {
            for j in 0..=NP {
                let v = grid[i][j];
                let low = (i == 0 || v <= grid[i - 1][j])
                    && (i == NY || v <= grid[i + 1][j])
                    && (j == 0 || v <= grid[i][j - 1])
                    && (j == NP || v <= grid[i][j + 1]);
                if !low || v == f64::MAX {
                    continue;
                }
                let (mut v, mut y, mut p) = (v, y_at(i), p_at(j));
                let (mut dy, mut dp) = (2.0 * d / NY as f64, 1.0 / NP as f64);
                while dy > 1.0e-7 || dp > 1.0e-7 {
                    let mut moved = false;
                    for (sy, sp) in [(dy, 0.0), (-dy, 0.0), (0.0, dp), (0.0, -dp)] {
                        let w = at(k, y + sy, (p + sp).clamp(0.0, 1.0));
                        if w < v {
                            (y, p, v) = (y + sy, (p + sp).clamp(0.0, 1.0), w);
                            moved = true;
                        }
                    }
                    if !moved {
                        dy *= 0.5;
                        dp *= 0.5;
                    }
                }
                best = best.min(v);
            }
        }
    }
    best
}

/// Points spread over a triangle: its corners, the middles of its edges,
/// its centre and three points between.
fn spread(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Vec<[f64; 3]> {
    let at = |wa: f64, wb: f64, wc: f64| {
        [
            wa * a[0] + wb * b[0] + wc * c[0],
            wa * a[1] + wb * b[1] + wc * c[1],
            wa * a[2] + wb * b[2] + wc * c[2],
        ]
    };
    let s = 1.0 / 6.0;
    vec![
        a,
        b,
        c,
        at(0.5, 0.5, 0.0),
        at(0.0, 0.5, 0.5),
        at(0.5, 0.0, 0.5),
        at(1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0),
        at(4.0 * s, s, s),
        at(s, 4.0 * s, s),
        at(s, s, 4.0 * s),
    ]
}

struct Worst {
    dev: f64,
    at: [f64; 3],
    triangles: usize,
}

/// The fin of `plan` and `kind` at `tol`, meshed, and its worst point.
fn worst(plan: Planform, kind: FinCrossSection, tol: f64) -> Worst {
    let model = kit_with(plan.shape(kind));
    let ctx = ProduceCtx {
        model: &model,
        tolerance_mm: tol,
    };
    let c = model.components.iter().find(|c| c.id == FIN).expect(FIN);
    let part = produce(&ctx, c).unwrap_or_else(|e| panic!("{e}"));
    let solid = evaluate(
        &part.bodies[0],
        &MeshOptions {
            tolerance_mm: tol,
            segments: 32,
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let top = solid.bbox.max[1];
    let t = THICKNESS_M * 1e3;
    let mut out = Worst {
        dev: 0.0,
        at: [0.0; 3],
        triangles: solid.triangles.len(),
    };
    for tri in &solid.triangles {
        let [a, b, c] = tri.map(|i| solid.positions[i as usize]);
        for q in spread(a, b, c) {
            // The root and the tip are caps, not the side surface.
            if q[1] <= 1.0e-6 || q[1] >= top - 1.0e-6 {
                continue;
            }
            let d = surface_dist(plan, kind, t, q, tol);
            if d > out.dev {
                out = Worst {
                    dev: d,
                    at: q,
                    triangles: out.triangles,
                };
            }
        }
    }
    out
}

const PLANFORMS: [(&str, Planform); 8] = [
    // C7's case: unswept, root 100, tip 10, span 90.
    ("tapered", Planform::Trapezoid([0.1, 0.01, 0.09, 0.0])),
    ("kit", Planform::Trapezoid([0.1, 0.04, 0.08, 0.05])),
    ("swept", Planform::Trapezoid([0.06, 0.03, 0.1, 0.12])),
    ("delta", Planform::Trapezoid([0.1, 0.0, 0.08, 0.1])),
    ("pointed", Planform::Trapezoid([0.1, 0.0, 0.06, 0.05])),
    ("elliptical", Planform::Elliptical([0.1, 0.08])),
    (
        "freeform",
        Planform::Freeform(&[
            [0.0, 0.0],
            [0.03, 0.06],
            [0.07, 0.08],
            [0.09, 0.03],
            [0.1, 0.0],
        ]),
    ),
    (
        "freeform-pointed",
        Planform::Freeform(&[[0.0, 0.0], [0.08, 0.09], [0.1, 0.0]]),
    ),
];

/// C7: no point of any side triangle is further than the tolerance from the
/// model's surface, for every section and planform, at the default
/// tolerance and a coarse one.
#[test]
fn loft_triangles_stay_within_the_tolerance_of_the_model_surface() {
    sweep(&[0.01, 0.05]);
}

/// The same at every tolerance from 0.005 to 0.05 mm; about three minutes
/// in a debug build: `cargo test -p rw-solid --test loft_deviation --
/// --ignored`.
#[test]
#[ignore = "slow: the full sweep of tolerances"]
fn loft_triangles_stay_within_the_tolerance_at_every_tolerance() {
    sweep(&TOLERANCES);
}

fn sweep(tolerances: &[f64]) {
    // `RW_LOFT_CASE=<text>` runs only the cases whose line holds it.
    let only = std::env::var("RW_LOFT_CASE").unwrap_or_default();
    let mut failed = Vec::new();
    for (name, plan) in PLANFORMS {
        for kind in SECTIONS {
            for &tol in tolerances {
                if !format!("{name} {} {tol}", kind_name(kind)).contains(&only) {
                    continue;
                }
                let w = worst(plan, kind, tol);
                let share = w.dev / tol;
                println!(
                    "{name:>16} {:<8} tol {tol:<5}: worst {:.5} mm = {share:.3} tol at \
                     [{:.3}, {:.3}, {:.4}], {} triangles",
                    kind_name(kind),
                    w.dev,
                    w.at[0],
                    w.at[1],
                    w.at[2],
                    w.triangles
                );
                if w.dev > tol {
                    failed.push(format!(
                        "{name} {} at {tol}: {share:.3} tol",
                        kind_name(kind)
                    ));
                }
            }
        }
    }
    assert!(
        failed.is_empty(),
        "past the tolerance:\n{}",
        failed.join("\n")
    );
}

fn kind_name(kind: FinCrossSection) -> &'static str {
    match kind {
        FinCrossSection::Square => "square",
        FinCrossSection::Rounded => "rounded",
        FinCrossSection::Airfoil => "airfoil",
        FinCrossSection::Wedge => "wedge",
    }
}
