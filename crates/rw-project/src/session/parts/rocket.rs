//! What there is to draw of the whole rocket (S6): every component where the
//! model puts it, its custom parts built, as the same kind of request as a
//! picture of one part ([`super::picture`]).
//!
//! A component's shape has two makers besides the CAD worker: `rw-solid`, which
//! has the cuts and the tab slots in it, and `rw-geom` for what is no solid (a
//! parachute, a mass) or for what that one cannot make.

use std::collections::BTreeMap;

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, PartView, RenderIn, RenderScheme, SceneStyle, SectionCut, View,
};
use rw_geom::{ComponentGeometry, Geometry, InstanceGeometry};
use rw_model::parts::used_by;
use rw_model::types::AppearancePreset;
use rw_model::{
    ComponentType, EvalComponent, EvalShape, EvaluatedModel, MountStatus, PartLook, PartPose,
    PartRow, PartStatus, PlacedPart,
};
use rw_part::looks::land;
use rw_part::mesh::{Edge, Face, MeshFile};
use rw_solid::{
    BuildCaps, Instances, MeshSolid, PartFormat, PartRequest, Placement, SolidErrorKind,
};

use super::picture::{Pick, Scene, Shape, Stage, cross, dot, unit};
use super::{Attempt, OnFault, Session, SharedSession, drive, err, lock, role_of, with_hint};

/// How far the polygons of a round part may be from it, mm.
pub(super) const CHORD: f64 = 0.02;
/// Segments of a turn, of every round part: tubes that touch then touch all
/// round.
const SEGMENTS: u32 = 144;
/// Faces that meet at more than this, in degrees, have an edge between them. A
/// tube of 2 mm has a facet every 25.
const CREASE: f64 = 35.0;

/// The rocket as it is to be drawn, taken from the session. Its solids are
/// made without it ([`RocketLook::picture`]).
#[derive(Debug)]
pub struct RocketLook {
    ask: RenderIn,
    size: (u32, u32),
    model: EvaluatedModel,
    pick: Pick,
    parts: BTreeMap<String, Placed>,
}

/// The rocket, ready to be drawn.
#[derive(Debug, Clone)]
pub struct RocketPicture {
    pub scene: Scene,
    pub model: EvaluatedModel,
    pub geometry: Geometry,
    /// The components in it.
    pub drawn: Vec<String>,
    /// From where to where each custom part in it is off the rocket's axis, in
    /// metres. `geometry` has a round body for one, about its own axis.
    pub reach: BTreeMap<String, [f64; 2]>,
}

/// What is known of the shape of a placed part.
#[derive(Debug)]
enum Placed {
    Built(Shape, Vec<PartLook>),
    /// Not built: its size, and why.
    Box(Box<PartRow>, String),
    Unknown(String),
}

/// [`Session::rocket_look`] on a shared session, its lock free while parts are
/// built.
pub fn rocket_look_shared(
    session: &SharedSession,
    i: &RenderIn,
    size: (u32, u32),
    ctx: &CallCtx,
) -> Result<RocketLook, ApiError> {
    drive(OnFault::LeaveIfUnavailable, role_of(ctx), |m| {
        lock(session).attempt(m, |s| s.rocket_look_once(i, size))
    })
}

impl Session {
    pub fn rocket_look(
        &mut self,
        i: &RenderIn,
        size: (u32, u32),
        ctx: &CallCtx,
    ) -> Result<RocketLook, ApiError> {
        drive(
            OnFault::LeaveIfUnavailable,
            role_of(ctx),
            |m| -> Attempt<_> { self.attempt(m, |s| s.rocket_look_once(i, size)) },
        )
    }

