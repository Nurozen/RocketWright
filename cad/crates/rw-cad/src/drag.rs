//! Moves something of a solved sketch to where the pointer is, without the rest
//! jumping to another solution.
//!
//! A sketch usually has several: an elbow up or down, a fillet inside or outside
//! its corner. Each solve holds what is dragged and starts from the positions
//! before it, and a long way is walked in short steps, so that what the
//! constraints leave open stays as it was. A step that would turn an arc through
//! its own start, press a line to nothing or throw a point far off is taken
//! back. When the way is blocked, a point and a line go to the nearest place the
//! constraints allow.
//!
//! What a solve is started from and how a step is judged are upstream's rules,
//! which a hundred of its own tests hold.
// Ported from SolidCraft (MIT OR Apache-2.0) crates/engine/src/cmd/sketch_drag.rs

use std::f64::consts::{PI, TAU};

use solidcraft_kernel::api::Vec2;
use solidcraft_sketch::cancel::{self, CancelToken};
use solidcraft_sketch::{
    Analysis, Budget, ConstraintKind, CurveKind, Hold, Sketch, fillets_kept, move_line_towards,
    move_point_towards, solve_with,
};

use crate::vector::Flat;

/// A step's length by the smallest size that can turn over: at 1 an arc's end
/// passes through its start.
const STEP: f64 = 0.25;
/// The same once a solve could not place everything it starts from.
const SHORT_STEP: f64 = 0.125;
const LEAST_STEP: f64 = 1e-3;
const MOST_STEPS: usize = 64;
/// How finely the way to a step that fails is halved.
const HALVINGS: f64 = 16.0;
/// An arc this close to nothing or to a whole turn has met its start, radians.
const SWEEP_EPS: f64 = 1e-6;
/// A line or circle from more than the first to less than the second, in mm,
/// was shrunk to a point: it then holds any constraint and has no direction.
const SHRINK_FROM: f64 = 1e-3;
const SHRINK_TO: f64 = 1e-4;
/// A line that is tangent to an arc stays longer than this part of its radius.
const LEAST_TANGENT: f64 = 0.02;
/// A point thrown this many times the sketch's size is on another solution.
const FLUNG: f64 = 1000.0;
/// The work of one frame's solves, in products of numbers: about 5 ms on a
/// laptop core. A frame that has done it hands over what is left of the way.
/// The solver's own frame budget only counts a solve and lets it end, and one
/// that cannot succeed goes on for 500 rounds: half a second for a hundred
/// curves. So a solve is stopped here, by the number of its steps and never by
/// a clock.
const SOLVE_WORK: usize = 200_000_000;
/// However large the sketch is, a frame has this many rounds: a solve that
/// starts next to its solution takes about ten.
const LEAST_ROUNDS: usize = 16;
/// The same for placing by construction, in the solver's units of about 16 ns.
const PLACING_WORK: usize = 1_000_000;
/// The same for looking for the nearest place that can be reached. With less it
/// does not get along what is in the way.
const NEAREST_WORK: usize = 200_000_000;
/// The search costs the cube of the unknowns it may move. While the pointer goes
/// on it moves this many around what is held, and all of them once it rests.
const AROUND: usize = 60;
/// The pointer is reached within this, in mm.
const THERE: f64 = 1e-6;

/// What is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    Point(usize),
    Curve(usize),
}

/// What a drag remembers of the frame before, when that one was blocked.
#[derive(Clone, Copy, Debug)]
pub struct Blocked {
    /// Where the pointer was.
    to: Vec2,
    /// Where it was when the way to it was last walked, and how much was left.
    walked: Vec2,
    left: f64,
    /// Everything was tried: the same frame again finds nothing else.
    settled: bool,
}

/// How far a frame got.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Got {
    /// Where the place that was taken hold of is.
    pub at: Vec2,
    /// The frame's work ran out on the way.
    pub more: bool,
}

