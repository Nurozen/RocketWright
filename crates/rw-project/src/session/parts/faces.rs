//! `component_faces`: the faces of one of the rocket's own components, for the
//! window that lets a person pick one.
//!
//! The CAD worker says what each face is called and where it is; it sends no
//! mesh of a component. The mesh is the one `rw-solid` makes for a picture or an
//! export, of the same shape. A stretch of it that no edge crosses is the face
//! the worker has a point on there, if it is one face and as large. Where that
//! is not so (two rounds that run smoothly into each other), the triangles have
//! no name, and the face says that it is not drawn.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, ComponentFace, ComponentFacesIn, ComponentFacesOut,
    PartFrameOut, PartMesh,
};
use rw_model::parts::{LockedFace, Rocket};
use rw_model::{EvalShape, EvaluatedModel};
use rw_part::document::RefKind;
use rw_part::mesh::{Face, MeshFile};
use rw_part::worker::{BodyMesh, BuildShape, Call, Motion, Output, ShapeBuilt};

use super::rocket::{CHORD, creased_stretches, first_of, options};
use super::settle::{asked, component_shape, in_si};
use super::shapes::{self, Taken};
use super::solids::apply;
use super::{
    Attempt, OnFault, PartCache, Session, SharedSession, Task, drive, err, lock, role_of, with_hint,
};
use crate::export_parts::six;

/// How far a point of the worker's may be from the polygons that stand for the
/// face it is on, mm.
const NEAR: f64 = 4.0 * CHORD;
/// How much of its area the polygons of a face may lack.
const AREA: f64 = 0.03;
/// How far a corner of a flat may be out of its plane, mm.
const FLAT: f64 = 1e-3;

/// All that is needed of the session: the rest is done without its lock.
pub struct FacesLook {
    component: String,
    model: EvaluatedModel,
    built: Arc<Output>,
    /// From the axes the worker was asked in to the rocket's.
    axes: Motion,
    /// Names the component's solid, for a row of its faces.
    solid: Option<String>,
    pin: String,
    cache: Arc<PartCache>,
}

/// `component_faces` on a shared session. The lock is free while the worker
/// builds the component and while its mesh is made.
pub fn component_faces_shared(
    session: &SharedSession,
    i: &ComponentFacesIn,
    ctx: &CallCtx,
) -> Result<ComponentFacesOut, ApiError> {
    let look = drive(OnFault::Refuse, role_of(ctx), |m| -> Attempt<_> {
        lock(session).attempt(m, |s| {
            s.catch_up();
            s.faces_look(i)
        })
    })?;
    look.told()
}

impl Session {
    pub(crate) fn component_faces(
        &mut self,
        i: &ComponentFacesIn,
    ) -> Result<ComponentFacesOut, ApiError> {
        self.faces_look(i)?.told()
    }

    fn faces_look(&mut self, i: &ComponentFacesIn) -> Result<FacesLook, ApiError> {
        let (built, axes) = self.component_built(&i.component)?;
        let rocket = Rocket::new(self.library.eval_sources(self.store.sources()), &self.model);
        Ok(FacesLook {
            solid: rocket.solid_key(&i.component),
            pin: self.cad.kernel_pin().to_owned(),
            component: i.component.clone(),
            model: self.model.clone(),
            built,
            axes,
            cache: self.parts.cache.clone(),
        })
    }