    fn rocket_look_once(&mut self, i: &RenderIn, size: (u32, u32)) -> Result<RocketLook, ApiError> {
        self.catch_up();
        let (mut model, _) = self.evaluated(i.config.as_deref())?;
        let things = things(&model);
        let pick = Pick::new("component", &things, &i.isolate, &i.hide, &i.clear)?;
        if !pick.drawn.contains(&true) {
            return Err(with_hint(
                err(ApiErrorCode::InvalidInput, "nothing is left to draw"),
                "leave one of the components in",
            ));
        }
        let mut parts = BTreeMap::new();
        let mut built = Vec::new();
        // All of them before any is written down: a step in between would make
        // the project another one, and this command would start again.
        for (n, (id, _)) in things.iter().enumerate() {
            let shape = model.components.iter().find(|c| c.id == *id);
            let Some(EvalShape::Part(p)) = shape.map(|c| &c.shape).filter(|_| pick.drawn[n]) else {
                continue;
            };
            let placed = self.placed_shape(p)?;
            if p.status == PartStatus::Pending && matches!(placed, Placed::Built(..)) {
                built.push(used_by(p).id());
            }
            parts.insert(id.clone(), placed);
        }
        let filed = built.iter().filter(|id| self.file_built(id)).count();
        if filed > 0 {
            // Where a part sits can follow from what it came out as.
            model = self.evaluated(i.config.as_deref())?.0;
        }
        Ok(RocketLook {
            ask: i.clone(),
            size,
            model,
            pick,
            parts,
        })
    }

    fn placed_shape(&mut self, p: &PlacedPart) -> Result<Placed, ApiError> {
        if self.document(&p.document).is_err() {
            return Ok(Placed::Unknown("there is no such part".into()));
        }
        if p.key.is_none() {
            let why = "the part has a problem that stops it from being built";
            return Ok(Placed::Unknown(why.into()));
        }
        let used = used_by(p);
        if let Some(shape) = self.shape(&used)? {
            let looks = land(self.document(&p.document)?, &shape.0.bodies, &shape.0.named).looks;
            return Ok(Placed::Built(shape, looks));
        }
        let why = self.why_no_shape(&used);
        Ok(match self.any_row(&used) {
            Some(row) => Placed::Box(Box::new(row.clone()), why),
            None => Placed::Unknown(format!("{why}, and nothing is known of its size")),
        })
    }
}

/// What can be called by name: a cut is only seen in what it cuts.
fn things(model: &EvaluatedModel) -> Vec<(String, String)> {
    (model.components.iter().filter(|c| !c.cut))
        .map(|c| (c.id.clone(), c.name.clone()))
        .collect()
}

impl RocketLook {
    /// The request for the picture, and the meshes in it.
    pub fn picture(self) -> Result<RocketPicture, ApiError> {
        let RocketLook {
            ask,
            size,
            model,
            pick,
            parts,
        } = self;
        let geometry = rw_geom::build(&model);
        let whole = match ask.view {
            View::Exploded => 1.0,
            _ => 0.0,
        };
        let explode = ask.explode.unwrap_or(whole);
        if !(0.0..=1.0).contains(&explode) {
            let e = err(ApiErrorCode::InvalidInput, "explode must be 0..1");
            return Err(e);
        }
        let moves = rw_geom::explode_dirs(&geometry);
        let mut stage = Stage::default();
        let mut drawn = Vec::new();
        for (n, c) in model.components.iter().filter(|c| !c.cut).enumerate() {
            if !pick.drawn[n] {
                continue;
            }
            let aft = moves.get(&c.id).map_or(0.0, |d| d[0] * explode);
            let shape = geometry.components.iter().find(|g| g.id == c.id);
            let copies: Vec<InstanceGeometry> = (shape.iter())
                .flat_map(|g| &g.instances)
                .map(|i| InstanceGeometry {
                    offset: [i.offset[0] + aft, i.offset[1], i.offset[2]],
                    ..*i
                })
                .collect();
            let there = match &c.shape {
                EvalShape::Part(p) => stage.placed(c, p, parts.get(&c.id), &copies, pick.style(n)),
                _ => stage.typed(&model, c, shape, &copies, aft, pick.style(n)),
            };
            if there {
                drawn.push(c.id.clone());
            }
        }
        if ask.scheme == Some(RenderScheme::Check) {
            stage.plain();
        }
        let cut = SectionCut {
            normal: [0.0, -1.0, 0.0],
            through_mm: None,
        };
        let section = (ask.section).or_else(|| (ask.view == View::Section).then_some(cut));
        let scene = stage.taken(
            seen_from(ask.view)?,
            ask.camera.as_ref(),
            section.as_ref(),
            size,
            true,
        )?;
        let scene = scene.in_light(ask.look, "the rocket");
        let reach = (parts.keys())
            .filter_map(|id| Some((id.clone(), reach(&scene, id)?)))
            .collect();
        Ok(RocketPicture {
            reach,
            scene,
            model,
            geometry,
            drawn,
        })
    }
}

