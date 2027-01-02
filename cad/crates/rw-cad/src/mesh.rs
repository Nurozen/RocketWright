//! A body of the kernel as triangles.

use std::collections::BTreeMap;
use std::sync::Arc;

use solidcraft_kernel::api::record::brep;
use solidcraft_kernel::{self as kernel, Body, EdgeCurveKind, FaceSurface, MeshTolerance};

use crate::facet::net::{self, Net, Plain};
use crate::facet::surface::Surface;
use crate::facet::{self, Curve, Edge, Face, Facets, Pace, Solid, Work};
use crate::fault::{Code, Fault};
use crate::place::Frame;
use crate::vector::{V3, add, cross, dist, dot, from_vec3, scale, sub};

/// The part of a body's volume its triangles may be wrong by, at the tolerance
/// files are written with. A coarser one may be wrong by as much more.
const VOLUME: f64 = 9e-4;
const VOLUME_AT: f64 = 0.02;

/// The triangles of a body: for each face its corners and for each edge its
/// line, in the order the kernel counts them.
pub struct Cut {
    pub points: Vec<V3>,
    pub faces: Vec<Vec<[usize; 3]>>,
    /// For each face the normals at the corners it uses.
    pub normals: Vec<BTreeMap<usize, V3>>,
    pub edges: Vec<Vec<V3>>,
    /// What is not as it was asked for, where the work would have been too much.
    pub short_of: Option<String>,
}

fn failed(e: impl std::fmt::Display) -> Fault {
    Fault::new(Code::Kernel, e.to_string())
}

/// The most triangles the kernel's own mesher is asked for again and again.
const MOST_TRIANGLES: usize = 400_000;

/// Cuts `body` into triangles no farther than `chord` from it, and near enough
/// that its volume is right too: the corners of a round pin all lie on it, so
/// its triangles hold less, and of a thin one a good part less.
///
/// The work has a limit, counted and not timed, so that the same body always
/// comes out the same: one that would take more is cut less finely, and
/// [`Cut::short_of`] says so.
///
/// # Errors
/// The kernel's words, also when it leaves a face out.
pub fn cut(body: &Body, chord: f64) -> Result<Cut, Fault> {
    let exact = kernel::measure_mass(body).map_err(failed)?.volume;
    let most = |chord: f64| VOLUME * (chord / VOLUME_AT).max(1.0);
    let mut work = Work::new();
    for coarser in [1.0, 2.0, 4.0, 8.0] {
        let wide = coarser * chord;
        if let Some(mut cut) = within(body, wide, exact, most(wide), &mut work)? {
            if coarser > 1.0 {
                cut.short_of = Some(format!(
                    "its triangles are up to {wide} mm off its surface and not {chord} mm, for \
                     which there would be too many"
                ));
            }
            return Ok(cut);
        }
        if !work.too_much() {
            break;
        }
    }
    // A shape the outlines alone do not tell enough about.
    let mut fine = chord;
    loop {
        let mut cut = as_meshed(body, fine)?;
        let wrong = (cut.volume() / exact - 1.0).abs();
        if wrong <= most(chord) {
            return Ok(cut);
        }
        let triangles: usize = cut.faces.iter().map(Vec::len).sum();
        if fine < chord / 10.0 || triangles > MOST_TRIANGLES {
            let part = (1e4 * wrong).ceil() / 100.0;
            cut.short_of = Some(format!(
                "the volume of its triangles is {part} % off that of the body"
            ));
            return Ok(cut);
        }
        fine *= (0.9 * most(chord) / wrong).clamp(0.1, 0.8);
    }
}

/// The body cut with every spline cut here if that goes well, else with the
/// kernel's triangles of them. `None` when neither holds `exact` but for the
/// part `most` of it, or there is more to do than there may be.
fn within(
    body: &Body,
    chord: f64,
    exact: f64,
    most: f64,
    work: &mut Work,
) -> Result<Option<Cut>, Fault> {
    for nets in [true, false] {
        let mut pace = Pace::new(chord, most);
        let mut best: Option<(f64, Cut)> = None;
        while let Some([least, fine]) = pace.next() {
            let Some(seen) = Seen::new(body, least, fine, nets)? else {
                break;
            };
            let found = facet::facets(&seen.solid, least, fine, work).filter(Facets::closed);
            if work.too_much() {
                break;
            }
            pace.found(found.as_ref(), exact);
            let Some(found) = found else {
                continue;
            };
            let wrong = (found.volume() / exact - 1.0).abs();
            if best.as_ref().is_none_or(|(least, _)| wrong < *least) {
                best = Some((wrong, seen.cut(found)));
            }
        }
        let enough = if nets { most } else { 10.0 * most };
        if let Some((_, cut)) = best.filter(|(wrong, _)| *wrong <= enough) {
            return Ok(Some(cut));
        }
        // A try that was finer than the first may be what was too much.
        if work.too_much() {
            return Ok(None);
        }
    }
    Ok(None)
}

