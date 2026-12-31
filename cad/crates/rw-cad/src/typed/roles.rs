//! What each segment of a profile is called once it is a wall.
//!
//! Only from the profile itself, and from what a wall is rather than its place
//! in a list: a role goes to one segment or to none.

use rw_part::worker::{ProgramPoint as P, ProgramSeg};

use super::program::{Path, Wire};

/// The name of a wall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    pub text: String,
    /// False: other walls may have it, or it says too little to tell which wall
    /// it is.
    pub exact: bool,
}

pub fn exact(text: &str) -> Role {
    Role {
        text: text.to_owned(),
        exact: true,
    }
}

pub fn vague(text: &str) -> Role {
    Role {
        text: text.to_owned(),
        exact: false,
    }
}

/// How near two lengths have to be to count as one, in mm. The rocket's own
/// tree is on a grid of a millionth.
const SAME: f64 = 1e-6;

fn end(s: &ProgramSeg, from: P) -> P {
    match s {
        ProgramSeg::Line { to } | ProgramSeg::Arc { to, .. } => *to,
        ProgramSeg::Spline { fit, reversed, .. } => {
            let e = if *reversed { fit.first() } else { fit.last() };
            e.copied().unwrap_or(from)
        }
    }
}

/// Each segment with its two ends.
fn ends(start: P, segs: &[ProgramSeg]) -> Vec<(P, P)> {
    let mut now = start;
    (segs.iter())
        .map(|s| {
            let from = now;
            now = end(s, from);
            (from, now)
        })
        .collect()
}

/// Gives `text` to the only one of `which`.
fn give(out: &mut [Role], which: &[usize], text: &str) {
    if let [one] = which {
        out[*one] = exact(text);
    }
}

/// One segment of a turned profile: what is at right angles to the axis, what
/// runs along it, and everything else.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wall {
    /// Lies on the axis and sweeps nothing.
    Axis,
    /// Flat; true where it looks the way the axis runs.
    Flat(bool),
    /// Round, of one radius all along.
    Straight(f64),
    Shaped,
}

/// The walls of a profile turned about the line through `o` along `d`, both in
/// the wire's plane. The outside runs from the aft end back to the fore end, the
/// inside from there to the aft end again.
pub fn turned(wire: &Wire, o: P, d: P) -> Vec<Role> {
    let Path::Pieces(start, segs) = &wire.path else {
        return vec![vague("side")];
    };
    let mut out = vec![vague("side"); segs.len()];
    let place = |p: P| {
        let v = [p[0] - o[0], p[1] - o[1]];
        let r = v[1] * d[0] - v[0] * d[1];
        (v[0] * d[0] + v[1] * d[1], r)
    };
    let ends = ends(*start, segs);
    // On the other side of the axis the wire runs the other way round it.
    let side = ends.iter().map(|e| place(e.0).1).fold(
        0.0,
        |a: f64, r| {
            if r.abs() > a.abs() { r } else { a }
        },
    );
    let at: Vec<[(f64, f64); 2]> = (ends.iter())
        .map(|(a, b)| [*a, *b].map(|p| (place(p).0, place(p).1.abs())))
        .collect();
    let n = segs.len();
    let walls: Vec<Wall> = (0..n)
        .map(|i| {
            let [(s0, r0), (s1, r1)] = at[i];
            let line = matches!(segs[i], ProgramSeg::Line { .. });
            if line && r0 < SAME && r1 < SAME {
                Wall::Axis
            } else if line && (s0 - s1).abs() < SAME {
                // Counter-clockwise with the solid on its left: going away from
                // the axis it looks aft.
                Wall::Flat((r1 > r0) == (side > 0.0))
            } else if line && (r0 - r1).abs() < SAME {
                Wall::Straight(r0)
            } else {
                Wall::Shaped
            }
        })
        .collect();
    let stations = || at.iter().flatten().map(|e| e.0);
    let fore = stations().fold(f64::INFINITY, f64::min);
    let aft = stations().fold(f64::NEG_INFINITY, f64::max);
    let flat_at = |s: f64| -> Vec<usize> {
        let here = |i: &usize| matches!(walls[*i], Wall::Flat(_)) && (at[*i][0].0 - s).abs() < SAME;
        (0..n).filter(here).collect()
    };
    let (front, back) = (flat_at(fore), flat_at(aft));
    give(&mut out, &front, "fore");
    give(&mut out, &back, "aft");

    // The way the wire leaves the aft end is the outside; seen from the other
    // side of the axis it is the way it comes.
    let order: Vec<usize> = if side > 0.0 {
        (0..n).collect()
    } else {
        (0..n).rev().collect()
    };
    let first = |k: usize| if side > 0.0 { at[k][0] } else { at[k][1] };
    let last = |k: usize| if side > 0.0 { at[k][1] } else { at[k][0] };
    let Some(leave) = (0..n).find(|j| {
        let k = order[*j];
        (first(k).0 - aft).abs() < SAME
            && (last(k).0 - aft).abs() >= SAME
            && !matches!(walls[k], Wall::Axis)
    }) else {
        return out;
    };
    let (mut outside, mut inside) = (Vec::new(), Vec::new());
    let mut out_now = true;
    for j in 0..n {
        let k = order[(leave + j) % n];
        if out_now {
            outside.push(k);
            out_now = (last(k).0 - fore).abs() >= SAME;
        } else {
            inside.push(k);
        }
    }
    let ends_too: Vec<usize> = front.into_iter().chain(back).collect();
    let wall = |k: &usize| !ends_too.contains(k) && !matches!(walls[*k], Wall::Axis);
    outside.retain(wall);
    inside.retain(wall);
    let straight = |k: &usize| matches!(walls[*k], Wall::Straight(_));
    let shaped = |k: &usize| walls[*k] == Wall::Shaped;
    let facing = |aft: bool| move |w: Wall| w == Wall::Flat(aft);
    let only = |of: &[usize], is: &dyn Fn(&usize) -> bool| -> Vec<usize> {
        of.iter().copied().filter(|k| is(k)).collect()
    };
    let from = |k: usize| first(k).0.min(last(k).0);

    // Outside: the shaped wall, else the widest, with a shoulder on either side.
    let radius = |k: &usize| match walls[*k] {
        Wall::Straight(r) => r,
        _ => first(*k).1.max(last(*k).1),
    };
    let widest = outside.iter().map(&radius).fold(0.0, f64::max);
    let mut main = only(&outside, &shaped);
    if main.is_empty() {
        main = only(&outside, &|k| straight(k) && radius(k) > widest - SAME);
    } else {
        let band = only(&outside, &|k| straight(k) && radius(k) > widest - SAME);
        give(&mut out, &band, "band");
    }
    give(&mut out, &main, "outer");
    if let [main] = main.as_slice() {
        let narrow = |k: &usize| straight(k) && radius(k) < widest - SAME;
        let ahead = only(&outside, &|k| narrow(k) && from(*k) < from(*main));
        let behind = only(&outside, &|k| narrow(k) && from(*k) > from(*main));
        give(&mut out, &ahead, "fore shoulder");
        give(&mut out, &behind, "aft shoulder");
    }
    for (aft, text) in [(false, "fore step"), (true, "aft step")] {
        let is = facing(aft);
        give(&mut out, &only(&outside, &|k| is(walls[*k])), text);
    }

    // Inside: a bore, or a shaped wall between two.
    let shaped_in = only(&inside, &shaped);
    let mut straight_in = only(&inside, &straight);
    straight_in.sort_by(|a, b| from(*a).total_cmp(&from(*b)));
    give(&mut out, &shaped_in, "inner");
    match (shaped_in.as_slice(), straight_in.as_slice()) {
        ([], [_]) => give(&mut out, &straight_in, "bore"),
        ([], [a, b]) => {
            give(&mut out, &[*a], "fore bore");
            give(&mut out, &[*b], "aft bore");
        }
        ([], [a, middle, b]) => {
            give(&mut out, &[*a], "fore bore");
            give(&mut out, &[*middle], "bore");
            give(&mut out, &[*b], "aft bore");
        }
        ([main], _) => {
            let (a, b): (Vec<usize>, Vec<usize>) =
                straight_in.iter().partition(|k| from(**k) < from(*main));
            give(&mut out, &a, "fore bore");
            give(&mut out, &b, "aft bore");
        }
        _ => {}
    }
    for (aft, text) in [(false, "fore web"), (true, "aft web")] {
        let is = facing(aft);
        give(&mut out, &only(&inside, &|k| is(walls[*k])), text);
    }
    out
}