/// What moves, from where it is (0) to where the pointer puts it (1).
enum Path {
    Slide {
        points: Vec<(usize, Vec2)>,
        by: Vec2,
    },
    Radius {
        curve: usize,
        from: f64,
        to: f64,
    },
    /// An arc's ends move along their rays from its centre.
    ArcRadius {
        center: Vec2,
        ends: Vec<(usize, Vec2)>,
        from: f64,
        to: f64,
    },
}

impl Path {
    fn length(&self) -> f64 {
        match self {
            Path::Slide { by, .. } => by.len(),
            Path::Radius { from, to, .. } | Path::ArcRadius { from, to, .. } => (to - from).abs(),
        }
    }

    fn apply(&self, sk: &mut Sketch, t: f64) {
        match self {
            Path::Slide { points, by } => {
                for &(p, at) in points {
                    sk.points[p].pos = at + *by * t;
                }
            }
            Path::Radius { curve, from, to } => {
                if let CurveKind::Circle { r, .. } | CurveKind::Ellipse { r, .. } =
                    &mut sk.curves[*curve].kind
                {
                    *r = from + (to - from) * t;
                }
            }
            Path::ArcRadius {
                center,
                ends,
                from,
                to,
            } => {
                for &(p, along) in ends {
                    sk.points[p].pos = *center + along * (from + (to - from) * t);
                }
            }
        }
    }
}

/// A place on a line in the line's own axes, so that it stays the same place
/// when the line turns.
#[derive(Clone, Copy)]
struct OnLine {
    curve: usize,
    ends: [usize; 2],
    local: Vec2,
}

impl OnLine {
    fn new(sk: &Sketch, thing: Thing, at: Vec2) -> Option<OnLine> {
        let Thing::Curve(curve) = thing else {
            return None;
        };
        let CurveKind::Line { a, b } = sk.curves[curve].kind else {
            return None;
        };
        let start = sk.point(a)?;
        let along = sk.point(b)? - start;
        let square = along.dot(along);
        (square > 1e-18).then(|| OnLine {
            curve,
            ends: [a, b],
            local: Vec2::new(
                (at - start).dot(along) / square,
                along.cross(at - start) / square,
            ),
        })
    }

    fn now(&self, sk: &Sketch) -> Option<Vec2> {
        let start = sk.point(self.ends[0])?;
        let along = sk.point(self.ends[1])? - start;
        Some(start + along * self.local.x + Vec2::new(-along.y, along.x) * self.local.y)
    }
}

/// The geometry before a step, to compare with and to go back to.
struct Before {
    points: Vec<Vec2>,
    curves: Vec<(CurveKind, bool)>,
}

impl Before {
    fn new(sk: &Sketch) -> Before {
        Before {
            points: sk.points.iter().map(|p| p.pos).collect(),
            curves: (sk.curves.iter())
                .map(|c| (c.kind.clone(), c.reversed))
                .collect(),
        }
    }

    fn restore(&self, sk: &mut Sketch) {
        for (p, at) in sk.points.iter_mut().zip(&self.points) {
            p.pos = *at;
        }
        for (c, (kind, reversed)) in sk.curves.iter_mut().zip(&self.curves) {
            c.kind = kind.clone();
            c.reversed = *reversed;
        }
    }

    fn lines<'a>(&'a self, sk: &'a Sketch) -> impl Iterator<Item = (f64, f64)> + 'a {
        self.curves.iter().filter_map(|(kind, _)| {
            let CurveKind::Line { a, b } = *kind else {
                return None;
            };
            let was = self.points[a].dist(self.points[b]);
            Some((was, sk.point(a)?.dist(sk.point(b)?)))
        })
    }

    /// Pressed to a thousandth of its length: no direction is left for what is
    /// constrained to it.
    fn squashed(&self, sk: &Sketch) -> bool {
        self.lines(sk)
            .any(|(was, now)| was > SHRINK_FROM && now < was * 1e-3)
    }

    fn shrank(&self, sk: &Sketch) -> bool {
        let gone = |was: f64, now: f64| was > SHRINK_FROM && !matches!(now, r if r >= SHRINK_TO);
        self.lines(sk).any(|(was, now)| gone(was, now))
            || (self.curves.iter().zip(sk.curves.iter())).any(|((was, _), now)| {
                match (was, &now.kind) {
                    (CurveKind::Circle { r: was, .. }, CurveKind::Circle { r, .. }) => {
                        gone(*was, *r)
                    }
                    _ => false,
                }
            })
    }