/// What a face of the kernel's lies on, as the numbers say it.
enum Shape {
    Plane(Frame),
    Cylinder(Frame, f64),
    /// From its tip along z, with the tangent of the half angle.
    Cone(Frame, f64),
    Sphere(V3, f64),
    Torus(Frame, f64, f64),
    Net(Arc<Net>),
}

/// `None` for a surface that is known only to the kernel. Of a loft between two
/// circles it says a spline and the numbers of a cone are found here.
fn shape(body: &Body, f: usize, nets: bool) -> Option<Shape> {
    if let Some(s) = kernel::face_surface(body, f) {
        return Some(match s {
            FaceSurface::Plane { normal, point } => {
                Shape::Plane(Frame::facing(from_vec3(point), from_vec3(normal.into())))
            }
            FaceSurface::Cylinder {
                origin,
                axis,
                radius,
            } => Shape::Cylinder(
                Frame::facing(from_vec3(origin), from_vec3(axis.into())),
                radius,
            ),
            FaceSurface::Cone {
                apex,
                axis,
                half_angle,
            } => Shape::Cone(
                Frame::facing(from_vec3(apex), from_vec3(axis.into())),
                libm::tan(half_angle),
            ),
            FaceSurface::Sphere { center, radius } => Shape::Sphere(from_vec3(center), radius),
            FaceSurface::Torus {
                center,
                axis,
                major,
                minor,
            } => Shape::Torus(
                Frame::facing(from_vec3(center), from_vec3(axis.into())),
                major,
                minor,
            ),
        });
    }
    let face = body.record().faces.get(f)?;
    // A blend or a sweep carries the net it is drawn by.
    let net = match (&face.surface, face.nurbs.as_deref()) {
        (_, Some(net)) | (net, None) => net,
    };
    let net = match net {
        brep::Surface::Spline {
            u_knots,
            v_knots,
            points,
        } => {
            let one = |[x, y, z]: &[f64; 3]| [*x, *y, *z, 1.0];
            let points = points.iter().map(|r| r.iter().map(one).collect());
            Net::new(u_knots, v_knots, points.collect())?
        }
        brep::Surface::RationalSpline {
            u_knots,
            v_knots,
            homogeneous,
        } => Net::new(u_knots, v_knots, homogeneous.clone())?,
        _ => return None,
    };
    match net::plain(&net.sample()) {
        Some(Plain::Plane { point, normal }) => Some(Shape::Plane(Frame::facing(point, normal))),
        Some(Plain::Cylinder {
            point,
            axis,
            radius,
        }) => Some(Shape::Cylinder(Frame::facing(point, axis), radius)),
        Some(Plain::Cone { tip, axis, slope }) => {
            Some(Shape::Cone(Frame::facing(tip, axis), slope))
        }
        Some(Plain::Sphere { center, radius }) => Some(Shape::Sphere(center, radius)),
        None => nets.then(|| Shape::Net(Arc::new(net))),
    }
}

/// The kernel's own triangles.
fn as_meshed(body: &Body, chord: f64) -> Result<Cut, Fault> {
    let m = body.mesh(&MeshTolerance::chord(chord)).map_err(failed)?;
    let mut faces = vec![Vec::new(); body.face_count()];
    let mut normals = vec![BTreeMap::new(); faces.len()];
    for (t, f) in m.triangles.iter().zip(&m.tri_face) {
        let f = *f as usize;
        let of: &mut Vec<_> =
            (faces.get_mut(f)).ok_or_else(|| failed("a triangle of the mesh is on no face"))?;
        let t = t.map(|i| i as usize);
        of.push(t);
        normals[f].extend(t.map(|i| (i, V3::from(m.normals[i]))));
    }
    // The kernel leaves out a face it cannot mesh and says nothing.
    if faces.iter().any(Vec::is_empty) {
        let what = "result not trusted: a face is missing from the mesh";
        return Err(Fault::new(Code::NotTrusted, what));
    }
    Ok(Cut {
        points: m.positions.iter().map(|p| V3::from(*p)).collect(),
        faces,
        normals,
        edges: lines(body, chord)?,
        short_of: None,
    })
}

