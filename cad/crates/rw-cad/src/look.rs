//! Asking about single things of a finished part: what each named face, edge
//! and corner is and where, what they measure, and which of them is at a point.

use rw_part::document::{RefKind, Reference};
use rw_part::worker::{Axes, Candidate, MESH_CHORD_MM, Measurement, Named, PICK_MM, Round};
use solidcraft_kernel::{
    self as kernel, EdgeCurveKind, FaceSurface, FaceSurfaceKind, Members, MeshTolerance, PointClass,
};

use crate::build::Built;
use crate::fault::{Code, Fault};
use crate::label;
use crate::names::Spot;
use crate::place::{Frame, Line, Scene};
use crate::result::failed;
use crate::vector::{
    SAME_DIRECTION, V3, add, cross, dist, dot, foot, from_vec3, len, scale, sub, unit, vec3,
};

/// The kernel gives an area and a length to this, in mm.
const MEASURE: f64 = 0.01;

/// Two axes whose directions differ by less, in radians, are parallel.
const PARALLEL: f64 = 1e-7;

/// What a distance is measured to.
enum Thing {
    Point(V3),
    /// Without ends.
    Line(Line),
    /// Without edges.
    Plane(Frame),
    Faces(usize, Vec<usize>),
    Edge(usize, usize),
    Body(usize),
}

/// A box, and whether a point is in it or this near.
#[derive(Clone, Copy)]
struct Around {
    min: V3,
    max: V3,
}

impl Around {
    const NOTHING: Around = Around {
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
    };

    fn grow(&mut self, p: V3) {
        for i in 0..3 {
            self.min[i] = self.min[i].min(p[i]);
            self.max[i] = self.max[i].max(p[i]);
        }
    }

    fn holds(&self, p: V3, reach: f64) -> bool {
        (0..3).all(|i| self.min[i] - reach <= p[i] && p[i] <= self.max[i] + reach)
    }
}

impl Built {
    /// Every face, edge and corner with what there is to say of it: faces,
    /// then edges, then corners, each kind body by body.
    ///
    /// # Errors
    /// The kernel's words, when it cannot measure one of them.
    pub fn named(&self) -> Result<Vec<Named>, Fault> {
        let looking = self.index.looking();
        let (mut faces, mut edges, mut vertices) = (Vec::new(), Vec::new(), Vec::new());
        // Which of several features came last.
        let place = |id: &String| self.outcomes.iter().position(|o| o.id == *id);
        for (b, (own, shown)) in self.index.bodies.iter().zip(&looking.bodies).enumerate() {
            let body = &self.state.bodies[b].body;
            let labels = self.face_labels(b);
            let latest = |of: &mut dyn Iterator<Item = usize>| {
                let makers = of.filter_map(|f| own.makers.get(f)?.clone());
                makers.max_by_key(|id| place(id))
            };
            let blank = |kind, name: &str, label: String, exact: bool| Named {
                kind,
                body: own.name.clone(),
                name: name.to_owned(),
                label,
                exact,
                shape: None,
                size: None,
                at: None,
                feature: None,
            };

            let on = self.points_on_faces(b)?;
            let areas = body.faces(MEASURE).map_err(failed)?;
            for (f, n) in own.faces.iter().enumerate() {
                faces.push(Named {
                    shape: face_shape(body, f).map(str::to_owned),
                    size: areas.iter().find(|i| i.index == f).map(|i| i.area),
                    at: on.get(f).copied().flatten(),
                    feature: own.makers.get(f).cloned().flatten(),
                    ..blank(
                        RefKind::Face,
                        &shown.faces[f].text,
                        labels[f].clone(),
                        n.exact,
                    )
                });
            }
            let lengths = body.edges(MEASURE).map_err(failed)?;
            for (e, (n, s)) in own.edges.iter().zip(&shown.edges).enumerate() {
                let (Some(n), Some(s)) = (n, s) else { continue };
                let words = label::edge(n.faces.map(|f| labels[f].as_str()));
                edges.push(Named {
                    shape: edge_shape(body, e).map(str::to_owned),
                    size: lengths.iter().find(|i| i.index == e).map(|i| i.length),
                    at: kernel::edge_middle(body, e).map_err(failed)?.map(from_vec3),
                    feature: latest(&mut n.faces.into_iter()),
                    ..blank(RefKind::Edge, &s.name.text, words, n.name.exact)
                });
            }
            for (v, (n, s)) in own.vertices.iter().zip(&shown.vertices).enumerate() {
                let (Some(n), Some(s)) = (n, s) else { continue };
                let around: Vec<&str> = own.corner_faces(v).map(|f| labels[f].as_str()).collect();
                vertices.push(Named {
                    at: body.vertex_point(v).map(from_vec3),
                    feature: latest(&mut own.corner_faces(v)),
                    ..blank(RefKind::Vertex, &s.text, label::vertex(&around), n.exact)
                });
            }
        }
        faces.extend(edges);
        faces.extend(vertices);
        Ok(faces)
    }

