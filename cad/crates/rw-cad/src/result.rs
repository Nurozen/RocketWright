//! What can be asked of a built part.

use std::collections::BTreeMap;

use rw_model::PartNames;
use rw_part::document::{RefKind, Reference};
use rw_part::mesh::{Edge, Face, MeshFile, Vertex};
use rw_part::worker::{self, PartSummary};
use solidcraft_kernel as kernel;

use crate::build::{Built, Status};
use crate::fault::Fault;
use crate::label::{self, Says};
use crate::mesh;
use crate::names::{Index, Name};
use crate::place::{Frame, Scene};
use crate::vector::{V3, cross, from_vec3, sub, unit};

/// One body's numbers, in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyReport {
    pub name: String,
    /// The same in words.
    pub label: String,
    pub volume: f64,
    pub area: f64,
    pub center: V3,
    /// Second moments about `center` at a density of one: xx, yy, zz, xy, xz,
    /// yz, the products with the sign they have in the tensor.
    pub inertia: [f64; 6],
    pub min: V3,
    pub max: V3,
}

/// The triangles of one body.
pub struct Meshed {
    pub body: String,
    pub file: MeshFile,
    /// Which body it is and what of its mesh is not as it was asked for, when to
    /// make it so would have been too much work.
    pub short_of: Option<String>,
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

pub(crate) fn failed(what: impl std::fmt::Display) -> Fault {
    Fault::kernel(what)
}

impl Built {
    /// The finished part with the names of `index`.
    pub(crate) fn scene<'a>(&'a self, index: &'a Index) -> Scene<'a> {
        Scene {
            state: &self.state,
            index,
            made: &self.made,
            components: None,
            directions: None,
        }
    }

