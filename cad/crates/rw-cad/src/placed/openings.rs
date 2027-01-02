//! Whether anything covers a round hole.
//!
//! A pin a little thinner than the hole stands in it and out of either end; what
//! shares a volume with the pin is in the way of a wire. So a hole that is only
//! touched is open, one that is half covered is not, and one that does not go
//! through is closed by its own solid. An end is where the hole comes out of the
//! solid, past the cone it is sunk by and any wider hole behind that.

use rw_part::worker::{COVER_MM3, Cover, Opening, OpeningEnd, PIN_GAP_MM};
use solidcraft_kernel::query::Query;
use solidcraft_kernel::{self as kernel, Body, MeshTolerance};

use super::meet::{self, Met, Shared};
use super::{Piece, Placed};
use crate::fault::Fault;
use crate::vector::{V3, X, Y, Z, add, cross, dot, foot, from_vec3, len, neg, scale, squared, sub};

/// Two walls whose radii and axes are this near, in mm, are one.
const SAME: f64 = 1e-4;

/// Where a wall is looked for: so many places round the axis, and at each so
/// many heights, because the ends of a hole in a round tube are not flat.
const ROUND: usize = 16;
const HEIGHTS: usize = 9;

/// A round wall seen from inside, `from` to `to` along the axis.
struct Hole {
    faces: Vec<usize>,
    at: V3,
    along: V3,
    radius: f64,
    from: f64,
    to: f64,
    /// Where it comes out, before `from` and after `to`.
    mouths: [f64; 2],
}

/// A wall about the axis of a hole that is wider away from it, where it is
/// narrowest and where it ends, each along the axis with the radius there.
struct Wider {
    near: [f64; 2],
    far: [f64; 2],
}

/// The cones and cylinders about the axis of `h` seen from inside, as they
/// follow each other along `way` times its direction.
fn wider(body: &Body, h: &Hole, way: f64) -> Vec<Wider> {
    let mut out = Vec::new();
    for f in 0..body.face_count() {
        let (c, slope) = match kernel::cone_face(body, f) {
            Some((c, half)) => (c, libm::tan(half)),
            None => match kernel::cylinder_face(body, f) {
                Some(c) => (c, 0.0),
                None => continue,
            },
        };
        let (at, along) = (from_vec3(c.axis_point), from_vec3(*c.axis));
        let on_axis =
            len(cross(h.along, along)) < 1e-6 && len(sub(at, foot(at, h.at, h.along))) < SAME;
        if !c.internal || !on_axis {
            continue;
        }
        let [a, b] = [c.start, c.end].map(|s| {
            let radius = if slope > 0.0 { s * slope } else { c.radius };
            let p = add(at, scale(along, s));
            [way * dot(sub(p, h.at), h.along), radius]
        });
        let [near, far] = if a[0] <= b[0] { [a, b] } else { [b, a] };
        if far[1] >= near[1] - SAME {
            out.push(Wider { near, far });
        }
    }
    out
}

/// Where the hole comes out past `end`, over every wall that goes on from there
/// as wide or wider.
fn mouth(body: &Body, h: &Hole, last: bool) -> f64 {
    let way = if last { 1.0 } else { -1.0 };
    let all = wider(body, h, way);
    let mut at = [if last { h.to } else { -h.from }, h.radius];
    // Every step goes on along the axis, so there are no more than walls.
    for _ in 0..all.len() {
        let goes_on = |w: &&Wider| {
            (w.near[0] - at[0]).abs() < SAME && w.near[1] >= at[1] - SAME && w.far[0] > at[0] + SAME
        };
        let Some(w) = all.iter().find(goes_on) else {
            break;
        };
        at = w.far;
    }
    way * at[0]
}

/// The walls of `body` that are holes, one for each stretch of an axis.
fn holes(body: &Body) -> Vec<Hole> {
    let mut found: Vec<Hole> = Vec::new();
    for f in 0..body.face_count() {
        let Some(c) = kernel::cylinder_face(body, f).filter(|c| c.internal) else {
            continue;
        };
        let (at, along) = (from_vec3(c.axis_point), from_vec3(*c.axis));
        let (mut from, mut to) = (c.start.min(c.end), c.start.max(c.end));
        let mut wall = Hole {
            faces: vec![f],
            at,
            along,
            radius: c.radius,
            from,
            to,
            mouths: [from, to],
        };
        // Its parts lie one behind the other or side by side; each may close the
        // gap between two others.
        found.retain_mut(|h| {
            let one_line = len(cross(h.along, along)) < 1e-6
                && len(sub(at, foot(at, h.at, h.along))) < SAME
                && (h.radius - wall.radius).abs() < SAME;
            if !one_line {
                return true;
            }
            let start = dot(sub(h.at, at), along);
            let way = dot(h.along, along).signum();
            let (a, b) = (start + way * h.from, start + way * h.to);
            let (lo, hi) = (a.min(b), a.max(b));
            if lo > to + SAME || hi < from - SAME {
                return true;
            }
            (from, to) = (from.min(lo), to.max(hi));
            wall.faces.append(&mut h.faces);
            false
        });
        (wall.from, wall.to) = (from, to);
        wall.faces.sort_unstable();
        found.push(wall);
    }
    found.retain(|h| goes_round(body, h));
    for h in &mut found {
        h.mouths = [mouth(body, h, false), mouth(body, h, true)];
    }
    found.sort_by_key(|h| h.faces[0]);
    found
}

