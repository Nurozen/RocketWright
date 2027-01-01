//! What there is to draw of a custom part, as a request that stands by itself
//! (S6, C9): meshes by their keys, where each one is, how it looks, and where
//! the picture is taken from. The part need not be in the rocket. Nobody's
//! window has a hand in it.
//!
//! A part whose shape is not at hand is built for the picture like for any
//! other question ([`super::ask`]). With no worker, or for one the kernel gave
//! up on, a marked box stands in for it, and the notes say so.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, PartRenderIn, PartView, PictureFrom, PictureLook, SceneCamera,
    SceneItem, ScenePaper, ScenePlane, ScenePose, SceneRequest, SceneStyle, SectionCut,
};
use rw_model::components::appearance::{self, Pbr};
use rw_model::parts::PartUse;
use rw_model::types::Appearance;
use rw_model::{PartLook, PartRow, SchemaTag};
use rw_part::looks::land;
use rw_part::mesh::{Edge, Face, MeshFile};
use rw_part::worker::PartBuilt;

use super::ask::GaveUp;
use super::{Attempt, OnFault, Session, SharedSession, drive, err, lock, role_of, with_hint};

/// Room round what is drawn.
const MARGIN: f64 = 1.08;
/// Pixels, when the caller gives none.
const SIZE: (u32, u32) = (1200, 800);
const LARGEST: u32 = 4096;
/// The smallest and the largest height of a picture there is a use for, mm.
const HEIGHT: std::ops::RangeInclusive<f64> = 1e-3..=1e6;

/// A request and the meshes it names.
#[derive(Debug, Clone)]
pub struct Scene {
    pub request: SceneRequest,
    pub meshes: BTreeMap<String, MeshFile>,
    /// What in it is not as the project is, and why.
    pub notes: Vec<String>,
}

/// A custom part, ready to be drawn.
#[derive(Debug, Clone)]
pub struct PartPicture {
    pub scene: Scene,
    pub part: String,
    pub revision: String,
    /// The labels of the bodies in it, or their names.
    pub bodies: Vec<String>,
}

/// The bodies of a built part and the mesh of each.
pub(super) type Shape = (Arc<PartBuilt>, Vec<MeshFile>);

/// [`Session::part_picture`] on a shared session, its lock free while the part
/// is built.
pub fn part_picture_shared(
    session: &SharedSession,
    i: &PartRenderIn,
    ctx: &CallCtx,
) -> Result<PartPicture, ApiError> {
    drive(OnFault::LeaveIfUnavailable, role_of(ctx), |m| {
        lock(session).attempt(m, |s| s.part_picture_once(i))
    })
}

impl Session {
    pub fn part_picture(
        &mut self,
        i: &PartRenderIn,
        ctx: &CallCtx,
    ) -> Result<PartPicture, ApiError> {
        drive(
            OnFault::LeaveIfUnavailable,
            role_of(ctx),
            |m| -> Attempt<_> { self.attempt(m, |s| s.part_picture_once(i)) },
        )
    }

    fn part_picture_once(&mut self, i: &PartRenderIn) -> Result<PartPicture, ApiError> {
        self.catch_up();
        let id = i.part.as_str();
        let size = size(i.width, i.height)?;
        let used = PartUse::plain(id);
        let shape = self.shape(&used)?;
        if shape.is_some() {
            self.file_built(id);
        }
        let mut stage = Stage::default();
        let mut bodies = Vec::new();
        match &shape {
            Some((built, files)) => {
                let looks = land(self.document(id)?, &built.bodies, &built.named).looks;
                let names: Vec<(String, String)> = (built.bodies.iter())
                    .map(|b| (b.name.clone(), b.label.clone()))
                    .collect();
                let pick = Pick::new("body", &names, &i.isolate, &i.hide, &i.clear)?;
                for (n, (b, file)) in built.bodies.iter().zip(files).enumerate() {
                    if !pick.drawn[n] {
                        continue;
                    }
                    let style = pick.style(n);
                    stage.body(
                        &b.name,
                        file,
                        (None, &looks, &b.name),
                        ScenePose::HERE,
                        style,
                    );
                    bodies.push(match b.label.as_str() {
                        "" => b.name.clone(),
                        l => l.to_owned(),
                    });
                }
                if bodies.is_empty() {
                    return Err(with_hint(
                        err(ApiErrorCode::InvalidInput, "nothing is left to draw"),
                        "part_get lists the bodies; leave one of them in",
                    ));
                }
            }
            None => {
                let why = self.why_no_shape(&used);
                let Some(row) = self.any_row(&used) else {
                    return Err(with_hint(
                        err(
                            ApiErrorCode::CadUnavailable,
                            format!(
                                "`{id}` cannot be drawn: {why}, and nothing is known of its size"
                            ),
                        ),
                        "`rw cad doctor` says whether there is a CAD worker",
                    ));
                };
                stage.stand_in(id, row, ScenePose::HERE);
                (stage.notes).push(format!("a marked box is drawn for `{id}`: {why}"));
            }
        }
        let scene = stage.taken(
            i.view.unwrap_or_default(),
            i.camera.as_ref(),
            i.section.as_ref(),
            size,
            false,
        )?;
        let scene = scene.in_light(i.look, "it");
        Ok(PartPicture {
            scene,
            part: id.to_owned(),
            revision: self.part_revision(id).unwrap_or_default(),
            bodies,
        })
    }

