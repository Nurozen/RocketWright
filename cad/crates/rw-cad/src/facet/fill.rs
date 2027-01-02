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

/// Whether the side `a b` of the triangles `a b c` and `b a d` is better turned:
/// of the two corners across it, `c` and `d`, together more than half a turn.
fn sharp([pa, pb, pc, pd]: [P2; 4]) -> bool {
    let corner = |p: P2| {
        let (u, v) = ([pa[0] - p[0], pa[1] - p[1]], [pb[0] - p[0], pb[1] - p[1]]);
        (u[0] * v[0] + u[1] * v[1], (u[0] * v[1] - u[1] * v[0]).abs())
    };
    let ((cos_c, sin_c), (cos_d, sin_d)) = (corner(pc), corner(pd));
    let size = cos_c.hypot(sin_c) * cos_d.hypot(sin_d);
    cos_c * sin_d + cos_d * sin_c <= -1e-9 * size
}

/// Turns the shared side of two triangles wherever that takes their sharpest
/// corners away (Lawson's flips), and leaves `sides` as they are. False when
/// that takes more than `most` looks at a side; the triangles fill the region
/// all the same.
pub fn improve(
    points: &[P2],
    sides: &[[usize; 2]],
    around: Option<f64>,
    weigh: P2,
    triangles: &mut [[usize; 3]],
    most: usize,
) -> bool {
    let Some(mut net) = Joined::new(points, sides, around, weigh, triangles.to_vec()) else {
        return true;
    };
    let settled = net.settle(net.all_sides(), most, &mut |_, p| sharp(p));
    triangles.copy_from_slice(&net.triangles);
    settled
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
    let Some(mut net) = Joined::new(points, sides, around, weigh, triangles.to_vec()) else {
        return;
    };
    // Far more than it takes, in case rounding turns one side to and fro.
    net.settle(net.all_sides(), 400 * triangles.len(), &mut wanted);
    triangles.copy_from_slice(&net.triangles);
}

/// Puts the corners from `inner` on, which are all inside, into the `triangles`
/// the others make, one after another, each into the one it is in. With
/// [`improve`] that comes to what it makes of a [`fill`] with all of them. But
/// they go along the region from one end to the other, so that the next is never
/// far and little has to be turned each time, where a sweep of a long region with
/// many corners leaves slivers as long as itself, and turning them takes the
/// square of their number.
///
/// `None` when it cannot be done.
pub fn grow(
    points: &[P2],
    inner: usize,
    sides: &[[usize; 2]],
    around: Option<f64>,
    weigh: P2,
    triangles: Vec<[usize; 3]>,
) -> Option<Vec<[usize; 3]>> {
    let mut net = Joined::new(points, sides, around, weigh, triangles)?;
    // While there are few corners the best triangles go far round the circle, and
    // one that is more than half of it wide cannot be told from its other half.
    net.widest = around.map_or(f64::INFINITY, |turn| 0.4 * turn * weigh[0]);
    let most = |n: usize| 1000 + 400 * n;
    net.settle(net.all_sides(), most(net.triangles.len()), &mut |_, p| {
        sharp(p)
    })
    .then_some(())?;
    let long = |k: usize| {
        let of = points.iter().map(|p| p[k]);
        let (low, high) = of.fold((f64::MAX, f64::MIN), |(l, h), c| (l.min(c), h.max(c)));
        (high - low) * weigh[k]
    };
    let k = usize::from(long(1) >= long(0));
    let mut order: Vec<usize> = (inner..points.len()).collect();
    order.sort_by(|a, b| {
        let (a, b) = (points[*a], points[*b]);
        a[k].total_cmp(&b[k]).then(a[1 - k].total_cmp(&b[1 - k]))
    });
    let mut at = 0;
    for p in order {
        at = net.put(p, at)?;
    }
    let all = net.all_sides();
    let most = most(net.triangles.len());
    net.settle(all, most, &mut |_, p| sharp(p))
        .then_some(net.triangles)
}

/// Triangles and which is on either side of each side.
struct Joined<'a> {
    points: &'a [P2],
    around: Option<f64>,
    weigh: P2,
    /// No side is turned to one that runs farther than this across.
    widest: f64,
    /// Sides that stay, in order.
    fixed: Vec<[usize; 2]>,
    triangles: Vec<[usize; 3]>,
    /// The triangle to the left of each way along a side.
    left: BTreeMap<[usize; 2], usize>,
}