    fn flung(&self, sk: &Sketch, reach: f64) -> bool {
        // Written so that a position that is no number counts too.
        (sk.points.iter().zip(&self.points))
            .any(|(p, was)| !matches!(p.pos.dist(*was), d if d <= reach))
    }

    /// A line that is tangent to something round was pressed to next to nothing,
    /// or through it. It has no direction left to be tangent with, or is tangent
    /// on its far side, and no later step gets it out of there again.
    fn pressed(&self, sk: &Sketch) -> bool {
        let gone = |line: usize, round: usize| {
            let (Some((CurveKind::Line { a, b }, _)), Some(now)) =
                (self.curves.get(line), sk.curves.get(line))
            else {
                return false;
            };
            let CurveKind::Line { a: c, b: d } = now.kind else {
                return false;
            };
            let was = self.points[*b] - self.points[*a];
            let now = sk.point(c).zip(sk.point(d)).map(|(c, d)| d - c);
            let least = sk.radius(round).unwrap_or(0.0) * LEAST_TANGENT;
            now.is_some_and(|now| {
                was.dot(now) < 0.0 || (now.len() < least && now.len() < was.len())
            })
        };
        sk.constraints
            .iter()
            .any(|k| matches!(k.kind, ConstraintKind::Tangent { a, b } if gone(a, b) || gone(b, a)))
    }

    /// An arc's end passed through its start, or the arc is on the other side of
    /// its chord: that changes its sweep by half a turn exactly.
    fn wrapped(&self, sk: &Sketch) -> bool {
        let clear = |s: f64| (SWEEP_EPS..=TAU - SWEEP_EPS).contains(&s);
        self.curves.iter().any(|(kind, _)| {
            let CurveKind::Arc { c, a, b } = *kind else {
                return false;
            };
            let was = sweep(self.points[c], self.points[a], self.points[b]);
            let (Some(c), Some(a), Some(b)) = (sk.point(c), sk.point(a), sk.point(b)) else {
                return false;
            };
            let now = sweep(c, a, b);
            (now - was).abs() >= PI - SWEEP_EPS || (clear(was) && !clear(now))
        })
    }

    /// Ends exchanged by the solver: the caller knows an arc by its ends.
    fn turned(&self, sk: &Sketch) -> bool {
        (self.curves.iter().zip(sk.curves.iter())).any(|((was, _), now)| {
            matches!((was, &now.kind), (CurveKind::Arc { a, .. }, CurveKind::Arc { a: b, .. }) if a != b)
        })
    }
}

fn sweep(center: Vec2, a: Vec2, b: Vec2) -> f64 {
    ((b - center).angle() - (a - center).angle()).rem_euclid(TAU)
}

/// Moves `thing`, held at `from`, towards `to`. `sk` is solved and stays so.
/// `blocked` is kept from frame to frame of one drag.
pub fn drag(
    sk: &mut Sketch,
    thing: Thing,
    from: Vec2,
    to: Vec2,
    blocked: &mut Option<Blocked>,
) -> Got {
    let stays = Got {
        at: from,
        more: false,
    };
    if !(from.is_finite() && to.is_finite()) {
        return stays;
    }
    // A circle whose radius is given can only follow with its centre.
    if let Some((center, ends)) = held_radius(sk, thing) {
        let Some(at) = sk.point(center) else {
            return stays;
        };
        let way = to - from;
        let got = walk(sk, Thing::Point(center), &ends, at, at + way, blocked);
        return Got {
            at: got.at - at + from,
            ..got
        };
    }
    walk(sk, thing, &[], from, to, blocked)
}

/// How a step went. One that did not solve is taken back.
enum Step {
    Solved,
    Failed,
    /// It solved as another drawing: an arc has turned through itself.
    Wrapped,
}