/// The least and the greatest distance from the rocket's axis of what is drawn
/// under `name`, in metres.
fn reach(scene: &Scene, name: &str) -> Option<[f64; 2]> {
    let mut out: Option<[f64; 2]> = None;
    for item in scene.request.items.iter().filter(|i| i.name == name) {
        let mesh = &scene.meshes[&item.mesh];
        let end_on: Vec<[f64; 2]> = (mesh.positions.iter())
            .map(|p| item.pose.apply(p.map(f64::from)))
            .map(|[_, y, z]| [y, z])
            .collect();
        for t in &mesh.triangles {
            let t = t.map(|v| end_on[v as usize]);
            let far = t.map(|[y, z]| y.hypot(z)).into_iter().fold(0.0, f64::max);
            let [near, was] = out.unwrap_or([f64::INFINITY, 0.0]);
            out = Some([near.min(from_origin(t)), was.max(far)]);
        }
    }
    out.map(|r| r.map(|mm| mm / 1000.0))
}

/// How far a triangle is from the origin; nothing when that is inside it.
fn from_origin(t: [[f64; 2]; 3]) -> f64 {
    let mut near = f64::INFINITY;
    let mut sides = [0.0; 3];
    for k in 0..3 {
        let ([ay, az], [by, bz]) = (t[k], t[(k + 1) % 3]);
        let (dy, dz) = (by - ay, bz - az);
        sides[k] = ay * dz - az * dy;
        let along = match dy * dy + dz * dz {
            0.0 => 0.0,
            long => (-(ay * dy + az * dz) / long).clamp(0.0, 1.0),
        };
        near = near.min((ay + along * dy).hypot(az + along * dz));
    }
    let inside = sides.iter().all(|s| *s > 0.0) || sides.iter().all(|s| *s < 0.0);
    if inside { 0.0 } else { near }
}

fn seen_from(view: View) -> Result<PartView, ApiError> {
    Ok(match view {
        View::Iso | View::Exploded | View::Section => PartView::Iso,
        View::Top => PartView::Top,
        View::Side => PartView::Side,
        View::Front => PartView::Front,
        View::Rear => PartView::Rear,
        _ => {
            return Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    "a camera, a section, and what is left out or clear are for the 3D views",
                ),
                "use the view iso, top, side, front, rear, exploded or section",
            ));
        }
    })
}

impl Stage {
    /// Puts each copy of a placed part.
    fn placed(
        &mut self,
        c: &EvalComponent,
        p: &PlacedPart,
        shape: Option<&Placed>,
        copies: &[InstanceGeometry],
        style: SceneStyle,
    ) -> bool {
        let id = &c.id;
        if p.mount
            .as_ref()
            .is_some_and(|m| m.status != MountStatus::Current)
        {
            self.notes.push(format!(
                "`{id}` is not where its mount puts it: what it sits on is not known"
            ));
        }
        // A part with no row yet has its own fore end from its shape.
        let pose = |fore: f64| match (p.mounted(), &p.solid) {
            (Some(pose), _) => *pose,
            (None, Some(_)) => p.pose(c.x_fore),
            (None, None) => PartPose::moved([c.x_fore - fore, 0.0, 0.0]),
        };
        match shape {
            Some(Placed::Built((built, files), looks)) => {
                let own = (files.iter().flat_map(|f| &f.positions)).map(|v| f64::from(v[0]));
                let pose = pose(own.fold(f64::INFINITY, f64::min) / 1000.0);
                for copy in copies {
                    for (b, file) in built.bodies.iter().zip(files) {
                        let own = c.appearance.as_ref();
                        self.body(id, file, (own, looks, &b.name), at(&pose, copy), style);
                    }
                }
                true
            }
            Some(Placed::Box(row, why)) => {
                (self.notes).push(format!("a marked box is drawn for `{id}`: {why}"));
                for copy in copies {
                    self.stand_in(id, row, at(&pose(row.min[0]), copy));
                }
                true
            }
            Some(Placed::Unknown(why)) => {
                self.notes.push(format!("`{id}` is not drawn: {why}"));
                false
            }
            None => false,
        }
    }