impl<'a> Joined<'a> {
    /// `None` for two corners that are joined twice, once each way round.
    fn new(
        points: &'a [P2],
        sides: &[[usize; 2]],
        around: Option<f64>,
        weigh: P2,
        triangles: Vec<[usize; 3]>,
    ) -> Option<Joined<'a>> {
        let mut fixed: Vec<[usize; 2]> =
            sides.iter().map(|[a, b]| [*a.min(b), *a.max(b)]).collect();
        fixed.sort_unstable();
        let mut left = BTreeMap::new();
        for (t, [a, b, c]) in triangles.iter().enumerate() {
            for way in [[*a, *b], [*b, *c], [*c, *a]] {
                if left.insert(way, t).is_some() {
                    return None;
                }
            }
        }
        Some(Joined {
            points,
            around,
            weigh,
            widest: f64::INFINITY,
            fixed,
            triangles,
            left,
        })
    }

    fn all_sides(&self) -> Vec<[usize; 2]> {
        self.left.keys().filter(|[a, b]| a < b).copied().collect()
    }

    /// Where `i` is as `from` sees it.
    fn near(&self, from: usize, i: usize) -> P2 {
        let (p, o) = (self.points[i], self.points[from]);
        let across = short(p[0] - o[0], self.around);
        [across * self.weigh[0], (p[1] - o[1]) * self.weigh[1]]
    }

    fn is_fixed(&self, [a, b]: [usize; 2]) -> bool {
        self.fixed.binary_search(&[a.min(b), a.max(b)]).is_ok()
    }

    /// Turns sides until none of `todo` and of those round a turned one is
    /// `wanted`. False when `budget` looks were not enough.
    fn settle(
        &mut self,
        mut todo: Vec<[usize; 2]>,
        mut budget: usize,
        wanted: &mut dyn FnMut([usize; 4], [P2; 4]) -> bool,
    ) -> bool {
        while let Some([a, b]) = todo.pop() {
            if budget == 0 {
                return false;
            }
            budget -= 1;
            if self.is_fixed([a, b]) {
                continue;
            }
            let left = &self.left;
            let (Some(t), Some(s)) = (left.get(&[a, b]).copied(), left.get(&[b, a]).copied())
            else {
                continue;
            };
            let other = |t: usize| (self.triangles[t].iter().copied()).find(|i| *i != a && *i != b);
            let (Some(c), Some(d)) = (other(t), other(s)) else {
                continue;
            };
            if left.contains_key(&[c, d]) || left.contains_key(&[d, c]) {
                continue;
            }
            let [pa, pb, pc, pd] = [a, b, c, d].map(|i| self.near(a, i));
            let long = |p: P2, q: P2| (p[0] - q[0]).hypot(p[1] - q[1]);
            let least = 1e-9 * long(pa, pb) * long(pc, pd);
            if turn(pa, pd, pc) <= least || turn(pd, pb, pc) <= least {
                continue;
            }
            if (pc[0] - pd[0]).abs() > self.widest {
                continue;
            }
            if !wanted([a, b, c, d], [pa, pb, pc, pd]) {
                continue;
            }
            self.left.remove(&[a, b]);
            self.left.remove(&[b, a]);
            self.set(t, [a, d, c]);
            self.set(s, [d, b, c]);
            todo.extend([[a, d], [d, b], [b, c], [c, a]]);
        }
        true
    }

    fn set(&mut self, t: usize, [a, b, c]: [usize; 3]) {
        if t == self.triangles.len() {
            self.triangles.push([a, b, c]);
        } else {
            self.triangles[t] = [a, b, c];
        }
        for way in [[a, b], [b, c], [c, a]] {
            self.left.insert(way, t);
        }
    }

    /// Puts the corner `p` in, looked for from the triangle `from` on, and says
    /// one it is in.
    fn put(&mut self, p: usize, from: usize) -> Option<usize> {
        let mut t = from;
        let mut steps = self.triangles.len() + 100;
        let mut before: Option<(usize, f64)> = None;
        let (ring, close) = loop {
            steps = steps.checked_sub(1)?;
            let ring = self.triangles[t];
            // How far `p` is to the left of each side, in the width of it.
            // Seen from the triangle, as from `p` one across the circle would be
            // torn in two, and on the way round that was taken so far.
            let mut here = self.near(ring[0], p);
            if let (Some(turn), Some((i, u))) = (self.around, before) {
                let turn = turn * self.weigh[0];
                let was = u - self.near(i, ring[0])[0];
                here[0] += turn * ((was - here[0]) / turn).round();
            }
            before = Some((ring[0], here[0]));
            let at = ring.map(|i| self.near(ring[0], i));
            let side = |k: usize| {
                let [a, b] = [at[k], at[(k + 1) % 3]];
                let long = (b[0] - a[0]).hypot(b[1] - a[1]);
                turn(a, b, here) / long.max(f64::MIN_POSITIVE)
            };
            let off = [0, 1, 2].map(side);
            let k = (0..3).fold(0, |i, j| if off[j] < off[i] { j } else { i });
            if off[k] >= -1e-9 {
                break (ring, (off[k] < 1e-9).then_some(k));
            }
            t = *self.left.get(&[ring[(k + 1) % 3], ring[k]])?;
        };
        let new = self.triangles.len();
        let around = if let Some(k) = close {
            // On a side: the triangles on both sides of it are cut in two.
            let [a, b, c] = [ring[k], ring[(k + 1) % 3], ring[(k + 2) % 3]];
            if self.is_fixed([a, b]) {
                return None;
            }
            let s = *self.left.get(&[b, a])?;
            let d = self.triangles[s].into_iter().find(|i| *i != a && *i != b)?;
            self.left.remove(&[a, b]);
            self.left.remove(&[b, a]);
            self.set(t, [a, p, c]);
            self.set(new, [p, b, c]);
            self.set(s, [b, p, d]);
            self.set(new + 1, [p, a, d]);
            vec![[b, c], [c, a], [a, d], [d, b]]
        } else {
            let [a, b, c] = ring;
            self.set(t, [a, b, p]);
            self.set(new, [b, c, p]);
            self.set(new + 1, [c, a, p]);
            vec![[a, b], [b, c], [c, a]]
        };
        let first = around[0];
        self.settle(around, 1_000_000, &mut |_, p| sharp(p))
            .then_some(())?;
        // The side opposite may be turned by now; one of its ends is next to `p`.
        let beside = |[a, b]: [usize; 2]| self.left.get(&[p, a]).or(self.left.get(&[p, b]));
        beside(first).copied().or(Some(t))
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
