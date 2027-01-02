//! A program's tree built on the kernel, each face with what it is called.
//!
//! Nothing is taken on trust: every sweep is weighed against the integral of
//! its own profile, and every boolean against what it can have done.

use std::collections::BTreeSet;

use solidcraft_kernel::api::{BoolOp, Loop2, Plane, Region2, Seg2};
use solidcraft_kernel::history::FaceOrigin;
use solidcraft_kernel::{self as kernel, Body};

use super::outline::{Traced, area, area_between, trace, turned_volume};
use super::program::{Face, Solid, What, Wire};
use super::roles::{self, Role};
use crate::place::Frame;
use crate::vector::{V3, cross, dot, from_vec3, len, scale, sub, unit, vec2, vec3};

/// A solid and the role of each of its faces, by the kernel's face index.
#[derive(Clone, Debug)]
pub struct Part {
    pub body: Body,
    pub faces: Vec<Role>,
}

/// How far the volume of a turned or pushed profile may be from its integral,
/// as a share. Both are good to about 1e-8.
const EXACT: f64 = 1e-6;
/// The same for a fin of many sections. The straight lines between them lie
/// inside a round outline, by as much as the sections were allowed to.
const SMOOTHED: f64 = 3e-4;
/// The most sections one smooth piece of a fin goes through. The kernel takes
/// 50, and the time grows faster than their number.
const SECTIONS: usize = 40;
/// A direction that turns by more than this from one section to the next is a
/// corner of the outline, in radians.
const CORNER: f64 = 0.25;
/// How far a smooth fin may leave the box of its sections, in mm.
const BULGE: f64 = 0.02;

type R<T> = Result<T, String>;

fn said(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn volume(b: &Body) -> R<f64> {
    let v = kernel::measure_mass(b).map_err(said)?.volume;
    if v.is_finite() && v > 0.0 {
        Ok(v)
    } else {
        Err(format!("a volume of {v} mm³"))
    }
}

fn weigh(b: &Body, want: f64, within: f64) -> R<()> {
    let v = volume(b)?;
    if (v - want).abs() > within * want.abs() + 1e-6 {
        return Err(format!("it came out with {v:.3} mm³ instead of {want:.3}"));
    }
    Ok(())
}

fn plane(f: &Frame) -> Plane {
    Plane {
        origin: vec3(f.origin),
        x: vec3(f.x),
        y: vec3(f.y),
    }
}

fn one(mut all: Vec<Body>) -> R<Body> {
    match (all.pop(), all.is_empty()) {
        (Some(b), true) => Ok(b),
        _ => Err("a profile that is not one piece".to_owned()),
    }
}

/// The roles that made a face, as one.
fn joined<'a>(of: impl IntoIterator<Item = &'a Role>) -> Role {
    let of: Vec<&Role> = of.into_iter().collect();
    let texts: BTreeSet<&str> = of.iter().map(|r| r.text.as_str()).collect();
    if texts.is_empty() {
        return roles::vague("face");
    }
    Role {
        exact: of.iter().all(|r| r.exact),
        text: texts.into_iter().collect::<Vec<_>>().join("+"),
    }
}

/// Reads the kernel's record of what each face of `body` came from.
fn faces(body: &Body, of: &dyn Fn(&FaceOrigin) -> Option<Role>) -> R<Vec<Role>> {
    let h = body
        .history()
        .ok_or("the kernel does not say where its faces are from")?;
    if h.faces.len() != body.face_count() {
        return Err("the kernel does not say where all its faces are from".to_owned());
    }
    // Next to a very thin wall the kernel also lists the pieces the face only
    // meets. A piece that has a face to itself did not make another.
    let alone = |o: &FaceOrigin| h.faces.iter().any(|f| f.origins == [*o]);
    let all = h.faces.iter().map(|f| {
        let mut made: Vec<&FaceOrigin> = f.origins.iter().collect();
        if made.len() > 1 && !made.iter().all(|o| alone(o)) {
            made.retain(|o| !alone(o));
        }
        let from: Option<Vec<Role>> = made.into_iter().map(of).collect();
        joined(&from.unwrap_or_default())
    });
    Ok(all.collect())
}

/// The profile of a face with the role of each of its pieces, the outer loop
/// first.
struct Profile {
    region: Region2,
    outer: Traced,
    holes: Vec<Traced>,
    roles: Vec<Role>,
}