    /// Puts any other component.
    fn typed(
        &mut self,
        model: &EvaluatedModel,
        c: &EvalComponent,
        shape: Option<&ComponentGeometry>,
        copies: &[InstanceGeometry],
        aft: f64,
        style: SceneStyle,
    ) -> bool {
        let mut own = c.appearance.clone().unwrap_or_default();
        let kind = c.shape.component_type();
        own.preset.get_or_insert(usual(kind));
        let look = rw_model::components::appearance::resolve(Some(&own));
        match solids(model, c) {
            Ok(made) => {
                let there = [1000.0 * aft, 0.0, 0.0];
                for (mesh, name) in &made {
                    let pose = rw_api::ScenePose {
                        at: there,
                        ..rw_api::ScenePose::HERE
                    };
                    self.put(name, mesh, pose, look, style);
                }
                return !made.is_empty();
            }
            Err(None) => {}
            Err(Some(why)) => (self.notes).push(format!(
                "`{}` is drawn without its cuts and slots: {why}",
                c.id
            )),
        }
        let Some(mesh) = shape.and_then(|g| simple(g, &c.id)) else {
            return false;
        };
        for copy in copies {
            let pose = at(&PartPose::moved([0.0; 3]), copy);
            self.put(&c.id, &mesh, pose, look, style);
        }
        true
    }
}

/// The look of a component that has none of its own, by what it is. The app
/// has the same table (`defaultPreset`).
fn usual(kind: ComponentType) -> AppearancePreset {
    use ComponentType as T;
    match kind {
        T::Parachute | T::Streamer => AppearancePreset::NylonOrange,
        T::MassComponent => AppearancePreset::PcbGreen,
        T::InnerTube | T::EngineBlock | T::Tank => AppearancePreset::AluminiumBrushed,
        T::CenteringRing | T::Bulkhead | T::Coupler | T::ShockCord => {
            AppearancePreset::CompositeGray
        }
        T::LaunchLug | T::RailButton => AppearancePreset::BlackGloss,
        _ => AppearancePreset::CompositeWhite,
    }
}

/// `pose`, then the component's own roll and its place in the pattern; mm.
pub(super) fn at(pose: &PartPose, copy: &InstanceGeometry) -> rw_api::ScenePose {
    let turned = |v: [f64; 3]| rw_geom::frames::roll_about_x(v, copy.roll);
    let t = pose.turn;
    let columns = [0, 1, 2].map(|k| turned([t[0][k], t[1][k], t[2][k]]));
    let moved = turned(pose.at);
    rw_api::ScenePose {
        turn: [0, 1, 2].map(|i| [0, 1, 2].map(|k| columns[k][i] + 0.0)),
        at: [0, 1, 2].map(|i| 1000.0 * (moved[i] + copy.offset[i]) + 0.0),
    }
}

/// The solids an export of `c` would write, every copy in its place. `None`
/// for a kind that has none, and why when it should have had.
fn solids(
    model: &EvaluatedModel,
    c: &EvalComponent,
) -> Result<Vec<(MeshFile, String)>, Option<String>> {
    if !rw_solid::produce::exportable(c.shape.component_type()) {
        return Err(None);
    }
    let request = PartRequest {
        components: vec![c.id.clone()],
        instances: Instances::All,
        placement: Some(Placement::Design),
        tolerance: Some(CHORD / 1000.0),
        format: PartFormat::Stl,
        ..PartRequest::default()
    };
    let plan = rw_solid::plan(model, &request, BuildCaps { step: false }).map_err(|e| {
        let none = e.kind == SolidErrorKind::NotExportable && !e.in_cut();
        (!none).then_some(e.message)
    })?;
    let mut out = Vec::new();
    for solid in &plan.solids {
        let mesh = crate::export_parts::guarded(solid, || {
            rw_solid::mesh::evaluate(&solid.placed(), &options())
        });
        let mesh = mesh.map_err(|e| Some(e.message))?;
        out.push((creased(&mesh, &c.id), c.id.clone()));
    }
    Ok(out)
}

/// How finely a component is meshed to be looked at.
pub(super) fn options() -> rw_solid::MeshOptions {
    rw_solid::MeshOptions {
        tolerance_mm: CHORD,
        segments: SEGMENTS,
    }
}