struct Walker {
    path: Path,
    hold: Hold,
    /// The same, and what should stay put when it can.
    keep: Option<Hold>,
    found: Before,
    reach: f64,
    /// What the solver may spend on placing things by construction.
    budget: Budget,
    /// Stops a solve once the frame's work is done.
    stop: CancelToken,
}

impl Walker {
    fn step(&mut self, sk: &mut Sketch, last: &Before, t: f64) -> Step {
        let mut solve = |sk: &mut Sketch, hold: &Hold| {
            self.path.apply(sk, t);
            let from = Some(last.points.as_slice());
            let budget = Some(&mut self.budget);
            cancel::within(&self.stop, || {
                solve_with(sk, hold, from, Analysis::StatusOnly, budget).ok()
            })
        };
        let mut ok = false;
        if let Some(keep) = &self.keep {
            ok = solve(sk, keep) && !last.wrapped(sk) && !last.shrank(sk);
            if !ok {
                last.restore(sk);
            }
        }
        let how = if !(ok || solve(sk, &self.hold)) || last.shrank(sk) {
            Step::Failed
        } else if last.wrapped(sk) || last.turned(sk) {
            Step::Wrapped
        } else if last.flung(sk, self.reach) || self.found.squashed(sk) || last.pressed(sk) {
            Step::Failed
        } else {
            return Step::Solved;
        };
        last.restore(sk);
        how
    }

    fn steps(&self, sk: &Sketch, fraction: f64) -> usize {
        let step = |size: f64| (size * fraction).max(LEAST_STEP);
        let way = self.path.length();
        // A frame of a slow drag: told without looking at what hangs together.
        if way <= step(smallest(sk, &self.hold, None)) {
            return 1;
        }
        let together = sk.coupled(&self.hold.points, &self.hold.radii);
        let n = (way / step(smallest(sk, &self.hold, Some(&together)))).ceil();
        if n.is_finite() && n >= 1.0 {
            (n as usize).min(MOST_STEPS)
        } else {
            1
        }
    }
}