fn lines(body: &Body, chord: f64) -> Result<Vec<Vec<V3>>, Fault> {
    let lines = body.edge_polylines(chord).map_err(failed)?;
    let points = |l: Vec<_>| l.into_iter().map(from_vec3).collect();
    Ok(lines.into_iter().map(points).collect())
}

/// A body as the mesher wants it.
struct Seen {
    solid: Solid,
    /// The kernel's number of each edge of `solid`.
    edges: Vec<usize>,
    /// Every edge of the body, for those that are none of `solid`.
    lines: Vec<Vec<V3>>,
}

impl Seen {
    /// `None` when the body has an edge that more than two faces share.
    fn new(body: &Body, chord: f64, fine: f64, nets: bool) -> Result<Option<Seen>, Fault> {
        let count = body.face_count();
        let surfaces: Vec<Option<Shape>> = (0..count).map(|f| shape(body, f, nets)).collect();
        // Which way a face looks and where it lies on its surface is read off
        // the kernel's triangles; those of other surfaces are used as they are.
        let all_known = surfaces.iter().all(Option::is_some);
        let tolerance = if all_known { chord.max(0.05) } else { fine };
        let mut rough = as_meshed(body, tolerance)?;
        let lines = lines(body, chord / 20.0)?;
        let topology = body.topology();
        let mut solid = Solid::default();
        for v in 0..topology.vertex_count() {
            let at = body.vertex_point(v).map_or([f64::NAN; 3], from_vec3);
            solid.vertices.push(at);
        }
        let mut edges = Vec::new();
        // The corners each face reaches, also those only its seam ends in.
        let mut reached: Vec<Vec<V3>> = vec![Vec::new(); count];
        for (e, line) in lines.iter().enumerate() {
            let beside = topology.edge_faces(e);
            let (Some(first), Some(last)) = (line.first(), line.last()) else {
                return Ok(None);
            };
            let ends = topology.edge_vertices(e).map(|v| v.map(|v| v as usize));
            for f in &beside {
                reached[*f].extend([*first, *last]);
            }
            let faces = match beside.as_slice() {
                [_] => continue,
                [a, b] => [*a, *b],
                _ => return Ok(None),
            };
            let ends = ends.unwrap_or_else(|| {
                solid.vertices.push(*first);
                [solid.vertices.len() - 1; 2]
            });
            let given = faces.iter().any(|f| surfaces[*f].is_none());
            edges.push(e);
            // The rim of a loft is a circle that is kept as a spline.
            let round = || match net::circle(line) {
                Some((center, axis, span)) => Curve::Circle { center, axis, span },
                None => Curve::Other,
            };
            solid.edges.push(Edge {
                curve: match body.edge_curve_kind(e) {
                    EdgeCurveKind::Line => Curve::Line,
                    EdgeCurveKind::Circle {
                        center, axis, span, ..
                    } => Curve::Circle {
                        center: from_vec3(center),
                        axis: from_vec3(axis.into()),
                        span,
                    },
                    _ => round(),
                },
                points: if given {
                    rough.edges[e].clone()
                } else {
                    line.clone()
                },
                ends,
                faces,
            });
        }
        for (f, surface) in surfaces.into_iter().enumerate() {
            let own = |e: &&Edge| e.faces.contains(&f);
            let outline: Vec<&Edge> = solid.edges.iter().filter(own).collect();
            let Some(surface) = surface else {
                solid.faces.push(rough.given(f));
                continue;
            };
            match rough.known(f, surface, &outline, &reached[f]) {
                Some(known) => solid.faces.push(known),
                // Known, but not where on it the face lies.
                None => return Ok(None),
            }
        }
        Ok(Some(Seen {
            solid,
            edges,
            lines,
        }))
    }

    fn cut(self, found: Facets) -> Cut {
        let mut edges = self.lines;
        for (e, points) in self.edges.iter().zip(&found.edges) {
            edges[*e] = points.iter().map(|i| found.points[*i]).collect();
        }
        Cut {
            points: found.points,
            faces: found.faces,
            normals: found.normals,
            edges,
            short_of: None,
        }
    }
}

impl Cut {
    fn volume(&self) -> f64 {
        facet::volume(&self.points, &self.faces)
    }