    /// The component `id` as the worker builds it by itself, and the way from the
    /// axes it was asked in to the rocket's.
    pub(super) fn component_built(&mut self, id: &str) -> Result<(Arc<Output>, Motion), ApiError> {
        let Some(c) = self.model.components.iter().find(|c| c.id == id) else {
            return Err(err(
                ApiErrorCode::NotFound,
                format!("the rocket has no component `{id}`"),
            ));
        };
        if let EvalShape::Part(p) = &c.shape {
            return Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    format!("`{id}` is the custom part `{}`", p.document),
                ),
                "part_get has its frames and meshes, and part_names its faces",
            ));
        }
        let rocket = Rocket::new(self.library.eval_sources(self.store.sources()), &self.model);
        let nothing = || {
            err(
                ApiErrorCode::InvalidInput,
                format!("`{id}` has no solid, so it has no faces"),
            )
        };
        let axes = rocket.axes_of(id).ok_or_else(nothing)?;
        let shape = component_shape(self.store.lock(), &rocket, id).ok_or_else(nothing)?;
        let ask = BuildShape { shape };
        let key = asked(&ask, self.cad.kernel_pin());
        let held = (self.at_hand()).tell(&key, || Call::BuildShape(Box::new(ask.clone())));
        match held {
            Ok(Some(built)) => Ok((built, shapes::motion(&axes))),
            Ok(None) => {
                let call = Box::new(Call::BuildShape(Box::new(ask)));
                Err(self.leave(format!("faces {key}"), Task::Tell { key, call }))
            }
            // It said why it cannot build this.
            Err(e) => Err(err(ApiErrorCode::InvalidInput, e.message)),
        }
    }
}

impl FacesLook {
    fn told(self) -> Result<ComponentFacesOut, ApiError> {
        let Output::ShapeBuilt(built) = &*self.built else {
            return Err(err(
                ApiErrorCode::Internal,
                "the worker answered a component with something else",
            ));
        };
        let mut faces = faces(built, &self.axes);
        let measured = self.measured(built, &faces);
        let made = catch_unwind(AssertUnwindSafe(|| self.mesh(&mut faces)));
        let made = made.unwrap_or_else(|_| Err("the geometry kernel stopped unexpectedly".into()));
        let (mesh, note) = match made {
            Ok(m) => (Some(m), None),
            Err(why) => {
                for f in &mut faces {
                    f.drawn = false;
                }
                (None, Some(format!("there is no mesh to pick on: {why}")))
            }
        };
        Ok(ComponentFacesOut {
            component: self.component,
            faces,
            mesh,
            measured,
            note,
        })
    }

    /// The rows the lock would have of these faces.
    fn measured(&self, built: &ShapeBuilt, faces: &[ComponentFace]) -> Vec<LockedFace> {
        let Some(key) = &self.solid else {
            return Vec::new();
        };
        let told = |name: &str| (faces.iter()).any(|f| f.name == name && f.frame.is_some());
        (built.frames.iter())
            .filter(|f| told(&f.face))
            .map(|f| LockedFace {
                component: self.component.clone(),
                face: f.face.clone(),
                key: key.clone(),
                pin: self.pin.clone(),
                frame: in_si(&f.frame),
            })
            .collect()
    }

    /// The mesh of every copy, its stretches named after `faces`, in the store
    /// the window reads meshes from.
    fn mesh(&self, faces: &mut [ComponentFace]) -> Result<PartMesh, String> {
        let trees = shapes::placed(&self.model, &self.component, Taken::Cuts)
            .map_err(|e| e.message.clone())?;
        let mut whole = MeshFile::default();
        for tree in &trees {
            let solid = rw_solid::mesh::evaluate(tree, &options()).map_err(|e| e.message)?;
            join(&mut whole, creased_stretches(&solid));
        }
        name(&mut whole, faces);
        let bytes = whole.encode().map_err(|e| e.to_string())?;
        let mesh = BodyMesh {
            body: self.component.clone(),
            key: blake3::hash(&bytes).to_hex().to_string(),
            bytes: bytes.len() as u64,
        };
        (self.cache.meshes)
            .put(std::slice::from_ref(&mesh), &bytes)
            .map_err(|e| e.message)?;
        if !self.cache.meshes.has(&mesh.key) {
            return Err("it could not be written to the project's cache".into());
        }
        Ok(PartMesh {
            body: mesh.body,
            key: mesh.key,
            bytes: mesh.bytes,
        })
    }
}