    /// What `used` came out as, with its meshes, built if it has to be. `None`
    /// when it cannot be had.
    pub(super) fn shape(&mut self, used: &PartUse) -> Result<Option<Shape>, ApiError> {
        let doc = self.document(&used.document)?.clone();
        for _ in 0..2 {
            let looked = self.look_at(used, &doc, GaveUp::IsAnAnswer, true)?;
            let Some(built) = looked.built else {
                return Ok(None);
            };
            let files: Option<Vec<MeshFile>> = (built.bodies.iter())
                .map(|b| {
                    let m = built.meshes.iter().find(|m| m.body == b.name)?;
                    MeshFile::decode(&self.parts.cache.meshes.read(&m.key)?).ok()
                })
                .collect();
            if let Some(f) = files {
                return Ok(Some((built, f)));
            }
            // One was found damaged as it was read, and is gone: now it is asked
            // for.
        }
        Ok(None)
    }

    /// Why [`Session::shape`] had nothing.
    pub(super) fn why_no_shape(&self, used: &PartUse) -> String {
        let (part, _) = self.rocket().part(self.store.lock(), used);
        let pin = self.cad.kernel_pin();
        let fault = part
            .key
            .and_then(|k| (self.parts.cache).fault(&rw_model::parts::build_key(&k, pin)));
        fault.map_or_else(
            || "it is not built, and no CAD worker is there to build it".to_owned(),
            |f| format!("the CAD worker gave up on it ({f})"),
        )
    }

    /// The row of `used`, or another of the same document when it has none:
    /// near enough for a box that says it is one.
    pub(super) fn any_row(&self, used: &PartUse) -> Option<&PartRow> {
        let lock = self.store.lock();
        let rows = &lock.parts.get(&used.document)?.rows;
        let key = self.rocket().part(lock, used).0.key;
        (rows.iter().find(|r| Some(&r.key) == key.as_ref())).or(rows.first())
    }
}

/// Which of the things that can be drawn are, and how.
#[derive(Debug)]
pub(super) struct Pick {
    pub drawn: Vec<bool>,
    clear: Vec<bool>,
}

impl Pick {
    /// `things` are names and labels; either can be used to call one.
    pub(super) fn new(
        what: &str,
        things: &[(String, String)],
        isolate: &[String],
        hide: &[String],
        clear: &[String],
    ) -> Result<Pick, ApiError> {
        let find = |asked: &[String]| -> Result<Vec<bool>, ApiError> {
            let mut hit = vec![false; things.len()];
            for a in asked {
                let by_name = things.iter().position(|t| t.0 == *a);
                let named: Vec<usize> = match by_name {
                    Some(n) => vec![n],
                    None => (0..things.len())
                        .filter(|n| things[*n].1.eq_ignore_ascii_case(a))
                        .collect(),
                };
                if named.is_empty() {
                    let known: Vec<String> = (things.iter())
                        .map(|(n, l)| match l.is_empty() || l == n {
                            true => format!("`{n}`"),
                            false => format!("`{n}` ({l})"),
                        })
                        .collect();
                    return Err(with_hint(
                        err(
                            ApiErrorCode::NotFound,
                            format!("there is no {what} `{a}` to draw"),
                        ),
                        format!("there are {}", known.join(", ")),
                    ));
                }
                for n in named {
                    hit[n] = true;
                }
            }
            Ok(hit)
        };
        let (only, not, clear) = (find(isolate)?, find(hide)?, find(clear)?);
        let drawn = (0..things.len())
            .map(|n| (isolate.is_empty() || only[n]) && !not[n])
            .collect();
        Ok(Pick { drawn, clear })
    }

