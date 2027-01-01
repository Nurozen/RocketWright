//! Which of many points is the nearest to a place, without looking at all of
//! them: a thread has tens of thousands, and every corner of its facets asks.

use crate::vector::{V3, dot, sub};

/// So few are looked at one by one.
const FEW: usize = 8;

#[derive(Clone, Copy, Debug)]
struct Point {
    at: V3,
    /// Its place in the list it came from.
    place: usize,
    /// The coordinate by which it parts those before it from those after it,
    /// where it is the middle of its stretch.
    parts: usize,
}

/// Points, sorted so that each half of a stretch, and each half of that, is on
/// one side of the point between them.
#[derive(Clone, Debug)]
pub struct Near(Vec<Point>);

impl Near {
    pub fn new(points: impl Iterator<Item = V3>) -> Self {
        let of = |(place, at)| Point {
            at,
            place,
            parts: 0,
        };
        let mut points: Vec<Point> = points.enumerate().map(of).collect();
        halve(&mut points);
        Self(points)
    }

    /// The place in the list of the point nearest `p`, and its distance squared:
    /// of two as near, the one that came first.
    pub fn nearest(&self, p: V3) -> Option<(usize, f64)> {
        let mut best = (usize::MAX, f64::INFINITY);
        look(&self.0, p, &mut best);
        (best.0 != usize::MAX).then_some(best)
    }
}

/// The coordinate in which these go the farthest.
fn longest(points: &[Point]) -> usize {
    let wide = [0, 1, 2].map(|k| {
        let of = |(low, high): (f64, f64), p: &Point| (low.min(p.at[k]), high.max(p.at[k]));
        let (low, high) = points.iter().fold((f64::INFINITY, -f64::INFINITY), of);
        high - low
    });
    (1..3).fold(0, |best, k| if wide[k] > wide[best] { k } else { best })
}

fn halve(points: &mut [Point]) {
    if points.len() <= FEW {
        return;
    }
    let (k, middle) = (longest(points), points.len() / 2);
    points.select_nth_unstable_by(middle, |a, b| {
        a.at[k].total_cmp(&b.at[k]).then(a.place.cmp(&b.place))
    });
    points[middle].parts = k;
    let (before, after) = points.split_at_mut(middle);
    halve(before);
    halve(&mut after[1..]);
}

fn look(points: &[Point], p: V3, best: &mut (usize, f64)) {
    let one = |q: &Point, best: &mut (usize, f64)| {
        let d = sub(q.at, p);
        let d = dot(d, d);
        if d < best.1 || (d == best.1 && q.place < best.0) {
            *best = (q.place, d);
        }
    };
    if points.len() <= FEW {
        points.iter().for_each(|q| one(q, best));
        return;
    }
    let middle = points.len() / 2;
    let between = points[middle];
    one(&between, best);
    let (before, after) = (&points[..middle], &points[middle + 1..]);
    let off = p[between.parts] - between.at[between.parts];
    let (own, other) = if off < 0.0 {
        (before, after)
    } else {
        (after, before)
    };
    look(own, p, best);
    // As near is near enough: it may have come first.
    if off * off <= best.1 {
        look(other, p, best);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_looking_at_all_of_them_finds() {
        // Along a helix, with every seventh point there twice.
        let of = |i: usize| {
            let t = (i - usize::from(i % 7 == 1)) as f64 * 0.01;
            [3.0 * libm::cos(t), 3.0 * libm::sin(t), 0.16 * t]
        };
        for n in [0, 1, 8, 9, 2000] {
            let points: Vec<V3> = (0..n).map(of).collect();
            let near = Near::new(points.iter().copied());
            for i in 0..200 {
                let t = f64::from(i) * 0.13;
                let p = [3.1 * libm::cos(t), 2.8 * libm::sin(t), 0.2 * t - 1.0];
                // On some of them too, where two are as near.
                let p = if i % 3 == 0 && n > 200 {
                    points[i as usize]
                } else {
                    p
                };
                let away = |q: &V3| dot(sub(*q, p), sub(*q, p));
                let all = points.iter().enumerate().map(|(i, q)| (i, away(q)));
                let want = all.min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
                assert_eq!(near.nearest(p), want);
            }
        }
    }
}