/// The worker's faces in the rocket's axes.
fn faces(built: &ShapeBuilt, axes: &Motion) -> Vec<ComponentFace> {
    let point = |p: [f64; 3]| apply(axes, p).map(six);
    let way = |v: [f64; 3]| {
        axes.map(|r| {
            let x = r[0] * v[0] + r[1] * v[1] + r[2] * v[2];
            (x * 1e9).round() / 1e9 + 0.0
        })
    };
    let frames: BTreeMap<&str, _> = (built.frames.iter())
        .map(|f| (f.face.as_str(), &f.frame))
        .collect();
    (built.named.iter())
        .filter(|n| n.kind == RefKind::Face)
        .map(|n| ComponentFace {
            name: n.name.clone(),
            label: n.label.clone(),
            exact: n.exact,
            shape: n.shape.clone(),
            area_mm2: n.size,
            at_mm: n.at.map(point),
            frame: (frames.get(n.name.as_str()).filter(|_| n.exact)).map(|f| PartFrameOut {
                origin_mm: point(f.origin),
                x: way(f.x),
                z: way(f.z),
            }),
            drawn: false,
        })
        .collect()
}

fn join(to: &mut MeshFile, more: MeshFile) {
    let (points, triangles) = (to.positions.len() as u32, to.triangles.len() as u32);
    to.positions.extend(more.positions);
    to.normals.extend(more.normals);
    (to.triangles).extend(more.triangles.iter().map(|t| t.map(|v| v + points)));
    to.edges.extend(more.edges);
    to.faces.extend(more.faces.into_iter().map(|f| Face {
        triangles: f.triangles.start + triangles..f.triangles.end + triangles,
        ..f
    }));
}

/// Gives each stretch of `mesh` the name of the one face that has a point on it
/// and is as large. A flat that runs smoothly into a round, as the side of a fin
/// does into its edges, is taken out of its stretch first.
fn name(mesh: &mut MeshFile, faces: &mut [ComponentFace]) {
    let mut on = points_on(mesh, faces);
    let shared = on.iter().filter(|on| on.len() > 1).flatten();
    let flats: Vec<_> = (shared.copied())
        .filter(|(n, _)| faces[*n].shape.as_deref() == Some("plane"))
        .collect();
    if !flats.is_empty() {
        part_flats(mesh, &flats);
        on = points_on(mesh, faces);
    }
    let areas: Vec<f64> = (mesh.faces.iter())
        .map(|s| {
            let all = s.triangles.clone();
            all.map(|t| 0.5 * size(normal(corners(mesh, t)))).sum()
        })
        .collect();
    for ((s, on), area) in mesh.faces.iter_mut().zip(on).zip(areas) {
        let [(n, _)] = on[..] else { continue };
        let f = &mut faces[n];
        if !f.area_mm2.is_some_and(|a| (area - a).abs() <= AREA * a) {
            continue;
        }
        f.drawn = true;
        s.label = f.label.clone();
        // A name in a mesh is one a reference may use.
        if f.exact {
            s.name = f.name.clone();
        }
    }
}

/// For each stretch, the faces with their point on it, and on which triangle.
fn points_on(mesh: &MeshFile, faces: &[ComponentFace]) -> Vec<Vec<(usize, u32)>> {
    let mut on = vec![Vec::new(); mesh.faces.len()];
    for (n, f) in faces.iter().enumerate() {
        let Some(at) = f.at_mm else { continue };
        let nearest = (mesh.faces.iter().enumerate())
            .flat_map(|(k, s)| s.triangles.clone().map(move |t| (k, t)))
            .map(|(k, t)| (k, t, away(at, corners(mesh, t))))
            .min_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((k, t, far)) = nearest
            && far <= NEAR
        {
            on[k].push((n, t));
        }
    }
    on
}

