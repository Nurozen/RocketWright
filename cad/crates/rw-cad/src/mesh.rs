//! A body of the kernel as triangles.

use std::collections::BTreeMap;

use solidcraft_kernel::{self as kernel, Body, EdgeCurveKind, FaceSurface, MeshTolerance};

use crate::facet::surface::Surface;
use crate::facet::{self, Curve, Edge, Face, Facets, Solid};
use crate::fault::{Code, Fault};
use crate::place::Frame;
use crate::vector::{V3, add, cross, dist, dot, from_vec3, scale, sub};

/// The part of a body's volume its triangles may be wrong by, at the tolerance
/// files are written with. A coarser one may be wrong by as much more.
const VOLUME: f64 = 7e-4;
const VOLUME_AT: f64 = 0.02;

/// The triangles of a body: for each face its corners and for each edge its
/// line, in the order the kernel counts them.
pub struct Cut {
    pub points: Vec<V3>,
    pub faces: Vec<Vec<[usize; 3]>>,
    /// For each face the normals at the corners it uses.
    pub normals: Vec<BTreeMap<usize, V3>>,
    pub edges: Vec<Vec<V3>>,
}

fn failed(e: impl std::fmt::Display) -> Fault {
    Fault::new(Code::Kernel, e.to_string())
}

/// Cuts `body` into triangles no farther than `chord` from it, and near enough
/// that its volume is right too: the corners of a round pin all lie on it, so
/// its triangles hold less, and of a thin one a good part less.
///
/// # Errors
/// The kernel's words, also when it leaves a face out.
pub fn cut(body: &Body, chord: f64) -> Result<Cut, Fault> {
    let exact = kernel::measure_mass(body).map_err(failed)?.volume;
    let most = VOLUME * (chord / VOLUME_AT).max(1.0);
    let mut fine = chord;
    let mut best: Option<(f64, Cut)> = None;
    for _ in 0..6 {
        let Some(seen) = Seen::new(body, fine)? else {
            break;
        };
        let found = facet::facets(&seen.solid, fine).filter(Facets::closed);
        let Some(found) = found else {
            fine /= 2.0;
            continue;
        };
        let wrong = (found.volume() / exact - 1.0).abs();
        if best.as_ref().is_none_or(|(least, _)| wrong < *least) {
            best = Some((wrong, seen.cut(found)));
        }
        if wrong <= most {
            break;
        }
        // What is missing shrinks with the tolerance.
        fine *= (0.9 * most / wrong).clamp(0.1, 0.8);
    }
    match best {
        Some((wrong, cut)) if wrong <= 10.0 * most => Ok(cut),
        // A shape the outlines alone do not tell enough about.
        _ => {
            let mut fine = chord;
            loop {
                let cut = as_meshed(body, fine)?;
                let wrong = (cut.volume() / exact - 1.0).abs();
                if wrong <= most || fine < chord / 10.0 {
                    return Ok(cut);
                }
                fine *= (0.9 * most / wrong).clamp(0.1, 0.8);
            }
        }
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
    fn new(body: &Body, chord: f64) -> Result<Option<Seen>, Fault> {
        let count = body.face_count();
        let surfaces: Vec<Option<FaceSurface>> =
            (0..count).map(|f| kernel::face_surface(body, f)).collect();
        // Which way a face looks and where it lies on its surface is read off
        // the kernel's triangles; those of other surfaces are used as they are.
        let all_known = surfaces.iter().all(Option::is_some);
        let tolerance = if all_known { chord.max(0.05) } else { chord };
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
                    _ => Curve::Other,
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
            let known = surface.and_then(|s| rough.known(f, s, &outline, &reached[f]));
            solid.faces.push(match known {
                Some(known) => known,
                // Known, but not where on it the face lies.
                None if surface.is_some() => return Ok(None),
                None => rough.given(f),
            });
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
        }
    }
}

impl Cut {
    fn volume(&self) -> f64 {
        facet::volume(&self.points, &self.faces)
    }

    /// Face `f` with the numbers of its surface and how it lies on it.
    fn known(&self, f: usize, s: FaceSurface, edges: &[&Edge], reached: &[V3]) -> Option<Face> {
        // Points all over the face, not quite on it.
        let mut points = Vec::new();
        for t in &self.faces[f] {
            let [a, b, c] = t.map(|i| self.points[i]);
            for (i, j) in (0..=8).flat_map(|i| (0..=8 - i).map(move |j| (i, j))) {
                let [i, j] = [i, j].map(|k| f64::from(k) / 8.0);
                let p = add(scale(a, i), scale(b, j));
                points.push(add(p, scale(c, 1.0 - i - j)));
            }
        }
        let surface = match s {
            FaceSurface::Plane { normal, point } => {
                Surface::Plane(Frame::facing(from_vec3(point), from_vec3(normal.into())))
            }
            FaceSurface::Cylinder {
                origin,
                axis,
                radius,
            } => Surface::Cylinder(
                Frame::facing(from_vec3(origin), from_vec3(axis.into())),
                radius,
            ),
            FaceSurface::Cone {
                apex,
                axis,
                half_angle,
            } => Surface::Cone(
                Frame::facing(from_vec3(apex), from_vec3(axis.into())),
                libm::tan(half_angle),
            ),
            FaceSurface::Sphere { center, radius } => {
                let center = from_vec3(center);
                let up = if edges.is_empty() {
                    [0.0, 0.0, 1.0]
                } else {
                    let outline: Vec<V3> = edges.iter().flat_map(|e| e.points.clone()).collect();
                    facet::towards(center, &outline, &points)?
                };
                Surface::Sphere(Frame::facing(center, up), radius)
            }
            FaceSurface::Torus {
                center,
                axis,
                major,
                minor,
            } => {
                let frame = Frame::facing(from_vec3(center), from_vec3(axis.into()));
                let ring = |cut: f64, tube_first: bool| Surface::Torus {
                    frame,
                    major,
                    minor,
                    cut,
                    tube_first,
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
                    facet::opening(&covered, &points.iter().map(along).collect::<Vec<_>>())
                };
                if edges.is_empty() && tips.is_empty() {
                    whole
                } else if let Some(cut) = open(1) {
                    ring(cut, false)
                } else {
                    ring(open(0)?, true)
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
        let looks = self.faces[f].iter().map(|t| {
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