    /// A point on each face of body `b`, away from the face's rim: in the
    /// middle of the roundest large triangle of its mesh, on the real surface.
    fn points_on_faces(&self, b: usize) -> Result<Vec<Option<V3>>, Fault> {
        let body = &self.state.bodies[b].body;
        let tolerance = MeshTolerance::chord(MESH_CHORD_MM);
        let m = body.mesh(&tolerance).map_err(failed)?;
        let mut best: Vec<Option<(f64, V3)>> = vec![None; self.index.bodies[b].faces.len()];
        for (t, f) in m.triangles.iter().zip(&m.tri_face) {
            let [p, q, r] = t.map(|i| <V3>::from(m.positions[i as usize]));
            let around = dist(p, q) + dist(q, r) + dist(r, p);
            let double = len(cross(sub(q, p), sub(r, p)));
            // Twice the radius of the circle inside it.
            let wide = if around > 0.0 {
                2.0 * double / around
            } else {
                0.0
            };
            if let Some(best) = best.get_mut(*f as usize)
                && best.is_none_or(|(w, _)| wide > w)
            {
                *best = Some((wide, scale(add(add(p, q), r), 1.0 / 3.0)));
            }
        }
        (best.into_iter().enumerate())
            .map(|(f, p)| p.map(|(_, p)| onto(body, f, p)).transpose())
            .collect()
    }

    /// Measures one named thing, or two against each other: faces, edges,
    /// corners and bodies of the part by the names [`Built::named`] gives, and
    /// every plane, axis, point and frame.
    ///
    /// # Errors
    /// Which name finds nothing.
    pub fn measure(&self, a: &Reference, b: Option<&Reference>) -> Result<Measurement, Fault> {
        let index = self.index.looking();
        let scene = self.scene(&index);
        let mut out = Measurement::default();
        match a.kind {
            RefKind::Edge => {
                let (b, e) = scene.edge(a)?;
                let body = &scene.at(b).body;
                if let EdgeCurveKind::Circle { radius, .. } = body.edge_curve_kind(e) {
                    out.radius = Some(radius);
                }
                let all = body.edges(MEASURE).map_err(failed)?;
                out.length = all.iter().find(|i| i.index == e).map(|i| i.length);
            }
            RefKind::Face => {
                let (b, f) = scene.face(a)?;
                let body = &scene.at(b).body;
                out.radius = match kernel::face_surface(body, f) {
                    Some(
                        FaceSurface::Cylinder { radius, .. } | FaceSurface::Sphere { radius, .. },
                    ) => Some(radius),
                    Some(FaceSurface::Torus { minor, .. }) => Some(minor),
                    _ => None,
                };
                let all = body.faces(MEASURE).map_err(failed)?;
                out.area = all.iter().find(|i| i.index == f).map(|i| i.area);
            }
            // Only that it is there.
            _ => drop(thing(a, &scene)?),
        }
        out.round = self.round(a, &scene)?;
        let Some(b) = b else { return Ok(out) };
        out.other_round = self.round(b, &scene)?;
        out.distance = Some(self.distance(&thing(a, &scene)?, &thing(b, &scene)?)?);
        if let (Some(u), Some(w)) = (direction(a, &scene)?, direction(b, &scene)?) {
            // Of a flat face the normal is known, of a line its direction: one
            // of each is square when they are parallel.
            let turn = len(cross(u.1, w.1)).atan2(dot(u.1, w.1).abs()).to_degrees();
            out.angle = Some(if u.0 == w.0 { turn } else { 90.0 - turn });
            if !u.0 && !w.0 && (out.round.is_some() || out.other_round.is_some()) {
                out.axes = Some(between(&scene.axis(a)?, &scene.axis(b)?));
            }
        }
        Ok(out)
    }