    pub(super) fn style(&self, n: usize) -> SceneStyle {
        match self.clear[n] {
            true => SceneStyle::Clear,
            false => SceneStyle::Solid,
        }
    }
}

/// The picture's size in pixels; one side alone keeps the usual shape.
pub(super) fn size(width: Option<u32>, height: Option<u32>) -> Result<(u32, u32), ApiError> {
    for (what, v) in [("width", width), ("height", height)] {
        if v.is_some_and(|v| v == 0 || v > LARGEST) {
            return Err(err(
                ApiErrorCode::InvalidInput,
                format!("{what} is 1 to {LARGEST} px"),
            ));
        }
    }
    let of = |v: u32, num: u32, den: u32| (v * num / den).clamp(1, LARGEST);
    Ok(match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, of(w, SIZE.1, SIZE.0)),
        (None, Some(h)) => (of(h, SIZE.0, SIZE.1), h),
        (None, None) => SIZE,
    })
}

/// What has been put before the camera.
#[derive(Default)]
pub(super) struct Stage {
    items: Vec<SceneItem>,
    meshes: BTreeMap<String, MeshFile>,
    pub notes: Vec<String>,
}

impl Stage {
    /// Puts `mesh` at `pose`; gives its key.
    pub(super) fn put(
        &mut self,
        name: &str,
        mesh: &MeshFile,
        pose: ScenePose,
        look: Pbr,
        style: SceneStyle,
    ) -> &mut SceneItem {
        let key = match mesh.encode() {
            Ok(bytes) => blake3::hash(&bytes).to_hex().to_string(),
            // Only a mesh made here could break the rules; it is then drawn
            // as it is, and called by what it is of.
            Err(_) => format!("unnamed {name}"),
        };
        self.meshes
            .entry(key.clone())
            .or_insert_with(|| mesh.clone());
        self.items.push(SceneItem {
            name: name.to_owned(),
            mesh: key,
            pose,
            look,
            faces: BTreeMap::new(),
            marked: BTreeSet::new(),
            style,
        });
        let last = self.items.len() - 1;
        &mut self.items[last]
    }

    /// Puts the body `body` of a custom part: the component's own look, what
    /// the part says of its bodies and faces, and the body's name.
    pub(super) fn body(
        &mut self,
        name: &str,
        mesh: &MeshFile,
        (own, looks, body): (Option<&Appearance>, &[PartLook], &str),
        pose: ScenePose,
        style: SceneStyle,
    ) {
        let whole = appearance::face(own, looks, body, "");
        let faces = (mesh.faces.iter())
            .map(|f| (&f.name, appearance::face(own, looks, body, &f.name)))
            .filter(|(_, l)| *l != whole)
            .map(|(n, l)| (n.clone(), l))
            .collect();
        self.put(name, mesh, pose, whole, style).faces = faces;
    }

    /// Everything in one plain color, to see the shapes.
    pub(super) fn plain(&mut self) {
        for item in &mut self.items {
            item.look = Pbr {
                color: [0xb8, 0xbd, 0xc4],
                ..appearance::resolve(None)
            };
            item.faces.clear();
        }
    }

    /// Puts a box where a part should be.
    pub(super) fn stand_in(&mut self, name: &str, row: &PartRow, pose: ScenePose) {
        let mm = |v: [f64; 3]| v.map(|x| x * 1000.0);
        let look = appearance::resolve(None);
        self.put(
            name,
            &boxed(mm(row.min), mm(row.max)),
            pose,
            look,
            SceneStyle::StandIn,
        );
    }