fn walk(
    sk: &mut Sketch,
    thing: Thing,
    along: &[usize],
    from: Vec2,
    to: Vec2,
    before: &mut Option<Blocked>,
) -> Got {
    let stays = Got {
        at: from,
        more: false,
    };
    let was = before.take();
    // The pointer rests.
    let rests = was.is_some_and(|b| b.to == to);
    if was.is_some_and(|b| rests && b.settled) {
        *before = was;
        return stays;
    }
    // On the blocked side a step fails after all its rounds, a third of what a
    // frame costs, and the search along what is in the way gets to the pointer
    // too when it comes back. Only what is behind it has to be walked to: that is
    // tried again once the pointer is somewhere else.
    let skip = was.filter(|b| !rests && b.walked.dist(to) < b.left / 2.0);
    let Some((mut path, hold)) = plan(sk, thing, from, to) else {
        return stays;
    };
    let mut keep = kept_ends(sk, thing, &hold);
    if let Path::Slide { points, .. } = &mut path
        && !along.is_empty()
    {
        let keep = keep.get_or_insert_with(|| hold.clone());
        keep.points.extend(along);
        points.extend(along.iter().filter_map(|&p| Some((p, sk.point(p)?))));
    }
    let on_line = OnLine::new(sk, thing, from);
    let mut walker = Walker {
        reach: FLUNG * (extent(sk) + path.length()).max(1.0),
        found: Before::new(sk),
        budget: Budget::new(PLACING_WORK),
        stop: stop(sk),
        path,
        hold,
        keep,
    };
    let mut last = Before::new(sk);
    let mut size = 1.0 / walker.steps(sk, STEP) as f64;
    let (mut t, mut good) = (0.0, 0.0);
    let (mut blocked, mut wrapped, mut more, mut short) = (false, false, false, false);
    'walk: while t < 1.0 && skip.is_none() {
        if walker.stop.is_cancelled() {
            // The rest of the way is for the next frame.
            more = good > 0.0;
            break;
        }
        if walker.budget.exhausted() && !short {
            short = true;
            size = 1.0 / walker.steps(sk, SHORT_STEP) as f64;
        }
        t = if t + 1.5 * size > 1.0 { 1.0 } else { t + size };
        match walker.step(sk, &last, t) {
            Step::Solved => {
                (good, blocked) = (t, false);
                last = Before::new(sk);
                continue;
            }
            Step::Wrapped => {
                wrapped = true;
                break;
            }
            Step::Failed => {}
        }
        // A line that cannot be moved as it lies may turn, which is found below.
        if on_line.is_some() {
            break;
        }
        if !blocked {
            // As near as it goes to the step that fails: the next ones start
            // there, and may land past what is in the way. The shortest first,
            // so that what cannot move at all costs one solve.
            blocked = true;
            let fine = size / HALVINGS;
            let (mut miss, mut mid) = (t, good + fine);
            while miss - good > fine && !walker.stop.is_cancelled() {
                match walker.step(sk, &last, mid) {
                    Step::Solved => {
                        good = mid;
                        last = Before::new(sk);
                    }
                    Step::Wrapped => {
                        wrapped = true;
                        break 'walk;
                    }
                    Step::Failed => miss = mid,
                }
                mid = f64::midpoint(good, miss);
            }
        }
    }

    let place = |sk: &Sketch| match (on_line, thing) {
        (Some(l), _) => l.now(sk),
        (None, Thing::Point(p)) => sk.point(p),
        (None, Thing::Curve(_)) => None,
    };
    let short_of_it = place(sk).is_some_and(|at| at.dist(to) > THERE);
    if short_of_it && !wrapped {
        let together = sk.coupled(&walker.hold.points, &walker.hold.radii);
        let most = smallest(sk, &walker.hold, Some(&together)) * SHORT_STEP;
        let most = most.min(walker.path.length()).max(LEAST_STEP);
        let (found, reach) = (&walker.found, walker.reach);
        let sound = |before: &Sketch, after: &Sketch| {
            let was = Before::new(before);
            !was.wrapped(after)
                && !was.turned(after)
                && !was.shrank(after)
                && !was.flung(after, reach)
                && !found.squashed(after)
                && !was.pressed(after)
                && fillets_kept(before, after)
        };
        let mut nearest = for_nearest(sk);
        let fixed = (!rests).then(|| fix_far(sk, &walker.hold.points, &together));
        let part = fixed.as_ref().is_some_and(|f| !f.is_empty());
        let budget = Some(&mut nearest);
        match (thing, on_line) {
            (Thing::Point(p), _) => move_point_towards(sk, p, to, most, budget, sound),
            (_, Some(l)) => move_line_towards(sk, l.curve, l.local, to, most, budget, sound),
            _ => false,
        };
        fixed.unwrap_or_default().free(sk);
        let at = place(sk).filter(|at| at.dist(to) > THERE);
        let ran_out = nearest.exhausted() && at.is_some_and(|at| at.dist(from) > 1e-9);
        more = at.is_some() && (part || ran_out);
        *before = at.map(|at| Blocked {
            to,
            walked: skip.map_or(to, |b| b.walked),
            left: skip.map_or(at.dist(to), |b| b.left),
            settled: !more,
        });
    }
    let at = place(sk).unwrap_or_else(|| match &walker.path {
        Path::Slide { by, .. } => from + *by * good,
        Path::Radius { .. } | Path::ArcRadius { .. } => rim(sk, thing, to).unwrap_or(from),
    });
    Got { at, more }
}

/// The points and radii that were fixed for a search.
#[derive(Default)]
struct Fixed {
    points: Vec<usize>,
    curves: Vec<usize>,
}

impl Fixed {
    fn is_empty(&self) -> bool {
        self.points.is_empty() && self.curves.is_empty()
    }

    fn free(self, sk: &mut Sketch) {
        for p in self.points {
            sk.points[p].fixed = false;
        }
        for c in self.curves {
            sk.curves[c].fixed = false;
        }
    }
}