    /// The axis of a round face or edge and how wide it is.
    fn round(&self, r: &Reference, scene: &Scene<'_>) -> Result<Option<Round>, Fault> {
        let (middle, diameter) = match r.kind {
            RefKind::Edge => {
                let (b, e) = scene.edge(r)?;
                match self.body(b).edge_curve_kind(e) {
                    EdgeCurveKind::Circle { center, radius, .. } => {
                        (from_vec3(center), Some(2.0 * radius))
                    }
                    _ => return Ok(None),
                }
            }
            RefKind::Face => {
                let (b, f) = scene.face(r)?;
                let diameter = match kernel::face_surface(self.body(b), f) {
                    Some(FaceSurface::Cylinder { radius, .. }) => Some(2.0 * radius),
                    Some(FaceSurface::Cone { .. } | FaceSurface::Torus { .. }) => None,
                    _ => return Ok(None),
                };
                let all = self.body(b).faces(MEASURE).map_err(failed)?;
                let Some(face) = all.iter().find(|i| i.index == f) else {
                    return Ok(None);
                };
                (from_vec3(face.centroid), diameter)
            }
            _ => return Ok(None),
        };
        let axis = scene.axis(r)?;
        Ok(Some(Round {
            at: foot(middle, axis.point, axis.along),
            along: axis.along,
            diameter,
        }))
    }

    fn body(&self, b: usize) -> &kernel::Body {
        &self.state.bodies[b].body
    }

    /// The shortest distance; none between a body and what is inside it.
    fn distance(&self, a: &Thing, b: &Thing) -> Result<f64, Fault> {
        use Thing::{Body, Edge, Faces, Plane, Point};
        if let (Body(i), Body(j)) = (a, b) {
            return self.clearance(*i, *j);
        }
        if let Some(d) = endless(a, b) {
            return Ok(d);
        }
        for (whole, other) in [(a, b), (b, a)] {
            if let Body(i) = whole
                && !matches!(other, Thing::Line(_) | Plane(_))
                && self.is_in(self.some_point(other)?, *i)?
            {
                return Ok(0.0);
            }
        }
        let all = |i: usize| (0..self.body(i).face_count()).collect::<Vec<_>>();
        let (from, to) = match (a, b) {
            (Body(i), other) => (&Faces(*i, all(*i)), other),
            (other, Body(i)) => (other, &Faces(*i, all(*i))),
            two => two,
        };
        let found = match (from, to) {
            (Point(p), Point(q)) => return Ok(dist(*p, *q)),
            (Point(p), Faces(i, f)) | (Faces(i, f), Point(p)) => {
                kernel::point_closest(vec3(*p), self.body(*i), Members::Faces(f))
            }
            (Point(p), Edge(i, e)) | (Edge(i, e), Point(p)) => {
                kernel::point_closest(vec3(*p), self.body(*i), Members::Edges(&[*e]))
            }
            (Faces(i, f), Faces(j, g)) => kernel::faces_closest(self.body(*i), f, self.body(*j), g),
            (Edge(i, e), Faces(j, f)) | (Faces(j, f), Edge(i, e)) => {
                kernel::edges_closest(self.body(*i), &[*e], self.body(*j), Members::Faces(f))
            }
            (Edge(i, e), Edge(j, g)) => {
                kernel::edges_closest(self.body(*i), &[*e], self.body(*j), Members::Edges(&[*g]))
            }
            (Thing::Line(l), Faces(i, _) | Edge(i, _))
            | (Faces(i, _) | Edge(i, _), Thing::Line(l)) => {
                let reach = self.reach(l.point);
                let end = |k: f64| vec3(add(l.point, scale(l.along, k * reach)));
                let solid = if matches!(from, Thing::Line(_)) {
                    to
                } else {
                    from
                };
                let body = self.body(*i);
                match solid {
                    Faces(_, f) => {
                        kernel::segment_closest(end(-1.0), end(1.0), body, Members::Faces(f))
                    }
                    Edge(_, e) => {
                        kernel::segment_closest(end(-1.0), end(1.0), body, Members::Edges(&[*e]))
                    }
                    _ => return Err(no_distance()),
                }
            }
            (Plane(p), solid @ (Faces(..) | Edge(..)))
            | (solid @ (Faces(..) | Edge(..)), Plane(p)) => {
                return self.off_plane(p, solid);
            }
            _ => return Err(no_distance()),
        };
        Ok(found.map_err(failed)?.ok_or_else(no_distance)?.distance)
    }

