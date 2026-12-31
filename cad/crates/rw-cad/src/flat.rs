//! Whether a body is a plate, and the outline of a flat face as the kernel
//! holds it. A drawing for a laser is made from these, so nothing is sampled,
//! and whatever cannot be read exactly is refused.

use std::f64::consts::TAU;

use rw_model::PartFrame;
use rw_part::document::{RefKind, Reference};
use rw_part::worker::{FaceOutline, MESH_CHORD_MM, OutlineCurve, OutlineLoop, Plate, PlateCheck};
use solidcraft_kernel::api::{Plane, Seg2, Vec2};
use solidcraft_kernel::{
    self as kernel, EdgeCurveKind, FaceSurface, MeshTolerance, PlanarPiece, api::topology::TopoLoop,
};

use crate::build::Built;
use crate::fault::{Code, Fault};
use crate::place::{Frame, Scene};
use crate::result::failed;
use crate::sketch::P2;
use crate::vector::{V3, cross, dot, from_vec3, len, neg, unit, vec3};

/// The kernel gives an area to this, in mm.
const MEASURE: f64 = 1e-3;

/// How far from square a face may be, as a sine: rounding, not a draft angle.
const SQUARE: f64 = 1e-6;

/// Faces no farther apart than this are at one height, in mm.
const LEVEL: f64 = 1e-6;

/// The ends of two curves are one point when they are this near, in mm. A file
/// keeps no more.
const JOINED: f64 = 1e-4;

struct FlatFace {
    face: usize,
    normal: V3,
    height: f64,
    area: f64,
}

impl Built {
    /// Whether the body `name` is a plate, and if not, what makes it none.
    ///
    /// # Errors
    /// When there is no such body, or the kernel cannot measure it.
    pub fn plate(&self, name: &str) -> Result<PlateCheck, Fault> {
        let index = self.index.looking();
        let b = index
            .body(name)
            .map_err(|why| Fault::lost(&Reference::new(RefKind::Body, name), why))?;
        let body = &self.state.bodies[b].body;
        let areas = body.faces(MEASURE).map_err(failed)?;
        let flat: Vec<FlatFace> = (areas.iter())
            .filter_map(|i| {
                let Some(FaceSurface::Plane { normal, .. }) = kernel::face_surface(body, i.index)
                else {
                    return None;
                };
                let normal = unit(from_vec3(normal.vec()))?;
                Some(FlatFace {
                    face: i.index,
                    normal,
                    height: dot(from_vec3(i.centroid), normal),
                    area: i.area,
                })
            })
            .collect();
        // Each way the body could lie flat, the one with the largest faces
        // first: that is the one a person means, and the one to speak of when
        // it fails.
        let mut ways: Vec<&FlatFace> = Vec::new();
        for f in &flat {
            if !(ways.iter()).any(|w| len(cross(w.normal, f.normal)) < SQUARE) {
                ways.push(f);
            }
        }
        let on = |way: V3| -> f64 {
            let level = flat.iter().filter(|f| len(cross(f.normal, way)) < SQUARE);
            level.map(|f| f.area).sum()
        };
        ways.sort_by(|a, b| on(b.normal).total_cmp(&on(a.normal)));
        let mut why = None;
        for way in ways {
            match self.lies_flat(b, &flat, up(way.normal), &areas)? {
                Ok((thickness, face, opposite)) => {
                    let name = |f: usize| index.bodies[b].faces[f].text.clone();
                    return Ok(PlateCheck {
                        plate: Some(Plate {
                            thickness,
                            face: name(face),
                            opposite: name(opposite),
                        }),
                        why: None,
                    });
                }
                Err(e) => why = why.or(Some(e)),
            }
        }
        Ok(PlateCheck {
            plate: None,
            why: Some(why.unwrap_or_else(|| "it has no flat face".to_owned())),
        })
    }