/// Fixes what the drag could move but for the [`AROUND`] unknowns nearest to the
/// `held` points, counted by the constraints between them.
fn fix_far(sk: &mut Sketch, held: &[usize], together: &(Vec<bool>, Vec<bool>)) -> Fixed {
    let n = sk.points.len();
    let round = |c: usize| {
        let kind = &sk.curves[c].kind;
        matches!(kind, CurveKind::Circle { .. } | CurveKind::Ellipse { .. })
    };
    // Points, then the radii of circles; what an equation is about is linked.
    let mut links: Vec<Vec<usize>> = Vec::new();
    for k in &sk.constraints {
        let mut all = sk.constraint_points(&k.kind);
        all.extend(
            (k.kind.indices().1.into_iter())
                .filter(|c| round(*c))
                .map(|c| n + c),
        );
        links.push(all);
    }
    for (i, c) in sk.curves.iter().enumerate() {
        match c.kind {
            CurveKind::Arc { .. } => links.push(c.kind.point_ids()),
            // Fixing its radius fixes its centre too.
            CurveKind::Circle { c, .. } | CurveKind::Ellipse { c, .. } => {
                links.push(vec![c, n + i])
            }
            _ => {}
        }
    }
    let mut at: Vec<Vec<usize>> = vec![Vec::new(); n + sk.curves.len()];
    for (i, link) in links.iter().enumerate() {
        for &v in link {
            at[v].push(i);
        }
    }
    let moves = |v: usize| match v.checked_sub(n) {
        None => together.0[v] && !sk.point_locked(v),
        Some(c) => together.1[c] && !sk.curves[c].fixed,
    };
    let mut near = vec![false; at.len()];
    let mut used = vec![false; links.len()];
    let mut queue: std::collections::VecDeque<usize> = held.iter().copied().collect();
    held.iter().for_each(|p| near[*p] = true);
    let mut room = AROUND;
    while let Some(v) = queue.pop_front() {
        for &i in &at[v] {
            if std::mem::replace(&mut used[i], true) {
                continue;
            }
            for &w in &links[i] {
                let takes = if w < n { 2 } else { 1 };
                if !near[w] && room >= takes && moves(w) {
                    near[w] = true;
                    room -= takes;
                    queue.push_back(w);
                }
            }
        }
    }
    let far = |v: &usize| !near[*v] && moves(*v);
    let fixed = Fixed {
        points: (0..n).filter(far).collect(),
        curves: (n..at.len()).filter(far).map(|v| v - n).collect(),
    };
    for &p in &fixed.points {
        sk.points[p].fixed = true;
    }
    for &c in &fixed.curves {
        sk.curves[c].fixed = true;
    }
    fixed
}

/// The point of a round curve that is nearest to `to`.
fn rim(sk: &Sketch, thing: Thing, to: Vec2) -> Option<Vec2> {
    let Thing::Curve(curve) = thing else {
        return None;
    };
    let (CurveKind::Circle { c, .. } | CurveKind::Arc { c, .. } | CurveKind::Ellipse { c, .. }) =
        sk.curves[curve].kind
    else {
        return None;
    };
    let center = sk.point(c)?;
    if let CurveKind::Ellipse { m, r, .. } = sk.curves[curve].kind {
        let across = (sk.point(m)? - center).normalized()?.perp();
        let side = across.dot(to - center).signum();
        return Some(to + across * (side * r - across.dot(to - center)));
    }
    Some(center + (to - center).normalized()? * sk.radius(curve)?)
}

/// The centre and the free ends of a circle or arc whose radius cannot change
/// while its centre stays.
fn held_radius(sk: &Sketch, thing: Thing) -> Option<(usize, Vec<usize>)> {
    let Thing::Curve(curve) = thing else {
        return None;
    };
    let (center, mut ends) = match sk.curves[curve].kind {
        CurveKind::Circle { c, .. } => (c, Vec::new()),
        CurveKind::Arc { c, a, b } => (c, vec![a, b]),
        _ => return None,
    };
    if sk.curve_locked(curve) || sk.point_locked(center) {
        return None;
    }
    let mut kinds = sk.constraints.iter().map(|k| &k.kind);
    let given = kinds.clone().any(|k| {
        matches!(*k, ConstraintKind::Radius { c, .. } | ConstraintKind::Diameter { c, .. } if c == curve)
    });
    let touched = ends.iter().any(|&p| sk.point_locked(p))
        || kinds.any(|k| {
            k.indices().1.contains(&curve)
                || sk.constraint_points(k).iter().any(|p| ends.contains(p))
        });
    if !(given || (touched && radius_determined(sk, curve, center))) {
        return None;
    }
    ends.retain(|&p| !sk.point_locked(p));
    Some((center, ends))
}

