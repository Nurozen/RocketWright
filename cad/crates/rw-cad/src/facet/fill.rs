//! Triangles that fill a region of the plane, from the corners of its outline
//! and no others.
//!
//! The region is swept from left to right. Each corner is joined to the side it
//! sees straight above and straight below it, which cuts the region into pieces
//! that each lie over or under one side; those are cut into triangles one by
//! one. So no triangle is wider than the widest side of the outline. On an
//! unrolled cylinder, where only the width of a facet takes it off the surface,
//! that is as few triangles as the tolerance allows: nothing is ever divided
//! along the length.
//!
//! The method is the known way to cut a polygon up by the heights of its
//! corners (Fournier and Montuno 1984, "Triangulating simple polygons and
//! equivalent problems").

use std::collections::BTreeMap;

pub type P2 = [f64; 2];

/// Twice the area of a triangle, more than 0 when it runs counter-clockwise.
fn turn(a: P2, b: P2, c: P2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// `a` and `b` in the order the sweep meets them: from the left, and from below
/// where one is straight above the other.
fn order(a: P2, b: P2) -> std::cmp::Ordering {
    a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1]))
}

/// `d` as the short way round a circle of length `around`.
fn short(d: f64, around: Option<f64>) -> f64 {
    match around {
        Some(p) if d > p / 2.0 => d - p,
        Some(p) if d < -p / 2.0 => d + p,
        _ => d,
    }
}

struct Side {
    left: usize,
    right: usize,
    from: P2,
    /// Past the end of the sweep when the side goes over the place where the
    /// circle was cut open.
    to: P2,
    over_cut: bool,
    /// The corners that see it from above and from below.
    above: Vec<(P2, usize)>,
    below: Vec<(P2, usize)>,
}

/// A side the sweep is over. The part of a side past the cut is met first, one
/// turn to the left of where it is.
#[derive(Clone, Copy)]
struct Active {
    side: usize,
    back: f64,
}

/// Fills the region between `sides`, each a pair of places in `points`: inside
/// is where an odd number of them lie below. `around` is the length of a circle
/// the first coordinate runs on. Points on no side become corners inside the
/// region. `weigh` turns the two coordinates into lengths, to tell a good
/// triangle from a sliver.
///
/// `None` when the sides cross or do not close.
pub fn fill(
    points: &[P2],
    sides: &[[usize; 2]],
    around: Option<f64>,
    weigh: P2,
) -> Option<Vec<[usize; 3]>> {
    let cut = around.map_or(0.0, |p| widest_gap(points, p));
    let at: Vec<P2> = (points.iter())
        .map(|p| match around {
            Some(turn) => {
                let u = p[0] - cut;
                [if u < 0.0 { u + turn } else { u }, p[1]]
            }
            None => *p,
        })
        .collect();
    let mut all = Vec::with_capacity(sides.len());
    for [a, b] in sides {
        let step = [short(at[*b][0] - at[*a][0], around), at[*b][1] - at[*a][1]];
        let forward = order([0.0; 2], step).is_lt();
        let (left, right) = if forward { (*a, *b) } else { (*b, *a) };
        let over_cut = at[right][0] < at[left][0];
        let past = if over_cut { around? } else { 0.0 };
        all.push(Side {
            left,
            right,
            from: at[left],
            to: [at[right][0] + past, at[right][1]],
            over_cut,
            above: Vec::new(),
            below: Vec::new(),
        });
    }
    sweep(&at, &mut all, around.unwrap_or(0.0))?;
    let mut out = Vec::new();
    for s in &mut all {
        let (from, to) = ((s.from, s.left), (s.to, s.right));
        for (seen, over) in [(&mut s.above, true), (&mut s.below, false)] {
            seen.sort_by(|a, b| order(a.0, b.0));
            if seen.is_empty() {
                continue;
            }
            let mut ring = vec![from];
            if over {
                ring.push(to);
                ring.extend(seen.iter().rev());
            } else {
                ring.extend(seen.iter());
                ring.push(to);
            }
            clip(ring, if over { 1 } else { usize::MAX }, weigh, &mut out)?;
        }
    }
    Some(out)
}

/// The middle of the widest stretch of the circle without a point.
fn widest_gap(points: &[P2], around: f64) -> f64 {
    let mut u: Vec<f64> = points.iter().map(|p| p[0]).collect();
    u.sort_by(f64::total_cmp);
    let (Some(first), Some(last)) = (u.first(), u.last()) else {
        return 0.0;
    };
    let mut best = (first + around - last, (last + first + around) / 2.0);
    for w in u.windows(2) {
        if w[1] - w[0] > best.0 {
            best = (w[1] - w[0], (w[0] + w[1]) / 2.0);
        }
    }
    if best.1 >= around {
        best.1 - around
    } else {
        best.1
    }
}