    /// Face `f` with the numbers of its surface and how it lies on it.
    fn known(&self, f: usize, s: Shape, edges: &[&Edge], reached: &[V3]) -> Option<Face> {
        // Points all over the face, not quite on it.
        let all_over = || {
            let mut points = Vec::new();
            for t in &self.faces[f] {
                let [a, b, c] = t.map(|i| self.points[i]);
                for (i, j) in (0..=8).flat_map(|i| (0..=8 - i).map(move |j| (i, j))) {
                    let [i, j] = [i, j].map(|k| f64::from(k) / 8.0);
                    let p = add(scale(a, i), scale(b, j));
                    points.push(add(p, scale(c, 1.0 - i - j)));
                }
            }
            points
        };
        let surface = match s {
            Shape::Plane(frame) => Surface::Plane(frame),
            Shape::Cylinder(frame, radius) => Surface::Cylinder(frame, radius),
            Shape::Cone(frame, slope) => Surface::Cone(frame, slope),
            Shape::Net(net) => {
                let ends = net.tips();
                // At a point of it there has to be a whole turn to close.
                let whole = net.closed || {
                    let tip = |v: &f64| net.local([0.0, *v]).at;
                    !ends
                        .iter()
                        .any(|v| reached.iter().any(|p| near(*p, tip(v))))
                };
                if !whole || edges.is_empty() {
                    return None;
                }
                Surface::Net(net)
            }
            Shape::Sphere(center, radius) => {
                let up = if edges.is_empty() {
                    [0.0, 0.0, 1.0]
                } else {
                    let outline: Vec<V3> = edges.iter().flat_map(|e| e.points.clone()).collect();
                    facet::towards(center, &outline, &all_over())?
                };
                Surface::Sphere(Frame::facing(center, up), radius)
            }
            Shape::Torus(frame, major, minor) => {
                let points = all_over();
                let ring = |cut: f64, tube_first: bool| Surface::Torus {
                    frame,
                    major,
                    minor,
                    cut,
                    tube_first,
                    seam: false,
                };
                let whole = ring(0.0, false);
                // Where it closes on the axis a face may end without an edge.
                let tips = whole.tips();
                let tips = tips.iter().map(|v| whole.at([0.0, *v]));
                let tips: Vec<V3> =
                    (tips.filter(|t| reached.iter().any(|p| near(*p, *t)))).collect();
                let open = |of: usize| {
                    let along = |p: &V3| whole.flat(*p)[of];
                    let steps = edges.iter().flat_map(|e| e.points.windows(2));
                    let mut covered: Vec<[f64; 2]> =
                        steps.map(|w| [along(&w[0]), along(&w[1])]).collect();
                    if of == 1 {
                        covered.extend(tips.iter().map(|t| [along(t); 2]));
                    }
                    (covered, points.iter().map(along).collect::<Vec<_>>())
                };
                let (covered, inside) = open(1);
                if edges.is_empty() && tips.is_empty() {
                    whole
                } else if let Some(cut) = facet::opening(&covered, &inside) {
                    ring(cut, false)
                } else if let (covered, inside) = open(0)
                    && let Some(cut) = facet::opening(&covered, &inside)
                {
                    ring(cut, true)
                } else {
                    // It has a hole and no end.
                    Surface::Torus {
                        frame,
                        major,
                        minor,
                        cut: facet::opening(&covered, &[]).filter(|_| tips.is_empty())?,
                        tube_first: false,
                        seam: true,
                    }
                }
            }
        };
        let mut tips = surface.tips().into_iter().enumerate();
        let mut tips = tips.by_ref().filter(|(_, v)| {
            let tip = surface.at([0.0, *v]);
            reached.iter().any(|p| near(*p, tip))
        });
        let tip = tips.next().map(|(i, _)| i);
        if tips.next().is_some() {
            return None;
        }
        // The side most of the face looks to.
        let few = self.faces[f].len().div_ceil(500);
        let looks = self.faces[f].iter().step_by(few).map(|t| {
            let [a, b, c] = t.map(|i| self.points[i]);
            let middle = scale(add(add(a, b), c), 1.0 / 3.0);
            dot(cross(sub(b, a), sub(c, a)), surface.normal(middle))
        });
        let outward = looks.sum::<f64>() > 0.0;
        Some(Face::Known {
            surface,
            outward,
            tip,
        })
    }

    fn given(&mut self, f: usize) -> Face {
        let mut number: BTreeMap<usize, usize> = BTreeMap::new();
        let (mut points, mut normals) = (Vec::new(), Vec::new());
        for (i, n) in std::mem::take(&mut self.normals[f]) {
            number.insert(i, points.len());
            points.push(self.points[i]);
            normals.push(n);
        }
        let triangles = std::mem::take(&mut self.faces[f]).into_iter();
        Face::Given {
            points,
            normals,
            triangles: triangles.map(|t| t.map(|i| number[&i])).collect(),
        }
    }
}

fn near(a: V3, b: V3) -> bool {
    dist(a, b) < 1e-6
}