/// Whether the wall is all the way round: a rounded inner corner is not.
fn goes_round(body: &Body, h: &Hole) -> bool {
    let Some(u) = [X, Y, Z].iter().find_map(|a| squared(*a, h.along)) else {
        return false;
    };
    let v = cross(h.along, u);
    let look = Query::of(body);
    (0..ROUND).all(|i| {
        let turn = std::f64::consts::TAU * i as f64 / ROUND as f64;
        let (sin, cos) = libm::sincos(turn);
        let side = add(scale(u, h.radius * cos), scale(v, h.radius * sin));
        // From the middle outwards: there it nearly always is.
        (0..HEIGHTS).any(|k| {
            let step = k.div_ceil(2) as f64 / HEIGHTS as f64;
            let height = if k % 2 == 0 { 0.5 + step } else { 0.5 - step };
            let along = h.from + (h.to - h.from) * height;
            let p = add(add(h.at, scale(h.along, along)), side);
            (h.faces.iter()).any(|f| look.face_contains(*f, crate::vector::vec3(p), 10.0 * SAME))
        })
    })
}

/// How far beyond `at` along `out` the nearest point of `body` is.
fn gap(body: &Body, at: V3, out: V3) -> f64 {
    let mesh = body.mesh(&MeshTolerance::chord(0.01));
    let points = mesh.iter().flat_map(|m| &m.positions);
    let nearest = points.map(|p| dot(sub(V3::from(*p), at), out));
    nearest.fold(f64::INFINITY, f64::min).max(0.0)
}

fn end(all: &[Placed], h: &Hole, last: bool, reach: f64) -> Result<OpeningEnd, String> {
    let (to, out) = match last {
        true => (h.mouths[1], h.along),
        false => (h.mouths[0], neg(h.along)),
    };
    let sunk = (to - if last { h.to } else { h.from }).abs();
    // A plug deep in a long bore is not at its mouth.
    let half = ((h.to - h.from) / 2.0).min(reach) + sunk;
    let at = add(h.at, scale(h.along, to));
    let radius = (h.radius - PIN_GAP_MM / 2.0).max(h.radius / 2.0);
    let (foot, up) = (sub(at, scale(out, half)), crate::vector::vec3(out));
    let pin = kernel::cylinder(crate::vector::vec3(foot), up, radius, half + reach);
    let pin = Piece::new(pin.map_err(|e| e.to_string())?, Vec::new());
    let (mut covers, mut not_checked) = (Vec::new(), Vec::new());
    for s in all {
        let pieces = match s.pieces() {
            Ok(p) => p,
            Err(why) => {
                not_checked.push(why);
                continue;
            }
        };
        let (mut shared, mut first) = (Vec::new(), f64::INFINITY);
        for p in pieces {
            match meet::bodies(&pin, p) {
                Met::Apart | Met::Contact => {}
                Met::Overlap(v, middle, body) => {
                    first = first.min(gap(&body, at, out));
                    shared.push(Shared::new(v, middle, *body));
                }
                Met::Unsure(why) => not_checked.push(format!("against `{}`: {why}", s.id)),
            }
        }
        let (volume, _) = meet::together(shared);
        if volume >= COVER_MM3 {
            covers.push(Cover {
                solid: s.id.clone(),
                volume,
                gap: if first.is_finite() { first } else { 0.0 },
            });
        }
    }
    Ok(OpeningEnd {
        at,
        out,
        covers,
        not_checked,
    })
}

/// # Errors
/// That `face` is not of the solid.
pub fn openings(
    all: &[Placed],
    solid: &Placed,
    face: Option<&str>,
    reach: f64,
) -> Result<Result<Vec<Opening>, String>, Fault> {
    let pieces = match solid.pieces() {
        Ok(p) => p,
        Err(why) => return Ok(Err(why)),
    };
    let mut out = Vec::new();
    let mut known = false;
    for p in pieces {
        let wanted = |f: usize| face.is_none_or(|n| p.face(f) == n);
        known |= (0..p.body.face_count()).any(wanted);
        for h in holes(&p.body) {
            if !h.faces.iter().any(|f| wanted(*f)) {
                continue;
            }
            let ends = (end(all, &h, false, reach), end(all, &h, true, reach));
            let ends = match ends {
                (Ok(a), Ok(b)) => [a, b],
                (Err(why), _) | (_, Err(why)) => return Ok(Err(why)),
            };
            out.push(Opening {
                faces: h.faces.iter().map(|f| p.face(*f)).collect(),
                diameter: 2.0 * h.radius,
                ends,
            });
        }
    }
    if let (false, Some(f)) = (known, face) {
        return Err(Fault::input(format!("`{}` has no face `{f}`", solid.id)));
    }
    // A hole of flat facets is none to this, so nothing found is no pass.
    if out.is_empty() {
        return Ok(Err(match face {
            Some(f) => format!("`{f}` of `{}` is not the wall of a round hole", solid.id),
            None => format!("`{}` has no round hole", solid.id),
        }));
    }
    Ok(Ok(out))
}