fn sweep(at: &[P2], all: &mut [Side], around: f64) -> Option<()> {
    let mut starts: Vec<Vec<usize>> = vec![Vec::new(); at.len()];
    let mut open: Vec<Active> = Vec::new();
    for (i, s) in all.iter().enumerate() {
        starts[s.left].push(i);
        if s.over_cut {
            let back = around;
            open.push(Active { side: i, back });
        }
    }
    let height = |a: &Active| {
        let s = &all[a.side];
        let k = (a.back - s.from[0]) / (s.to[0] - s.from[0]);
        s.from[1] + k * (s.to[1] - s.from[1])
    };
    open.sort_by(|a, b| height(a).total_cmp(&height(b)));

    let mut queue: Vec<usize> = (0..at.len()).collect();
    queue.sort_by(|a, b| order(at[*a], at[*b]));
    for p in queue {
        let here = at[p];
        let ends = |a: &Active| all[a.side].right == p && (a.back > 0.0) == all[a.side].over_cut;
        let ending = open.iter().filter(|a| ends(a)).count();
        let place = if ending > 0 {
            let first = open.iter().position(ends)?;
            if !open[first..first + ending].iter().all(ends) {
                return None;
            }
            open.drain(first..first + ending);
            first
        } else {
            open.partition_point(|a| {
                let s = &all[a.side];
                let back = |q: P2| [q[0] - a.back, q[1]];
                turn(back(s.from), back(s.to), here) > 0.0
            })
        };
        // Straight below the corner is inside after an odd number of sides, and
        // straight above it when those that meet in it make the number odd.
        let seen = |a: &Active| ([here[0] + a.back, here[1]], p);
        if place % 2 == 1 {
            let under = open.get(place - 1)?;
            all[under.side].above.push(seen(under));
        }
        if (place + ending) % 2 == 1 {
            let over = open.get(place)?;
            all[over.side].below.push(seen(over));
        }
        let mut new = std::mem::take(&mut starts[p]);
        if (new.len() + ending) % 2 == 1 {
            return None;
        }
        new.sort_by(|a, b| {
            let away = |i: usize| all[i].to;
            0.0_f64.total_cmp(&turn(here, away(*a), away(*b)))
        });
        let new = new.into_iter().map(|side| Active { side, back: 0.0 });
        open.splice(place..place, new);
    }
    // What is still open went over the cut, where it was at the start.
    open.iter().all(|a| all[a.side].over_cut).then_some(())
}

/// Cuts a ring that lies on one side of its base into triangles. The base is
/// the side that ends at `base`, or the one that closes the ring.
fn clip(
    mut ring: Vec<(P2, usize)>,
    base: usize,
    weigh: P2,
    out: &mut Vec<[usize; 3]>,
) -> Option<()> {
    let good = |a: P2, b: P2, c: P2| {
        let [a, b, c] = [a, b, c].map(|p| [p[0] * weigh[0], p[1] * weigh[1]]);
        let long = |p: P2, q: P2| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
        let most = long(a, b).max(long(b, c)).max(long(c, a));
        turn(a, b, c) / most.max(f64::MIN_POSITIVE)
    };
    while ring.len() > 3 {
        let n = ring.len();
        // Of a ring over one side, every other corner that points outwards can
        // be cut off without looking at the rest.
        let free = |i: &usize| {
            if base == 1 {
                *i > 1
            } else {
                *i > 0 && *i < n - 1
            }
        };
        let of = |i: usize| good(ring[(i + n - 1) % n].0, ring[i].0, ring[(i + 1) % n].0);
        let best = (0..n)
            .filter(free)
            .map(|i| (of(i), i))
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))?;
        if best.0 <= 0.0 {
            return None;
        }
        let i = best.1;
        out.push([ring[(i + n - 1) % n].1, ring[i].1, ring[(i + 1) % n].1]);
        ring.remove(i);
    }
    let [a, b, c] = ring.as_slice() else {
        return None;
    };
    if turn(a.0, b.0, c.0) <= 0.0 {
        return None;
    }
    out.push([a.1, b.1, c.1]);
    Some(())
}