    /// The request for a picture of all that. A section the caller gives no
    /// point for goes through its middle; `on_axis` keeps that point on the
    /// axis of the rocket.
    pub(super) fn taken(
        self,
        view: PartView,
        camera: Option<&PictureFrom>,
        section: Option<&SectionCut>,
        (width, height): (u32, u32),
        on_axis: bool,
    ) -> Result<Scene, ApiError> {
        let given = camera.cloned().unwrap_or_default();
        let (from, up) = axes(view, &given)?;
        let right = cross(up, from);
        let sides = [right, up, from];
        // The extent along the picture's own axes, and along the part's.
        let mut seen = [(f64::INFINITY, f64::NEG_INFINITY); 3];
        let mut own = seen;
        for item in &self.items {
            let positions = self.meshes.get(&item.mesh).map(|m| &m.positions);
            for p in positions.into_iter().flatten() {
                let p = item.pose.apply(p.map(f64::from));
                for k in 0..3 {
                    let d = dot(p, sides[k]);
                    seen[k] = (seen[k].0.min(d), seen[k].1.max(d));
                    own[k] = (own[k].0.min(p[k]), own[k].1.max(p[k]));
                }
            }
        }
        if !seen.iter().all(|s| s.0.is_finite() && s.1.is_finite()) {
            return Err(err(
                ApiErrorCode::InvalidInput,
                "what is asked for has no shape to draw",
            ));
        }
        let half = |k: usize| 0.5 * (seen[k].0 + seen[k].1);
        let center = given.center_mm.unwrap_or_else(|| {
            [0, 1, 2].map(|i| (0..3).map(|k| half(k) * sides[k][i]).sum::<f64>())
        });
        let aspect = f64::from(width) / f64::from(height);
        let span = |k: usize| seen[k].1 - seen[k].0;
        let fits = (span(1).max(span(0) / aspect) * MARGIN).max(0.1);
        let tall = given.height_mm.unwrap_or(fits);
        if !HEIGHT.contains(&tall) || !center.iter().all(|c| c.is_finite()) {
            return Err(err(
                ApiErrorCode::InvalidInput,
                "a picture shows 0.001 mm to 1 km from its lower to its upper edge",
            ));
        }
        let plane = section
            .map(|s| -> Result<ScenePlane, ApiError> {
                let normal = unit(s.normal).ok_or_else(|| {
                    with_hint(
                        err(ApiErrorCode::InvalidInput, "the section has no direction"),
                        "`normal` points to the side that is taken away, such as [0, -1, 0]",
                    )
                })?;
                // Of what is drawn: the middle of the whole rocket can be far
                // from the few things a picture was asked for, and all of them
                // on the side that goes.
                let mut middle = own.map(|(lo, hi)| 0.5 * (lo + hi));
                if on_axis {
                    (middle[1], middle[2]) = (0.0, 0.0);
                }
                let at = dot(normal, s.through_mm.unwrap_or(middle));
                Ok(ScenePlane {
                    normal,
                    at: tidy(at),
                })
            })
            .transpose()?;
        Ok(Scene {
            request: SceneRequest {
                schema: SchemaTag,
                width,
                height,
                camera: SceneCamera {
                    from,
                    up,
                    center: center.map(tidy),
                    height: tidy(tall),
                },
                section: plane,
                items: self.items,
                look: PictureLook::Studio,
                paper: ScenePaper::White,
            },
            meshes: self.meshes,
            notes: self.notes,
        })
    }
}

impl Scene {
    /// The scene in the light that is asked for. Without a lamp a night is
    /// black, so what gives off none, called `what`, is drawn as by day.
    pub(super) fn in_light(mut self, look: Option<PictureLook>, what: &str) -> Scene {
        if look.unwrap_or_default().is_studio() {
            return self;
        }
        let shines = |l: &Pbr| l.emission != [0; 3] && l.emission_strength > 0.0;
        let lamp = |i: &SceneItem| {
            i.style != SceneStyle::StandIn && (shines(&i.look) || i.faces.values().any(shines))
        };
        match self.request.items.iter().any(lamp) {
            true => self.request.look = PictureLook::Night,
            false => (self.notes).push(format!(
                "drawn in the studio's light: nothing of {what} in the picture gives off light \
                 (`emission`)"
            )),
        }
        self
    }
}

/// The direction to the eye and the one that is up, at a right angle to it.
fn axes(view: PartView, given: &PictureFrom) -> Result<([f64; 3], [f64; 3]), ApiError> {
    let (from, up) = match view {
        PartView::Iso => ([1.0, -1.1, 0.85], [0.0, 0.0, 1.0]),
        PartView::Top => ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        PartView::Bottom => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        PartView::Side => ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
        PartView::Front => ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        PartView::Rear => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    };
    let wrong = |m: &str| Err(err(ApiErrorCode::InvalidInput, m));
    let Some(from) = unit(given.from.unwrap_or(from)) else {
        return wrong("`from` is a direction, such as [1, -1, 1]");
    };
    // Up in a view from another side than its own: up as before, or +y where
    // that is the line of sight.
    let square = |up: [f64; 3]| {
        let along = dot(up, from);
        if along.abs() < 1e-9 {
            return unit(up);
        }
        let left = [0, 1, 2].map(|i| up[i] - along * from[i]);
        (dot(left, left) > 1e-12).then(|| unit(left)).flatten()
    };
    let up = match given.up {
        Some(u) => unit(u).and_then(square),
        None => square(up).or_else(|| square([0.0, 1.0, 0.0])),
    };
    match up {
        Some(up) => Ok((from, up)),
        None => wrong("`up` is a direction other than the line of sight"),
    }
}