    /// The thickness along `z` of a body that is a plate when it lies on the
    /// plane square to `z`, with its upper and its lower face; or why it is not.
    fn lies_flat(
        &self,
        b: usize,
        flat: &[FlatFace],
        z: V3,
        areas: &[kernel::FaceInfo],
    ) -> Result<Result<(f64, usize, usize), String>, Fault> {
        let body = &self.state.bodies[b].body;
        let labels = self.face_labels(b);
        let along = |f: &&FlatFace| len(cross(f.normal, z)) < SQUARE;
        let (above, below): (Vec<&FlatFace>, Vec<&FlatFace>) =
            (flat.iter().filter(along)).partition(|f| dot(f.normal, z) > 0.0);
        let mut heights: Vec<f64> = (above.iter().map(|f| f.height))
            .chain(below.iter().map(|f| -f.height))
            .collect();
        heights.sort_by(f64::total_cmp);
        heights.dedup_by(|a, b| (*a - *b).abs() < LEVEL);
        let ([top], [bottom], [low, high]) =
            (above.as_slice(), below.as_slice(), heights.as_slice())
        else {
            return Ok(Err(match heights.len() {
                0 | 1 => "it has no two flat faces opposite each other".to_owned(),
                2 => "one of its two flat sides is in several pieces".to_owned(),
                n => format!("its flat faces are at {n} different heights, not two"),
            }));
        };
        for f in 0..body.face_count() {
            if f != top.face && f != bottom.face && !self.is_square(b, f, z)? {
                let what = labels.get(f).map_or("", String::as_str);
                return Ok(Err(format!("\"{what}\" is not square to its flat faces")));
            }
        }
        let thickness = high - low;
        // A bar is the same all along too, and nobody cuts one from a sheet.
        let on = Frame::facing([0.0; 3], z);
        let mesh = body.mesh(&MeshTolerance::chord(MESH_CHORD_MM));
        let mesh = mesh.map_err(failed)?;
        let (mut least, mut most) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in mesh.positions.iter().map(|p| on.drop(<V3>::from(*p))) {
            least = [0, 1].map(|i| p[i].min(least[i]));
            most = [0, 1].map(|i| p[i].max(most[i]));
        }
        let wide = (most[0] - least[0]).max(most[1] - least[1]);
        if thickness > wide + LEVEL {
            return Ok(Err(format!(
                "it is {thickness:.3} mm thick and at most {wide:.3} mm across"
            )));
        }
        // Two faces of one outline with walls square to them: nothing else has
        // this volume, so a wall that was only looked at in places is caught.
        let volume = kernel::measure_mass(body).map_err(failed)?.volume;
        let area = areas.iter().find(|i| i.index == top.face).map(|i| i.area);
        let area = area.ok_or_else(|| failed("a face has no area"))?;
        let near = |v: f64| (v - volume).abs() <= 1e-5 * volume.max(1.0);
        if !near(area * thickness) || !near(bottom.area * thickness) {
            return Ok(Err("its two flat faces are not alike".to_owned()));
        }
        Ok(Ok((thickness, top.face, bottom.face)))
    }

    /// Whether face `f` is square to the plane that `z` is the normal of.
    fn is_square(&self, b: usize, f: usize, z: V3) -> Result<bool, Fault> {
        let body = &self.state.bodies[b].body;
        Ok(match kernel::face_surface(body, f) {
            Some(FaceSurface::Plane { normal, .. }) => {
                dot(from_vec3(normal.vec()), z).abs() < SQUARE
            }
            Some(FaceSurface::Cylinder { axis, .. }) => {
                len(cross(from_vec3(axis.vec()), z)) < SQUARE
            }
            Some(_) => false,
            None => {
                // A swept curve: its normal where the mesh touches it.
                let m = body.mesh(&MeshTolerance::chord(MESH_CHORD_MM));
                let m = m.map_err(failed)?;
                let own = m.triangles.iter().zip(&m.tri_face);
                let mut seen = 0;
                for (t, _) in own.filter(|(_, of)| **of as usize == f) {
                    let at = m.positions[t[0] as usize];
                    if let Ok(Some(n)) = body.face_normal_at(f, at) {
                        seen += 1;
                        if dot(from_vec3(n), z).abs() > SQUARE {
                            return Ok(false);
                        }
                    }
                }
                seen > 0
            }
        })
    }

    /// The outline of the flat face `r` in the axes of a sketch on it.
    ///
    /// # Errors
    /// When the face is not there or not flat, or when one of its edges cannot
    /// be read exactly.
    pub fn outline(&self, r: &Reference) -> Result<FaceOutline, Fault> {
        let index = self.index.looking();
        let (on, loops) = around(&self.scene(&index), r)?;
        Ok(FaceOutline {
            frame: PartFrame {
                origin: on.origin,
                x: on.x,
                z: on.z,
            },
            loops,
        })
    }
}

