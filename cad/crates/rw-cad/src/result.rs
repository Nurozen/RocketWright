//! What can be asked of a built part.

use std::collections::BTreeMap;

use rw_model::{PartFrame, PartNames};
use rw_part::document::{RefKind, Reference};
use rw_part::mesh::{Edge, Face, MeshFile, Vertex};
use rw_part::worker::PartSummary;
use solidcraft_kernel::{self as kernel, EdgeCurveKind, Members, MeshTolerance};

use crate::build::{Built, Status};
use crate::fault::{Code, Fault};
use crate::label;
use crate::names::{Name, Spot};
use crate::place::{Frame, Scene};
use crate::vector::{V3, cross, dist, dot, from_vec3, len, sub, unit};

/// One body's numbers, in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyReport {
    pub name: String,
    pub volume: f64,
    pub area: f64,
    pub center: V3,
    /// Second moments about `center` at a density of one: xx, yy, zz, xy, xz,
    /// yz, the products with the sign they have in the tensor.
    pub inertia: [f64; 6],
    pub min: V3,
    pub max: V3,
}

/// A face, edge or corner by its stored name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub body: String,
    pub name: String,
    pub label: String,
    /// False: nothing may refer to it.
    pub exact: bool,
}

/// Everything in the part that has a name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub faces: Vec<Listed>,
    pub edges: Vec<Listed>,
    pub vertices: Vec<Listed>,
}

/// What two named things, or one, measure. Lengths in mm, angles in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measurement {
    /// The shortest distance between the two.
    pub distance: Option<f64>,
    /// Between flat faces, straight edges and round ones' axes: 0 to 90.
    pub angle: Option<f64>,
    /// The first one's radius, when it is round.
    pub radius: Option<f64>,
    /// The first one's length, when it is an edge.
    pub length: Option<f64>,
    /// The first one's area, when it is a face.
    pub area: Option<f64>,
}

fn failed(what: impl std::fmt::Display) -> Fault {
    Fault::kernel(what)
}