pub(super) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The direction of `v`. One that came from here stays as it is, digit for
/// digit, so the camera of a reply sent back is the same request.
pub(super) fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let n = dot(v, v).sqrt();
    if (n - 1.0).abs() < 1e-9 {
        return Some(v);
    }
    let short = |x: f64| (x / n * 1e12).round() / 1e12 + 0.0;
    (n.is_finite() && n > 1e-12).then(|| v.map(short))
}

/// To a thousandth of a micrometre.
fn tidy(x: f64) -> f64 {
    (x * 1e6).round() / 1e6 + 0.0
}

/// The box between two corners, each side its own face.
fn boxed(min: [f64; 3], max: [f64; 3]) -> MeshFile {
    let mut out = MeshFile::default();
    #[allow(clippy::cast_possible_truncation)]
    let f = |v: [f64; 3]| v.map(|x| x as f32);
    for axis in 0..3 {
        for far in [false, true] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let corner = |a: bool, b: bool| {
                let mut p = [0.0; 3];
                p[axis] = if far { max[axis] } else { min[axis] };
                p[u] = if a { max[u] } else { min[u] };
                p[v] = if b { max[v] } else { min[v] };
                f(p)
            };
            let mut ring = [
                corner(false, false),
                corner(true, false),
                corner(true, true),
                corner(false, true),
            ];
            if !far {
                ring.reverse();
            }
            let mut normal = [0.0_f32; 3];
            normal[axis] = if far { 1.0 } else { -1.0 };
            let first = out.positions.len() as u32;
            let t = out.triangles.len() as u32;
            out.positions.extend(ring);
            out.normals.extend([normal; 4]);
            out.triangles
                .extend([[first, first + 1, first + 2], [first, first + 2, first + 3]]);
            out.faces.push(Face {
                triangles: t..t + 2,
                name: String::new(),
                label: String::new(),
            });
            let mut points = ring.to_vec();
            points.push(ring[0]);
            out.edges.push(Edge {
                points,
                name: String::new(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_a_mesh_file_and_faces_outward() {
        let b = boxed([0.0; 3], [1.0, 2.0, 3.0]);
        assert_eq!(MeshFile::decode(&b.encode().unwrap()).unwrap(), b);
        for (t, n) in (b.triangles.iter()).map(|t| (t, b.normals[t[0] as usize])) {
            let [p, q, r] = t.map(|i| b.positions[i as usize].map(f64::from));
            let side = |a: [f64; 3], b: [f64; 3]| [0, 1, 2].map(|k| b[k] - a[k]);
            let turned = cross(side(p, q), side(p, r));
            assert!(dot(turned, n.map(f64::from)) > 0.0, "{t:?}");
        }
    }

    #[test]
    fn a_picture_is_square_to_its_line_of_sight() {
        for view in [
            PartView::Iso,
            PartView::Top,
            PartView::Bottom,
            PartView::Side,
            PartView::Front,
            PartView::Rear,
        ] {
            let (from, up) = axes(view, &PictureFrom::default()).unwrap();
            assert!(dot(from, up).abs() < 1e-12, "{view:?}");
        }
        let from = |from, up| PictureFrom {
            from: Some(from),
            up,
            ..PictureFrom::default()
        };
        // Straight down, where the usual up is the line of sight.
        let (_, up) = axes(PartView::Iso, &from([0.0, 0.0, 2.0], None)).unwrap();
        assert_eq!(up, [0.0, 1.0, 0.0]);
        let along = from([0.0, 0.0, 2.0], Some([0.0, 0.0, 1.0]));
        assert!(axes(PartView::Iso, &along).is_err());
        assert!(axes(PartView::Iso, &from([0.0; 3], None)).is_err());
    }
}