    pub(crate) fn body_label(&self, name: &str) -> String {
        let maker = name.split('.').next();
        let number = maker.and_then(crate::solids::feature_number);
        let title = number.and_then(|n| self.titles.get(&n));
        label::body(name, title.map(String::as_str))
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
            let name = self.index.bodies[out.len()].name.clone();
            out.push(BodyReport {
                label: self.body_label(&name),
                name,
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

    /// [`Built::body_reports`] as the worker sends them.
    ///
    /// # Errors
    /// The kernel's words, when a body cannot be measured.
    pub fn bodies_sent(&self) -> Result<Vec<worker::BodyReport>, Fault> {
        let sent = self
            .body_reports()?
            .into_iter()
            .map(|b| worker::BodyReport {
                name: b.name,
                label: b.label,
                volume: b.volume,
                area: b.area,
                center: b.center,
                min: b.min,
                max: b.max,
            });
        Ok(sent.collect())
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
                .map(|(id, f)| (id.clone(), f.wire()))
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

    pub(crate) fn says(&self) -> Says<'_> {
        Says {
            titles: &self.titles,
            history: &self.history,
        }
    }

    pub(crate) fn face_labels(&self, b: usize) -> Vec<String> {
        label::faces(&self.state.bodies[b], self.says())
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

    /// The bodies as one STEP file.
    ///
    /// # Errors
    /// The kernel's words.
    pub fn step(&self, part: &str) -> Result<String, Fault> {
        let bodies: Vec<(String, &kernel::Body)> =
            (self.state.bodies.iter().zip(&self.index.bodies))
                .map(|(b, named)| {
                    let name = if self.index.bodies.len() == 1 {
                        part.to_owned()
                    } else {
                        format!("{part} {}", named.name)
                    };
                    (name, &b.body)
                })
                .collect();
        if bodies.is_empty() {
            return Err(Fault::input("the part has no body"));
        }
        step_text(part, &bodies)
    }

    /// Each body as triangles no farther than `chord` mm from the real
    /// surface, with the body's name.
    ///
    /// # Errors
    /// The kernel's words, also when it leaves a face out.
    pub fn meshes(&self, chord: f64) -> Result<Vec<(String, MeshFile)>, Fault> {
        let all = (0..self.bodies().len()).map(|b| {
            let m = self.meshed(b, chord)?;
            Ok((m.body, m.file))
        });
        all.collect()
    }

    /// Body `b`, counted from 0, as [`Built::meshes`] gives it.
    ///
    /// # Errors
    /// The kernel's words, also when it leaves a face out.
    pub fn meshed(&self, b: usize, chord: f64) -> Result<Meshed, Fault> {
        let body = &self.state.bodies[b].body;
        let named = &self.index.bodies[b];
        let labels = self.face_labels(b);
        let cut = mesh::cut(body, chord)?;
        let short_of = (cut.short_of.as_ref())
            .map(|why| format!("{} (`{}`): {why}", self.body_label(&named.name), named.name));
        let mut file = MeshFile::default();
        let known = |n: &Name| {
            if n.exact {
                n.text.clone()
            } else {
                String::new()
            }
        };
        for (f, triangles) in cut.faces.iter().enumerate() {
            let start = file.triangles.len() as u32;
            // Corners are shared inside a face and never across one, so that a
            // sharp edge stays sharp.
            let mut placed: BTreeMap<usize, u32> = BTreeMap::new();
            for t in triangles {
                let corners = t.map(|i| {
                    *placed.entry(i).or_insert_with(|| {
                        file.positions.push(cut.points[i].map(|c| c as f32));
                        file.normals.push(cut.normals[f][&i].map(|c| c as f32));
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
        for (e, points) in cut.edges.iter().enumerate() {
            let Some(Some(entry)) = named.edges.get(e) else {
                continue;
            };
            let points = points.iter().map(|p| p.map(|c| c as f32));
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
        Ok(Meshed {
            body: named.name.clone(),
            file,
            short_of,
        })
    }
}

/// Some solids with their names as one STEP file. Its header has no date and
/// names no program but RocketWright, so the same solids give the same bytes.
///
/// # Errors
/// The kernel's words.
pub(crate) fn step_text(
    product: &str,
    bodies: &[(String, &kernel::Body)],
) -> Result<String, Fault> {
    let bodies: Vec<_> = (bodies.iter())
        .map(|(name, body)| kernel::ExportBody {
            name: name.clone(),
            body,
            color: None,
        })
        .collect();
    let header = kernel::StepHeader {
        part_number: product.to_owned(),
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

/// How many faces of each surface type `step`, a file of [`Built::step`],
/// holds: `plane`, `cylinder`, ... The file may cut a round face in two, so
/// they are counted there and not on the bodies.
pub fn step_faces(step: &str) -> BTreeMap<String, u32> {
    let mut of_entity: BTreeMap<&str, &'static str> = BTreeMap::new();
    let mut faces: Vec<&str> = Vec::new();
    for line in step.split(";\n") {
        let Some((id, what)) = line.trim().split_once('=') else {
            continue;
        };
        let what = what.trim_start();
        if let Some(face) = what.strip_prefix("ADVANCED_FACE(") {
            // `'',(#bounds),#surface,.T.)`: the surface is the last but one.
            faces.extend(face.rsplit(',').nth(1).map(str::trim));
        } else if let Some(kind) = surface_of(what) {
            of_entity.insert(id.trim(), kind);
        }
    }
    let mut out = BTreeMap::new();
    for f in faces {
        let kind = of_entity.get(f).copied().unwrap_or("other");
        *out.entry(kind.to_owned()).or_default() += 1;
    }
    out
}

/// The surface a STEP entity is, in the words of `ExportedSolid`.
fn surface_of(entity: &str) -> Option<&'static str> {
    const PLAIN: [(&str, &str); 7] = [
        ("PLANE(", "plane"),
        ("CYLINDRICAL_SURFACE(", "cylinder"),
        ("CONICAL_SURFACE(", "cone"),
        ("SPHERICAL_SURFACE(", "sphere"),
        ("TOROIDAL_SURFACE(", "torus"),
        ("SURFACE_OF_REVOLUTION(", "revolution"),
        ("SURFACE_OF_LINEAR_EXTRUSION(", "extrusion"),
    ];
    let plain = PLAIN.iter().find(|(start, _)| entity.starts_with(start));
    // A spline with weights is several entities in one pair of brackets.
    plain.map(|(_, kind)| *kind).or_else(|| {
        let spline = entity.starts_with("B_SPLINE_SURFACE")
            || (entity.starts_with('(') && entity.contains("B_SPLINE_SURFACE"));
        spline.then_some("bspline")
    })
}

/// The unit normal of a triangle, for a file that wants one.
pub fn triangle_normal(p: [V3; 3]) -> V3 {
    unit(cross(sub(p[1], p[0]), sub(p[2], p[0]))).unwrap_or([0.0; 3])
}