    /// From a plane to faces or an edge: from a disc that lies on the plane, on
    /// the side the thing is not.
    fn off_plane(&self, p: &Frame, solid: &Thing) -> Result<f64, Fault> {
        let (body, points) = match solid {
            Thing::Faces(b, f) => {
                let body = self.body(*b);
                let m = body.mesh(&MeshTolerance::chord(MESH_CHORD_MM));
                let m = m.map_err(failed)?;
                let of = m.triangles.iter().zip(&m.tri_face);
                let own = of.filter(|(_, face)| f.contains(&(**face as usize)));
                let at = |i: u32| <V3>::from(m.positions[i as usize]);
                (body, own.flat_map(|(t, _)| t.map(at)).collect::<Vec<_>>())
            }
            Thing::Edge(b, e) => {
                let body = self.body(*b);
                let all = body.edges(MEASURE).map_err(failed)?;
                let own = all.into_iter().filter(|i| i.index == *e);
                (body, own.flat_map(|i| i.points).map(from_vec3).collect())
            }
            _ => return Err(no_distance()),
        };
        let heights = points.iter().map(|q| p.height(*q));
        let (low, high) = heights.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| {
            (l.min(x), h.max(x))
        });
        if low <= 0.0 && high >= 0.0 {
            return Ok(0.0);
        }
        let away = scale(p.z, if low > 0.0 { -1.0 } else { 1.0 });
        let disc = kernel::cylinder(vec3(p.origin), vec3(away), self.reach(p.origin), 1.0);
        let disc = disc.map_err(failed)?;
        let all: Vec<usize> = (0..disc.face_count()).collect();
        let found = match solid {
            Thing::Edge(_, e) => kernel::edges_closest(body, &[*e], &disc, Members::Faces(&all)),
            Thing::Faces(_, f) => kernel::faces_closest(body, f, &disc, &all),
            _ => return Err(no_distance()),
        };
        Ok(found.map_err(failed)?.ok_or_else(no_distance)?.distance)
    }

    /// Farther from `p` than anything of the part is.
    fn reach(&self, p: V3) -> f64 {
        let corners = self.measured.iter().flat_map(|m| [m.min, m.max]);
        let far = corners.flat_map(|c| (0..3).map(move |i| (c[i] - p[i]).abs()));
        2.0 * far.fold(1.0, f64::max)
    }

    /// Between two bodies: from their meshes to the faces that are near, and
    /// there exactly.
    fn clearance(&self, i: usize, j: usize) -> Result<f64, Fault> {
        if i == j {
            return Ok(0.0);
        }
        let (a, b) = (self.body(i), self.body(j));
        // One wholly inside the other is no distance from it.
        for (whole, inner) in [(i, j), (j, i)] {
            if self.is_in(self.some_point(&Thing::Body(inner))?, whole)? {
                return Ok(0.0);
            }
        }
        let tolerance = MeshTolerance::chord(MESH_CHORD_MM);
        let (m, n) = (a.mesh(&tolerance), b.mesh(&tolerance));
        let (m, n) = (m.map_err(failed)?, n.map_err(failed)?);
        let near = kernel::body_distance(
            &kernel::DistanceShape::new(a, &m, MESH_CHORD_MM),
            &kernel::DistanceShape::new(b, &n, MESH_CHORD_MM),
            f64::INFINITY,
        );
        Ok(near.map_err(failed)?.ok_or_else(no_distance)?.distance)
    }

    fn is_in(&self, p: V3, b: usize) -> Result<bool, Fault> {
        let class = self.body(b).classify_point(vec3(p)).map_err(failed)?;
        Ok(class != PointClass::Outside)
    }

    fn some_point(&self, of: &Thing) -> Result<V3, Fault> {
        let on_face = |b: usize, f: usize| self.points_on_faces(b).map(|all| all.get(f).copied());
        let found = match of {
            Thing::Point(p) => Some(*p),
            Thing::Line(_) | Thing::Plane(_) => None,
            Thing::Faces(b, f) => on_face(*b, f.first().copied().unwrap_or(0))?.flatten(),
            Thing::Edge(b, e) => kernel::edge_middle(self.body(*b), *e)
                .map_err(failed)?
                .map(from_vec3),
            Thing::Body(b) => on_face(*b, 0)?.flatten(),
        };
        found.ok_or_else(no_distance)
    }

    /// The faces, edges, corners or bodies no farther than [`PICK_MM`] from
    /// `at`, the nearest first; for a body, also `at` inside it.
    ///
    /// # Errors
    /// The kernel's words.
    pub fn pick(&self, what: RefKind, at: V3) -> Result<Vec<Candidate>, Fault> {
        let index = self.index.looking();
        let mut found: Vec<(f64, Candidate)> = Vec::new();
        for (b, m) in self.measured.iter().enumerate() {
            let near = Around {
                min: m.min,
                max: m.max,
            };
            if !near.holds(at, PICK_MM) {
                continue;
            }
            let (body, named) = (self.body(b), &index.bodies[b]);
            let away = |to: Members<'_>| {
                let d = kernel::point_closest(vec3(at), body, to).map_err(failed)?;
                Ok::<f64, Fault>(d.ok_or_else(no_distance)?.distance)
            };
            let mut keep = |d: f64, spot: usize, name: &str| {
                if d <= PICK_MM {
                    let label = match what {
                        RefKind::Body => self.body_label(name),
                        _ => label::spot(&self.state, &index, what, (b, spot), self.says()),
                    };
                    let name = name.to_owned();
                    found.push((d, Candidate { name, label }));
                }
            };
            match what {
                RefKind::Body => {
                    let d = if self.is_in(at, b)? {
                        0.0
                    } else {
                        away(Members::Faces(&(0..body.face_count()).collect::<Vec<_>>()))?
                    };
                    keep(d, 0, &named.name);
                }
                RefKind::Face => {
                    let tolerance = MeshTolerance::chord(MESH_CHORD_MM);
                    let mesh = body.mesh(&tolerance).map_err(failed)?;
                    let mut around = vec![Around::NOTHING; named.faces.len()];
                    for (t, f) in mesh.triangles.iter().zip(&mesh.tri_face) {
                        if let Some(a) = around.get_mut(*f as usize) {
                            t.iter()
                                .for_each(|i| a.grow(<V3>::from(mesh.positions[*i as usize])));
                        }
                    }
                    for (f, n) in named.faces.iter().enumerate() {
                        if around[f].holds(at, MESH_CHORD_MM + PICK_MM) {
                            keep(away(Members::Faces(&[f]))?, f, &n.text);
                        }
                    }
                }
                RefKind::Edge => {
                    for e in body.edges(MEASURE).map_err(failed)? {
                        let Some(Some(n)) = named.edges.get(e.index) else {
                            continue;
                        };
                        let mut around = Around::NOTHING;
                        e.points.iter().for_each(|p| around.grow(from_vec3(*p)));
                        if around.holds(at, MEASURE + PICK_MM) {
                            keep(away(Members::Edges(&[e.index]))?, e.index, &n.name.text);
                        }
                    }
                }
                RefKind::Vertex => {
                    for (v, n) in named.vertices.iter().enumerate() {
                        if let (Some(n), Some(p)) = (n, body.vertex_point(v)) {
                            keep(dist(from_vec3(p), at), v, &n.text);
                        }
                    }
                }
                _ => {
                    let what = format!("a {} cannot be found by a point", what.key());
                    return Err(Fault::input(what));
                }
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(found.into_iter().map(|(_, c)| c).collect())
    }
}