/// Makes a stretch of its own of what is in the plane of each triangle of
/// `flats`, and of each piece of what is left.
fn part_flats(mesh: &mut MeshFile, flats: &[(usize, u32)]) {
    let planes: Vec<_> = (flats.iter())
        .map(|(_, t)| {
            let c = corners(mesh, *t);
            let n = normal(c);
            let long = size(n);
            (c[0], n.map(|x| x / long))
        })
        .collect();
    let old = std::mem::take(&mut mesh.faces);
    let mut triangles = Vec::with_capacity(mesh.triangles.len());
    for s in old {
        let of_it: Vec<usize> = (flats.iter().enumerate())
            .filter(|(_, (_, t))| s.triangles.contains(t))
            .map(|(k, _)| k)
            .collect();
        // Which plane each triangle is in, and the triangles beside it.
        let plane = |t: u32| {
            let c = corners(mesh, t);
            (of_it.iter().copied()).find(|k| {
                let (at, n) = planes[*k];
                dot(normal(c), n) > 0.0 && c.iter().all(|p| dot(sub(*p, at), n).abs() <= FLAT)
            })
        };
        let mut pieces: BTreeMap<usize, Vec<[u32; 3]>> = BTreeMap::new();
        if of_it.is_empty() {
            pieces.insert(0, mesh.triangles[range(&s)].to_vec());
        } else {
            let all: Vec<u32> = s.triangles.clone().collect();
            let planes: Vec<_> = all.iter().map(|t| plane(*t)).collect();
            let mut of: Vec<usize> = (0..all.len()).collect();
            let mut sides = BTreeMap::new();
            for (k, t) in all.iter().enumerate() {
                // The points of a mesh are written once for each triangle.
                let at = mesh.triangles[*t as usize]
                    .map(|v| mesh.positions[v as usize].map(|x| (x + 0.0).to_bits()));
                for (a, b) in [(at[0], at[1]), (at[1], at[2]), (at[2], at[0])] {
                    let Some(other) = sides.insert((a.min(b), a.max(b)), k) else {
                        continue;
                    };
                    if planes[k] == planes[other] {
                        let (a, b) = (first_of(&mut of, k), first_of(&mut of, other));
                        of[a.max(b)] = a.min(b);
                    }
                }
            }
            for (k, t) in all.iter().enumerate() {
                let piece = pieces.entry(first_of(&mut of, k)).or_default();
                piece.push(mesh.triangles[*t as usize]);
            }
        }
        for piece in pieces.into_values() {
            let from = triangles.len() as u32;
            triangles.extend(piece);
            mesh.faces.push(Face {
                triangles: from..triangles.len() as u32,
                name: String::new(),
                label: String::new(),
            });
        }
    }
    mesh.triangles = triangles;
}

fn range(f: &Face) -> std::ops::Range<usize> {
    f.triangles.start as usize..f.triangles.end as usize
}

fn corners(mesh: &MeshFile, t: u32) -> [[f64; 3]; 3] {
    mesh.triangles[t as usize].map(|v| mesh.positions[v as usize].map(f64::from))
}

/// Twice the area of a triangle, along its normal.
fn normal([a, b, c]: [[f64; 3]; 3]) -> [f64; 3] {
    cross(sub(b, a), sub(c, a))
}

/// How far `p` is from a triangle.
fn away(p: [f64; 3], [a, b, c]: [[f64; 3]; 3]) -> f64 {
    let edge = |a: [f64; 3], b: [f64; 3]| {
        let d = sub(b, a);
        let long = dot(d, d);
        let t = match long > 0.0 {
            true => (dot(sub(p, a), d) / long).clamp(0.0, 1.0),
            false => 0.0,
        };
        size(sub(p, [0, 1, 2].map(|k| a[k] + t * d[k])))
    };
    let n = normal([a, b, c]);
    let long = size(n);
    let inside = [(a, b), (b, c), (c, a)]
        .iter()
        .all(|(a, b)| dot(cross(sub(*b, *a), sub(p, *a)), n) >= 0.0);
    match long > 0.0 && inside {
        true => (dot(sub(p, a), n) / long).abs(),
        false => edge(a, b).min(edge(b, c)).min(edge(c, a)),
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|k| a[k] - b[k])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn size(v: [f64; 3]) -> f64 {
    dot(v, v).sqrt()
}
