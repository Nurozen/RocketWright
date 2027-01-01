//! Something of the model seen square to a sketch's plane.
//!
//! An edge comes out as what it is there: a circle on its side is a line. What
//! is neither straight nor round is the kernel's own curve, exactly, and never
//! a fit through points of it.

use rw_part::document::{RefKind, Reference};
use rw_part::worker::OutlineCurve;
use solidcraft_kernel::api::Plane;
use solidcraft_kernel::projection::{NET_WORK, Projection as Seen};
use solidcraft_kernel::{self as kernel, EdgeCurveKind};
use solidcraft_sketch::{MAX_COORD, MAX_SPLINE_POINTS};

use crate::fault::{Code, Fault};
use crate::flat;
use crate::place::{Frame, Scene, missing};
use crate::sketch::{Curve, P2, Projection};
use crate::vector::{SAME_DIRECTION, V3, add, cross, dot, from_vec3, len, scale, sub, unit, vec3};

/// An arc and the plane it is seen on.
struct Round {
    center: V3,
    axis: V3,
    radius: f64,
    /// Where it starts and ends, counter-clockwise about `axis`; `None` for a
    /// whole circle.
    ends: Option<[V3; 2]>,
}

impl Scene<'_> {
    /// `r` seen square to `on`.
    ///
    /// # Errors
    /// A lost reference, or what cannot be projected and why.
    pub fn project(&self, r: &Reference, on: &Frame) -> Result<Projection, Fault> {
        if let Some(id) = &r.component {
            let there = self.components.ok_or_else(|| missing(r))?.part(id)?;
            let own = Reference {
                component: None,
                ..r.clone()
            };
            return match there.scene(&there.index).project(&own, on) {
                Err(e) if e.code == Code::ReferenceLost => Err(Fault::lost(r, e.why())),
                other => other,
            };
        }
        let cannot = |why: &str| {
            let what = match r.label.as_str() {
                "" => format!("the {} `{}`", r.kind.key(), r.name),
                label => format!("the {label}"),
            };
            Fault::unsupported(format!("{what} cannot be projected: {why}"))
        };
        match r.kind {
            RefKind::Vertex | RefKind::Point | RefKind::SketchPoint | RefKind::Frame => {
                Ok(Projection::Point(on.drop(self.point(r)?)))
            }
            RefKind::Edge => {
                let (b, e) = self.edge(r)?;
                let body = &self.at(b).body;
                let ends = body.topology().edge_vertices(e).ok_or_else(|| missing(r))?;
                let at = |v: u32| body.vertex_point(v as usize).map(from_vec3);
                match body.edge_curve_kind(e) {
                    EdgeCurveKind::Line => {
                        let (Some(a), Some(b)) = (at(ends[0]), at(ends[1])) else {
                            return Err(missing(r));
                        };
                        Ok(line_or_point(on.drop(a), on.drop(b)))
                    }
                    EdgeCurveKind::Circle { radius, .. } => {
                        let circle = kernel::edge_circle(body, e)
                            .ok_or_else(|| cannot("its circle cannot be read"))?;
                        let round = Round {
                            center: from_vec3(circle.center),
                            axis: from_vec3(circle.axis.vec()),
                            radius,
                            ends: (ends[0] != ends[1])
                                .then(|| [from_vec3(circle.start), from_vec3(circle.end)]),
                        };
                        match round.seen(on) {
                            Some(seen) => Ok(seen),
                            None => curve(body, e, on).map_err(|why| cannot(&why)),
                        }
                    }
                    _ => curve(body, e, on).map_err(|why| cannot(&why)),
                }
            }
            RefKind::SketchCurve => {
                let ((frame, d), item) = self.drawn(r)?;
                let flat = len(cross(frame.z, on.z)) < SAME_DIRECTION;
                match d.curves.get(item) {
                    Some(Curve::Line(a, b)) => {
                        Ok(line_or_point(on.drop(frame.at(*a)), on.drop(frame.at(*b))))
                    }
                    Some(Curve::Round(c, radius)) if flat && !d.is_arc(item) => {
                        Ok(Projection::Circle(on.drop(frame.at(*c)), *radius))
                    }
                    Some(_) => Err(cannot(
                        "of another sketch only straight lines can be, and circles onto a plane parallel to it",
                    )),
                    None => Err(missing(r)),
                }
            }
            RefKind::Face => {
                let (face, loops) = flat::around(self, r)?;
                if len(cross(face.z, on.z)) > SAME_DIRECTION {
                    let what = "the outline of a face is only seen on a plane parallel to it";
                    return Err(cannot(what));
                }
                let mirrored = dot(face.z, on.z) < 0.0;
                let to = |p: P2| on.drop(face.at(p));
                let all = loops.into_iter().flat_map(|l| l.curves);
                Ok(Projection::Outline(
                    all.map(|c| flat::moved(c, &to, mirrored)).collect(),
                ))
            }
            _ => Err(cannot("it has no outline of its own")),
        }
    }
}