/// The loops of the flat face `r`, the outer one first, in its own axes.
///
/// # Errors
/// As [`Built::outline`].
pub(crate) fn around(scene: &Scene<'_>, r: &Reference) -> Result<(Frame, Vec<OutlineLoop>), Fault> {
    let (b, f) = scene.face(r)?;
    let on = scene.plane(r)?;
    let body = &scene.at(b).body;
    let loops = body.topology().face_loops(f).unwrap_or_default();
    let mut found: Vec<(f64, OutlineLoop)> = Vec::new();
    for l in loops {
        let TopoLoop::Edges(edges) = l else { continue };
        let mut curves: Vec<OutlineCurve> = Vec::new();
        for (e, forward) in edges {
            curves.extend(edge(body, e as usize, forward, &on)?);
        }
        let curves = joined(curves);
        closed(&curves)?;
        found.push((area(&curves), OutlineLoop { curves }));
    }
    found.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    let mut whole = 0.0;
    let loops: Vec<OutlineLoop> = (found.into_iter().enumerate())
        .map(|(i, (a, l))| {
            whole += if i == 0 { a.abs() } else { -a.abs() };
            if (a > 0.0) == (i == 0) { l } else { turned(l) }
        })
        .collect();
    let given = body.faces(MEASURE).map_err(failed)?;
    let given = given.iter().find(|i| i.index == f).map_or(0.0, |i| i.area);
    if loops.is_empty() || (whole - given).abs() > 1e-3 + 1e-5 * given {
        let what = format!(
            "result not trusted: the outline holds {whole:.3} mm^2 and the face has {given:.3}"
        );
        return Err(Fault::new(Code::NotTrusted, what));
    }
    Ok((on, loops))
}

/// `n` or its opposite: the one whose largest number is positive.
fn up(n: V3) -> V3 {
    let large = n.into_iter().fold(
        0.0_f64,
        |m, c| {
            if c.abs() > m.abs() + SQUARE { c } else { m }
        },
    );
    if large < 0.0 { neg(n) } else { n }
}

/// Edge `e` of `body` as curves of the plane `on`, run forward or back.
fn edge(
    body: &kernel::Body,
    e: usize,
    forward: bool,
    on: &Frame,
) -> Result<Vec<OutlineCurve>, Fault> {
    let unread = || Fault::unsupported("an edge of the face cannot be read exactly");
    let ends = body.topology().edge_vertices(e).ok_or_else(unread)?;
    let at = |v: u32| body.vertex_point(v as usize).map(|p| on.drop(from_vec3(p)));
    let (Some(a), Some(b)) = (at(ends[0]), at(ends[1])) else {
        return Err(unread());
    };
    let mut curves = match body.edge_curve_kind(e) {
        EdgeCurveKind::Line => vec![OutlineCurve::Line { from: a, to: b }],
        EdgeCurveKind::Circle {
            center,
            axis,
            radius,
            ..
        } => {
            let center = on.drop(from_vec3(center));
            let ccw = dot(from_vec3(axis.vec()), on.z) > 0.0;
            vec![if ends[0] == ends[1] {
                OutlineCurve::Circle {
                    center,
                    radius,
                    ccw,
                }
            } else {
                OutlineCurve::Arc {
                    from: a,
                    to: b,
                    center,
                    radius,
                    ccw,
                }
            }]
        }
        _ => {
            let plane = Plane {
                origin: vec3(on.origin),
                x: vec3(on.x),
                y: vec3(on.y),
            };
            let read = body.planar_edges(&plane, &[e]).pop().flatten();
            let pieces = read.filter(|p| !p.is_empty()).ok_or_else(unread)?;
            let mut curves: Vec<OutlineCurve> = pieces.into_iter().map(piece).collect();
            // The pieces run along the edge or against it.
            let first = curves[0].ends()[0];
            if apart(first, a) > apart(first, b) {
                curves = back(curves);
            }
            curves
        }
    };
    if !forward {
        curves = back(curves);
    }
    Ok(curves)
}

fn back(curves: Vec<OutlineCurve>) -> Vec<OutlineCurve> {
    let turned = curves.into_iter().rev().map(OutlineCurve::reversed);
    turned.collect()
}