/// What `rw-geom` draws of one copy.
fn simple(g: &ComponentGeometry, id: &str) -> Option<MeshFile> {
    let m = rw_geom::glb::component_mesh(g, SEGMENTS);
    (!m.indices.is_empty()).then(|| MeshFile {
        positions: m.positions.iter().map(|p| p.map(|x| x * 1000.0)).collect(),
        normals: m.normals,
        triangles: m.indices.as_chunks::<3>().0.to_vec(),
        faces: vec![one_face(m.indices.len() / 3, id)],
        ..MeshFile::default()
    })
}

fn one_face(triangles: usize, name: &str) -> Face {
    Face {
        triangles: 0..triangles as u32,
        name: name.to_owned(),
        label: String::new(),
    }
}

/// A solid of flat triangles with the normals of the shape it stands for: one
/// over what is round, and an edge where two sides meet.
fn creased(m: &MeshSolid, name: &str) -> MeshFile {
    let mut out = creased_stretches(m);
    out.faces = vec![one_face(out.triangles.len(), name)];
    out
}

/// The same with a face, that has no name yet, for each stretch of triangles no
/// edge crosses.
pub(super) fn creased_stretches(m: &MeshSolid) -> MeshFile {
    let sharp = CREASE.to_radians().cos();
    // Twice the area, along the normal: a sliver says little of the direction.
    let flat: Vec<[f64; 3]> = (m.triangles.iter())
        .map(|t| {
            let [a, b, c] = t.map(|v| m.positions[v as usize]);
            let side = |p: [f64; 3]| [0, 1, 2].map(|i| p[i] - a[i]);
            cross(side(b), side(c))
        })
        .collect();
    let mut round: Vec<Vec<u32>> = vec![Vec::new(); m.positions.len()];
    for (n, t) in m.triangles.iter().enumerate() {
        for v in t {
            round[*v as usize].push(n as u32);
        }
    }
    let ways: Vec<Option<[f64; 3]>> = flat.iter().map(|n| unit(*n)).collect();
    let smooth = |a: usize, b: usize| match (ways[a], ways[b]) {
        (Some(x), Some(y)) => dot(x, y) > sharp,
        _ => true,
    };
    let mut out = MeshFile::default();
    let mut edges: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    // Which stretch each triangle is of: the first of its triangles, by way of
    // others of it.
    let mut of: Vec<usize> = (0..m.triangles.len()).collect();
    for (n, t) in m.triangles.iter().enumerate() {
        let first = out.positions.len() as u32;
        for v in t {
            let near = round[*v as usize].iter().map(|k| *k as usize);
            let sum = near
                .filter(|k| smooth(n, *k))
                .fold([0.0; 3], |s, k| [0, 1, 2].map(|i| s[i] + flat[k][i]));
            let normal = unit(sum).or(ways[n]).unwrap_or([0.0, 0.0, 1.0]);
            out.positions
                .push(m.positions[*v as usize].map(|x| x as f32));
            out.normals.push(normal.map(|x| x as f32));
        }
        out.triangles.push([first, first + 1, first + 2]);
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let Some(other) = edges.insert((a.min(b), a.max(b)), n) else {
                continue;
            };
            if smooth(n, other) {
                let (a, b) = (first_of(&mut of, n), first_of(&mut of, other));
                of[a.max(b)] = a.min(b);
            } else {
                let ends = [a, b].map(|v| m.positions[v as usize].map(|x| x as f32));
                out.edges.push(Edge {
                    points: ends.to_vec(),
                    name: String::new(),
                });
            }
        }
    }
    let mut stretches: BTreeMap<usize, Vec<[u32; 3]>> = BTreeMap::new();
    for (n, t) in out.triangles.iter().enumerate() {
        stretches.entry(first_of(&mut of, n)).or_default().push(*t);
    }
    out.triangles.clear();
    for t in stretches.into_values() {
        let from = out.triangles.len() as u32;
        out.triangles.extend(t);
        out.faces.push(Face {
            triangles: from..out.triangles.len() as u32,
            name: String::new(),
            label: String::new(),
        });
    }
    out
}

pub(super) fn first_of(of: &mut [usize], mut n: usize) -> usize {
    while of[n] != n {
        of[n] = of[of[n]];
        n = of[n];
    }
    n
}