impl Round {
    /// As a circle, an arc, an ellipse or a line; `None` for a piece of an
    /// ellipse.
    fn seen(&self, on: &Frame) -> Option<Projection> {
        let (c, up) = (self.center, dot(self.axis, on.z));
        if len(cross(self.axis, on.z)) < SAME_DIRECTION {
            return Some(match self.ends {
                None => Projection::Circle(on.drop(c), self.radius),
                Some([a, b]) => {
                    let (a, b) = if up > 0.0 { (a, b) } else { (b, a) };
                    Projection::Arc(on.drop(c), on.drop(a), on.drop(b))
                }
            });
        }
        let long = unit(cross(self.axis, on.z))?;
        let far = scale(long, self.radius);
        if up.abs() <= SAME_DIRECTION {
            // On its side: as far as it goes each way.
            let Some([a, b]) = self.ends else {
                return Some(line_or_point(on.drop(sub(c, far)), on.drop(add(c, far))));
            };
            let along = |p: V3| dot(sub(p, c), long);
            let (mut low, mut high) = if along(a) <= along(b) { (a, b) } else { (b, a) };
            if self.passes([a, b], long) {
                high = add(c, far);
            }
            if self.passes([a, b], scale(long, -1.0)) {
                low = sub(c, far);
            }
            return Some(line_or_point(on.drop(low), on.drop(high)));
        }
        let whole = self.ends.is_none();
        whole.then(|| Projection::Ellipse(on.drop(c), on.drop(add(c, far)), self.radius * up.abs()))
    }

    /// Whether the arc from `a` to `b` goes through the place in direction `to`.
    fn passes(&self, [a, b]: [V3; 2], to: V3) -> bool {
        let turn = |p: V3| {
            let (x, y) = (sub(a, self.center), cross(self.axis, sub(a, self.center)));
            libm::atan2(dot(p, y), dot(p, x)).rem_euclid(std::f64::consts::TAU)
        };
        turn(to) < turn(sub(b, self.center))
    }
}

fn line_or_point(a: P2, b: P2) -> Projection {
    if (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6 {
        Projection::Point(a)
    } else {
        Projection::Line(a, b)
    }
}

/// Edge `e` as the kernel sees it on the plane.
fn curve(body: &kernel::Body, e: usize, on: &Frame) -> Result<Projection, String> {
    let plane = Plane {
        origin: vec3(on.origin),
        x: vec3(on.x),
        y: vec3(on.y),
    };
    let mut work = NET_WORK;
    let seen = body.projected_edge_within(&plane, e, MAX_SPLINE_POINTS, MAX_COORD, &mut work);
    let pieces = match seen {
        Ok(Some(pieces)) => pieces,
        Ok(None) => return Err("its curve cannot be seen exactly on this plane".to_owned()),
        Err(why) => return Err(why.to_string()),
    };
    let mut point = None;
    let mut curves = Vec::new();
    for p in pieces {
        match p {
            Seen::Point(at) => point = Some(at),
            Seen::Line(a, b) => curves.push(OutlineCurve::Line {
                from: a.into(),
                to: b.into(),
            }),
            Seen::Segment(s) => curves.push(flat::segment(s)),
            Seen::Spline { spline, .. } => curves.push(OutlineCurve::Spline {
                degree: spline.degree as u32,
                knots: spline.knots,
                points: spline.points.into_iter().map(P2::from).collect(),
                weights: spline.weights,
            }),
            Seen::Conic { a, apex, b, rho } => curves.push(OutlineCurve::Spline {
                degree: 2,
                knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                points: [a, apex, b].map(P2::from).to_vec(),
                weights: vec![1.0, rho / (1.0 - rho), 1.0],
            }),
            Seen::Ellipse {
                center,
                major,
                minor,
            } => return Ok(Projection::Ellipse(center.into(), major.into(), minor)),
        }
    }
    let mut curves = flat::joined(curves);
    if let Some(one) = conics(&curves) {
        curves = vec![one];
    }
    match (curves.as_slice(), point) {
        ([], Some(p)) => Ok(Projection::Point(p.into())),
        ([], None) => Err("nothing of it is seen on this plane".to_owned()),
        ([OutlineCurve::Line { from, to }], _) => Ok(line_or_point(*from, *to)),
        ([OutlineCurve::Circle { center, radius, .. }], _) => {
            Ok(Projection::Circle(*center, *radius))
        }
        (
            [
                OutlineCurve::Arc {
                    from,
                    to,
                    center,
                    ccw,
                    ..
                },
            ],
            _,
        ) => Ok(match ccw {
            true => Projection::Arc(*center, *from, *to),
            false => Projection::Arc(*center, *to, *from),
        }),
        ([OutlineCurve::Spline { .. }], _) => Ok(Projection::Curve(curves.remove(0))),
        _ => Ok(Projection::Outline(curves)),
    }
}

/// Pieces of an ellipse that go on from each other as one spline.
fn conics(pieces: &[OutlineCurve]) -> Option<OutlineCurve> {
    let (mut all, mut heavy) = (Vec::new(), Vec::new());
    let mut ks = vec![0.0; 3];
    for (i, p) in pieces.iter().enumerate() {
        match p {
            OutlineCurve::Spline {
                degree: 2,
                points,
                weights,
                ..
            } if points.len() == 3 && weights.len() == 3 => {
                let from = usize::from(i > 0);
                let near = |a: P2, b: P2| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6;
                if from == 1 && !all.last().is_some_and(|l| near(*l, points[0])) {
                    return None;
                }
                all.extend(&points[from..]);
                heavy.extend(&weights[from..]);
                ks.extend([(i + 1) as f64; 2]);
            }
            _ => return None,
        }
    }
    ks.push(pieces.len() as f64);
    (!pieces.is_empty()).then_some(OutlineCurve::Spline {
        degree: 2,
        knots: ks,
        points: all,
        weights: heavy,
    })
}