/// Whether a radius dimension would take no freedom away with the centre held.
fn radius_determined(sk: &Sketch, curve: usize, center: usize) -> bool {
    let hold = Hold {
        points: vec![center],
        radii: Vec::new(),
    };
    let mut probe = sk.clone();
    let before = solve_with(&mut probe, &hold, None, Analysis::Freedom, None);
    let Some(value) = probe.radius(curve) else {
        return false;
    };
    let kind = ConstraintKind::Radius { c: curve, value };
    if !before.ok() || probe.add_constraint(kind, None).is_err() {
        return false;
    }
    let after = solve_with(&mut probe, &hold, None, Analysis::Freedom, None);
    after.ok() && after.dof == before.dof
}

/// `hold` and the other ends of the lines a dragged point ends that are tangent
/// to something: the curve they touch should take the change, not they.
fn kept_ends(sk: &Sketch, thing: Thing, hold: &Hold) -> Option<Hold> {
    let Thing::Point(p) = thing else {
        return None;
    };
    let mut keep = hold.clone();
    for (i, c) in sk.curves.iter().enumerate() {
        let CurveKind::Line { a, b } = c.kind else {
            continue;
        };
        if a != p && b != p {
            continue;
        }
        let far = if a == p { b } else { a };
        let tangent = (sk.constraints.iter())
            .any(|k| matches!(k.kind, ConstraintKind::Tangent { a, b } if a == i || b == i));
        if tangent && far != p && !sk.point_locked(far) && !keep.points.contains(&far) {
            keep.points.push(far);
        }
    }
    (keep.points.len() > hold.points.len()).then_some(keep)
}

/// What moves and what the solves hold; `None` when it cannot move.
fn plan(sk: &Sketch, thing: Thing, from: Vec2, to: Vec2) -> Option<(Path, Hold)> {
    let mut hold = Hold::default();
    let curve = match thing {
        Thing::Point(p) => {
            let at = sk.point(p).filter(|_| !sk.point_locked(p))?;
            hold.points.push(p);
            let points = vec![(p, at)];
            return Some((
                Path::Slide {
                    points,
                    by: to - at,
                },
                hold,
            ));
        }
        Thing::Curve(c) if sk.curve_locked(c) => return None,
        Thing::Curve(c) => c,
    };
    let free = |p: &usize| !sk.point_locked(*p);
    let path = match sk.curves[curve].kind.clone() {
        CurveKind::Circle { c, r } => {
            let to = sk.point(c)?.dist(to);
            hold.points.push(c);
            hold.radii.push(curve);
            Path::Radius {
                curve,
                from: r,
                to: if to > 1e-9 { to } else { r },
            }
        }
        CurveKind::Ellipse { c, m, r } => {
            let center = sk.point(c)?;
            let long = (sk.point(m)? - center).normalized()?;
            let to = long.cross(to - center).abs();
            hold.points.extend([c, m]);
            hold.radii.push(curve);
            Path::Radius {
                curve,
                from: r,
                to: if to > 1e-9 { to } else { r },
            }
        }
        CurveKind::Arc { c, a, b } => {
            let center = sk.point(c)?;
            let (r, to) = (sk.radius(curve)?, center.dist(to));
            hold.points.extend([c, a, b]);
            let ray = |p: usize| Some((p, (sk.point(p)? - center).normalized()?));
            Path::ArcRadius {
                center,
                ends: [a, b].into_iter().filter(free).filter_map(ray).collect(),
                from: r,
                to: if to > 1e-9 { to } else { r },
            }
        }
        kind => {
            let mut all = kind.point_ids();
            all.sort_unstable();
            all.dedup();
            let own = all.iter().copied().filter(free);
            let points = own.filter_map(|p| Some((p, sk.point(p)?))).collect();
            hold.points = all;
            Path::Slide {
                points,
                by: to - from,
            }
        }
    };
    Some((path, hold))
}