fn profile(
    face: &Face,
    beyond: &dyn Fn([f64; 2]) -> bool,
    roles_of: &dyn Fn(&Wire, bool) -> Vec<Role>,
) -> R<Profile> {
    let outer = trace(&[&face.outer], beyond, None)?.remove(0);
    let mut roles = Vec::new();
    let mut note = |t: &Traced, w: &Wire, hole: bool| {
        let of = roles_of(w, hole);
        roles.extend((t.from.iter()).map(|k| of.get(*k).cloned().unwrap_or(roles::vague("side"))));
    };
    note(&outer, &face.outer, false);
    let mut holes = Vec::new();
    for w in &face.holes {
        let h = trace(&[w], beyond, None)?.remove(0).turned();
        note(&h, w, true);
        holes.push(h);
    }
    Ok(Profile {
        region: Region2 {
            outer: outer.outline(),
            holes: holes.iter().map(Traced::outline).collect(),
        },
        outer,
        holes,
        roles,
    })
}

impl Profile {
    fn one_curve(&self, a: &Seg2, b: &Seg2) -> bool {
        let mut all = std::iter::once(&self.outer).chain(&self.holes);
        all.any(|t| t.one_curve(a, b))
    }

    fn role(&self, o: &FaceOrigin) -> Option<Role> {
        match o {
            FaceOrigin::Profile { segment } => self.roles.get(*segment).cloned(),
            _ => None,
        }
    }
}

fn revolve(face: &Face, origin: V3, dir: V3) -> R<Part> {
    let f = &face.outer.frame;
    let dir = unit(dir).ok_or("a turn about nothing")?;
    if dot(dir, f.z).abs() > 1e-9 || f.height(origin).abs() > 1e-6 {
        return Err("a profile that does not lie beside its axis".to_owned());
    }
    let o = f.drop(origin);
    let d = [dot(dir, f.x), dot(dir, f.y)];
    let radius = |p: [f64; 2]| (p[1] - o[1]) * d[0] - (p[0] - o[0]) * d[1];
    // A spline may dip through the axis next to a pointed tip.
    let mut far = 0.0_f64;
    for p in trace(&[&face.outer], &|_| false, None)?[0].points() {
        let r = radius(p);
        if r.abs() > far.abs() {
            far = r;
        }
    }
    let beyond = |p: [f64; 2]| radius(p) * far.signum() < -1e-9;
    let p = profile(face, &beyond, &|w, hole| {
        if hole {
            Vec::new()
        } else {
            roles::turned(w, o, d)
        }
    })?;
    let whole = std::f64::consts::TAU;
    let joins = |a: &Seg2, b: &Seg2| p.one_curve(a, b);
    let body = kernel::revolve_joining_arcs_and_curves(
        &plane(f),
        std::slice::from_ref(&p.region),
        vec2(o),
        vec2(d),
        whole,
        &joins,
    );
    let body = one(body.map_err(said)?)?;
    let holes: f64 = p.holes.iter().map(|h| turned_volume(h, o, d)).sum();
    weigh(&body, turned_volume(&p.outer, o, d) - holes, EXACT)?;
    let faces = faces(&body, &|o| p.role(o))?;
    Ok(Part { body, faces })
}

fn push(face: &Face, by: V3) -> R<Part> {
    let f = &face.outer.frame;
    let h = dot(by, f.z);
    if len(sub(by, scale(f.z, h))) > 1e-6 || h.abs() < 1e-9 {
        return Err("a plate that is not pushed square to its outline".to_owned());
    }
    let p = profile(face, &|_| false, &|w, hole| roles::pushed(w, hole))?;
    let joins = |a: &Seg2, b: &Seg2| p.one_curve(a, b);
    let region = std::slice::from_ref(&p.region);
    let body = kernel::extrude_whole_sides(&plane(f), region, h.min(0.0), h.max(0.0), &joins);
    let body = one(body.map_err(said)?)?;
    let holes: f64 = p.holes.iter().map(area).sum();
    weigh(&body, (area(&p.outer) + holes) * h.abs(), EXACT)?;
    let faces = faces(&body, &|o| match o {
        FaceOrigin::Cap { end } if *end == (h > 0.0) => Some(roles::exact("flat_a")),
        FaceOrigin::Cap { .. } => Some(roles::exact("flat_b")),
        o => p.role(o),
    })?;
    Ok(Part { body, faces })
}

/// The sections of a fin, straight from each to the next.
struct Fin {
    planes: Vec<Plane>,
    wires: Vec<Traced>,
    roles: Vec<Role>,
    /// What lies between each section and the next, in mm³.
    volumes: Vec<f64>,
    /// How far the outline turns at each section, 0 at the ends.
    turns: Vec<f64>,
    /// Points of each section.
    points: Vec<Vec<V3>>,
}