/// `c` where the rigid motion `to` of the plane puts it, `mirrored` when it turns
/// left into right.
pub(crate) fn moved(c: OutlineCurve, to: &dyn Fn(P2) -> P2, mirrored: bool) -> OutlineCurve {
    match c {
        OutlineCurve::Line { from, to: end } => OutlineCurve::Line {
            from: to(from),
            to: to(end),
        },
        OutlineCurve::Arc {
            from,
            to: end,
            center,
            radius,
            ccw,
        } => OutlineCurve::Arc {
            from: to(from),
            to: to(end),
            center: to(center),
            radius,
            ccw: ccw != mirrored,
        },
        OutlineCurve::Circle {
            center,
            radius,
            ccw,
        } => OutlineCurve::Circle {
            center: to(center),
            radius,
            ccw: ccw != mirrored,
        },
        OutlineCurve::Spline {
            degree,
            knots,
            points,
            weights,
        } => OutlineCurve::Spline {
            degree,
            knots,
            points: points.into_iter().map(to).collect(),
            weights,
        },
    }
}

fn turned(l: OutlineLoop) -> OutlineLoop {
    OutlineLoop {
        curves: back(l.curves),
    }
}

fn piece(p: PlanarPiece) -> OutlineCurve {
    match p {
        PlanarPiece::Spline(s) => OutlineCurve::Spline {
            degree: s.degree as u32,
            knots: s.knots,
            points: s.points.into_iter().map(P2::from).collect(),
            weights: s.weights,
        },
        PlanarPiece::Seg(s) => segment(s),
    }
}

/// A piece of a sketch or a section as the wire writes it.
pub(crate) fn segment(s: Seg2) -> OutlineCurve {
    let one = |points: Vec<Vec2>, weights: Vec<f64>| {
        let degree = points.len() - 1;
        let mut knots = vec![0.0; degree + 1];
        knots.extend(vec![1.0; degree + 1]);
        OutlineCurve::Spline {
            degree: degree as u32,
            knots,
            points: points.into_iter().map(P2::from).collect(),
            weights,
        }
    };
    match s {
        Seg2::Line { a, b } => OutlineCurve::Line {
            from: a.into(),
            to: b.into(),
        },
        Seg2::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let at = |t: f64| [center.x + radius * t.cos(), center.y + radius * t.sin()];
            let (center, ccw) = (center.into(), sweep > 0.0);
            if sweep.abs() > TAU - 1e-9 {
                OutlineCurve::Circle {
                    center,
                    radius,
                    ccw,
                }
            } else {
                OutlineCurve::Arc {
                    from: at(start),
                    to: at(start + sweep),
                    center,
                    radius,
                    ccw,
                }
            }
        }
        Seg2::Cubic { p0, p1, p2, p3 } => one(vec![p0, p1, p2, p3], Vec::new()),
        Seg2::Conic { a, apex, b, w } => one(vec![a, apex, b], vec![1.0, w, 1.0]),
        Seg2::Bezier { n, p } => one(p[..=n as usize].to_vec(), Vec::new()),
    }
}