/// The unknowns and the rules, had everything one common system: a round of a
/// solve costs the unknowns by the unknowns by the rules.
fn size(sk: &Sketch) -> (usize, usize) {
    let radius = |k: &&CurveKind| matches!(k, CurveKind::Circle { .. } | CurveKind::Ellipse { .. });
    let kinds = || sk.curves.iter().map(|c| &c.kind);
    let arcs = kinds().filter(|k| matches!(k, CurveKind::Arc { .. }));
    let unknowns = 2 * sk.points.len() + kinds().filter(radius).count();
    (
        unknowns.max(1),
        (sk.constraints.len() + arcs.count()).max(1),
    )
}

/// Stops the solves of a frame. The solver asks once a round and once for each
/// unknown it eliminates, which costs about the unknowns by the rules.
fn stop(sk: &Sketch) -> CancelToken {
    let (unknowns, rules) = size(sk);
    let steps = (SOLVE_WORK / (unknowns * rules)).max(LEAST_ROUNDS * unknowns);
    CancelToken::after_polls(steps as u64)
}

fn for_nearest(sk: &Sketch) -> Budget {
    let (unknowns, rules) = size(sk);
    Budget::new(NEAREST_WORK.max(LEAST_ROUNDS * unknowns * unknowns * rules))
}

/// The diagonal of the points' box and the widest circle.
fn extent(sk: &Sketch) -> f64 {
    let mut span = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for p in sk.points.iter() {
        for (s, v) in span.iter_mut().zip([p.pos.x, p.pos.y]) {
            *s = [s[0].min(v), s[1].max(v)];
        }
    }
    let widest = (0..sk.curves.len())
        .filter_map(|c| sk.radius(c))
        .fold(0.0, f64::max);
    let [x, y] = span.map(|s| (s[1] - s[0]).max(0.0));
    x.hypot(y) + 2.0 * widest
}

/// The smallest size that can make the drawing take another solution: every
/// length a constraint holds. A line that only keeps its direction holds none,
/// and what is held moves as one. `together`: only of the points and radii that
/// the drag moves.
fn smallest(sk: &Sketch, hold: &Hold, together: Option<&(Vec<bool>, Vec<bool>)>) -> f64 {
    let moves = |points: &[usize], radii: &[usize]| {
        together.is_none_or(|(p, r)| points.iter().any(|&i| p[i]) || radii.iter().any(|&i| r[i]))
    };
    let round = |c: usize| match &sk.curves[c].kind {
        CurveKind::Circle { .. } | CurveKind::Ellipse { .. } => moves(&[], &[c]),
        kind => moves(&kind.point_ids(), &[]),
    };
    let length = |l: usize| match sk.curves[l].kind {
        CurveKind::Line { a, b } => Some(sk.point(a)?.dist(sk.point(b)?)),
        _ => None,
    };
    let mut least = f64::INFINITY;
    let mut take = |size: f64, counts: &dyn Fn() -> bool| {
        let size = size.abs();
        if size.is_finite() && size > 1e-9 && size < least && counts() {
            least = size;
        }
    };
    for k in sk.constraints.iter().map(|k| &k.kind) {
        match *k {
            ConstraintKind::Equal { a, b } => {
                for l in [a, b].into_iter().filter_map(length) {
                    take(l, &|| moves(&sk.constraint_points(k), &[]));
                }
            }
            ConstraintKind::Radius { c, value } => take(value, &|| round(c)),
            ConstraintKind::Diameter { c, value } => take(value / 2.0, &|| round(c)),
            _ if k.is_angle() => {}
            _ => {
                if let Some(v) = k.value() {
                    take(v, &|| {
                        let points = sk.constraint_points(k);
                        !points.iter().all(|p| hold.points.contains(p))
                            && moves(&points, &k.indices().1)
                    });
                }
            }
        }
    }
    for c in 0..sk.curves.len() {
        if let Some(r) = sk.radius(c) {
            take(r, &|| round(c));
        }
    }
    least
}