impl Fin {
    /// `single` as [`trace`] takes it.
    fn new(wires: &[Wire], single: Option<f64>) -> R<Fin> {
        let [first, .., _] = wires else {
            return Err("a fin of one section".to_owned());
        };
        let base = first.frame;
        let all: Vec<&Wire> = wires.iter().collect();
        let traced = trace(&all, &|_| false, single)?;
        let up: Vec<f64> = wires.iter().map(|w| base.height(w.frame.origin)).collect();
        let level = (wires.iter())
            .all(|w| len(cross(w.frame.x, base.x)) < 1e-9 && len(cross(w.frame.y, base.y)) < 1e-9);
        let ahead = up.windows(2).all(|h| (h[1] - h[0]) * (up[1] - up[0]) > 0.0);
        if !level || !ahead {
            return Err("sections that do not lie one above the other".to_owned());
        }
        // The areas are taken in the sections' own axes. An offset between two
        // of them moves the section between and leaves its area as it is.
        let volumes = (1..wires.len()).map(|i| {
            let (a, b) = (&traced[i - 1], &traced[i]);
            (up[i] - up[i - 1]).abs() * (area(a) + 4.0 * area_between(a, b) + area(b)) / 6.0
        });
        let volumes = volumes.collect();
        let points: Vec<Vec<V3>> = (wires.iter().zip(&traced))
            .map(|(w, t)| t.points().map(|p| w.at(p)).collect())
            .collect();
        let turn = |i: usize| {
            let step = |a: usize, b: usize, k: usize| unit(sub(points[b][k], points[a][k]));
            let corner = |k: usize| {
                let (Some(a), Some(b)) = (step(i - 1, i, k), step(i, i + 1, k)) else {
                    return 0.0;
                };
                len(cross(a, b)).atan2(dot(a, b))
            };
            (0..points[i].len()).map(corner).fold(0.0, f64::max)
        };
        let last = wires.len() - 1;
        Ok(Fin {
            planes: wires.iter().map(|w| plane(&w.frame)).collect(),
            roles: roles::ruled(wires),
            volumes,
            turns: (0..=last)
                .map(|i| if i == 0 || i == last { 0.0 } else { turn(i) })
                .collect(),
            points,
            wires: traced,
        })
    }

    /// The solid through the sections `a` to `b`.
    fn piece(&self, a: usize, b: usize) -> R<Part> {
        let sections: Vec<(Plane, Loop2)> = (a..=b)
            .map(|i| (self.planes[i], self.wires[i].outline()))
            .collect();
        let body = kernel::loft(&sections).map_err(said)?;
        let ruled: f64 = self.volumes[a..b].iter().sum();
        weigh(&body, ruled, if b - a == 1 { 1e-5 } else { SMOOTHED })?;
        let bounds = body.exact_bounds().map_err(said)?;
        let (lo, hi) = (from_vec3(bounds.min), from_vec3(bounds.max));
        for i in 0..3 {
            let all = self.points[a..=b].iter().flatten().map(|p| p[i]);
            let (l, h) = all.fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(x), h.max(x)));
            // A round edge of a section passes its points a little.
            if lo[i] < l - BULGE - 0.05 * (h - l).min(2.0)
                || hi[i] > h + BULGE + 0.05 * (h - l).min(2.0)
            {
                return Err("a fin that bulges between its sections".to_owned());
            }
        }
        if !kernel::validity(&body).ok() {
            return Err("a fin that is not sound".to_owned());
        }
        let count = self.wires[a].pieces.len();
        let from = &self.wires[a].from;
        let faces = faces(&body, &|o| match o {
            FaceOrigin::Cap { end: false } => Some(roles::exact("root")),
            FaceOrigin::Cap { end: true } => Some(roles::exact("tip")),
            FaceOrigin::Profile { segment } => {
                let k = from.get(segment % count)?;
                self.roles.get(*k).cloned()
            }
            _ => None,
        })?;
        Ok(Part { body, faces })
    }

    /// The pieces from section `a` to section `b`. The kernel goes smoothly
    /// through more than two, which is right for a round outline and wrong at a
    /// corner; a piece it gets wrong is split where it turns the most.
    fn pieces(&self, a: usize, b: usize, out: &mut Vec<Part>) -> R<()> {
        if b - a == 1 {
            out.push(self.piece(a, b)?);
            return Ok(());
        }
        let worst = (a + 1..b)
            .max_by(|i, k| self.turns[*i].total_cmp(&self.turns[*k]))
            .unwrap_or(a + 1);
        let at = if self.turns[worst] > CORNER {
            worst
        } else if b - a >= SECTIONS {
            (a + b) / 2
        } else {
            match self.piece(a, b) {
                Ok(p) => {
                    out.push(p);
                    return Ok(());
                }
                Err(_) => worst,
            }
        };
        self.pieces(a, at, out)?;
        self.pieces(at, b, out)
    }
}