impl Built {
    fn scene(&self) -> Scene<'_> {
        Scene {
            state: &self.state,
            index: &self.index,
            made: &self.made,
        }
    }

    /// The stored names of the bodies.
    pub fn bodies(&self) -> Vec<String> {
        self.index.bodies.iter().map(|b| b.name.clone()).collect()
    }

    /// # Errors
    /// The kernel's words, when a body cannot be measured.
    pub fn body_reports(&self) -> Result<Vec<BodyReport>, Fault> {
        let mut out = Vec::new();
        for (b, m) in self.state.bodies.iter().zip(&self.measured) {
            let mass = m.mass()?;
            let i = match mass.inertia {
                Some(i) => *i,
                None => (kernel::measure_inertia(&b.body).map_err(failed)?)
                    .ok_or_else(|| failed("the kernel gives no moments for this body"))?,
            };
            out.push(BodyReport {
                name: self.index.bodies[out.len()].name.clone(),
                volume: mass.volume,
                area: mass.area,
                center: from_vec3(mass.centroid),
                inertia: [i[0][0], i[1][1], i[2][2], i[0][1], i[0][2], i[1][2]],
                min: m.min,
                max: m.max,
            });
        }
        Ok(out)
    }

    /// The whole part in numbers, as the session keeps them.
    ///
    /// # Errors
    /// The kernel's words, when a body cannot be measured.
    pub fn summary(&self) -> Result<PartSummary, Fault> {
        let bodies = self.body_reports()?;
        let volume: f64 = bodies.iter().map(|b| b.volume).sum();
        let mean = |of: &dyn Fn(&BodyReport) -> f64| {
            let sum: f64 = bodies.iter().map(|b| b.volume * of(b)).sum();
            if volume > 0.0 { sum / volume } else { 0.0 }
        };
        let center = [0, 1, 2].map(|i| mean(&|b: &BodyReport| b.center[i]));
        let mut inertia = [0.0; 6];
        for b in &bodies {
            // Each body's own moments, moved to the common centre.
            let d = sub(b.center, center);
            let moved = [
                d[1] * d[1] + d[2] * d[2],
                d[0] * d[0] + d[2] * d[2],
                d[0] * d[0] + d[1] * d[1],
                -d[0] * d[1],
                -d[0] * d[2],
                -d[1] * d[2],
            ];
            for i in 0..6 {
                inertia[i] += b.inertia[i] + b.volume * moved[i];
            }
        }
        let corner = |of: &dyn Fn(&BodyReport) -> V3, pick: fn(f64, f64) -> f64| {
            let all = bodies.iter().map(of);
            all.reduce(|a, b| [0, 1, 2].map(|i| pick(a[i], b[i])))
                .unwrap_or_default()
        };
        let names = self.exact_names();
        let mut hash = blake3::Hasher::new();
        for n in &names {
            hash.update(n.as_bytes()).update(b"\n");
        }
        Ok(PartSummary {
            bodies: bodies.len() as u32,
            volume,
            area: bodies.iter().map(|b| b.area).sum(),
            center,
            inertia,
            min: corner(&|b| b.min, f64::min),
            max: corner(&|b| b.max, f64::max),
            frames: (self.mate_frames.iter())
                .map(|(id, f)| {
                    let frame = PartFrame {
                        origin: f.origin,
                        x: f.x,
                        z: f.z,
                    };
                    (id.clone(), frame)
                })
                .collect(),
            names: PartNames {
                count: names.len() as u32,
                hash: hash.finalize().to_hex().to_string(),
            },
        })
    }

    /// The mate frames that were built, by feature id.
    pub fn frames(&self) -> &BTreeMap<String, Frame> {
        &self.mate_frames
    }

    /// The axes that were built: a point and a direction each.
    pub fn axes(&self) -> BTreeMap<String, (V3, V3)> {
        let axes = self.made.axes.iter();
        axes.map(|(id, l)| (id.clone(), (l.point, l.along)))
            .collect()
    }

    /// The planes that were built.
    pub fn planes(&self) -> &BTreeMap<String, Frame> {
        &self.made.planes
    }

    /// How the feature `id` came out.
    pub fn status(&self, id: &str) -> Option<&Status> {
        self.outcomes.iter().find(|o| o.id == id).map(|o| &o.status)
    }

    fn face_labels(&self, b: usize) -> Vec<String> {
        label::faces(&self.state.bodies[b], &|n| self.titles.get(&n).cloned())
    }

    /// Every name in the part with its words, body by body.
    pub fn names(&self) -> Names {
        let mut out = Names::default();
        for (b, named) in self.index.bodies.iter().enumerate() {
            let labels = self.face_labels(b);
            let listed = |n: &Name, label: String| Listed {
                body: named.name.clone(),
                name: n.text.clone(),
                label,
                exact: n.exact,
            };
            for (f, label) in named.faces.iter().zip(&labels) {
                out.faces.push(listed(f, label.clone()));
            }
            for e in named.edges.iter().flatten() {
                let words = label::edge(e.faces.map(|f| labels[f].as_str()));
                out.edges.push(listed(&e.name, words));
            }
            for (v, n) in named.vertices.iter().enumerate() {
                let Some(n) = n else { continue };
                let faces: Vec<&str> = (named.corner_faces(v))
                    .map(|f| labels[f].as_str())
                    .collect();
                out.vertices.push(listed(n, label::vertex(&faces)));
            }
        }
        out
    }

    /// Every name a reference may use, sorted.
    pub fn exact_names(&self) -> Vec<String> {
        let n = self.names();
        let all = n.faces.into_iter().chain(n.edges).chain(n.vertices);
        let mut out: Vec<String> = all.filter(|l| l.exact).map(|l| l.name).collect();
        out.sort();
        out
    }

    /// The words for the thing `r` names now; `None` when it is gone.
    pub fn label(&self, r: &Reference) -> Option<String> {
        let n = self.names();
        let list = match r.kind {
            RefKind::Face => n.faces,
            RefKind::Edge => n.edges,
            RefKind::Vertex => n.vertices,
            _ => return None,
        };
        list.into_iter().find(|l| l.name == r.name).map(|l| l.label)
    }

    /// Measures one named thing, or two against each other. Faces, edges and
    /// corners of the part, and every plane, axis, point and frame can be
    /// named.
    ///
    /// # Errors
    /// Which name finds nothing.
    pub fn measure(&self, a: &Reference, b: Option<&Reference>) -> Result<Measurement, Fault> {
        let scene = self.scene();
        let mut out = Measurement {
            radius: self.radius(a, &scene)?,
            ..Measurement::default()
        };
        match a.kind {
            RefKind::Edge => {
                let (body, e) = scene.edge(a)?;
                let all = scene.at(body).body.edges(0.01).map_err(failed)?;
                out.length = all.iter().find(|i| i.index == e).map(|i| i.length);
            }
            RefKind::Face => {
                let (body, f) = scene.face(a)?;
                let all = scene.at(body).body.faces(0.01).map_err(failed)?;
                out.area = all.iter().find(|i| i.index == f).map(|i| i.area);
            }
            _ => {}
        }
        let Some(b) = b else { return Ok(out) };
        out.distance = Some(self.distance(a, b, &scene)?);
        if let (Some(u), Some(w)) = (direction(a, &scene)?, direction(b, &scene)?) {
            // Of a flat face the normal is known, of a line its direction: one
            // of each is square when they are parallel.
            let turn = len(cross(u.1, w.1)).atan2(dot(u.1, w.1).abs()).to_degrees();
            out.angle = Some(if u.0 == w.0 { turn } else { 90.0 - turn });
        }
        Ok(out)
    }

    fn radius(&self, r: &Reference, scene: &Scene<'_>) -> Result<Option<f64>, Fault> {
        use kernel::FaceSurface as S;
        Ok(match r.kind {
            RefKind::Edge => {
                let (b, e) = scene.edge(r)?;
                match scene.at(b).body.edge_curve_kind(e) {
                    EdgeCurveKind::Circle { radius, .. } => Some(radius),
                    _ => None,
                }
            }
            RefKind::Face => {
                let (b, f) = scene.face(r)?;
                match kernel::face_surface(&scene.at(b).body, f) {
                    Some(S::Cylinder { radius, .. } | S::Sphere { radius, .. }) => Some(radius),
                    Some(S::Torus { minor, .. }) => Some(minor),
                    _ => None,
                }
            }
            _ => None,
        })
    }

    fn distance(&self, a: &Reference, b: &Reference, scene: &Scene<'_>) -> Result<f64, Fault> {
        let far = |d: kernel::Result<Option<kernel::BodyDistance>>| {
            let d = d.map_err(failed)?;
            d.map(|d| d.distance)
                .ok_or_else(|| failed("the distance cannot be measured"))
        };
        let spot = |r: &Reference| -> Result<Option<Spot>, Fault> {
            match r.kind {
                RefKind::Face => scene.face(r).map(Some),
                RefKind::Edge => scene.edge(r).map(Some),
                _ => Ok(None),
            }
        };
        match (spot(a)?, spot(b)?) {
            (Some((ba, i)), Some((bb, j))) => {
                let (p, q) = (&scene.at(ba).body, &scene.at(bb).body);
                match (a.kind, b.kind) {
                    (RefKind::Face, RefKind::Face) => far(kernel::faces_closest(p, &[i], q, &[j])),
                    (RefKind::Edge, RefKind::Edge) => {
                        far(kernel::edges_closest(p, &[i], q, Members::Edges(&[j])))
                    }
                    (RefKind::Edge, _) => {
                        far(kernel::edges_closest(p, &[i], q, Members::Faces(&[j])))
                    }
                    _ => far(kernel::edges_closest(q, &[j], p, Members::Faces(&[i]))),
                }
            }
            (Some((ba, i)), None) | (None, Some((ba, i))) => {
                let (solid, other) = if spot(a)?.is_some() { (a, b) } else { (b, a) };
                let p = crate::vector::vec3(scene.point(other)?);
                let to = [i];
                let to = if solid.kind == RefKind::Face {
                    Members::Faces(&to)
                } else {
                    Members::Edges(&to)
                };
                far(kernel::point_closest(p, &scene.at(ba).body, to))
            }
            (None, None) => Ok(dist(scene.point(a)?, scene.point(b)?)),
        }
    }

    /// The bodies as one STEP file. Its header has no date and names no
    /// program but RocketWright, so the same part gives the same bytes.
    ///
    /// # Errors
    /// The kernel's words.
    pub fn step(&self, part: &str) -> Result<String, Fault> {
        let bodies: Vec<_> = (self.state.bodies.iter().zip(&self.index.bodies))
            .map(|(b, named)| kernel::ExportBody {
                name: if self.index.bodies.len() == 1 {
                    part.to_owned()
                } else {
                    format!("{part} {}", named.name)
                },
                body: &b.body,
                color: None,
            })
            .collect();
        if bodies.is_empty() {
            return Err(Fault::input("the part has no body"));
        }
        let header = kernel::StepHeader {
            part_number: part.to_owned(),
            revision: String::new(),
            file_name: String::new(),
            time_stamp: String::new(),
            author: String::new(),
            organization: String::new(),
            description: String::new(),
            originating_system: "RocketWright".to_owned(),
            edition: kernel::Ap242Edition::default(),
        };
        kernel::step_export_bodies(&bodies, &header).map_err(failed)
    }

    /// Each body as triangles no farther than `chord` mm from the real
    /// surface, with the body's name.
    ///
    /// # Errors
    /// The kernel's words, also when it leaves a face out.
    pub fn meshes(&self, chord: f64) -> Result<Vec<(String, MeshFile)>, Fault> {
        let mut out = Vec::new();
        for b in 0..self.state.bodies.len() {
            let named = &self.index.bodies[b];
            out.push((named.name.clone(), self.mesh(b, chord)?));
        }
        Ok(out)
    }

    pub(crate) fn mesh(&self, b: usize, chord: f64) -> Result<MeshFile, Fault> {
        let body = &self.state.bodies[b].body;
        let named = &self.index.bodies[b];
        let labels = self.face_labels(b);
        let m = body.mesh(&MeshTolerance::chord(chord)).map_err(failed)?;
        // The kernel leaves out a face it cannot mesh and says nothing.
        let mut by_face: Vec<Vec<usize>> = vec![Vec::new(); named.faces.len()];
        for (t, f) in m.tri_face.iter().enumerate() {
            let of = by_face.get_mut(*f as usize);
            of.ok_or_else(|| failed("a triangle of the mesh is on no face"))?
                .push(t);
        }
        if by_face.iter().any(Vec::is_empty) {
            let what = "result not trusted: a face is missing from the mesh";
            return Err(Fault::new(Code::NotTrusted, what));
        }
        let mut file = MeshFile::default();
        let known = |n: &Name| {
            if n.exact {
                n.text.clone()
            } else {
                String::new()
            }
        };
        for (f, triangles) in by_face.iter().enumerate() {
            let start = file.triangles.len() as u32;
            // Corners are shared inside a face and never across one, so that a
            // sharp edge stays sharp.
            let mut placed: BTreeMap<u32, u32> = BTreeMap::new();
            for t in triangles {
                let corners = m.triangles[*t].map(|i| {
                    *placed.entry(i).or_insert_with(|| {
                        let at = <V3>::from(m.positions[i as usize]);
                        let n = <V3>::from(m.normals[i as usize]);
                        file.positions.push(at.map(|c| c as f32));
                        file.normals.push(n.map(|c| c as f32));
                        file.positions.len() as u32 - 1
                    })
                });
                file.triangles.push(corners);
            }
            file.faces.push(Face {
                triangles: start..file.triangles.len() as u32,
                name: known(&named.faces[f]),
                label: labels[f].clone(),
            });
        }
        for e in body.edges(chord).map_err(failed)? {
            let Some(Some(entry)) = named.edges.get(e.index) else {
                continue;
            };
            let points = e.points.iter().map(|p| from_vec3(*p).map(|c| c as f32));
            file.edges.push(Edge {
                points: points.collect(),
                name: known(&entry.name),
            });
        }
        for (v, n) in named.vertices.iter().enumerate() {
            if let (Some(n), Some(at)) = (n, body.vertex_point(v)) {
                file.vertices.push(Vertex {
                    position: from_vec3(at).map(|c| c as f32),
                    name: known(n),
                });
            }
        }
        Ok(file)
    }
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

/// The unit normal of a triangle, for a file that wants one.
pub fn triangle_normal(p: [V3; 3]) -> V3 {
    unit(cross(sub(p[1], p[0]), sub(p[2], p[0]))).unwrap_or([0.0; 3])
}