/// The sides of a flat plate. A fin's chord lies on `v = 0` with its span above.
pub fn pushed(wire: &Wire, is_hole: bool) -> Vec<Role> {
    let Path::Pieces(start, segs) = &wire.path else {
        return vec![if is_hole {
            vague("hole")
        } else {
            exact("wall")
        }];
    };
    let mut out = vec![vague("outline"); segs.len()];
    if is_hole {
        return vec![vague("hole"); segs.len()];
    }
    let ends = ends(*start, segs);
    let top = ends.iter().map(|e| e.0[1]).fold(0.0, f64::max);
    let level = |v: f64| -> Vec<usize> {
        let flat = |i: &usize| {
            let (a, b) = ends[*i];
            matches!(segs[*i], ProgramSeg::Line { .. })
                && (a[1] - v).abs() < SAME
                && (b[1] - v).abs() < SAME
        };
        (0..segs.len()).filter(flat).collect()
    };
    if top > SAME {
        give(&mut out, &level(0.0), "root");
        give(&mut out, &level(top), "tip");
    }
    out
}

/// The sides of a fin made of sections, whose thickness lies along `v`.
pub fn ruled(wires: &[Wire]) -> Vec<Role> {
    let Some(Path::Pieces(_, first)) = wires.first().map(|w| &w.path) else {
        return vec![exact("outer")];
    };
    let mut out = vec![vague("outline"); first.len()];
    let mut looks: Vec<Option<bool>> = vec![None; first.len()];
    for (n, w) in wires.iter().enumerate() {
        let Path::Pieces(start, segs) = &w.path else {
            return out;
        };
        for (i, (a, b)) in ends(*start, segs).into_iter().enumerate().take(first.len()) {
            let level = matches!(segs[i], ProgramSeg::Line { .. })
                && (a[1] - b[1]).abs() < SAME
                && (a[0] - b[0]).abs() > SAME;
            // Counter-clockwise, the upper side runs back.
            let up = level.then_some(b[0] < a[0]);
            if n == 0 || looks[i] != up {
                looks[i] = if n == 0 { up } else { None };
            }
        }
    }
    for (up, text) in [(true, "flat_a"), (false, "flat_b")] {
        let which: Vec<usize> = (0..looks.len()).filter(|i| looks[*i] == Some(up)).collect();
        give(&mut out, &which, text);
    }
    out
}