/// The kernel pairs the pieces of two sections by where they lie on each, which
/// is not the pairing of the program when an outline of many pieces changes its
/// shape as well as its size. One piece for each side leaves it nothing to pair;
/// so that comes first, and what it is too coarse for is told by the weight.
fn fin(wires: &[Wire]) -> R<Part> {
    let mut first = None;
    for single in [Some(0.1), None, Some(1.0)] {
        match fin_of(wires, single) {
            Ok(p) => return Ok(p),
            Err(e) => first.get_or_insert(e),
        };
    }
    Err(first.unwrap_or_default())
}

fn fin_of(wires: &[Wire], single: Option<f64>) -> R<Part> {
    let f = Fin::new(wires, single)?;
    let mut pieces = Vec::new();
    f.pieces(0, wires.len() - 1, &mut pieces)?;
    let whole: f64 = f.volumes.iter().sum();
    let made = if pieces.len() == 1 {
        pieces.remove(0)
    } else {
        unite(&pieces)?
    };
    weigh(&made.body, whole, SMOOTHED)?;
    Ok(made)
}

fn unite(parts: &[Part]) -> R<Part> {
    let bodies: Vec<&Body> = parts.iter().map(|p| &p.body).collect();
    let body = kernel::union_all(&bodies).map_err(said)?;
    let faces = faces(&body, &|o| match o {
        FaceOrigin::Face { operand, face } => parts.get(*operand)?.faces.get(*face).cloned(),
        _ => None,
    })?;
    Ok(Part { body, faces })
}

/// `a` with `b` taken away, or what both share.
fn combine(a: &Part, b: &Part, op: BoolOp) -> R<Part> {
    let gone = match op {
        BoolOp::Cut => "nothing is left of it",
        _ => "its pieces share nothing",
    };
    let body = kernel::boolean(&a.body, &b.body, op).map_err(said)?;
    let body = body.ok_or(gone)?;
    let (v, va, vb) = (volume(&body)?, volume(&a.body)?, volume(&b.body)?);
    let slack = 1e-6 * va.max(vb);
    let (least, most) = match op {
        BoolOp::Cut => (va - vb, va),
        _ => (0.0, va.min(vb)),
    };
    if v < least - slack || v > most + slack {
        return Err(format!(
            "a cut that cannot be right: {va:.3} mm³ became {v:.3}"
        ));
    }
    if body.same(&a.body) {
        return Ok(a.clone());
    }
    let faces = faces(&body, &|o| match o {
        FaceOrigin::Face { operand, face } => [a, b].get(*operand)?.faces.get(*face).cloned(),
        _ => None,
    })?;
    Ok(Part { body, faces })
}

/// Builds `s`. `id` is the component's, whose own nodes start with it.
///
/// # Errors
/// What the kernel would not make, or what came out wrong.
pub fn build(s: &Solid, id: &str) -> R<Part> {
    Ok(match &s.what {
        What::Turned(face, o, d) => revolve(face, *o, *d)?,
        What::Pushed(face, by) => push(face, *by)?,
        What::Ruled(wires) => fin(wires)?,
        What::Fused(all) => {
            let parts = operands(all, id, false)?;
            let made = unite(&parts)?;
            let each = parts
                .iter()
                .map(|p| volume(&p.body))
                .collect::<R<Vec<f64>>>()?;
            let (sum, most) = (
                each.iter().sum::<f64>(),
                each.iter().copied().fold(0.0, f64::max),
            );
            let v = volume(&made.body)?;
            if v > sum * (1.0 + 1e-6) || v < most * (1.0 - 1e-6) {
                return Err(format!("a union that cannot be right: {v:.3} mm³"));
            }
            made
        }
        What::Cut(all) | What::Common(all) => {
            let cut = matches!(s.what, What::Cut(_));
            let op = if cut { BoolOp::Cut } else { BoolOp::Intersect };
            let mut parts = operands(all, id, cut)?.into_iter();
            let mut made = parts.next().ok_or("nothing to combine")?;
            for p in parts {
                made = combine(&made, &p, op)?;
            }
            made
        }
    })
}

/// The first keeps the names of its faces; the others say which they are.
fn operands(all: &[Solid], id: &str, cutters: bool) -> R<Vec<Part>> {
    let mut out = Vec::new();
    for (i, s) in all.iter().enumerate() {
        let mut p = build(s, id)?;
        if i > 0 {
            let own = (s.node.strip_prefix(id)).and_then(|n| n.strip_prefix('/'));
            let own = own.unwrap_or(&s.node);
            for f in &mut p.faces {
                // What is round about a cutter is a hole in what it cuts.
                let text = match f.text.as_str() {
                    "outer" | "wall" if cutters => "bore",
                    text => text,
                };
                f.text = format!("{own}/{text}");
            }
        }
        out.push(p);
    }
    Ok(out)
}