fn no_distance() -> Fault {
    Fault::new(Code::Kernel, "the distance cannot be measured")
}

/// The distance where only points, lines and planes are involved.
fn endless(a: &Thing, b: &Thing) -> Option<f64> {
    use Thing::{Line, Plane, Point};
    let square = |u: V3, v: V3| dot(u, v).abs() < SAME_DIRECTION;
    Some(match (a, b) {
        (Point(p), Point(q)) => dist(*p, *q),
        (Point(p), Line(l)) | (Line(l), Point(p)) => dist(*p, foot(*p, l.point, l.along)),
        (Point(p), Plane(f)) | (Plane(f), Point(p)) => f.height(*p).abs(),
        (Line(l), Plane(f)) | (Plane(f), Line(l)) => {
            if square(l.along, f.z) {
                f.height(l.point).abs()
            } else {
                0.0
            }
        }
        (Plane(f), Plane(g)) => {
            if len(cross(f.z, g.z)) < SAME_DIRECTION {
                f.height(g.origin).abs()
            } else {
                0.0
            }
        }
        (Line(l), Line(m)) => match unit(cross(l.along, m.along)) {
            Some(n) if len(cross(l.along, m.along)) >= SAME_DIRECTION => {
                dot(sub(m.point, l.point), n).abs()
            }
            _ => dist(m.point, foot(m.point, l.point, l.along)),
        },
        _ => return None,
    })
}