/// Turns the shared side of two triangles wherever that takes their sharpest
/// corners away (Lawson's flips), and leaves `sides` as they are.
pub fn improve(
    points: &[P2],
    sides: &[[usize; 2]],
    around: Option<f64>,
    weigh: P2,
    triangles: &mut [[usize; 3]],
) {
    flip(
        points,
        sides,
        around,
        weigh,
        triangles,
        |_, [pa, pb, pc, pd]| {
            // Of the two corners across the side, `c` and `d`: together more than
            // half a turn.
            let corner = |p: P2| {
                let (u, v) = ([pa[0] - p[0], pa[1] - p[1]], [pb[0] - p[0], pb[1] - p[1]]);
                (u[0] * v[0] + u[1] * v[1], (u[0] * v[1] - u[1] * v[0]).abs())
            };
            let ((cos_c, sin_c), (cos_d, sin_d)) = (corner(pc), corner(pd));
            let size = cos_c.hypot(sin_c) * cos_d.hypot(sin_d);
            cos_c * sin_d + cos_d * sin_c <= -1e-9 * size
        },
    );
}

/// Turns the shared side `a b` of the triangles `a b c` and `b a d` to `c d`
/// wherever `wanted` says so of the four, by their numbers and their places,
/// and the two can be turned.
pub fn flip(
    points: &[P2],
    sides: &[[usize; 2]],
    around: Option<f64>,
    weigh: P2,
    triangles: &mut [[usize; 3]],
    mut wanted: impl FnMut([usize; 4], [P2; 4]) -> bool,
) {
    let mut fixed: Vec<[usize; 2]> = sides.iter().map(|[a, b]| [*a.min(b), *a.max(b)]).collect();
    fixed.sort_unstable();
    // The triangle to the left of each way along a side.
    let mut left: BTreeMap<[usize; 2], usize> = BTreeMap::new();
    for (t, [a, b, c]) in triangles.iter().enumerate() {
        for way in [[*a, *b], [*b, *c], [*c, *a]] {
            if left.insert(way, t).is_some() {
                // Two corners joined twice, once each way round.
                return;
            }
        }
    }
    let mut todo: Vec<[usize; 2]> = left.keys().filter(|[a, b]| a < b).copied().collect();
    // Far more than it takes, in case rounding turns one side to and fro.
    let mut budget = 400 * triangles.len();
    while let Some([a, b]) = todo.pop() {
        if budget == 0 {
            return;
        }
        budget -= 1;
        if fixed.binary_search(&[a.min(b), a.max(b)]).is_ok() {
            continue;
        }
        let (Some(t), Some(s)) = (left.get(&[a, b]).copied(), left.get(&[b, a]).copied()) else {
            continue;
        };
        let other = |t: usize| (triangles[t].iter().copied()).find(|i| *i != a && *i != b);
        let (Some(c), Some(d)) = (other(t), other(s)) else {
            continue;
        };
        if left.contains_key(&[c, d]) || left.contains_key(&[d, c]) {
            continue;
        }
        let near = |i: usize| {
            let across = short(points[i][0] - points[a][0], around);
            [across * weigh[0], (points[i][1] - points[a][1]) * weigh[1]]
        };
        let [pa, pb, pc, pd] = [a, b, c, d].map(near);
        let long = |p: P2, q: P2| (p[0] - q[0]).hypot(p[1] - q[1]);
        let least = 1e-9 * long(pa, pb) * long(pc, pd);
        if turn(pa, pd, pc) <= least || turn(pd, pb, pc) <= least {
            continue;
        }
        if !wanted([a, b, c, d], [pa, pb, pc, pd]) {
            continue;
        }
        triangles[t] = [a, d, c];
        triangles[s] = [d, b, c];
        left.remove(&[a, b]);
        left.remove(&[b, a]);
        for (way, of) in [
            ([a, d], t),
            ([d, c], t),
            ([c, a], t),
            ([d, b], s),
            ([b, c], s),
            ([c, d], s),
        ] {
            left.insert(way, of);
        }
        todo.extend([[a, d], [d, b], [b, c], [c, a]]);
    }
}

/// Whether `p` is inside the region between `sides`.
pub fn inside(points: &[P2], sides: &[[usize; 2]], around: Option<f64>, p: P2) -> bool {
    let below = sides.iter().filter(|[a, b]| {
        let u = |i: usize| short(points[i][0] - p[0], around);
        let (ua, ub) = (u(*a), u(*b));
        // A side whose ends lie on the far half of the circle is not near `p`.
        if (ua - ub).abs() > around.map_or(f64::INFINITY, |t| t / 2.0) || (ua <= 0.0) == (ub <= 0.0)
        {
            return false;
        }
        let k = ua / (ua - ub);
        points[*a][1] + k * (points[*b][1] - points[*a][1]) < p[1]
    });
    below.count() % 2 == 1
}
