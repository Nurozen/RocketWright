//! Where the line or circle under a curve meets the other curves of a sketch.

use solidcraft_kernel::api::Vec2;
use solidcraft_kernel::api::record::Seg2;
use solidcraft_sketch::{Shape, intersections_within};

use super::{Draft, ONE, on};
use crate::vector::Flat;
use rw_part::document::sketch::{X_AXIS, Y_AXIS};

/// How finely a free-form piece is looked through. Two crossings closer than a
/// piece of this are not told apart, and nobody could pick between them.
const STEPS: usize = 128;

/// A place where a curve is met.
#[derive(Clone, Debug)]
pub(super) struct Hit {
    pub at: Vec2,
    /// The curve that is met.
    pub by: String,
}

/// Where every other curve meets the whole line or circle of `support`. The
/// sketch's own axes are no curves of it.
pub(super) fn hits(d: &Draft, of: &str, support: &Shape) -> Vec<Hit> {
    let mut out = Vec::new();
    for (i, c) in d.sk.curves.iter().enumerate() {
        if c.id == of || c.id == X_AXIS || c.id == Y_AXIS {
            continue;
        }
        let mut found = Vec::new();
        match d.sk.shape(i) {
            Some(other) => meets(support, &other, &mut found),
            None => {
                for piece in d.sk.exact_pieces(i) {
                    match piece {
                        Seg2::Line { a, b } => meets(support, &Shape::Line { a, b }, &mut found),
                        Seg2::Arc {
                            center: c,
                            radius: r,
                            start,
                            sweep,
                        } => {
                            // A shape turns left.
                            let start = if sweep < 0.0 { start + sweep } else { start };
                            let sweep = sweep.abs();
                            let arc = Shape::Round { c, r, start, sweep };
                            meets(support, &arc, &mut found);
                        }
                        _ => bends(support, &piece, &mut found),
                    }
                }
            }
        }
        let at = found.into_iter().map(|at| Hit {
            at,
            by: c.id.clone(),
        });
        out.extend(at);
    }
    out
}

/// A line or circle that only touches counts, within what the solver leaves of a
/// tangency; so does an end that lies on the support.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_modify.rs:cut_points
fn meets(support: &Shape, other: &Shape, out: &mut Vec<Vec2>) {
    let mut all = intersections_within(support, other, ONE);
    match *other {
        Shape::Line { a, b } => all.extend([a, b]),
        Shape::Round { sweep, .. } if !other.is_full() => {
            all.extend([other.point(0.0), other.point(sweep)]);
        }
        Shape::Round { .. } => {}
    }
    for q in all {
        if on(other, q).is_some() && beside(support, q).abs() <= ONE {
            put(out, q);
        }
    }
}

/// The same for a free-form piece: where it goes from one side to the other.
fn bends(support: &Shape, piece: &Seg2, out: &mut Vec<Vec2>) {
    let Some(at) = place(piece) else { return };
    let side = |t: f64| beside(support, at(t));
    let t = |k: usize| k as f64 / STEPS as f64;
    for k in 0..STEPS {
        let (mut lo, mut hi) = (t(k), t(k + 1));
        let (from, to) = (side(lo), side(hi));
        if from.abs() <= ONE {
            put(out, at(lo));
        }
        if to.abs() <= ONE {
            put(out, at(hi));
        }
        if from.abs() <= ONE || to.abs() <= ONE || from.signum() == to.signum() {
            continue;
        }
        for _ in 0..60 {
            let mid = (lo + hi) / 2.0;
            if side(mid).signum() == from.signum() {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        put(out, at((lo + hi) / 2.0));
    }
}

fn put(out: &mut Vec<Vec2>, q: Vec2) {
    if q.is_finite() && !out.iter().any(|p| p.dist(q) < ONE) {
        out.push(q);
    }
}

/// How far `q` is from the whole line or circle, with the side as its sign.
fn beside(support: &Shape, q: Vec2) -> f64 {
    match *support {
        Shape::Line { a, b } => (b - a).normalized().map_or(f64::NAN, |u| u.cross(q - a)),
        Shape::Round { c, r, .. } => q.dist(c) - r,
    }
}

/// The curve of a Bezier piece, plain or with weights.
fn place(piece: &Seg2) -> Option<impl Fn(f64) -> Vec2 + use<>> {
    let (points, weights) = match *piece {
        Seg2::Cubic { p0, p1, p2, p3 } => (vec![p0, p1, p2, p3], vec![1.0; 4]),
        Seg2::Conic { a, apex, b, w } => (vec![a, apex, b], vec![1.0, w, 1.0]),
        Seg2::Bezier { n, p } => (p[..=usize::from(n)].to_vec(), vec![1.0; usize::from(n) + 1]),
        Seg2::Line { .. } | Seg2::Arc { .. } => return None,
    };
    Some(move |t: f64| {
        let mut p: Vec<(Vec2, f64)> = (points.iter().zip(&weights))
            .map(|(p, w)| (*p * *w, *w))
            .collect();
        while p.len() > 1 {
            p = (p.windows(2))
                .map(|w| {
                    let mix = |a: f64, b: f64| a * (1.0 - t) + b * t;
                    (w[0].0 * (1.0 - t) + w[1].0 * t, mix(w[0].1, w[1].1))
                })
                .collect();
        }
        p[0].0 / p[0].1
    })
}