fn thing(r: &Reference, scene: &Scene<'_>) -> Result<Thing, Fault> {
    Ok(match r.kind {
        RefKind::Face => {
            let (b, f): Spot = scene.face(r)?;
            Thing::Faces(b, vec![f])
        }
        RefKind::Edge => {
            let (b, e) = scene.edge(r)?;
            Thing::Edge(b, e)
        }
        RefKind::Body => Thing::Body(scene.body(r)?),
        RefKind::Plane => Thing::Plane(scene.plane(r)?),
        RefKind::Axis => Thing::Line(scene.axis(r)?),
        _ => Thing::Point(scene.point(r)?),
    })
}

/// The direction `r` has, and whether it is a flat face's normal.
fn direction(r: &Reference, scene: &Scene<'_>) -> Result<Option<(bool, V3)>, Fault> {
    let flat = match r.kind {
        RefKind::Face => scene.flat(scene.face(r)?).is_some(),
        RefKind::Plane => return Ok(Some((true, scene.plane(r)?.z))),
        RefKind::Edge | RefKind::Axis | RefKind::SketchCurve | RefKind::Frame => false,
        _ => return Ok(None),
    };
    // A curve with no direction has no angle, which is no fault.
    Ok(scene.axis(r).ok().map(|l| (flat, l.along)))
}

/// How two lines without ends lie to each other.
fn between(a: &Line, b: &Line) -> Axes {
    let across = cross(a.along, b.along);
    let apart = sub(b.point, a.point);
    // Less than what a STEP file rounds a direction to is no angle.
    match unit(across).filter(|_| len(across) > PARALLEL) {
        Some(n) => Axes {
            distance: dot(apart, n).abs(),
            parallel: false,
        },
        None => Axes {
            distance: dist(b.point, foot(b.point, a.point, a.along)),
            parallel: true,
        },
    }
}

pub(crate) fn face_shape(body: &kernel::Body, f: usize) -> Option<&'static str> {
    Some(match kernel::face_surface_kind(body, f) {
        FaceSurfaceKind::Analytic(s) => match s {
            FaceSurface::Plane { .. } => "plane",
            FaceSurface::Cylinder { .. } => "cylinder",
            FaceSurface::Cone { .. } => "cone",
            FaceSurface::Sphere { .. } => "sphere",
            FaceSurface::Torus { .. } => "torus",
        },
        FaceSurfaceKind::Spline => "bspline",
        FaceSurfaceKind::Other => return None,
    })
}

fn edge_shape(body: &kernel::Body, e: usize) -> Option<&'static str> {
    Some(match body.edge_curve_kind(e) {
        EdgeCurveKind::Line => "line",
        EdgeCurveKind::Circle { .. } => "circle",
        EdgeCurveKind::Ellipse => "ellipse",
        EdgeCurveKind::Spline => "bspline",
        EdgeCurveKind::Polyline | EdgeCurveKind::Other => return None,
    })
}

/// `p`, which is within the mesh's chord of face `f`, moved onto it.
fn onto(body: &kernel::Body, f: usize, p: V3) -> Result<V3, Fault> {
    // From `from`, `far` along the way to `p`.
    let out = |from: V3, far: f64| unit(sub(p, from)).map(|u| add(from, scale(u, far)));
    let on = match kernel::face_surface(body, f) {
        Some(FaceSurface::Plane { normal, point }) => {
            let n = unit(from_vec3(normal.vec()));
            n.map(|n| sub(p, scale(n, dot(sub(p, from_vec3(point)), n))))
        }
        Some(FaceSurface::Cylinder {
            origin,
            axis,
            radius,
        }) => unit(from_vec3(axis.vec())).and_then(|along| {
            let line = Line {
                point: from_vec3(origin),
                along,
            };
            out(foot(p, line.point, line.along), radius)
        }),
        Some(FaceSurface::Sphere { center, radius }) => out(from_vec3(center), radius),
        _ => None,
    };
    if let Some(on) = on {
        return Ok(on);
    }
    let near = kernel::point_closest(vec3(p), body, Members::Faces(&[f])).map_err(failed)?;
    Ok(near.map_or(p, |d| from_vec3(d.to)))
}