fn apart(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The way an arc turns, in radians, always positive.
fn sweep(from: P2, to: P2, center: P2, ccw: bool) -> f64 {
    let angle = |p: P2| (p[1] - center[1]).atan2(p[0] - center[0]);
    let turn = if ccw {
        angle(to) - angle(from)
    } else {
        angle(from) - angle(to)
    };
    turn.rem_euclid(TAU)
}

/// Puts pieces of one line and of one circle together: where a wall beside the
/// face is in two, so is the edge, and that is nothing to see in a drawing.
pub(crate) fn joined(curves: Vec<OutlineCurve>) -> Vec<OutlineCurve> {
    let mut out: Vec<OutlineCurve> = Vec::new();
    for c in curves {
        match out.last().and_then(|last| one(last, &c)) {
            Some(both) => {
                out.pop();
                out.push(both);
            }
            None => out.push(c),
        }
    }
    while let [first, .., last] = out.as_slice()
        && let Some(both) = one(last, first)
    {
        out.pop();
        out[0] = both;
    }
    out
}

/// `a` and `b` after it as one curve, when they are one.
fn one(a: &OutlineCurve, b: &OutlineCurve) -> Option<OutlineCurve> {
    match (a, b) {
        (OutlineCurve::Line { from, to: mid }, OutlineCurve::Line { to, .. }) => {
            let (u, v) = (
                [mid[0] - from[0], mid[1] - from[1]],
                [to[0] - mid[0], to[1] - mid[1]],
            );
            let size = u[0].hypot(u[1]) * v[0].hypot(v[1]);
            let straight =
                (u[0] * v[1] - u[1] * v[0]).abs() <= 1e-9 * size && u[0] * v[0] + u[1] * v[1] > 0.0;
            straight.then_some(OutlineCurve::Line {
                from: *from,
                to: *to,
            })
        }
        (
            OutlineCurve::Arc {
                from,
                to: mid,
                center,
                radius,
                ccw,
            },
            OutlineCurve::Arc {
                to,
                center: c,
                radius: r,
                ccw: w,
                ..
            },
        ) => {
            let same = apart(*center, *c) < LEVEL && (radius - r).abs() < LEVEL && ccw == w;
            let turn = sweep(*from, *mid, *center, *ccw) + sweep(*mid, *to, *center, *ccw);
            if !same || turn > TAU + 1e-6 {
                None
            } else if apart(*from, *to) < JOINED && turn > 1.0 {
                Some(OutlineCurve::Circle {
                    center: *center,
                    radius: *radius,
                    ccw: *ccw,
                })
            } else {
                Some(OutlineCurve::Arc {
                    from: *from,
                    to: *to,
                    center: *center,
                    radius: *radius,
                    ccw: *ccw,
                })
            }
        }
        _ => None,
    }
}

fn closed(curves: &[OutlineCurve]) -> Result<(), Fault> {
    let next = curves.iter().cycle().skip(1);
    let gap = (curves.iter().zip(next)).map(|(a, b)| apart(a.ends()[1], b.ends()[0]));
    let gap = gap.fold(0.0, f64::max);
    if gap > JOINED {
        let what = format!("result not trusted: the outline is open by {gap:.4} mm");
        return Err(Fault::new(Code::NotTrusted, what));
    }
    Ok(())
}

/// What the curves go round, in mm^2: more than nothing when they turn left.
pub(crate) fn area(curves: &[OutlineCurve]) -> f64 {
    let chord = |a: P2, b: P2| (a[0] * b[1] - a[1] * b[0]) / 2.0;
    let bow = |radius: f64, turn: f64| radius * radius * (turn - turn.sin()) / 2.0;
    let of = |c: &OutlineCurve| match c {
        OutlineCurve::Line { from, to } => chord(*from, *to),
        OutlineCurve::Arc {
            from,
            to,
            center,
            radius,
            ccw,
        } => {
            let turn = sweep(*from, *to, *center, *ccw);
            let side = if *ccw { 1.0 } else { -1.0 };
            chord(*from, *to) + side * bow(*radius, turn)
        }
        OutlineCurve::Circle { radius, ccw, .. } => {
            let side = if *ccw { 1.0 } else { -1.0 };
            side * bow(*radius, TAU)
        }
        OutlineCurve::Spline { .. } => {
            const STEPS: u32 = 4000;
            let at = |k: u32| on_spline(c, f64::from(k) / f64::from(STEPS));
            (0..STEPS).map(|k| chord(at(k), at(k + 1))).sum()
        }
    };
    curves.iter().map(of).sum()
}

/// The point a share `t` of the way through a spline's knots (de Boor).
fn on_spline(c: &OutlineCurve, t: f64) -> P2 {
    let OutlineCurve::Spline {
        degree,
        knots,
        points,
        weights,
    } = c
    else {
        return [0.0; 2];
    };
    let p = *degree as usize;
    let (first, last) = (knots[p], knots[points.len()]);
    let u = first + t * (last - first);
    let span = (p..points.len()).rev().find(|i| knots[*i] <= u);
    let span = span.unwrap_or(p);
    let mut d: Vec<V3> = (0..=p)
        .map(|j| {
            let i = span - p + j;
            let w = weights.get(i).copied().unwrap_or(1.0);
            [points[i][0] * w, points[i][1] * w, w]
        })
        .collect();
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = span - p + j;
            let wide = knots[i + p + 1 - r] - knots[i];
            let k = if wide > 0.0 {
                (u - knots[i]) / wide
            } else {
                0.0
            };
            d[j] = [0, 1, 2].map(|n| (1.0 - k) * d[j - 1][n] + k * d[j][n]);
        }
    }
    [d[p][0] / d[p][2], d[p][1] / d[p][2]]
}
