//! The rocket's own components as exact solids.
//!
//! They arrive as the program every exporter of RocketWright follows
//! (`rw_part::worker::SolidProgram`). Here it is built on the kernel, and each
//! face is named by what swept it. A part document takes such a solid in as an
//! import, the only way its kernel has for a shape made elsewhere, with those
//! names on its faces; so what a part cuts with one, or draws from its edges,
//! says which face of which component it means.

mod outline;
mod program;
mod roles;
mod solid;
mod spline;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use rw_part::document::{RefKind, Reference};
use rw_part::worker::{ComponentShape, FaceFrame, ShapeBuilt};
use solidcraft_doc::FeatureKind;
use solidcraft_kernel::{self as kernel, Body, FaceSurface};

use crate::build::{Built, imported};
use crate::fault::Fault;
use crate::names::Name;
use crate::outside::Given;
use crate::place::{Frame, Scene, middle};
use crate::result::step_text;
use crate::vector::{V3, X, Y, add, cross, dist, dot, from_vec3, neg, scale, squared};

pub use program::{after, check, inverse, moved};

/// The first feature number of a document that holds only a component.
const FIRST: u64 = 1;

/// One solid of a component where a copy of it sits.
#[derive(Clone, Debug)]
pub struct Lowered {
    pub body: Body,
    /// By the kernel's face index.
    pub faces: Vec<Name>,
}

fn cannot(id: &str, why: impl std::fmt::Display) -> Fault {
    Fault::unsupported(format!("not available for `{id}`: {why}"))
}

/// `m` as the kernel takes one: column by column, with a last row.
pub fn matrix(m: &rw_part::worker::Motion) -> [[f64; 4]; 4] {
    let column = |k: usize, w: f64| [m[0][k], m[1][k], m[2][k], w];
    [
        column(0, 0.0),
        column(1, 0.0),
        column(2, 0.0),
        column(3, 1.0),
    ]
}

/// Every solid of `shape` where each of its copies sits.
///
/// # Errors
/// That the component is not available, and why.
pub fn lower(shape: &ComponentShape) -> Result<Vec<Lowered>, Fault> {
    let id = shape.id.as_str();
    let mut out = Vec::new();
    for s in &shape.solids {
        let [first, others @ ..] = s.copies.as_slice() else {
            continue;
        };
        for m in &s.copies {
            check(m).map_err(|e| cannot(id, e))?;
        }
        let mut tree = program::read(&s.program).map_err(|e| cannot(id, e))?;
        tree.move_by(first);
        let part = solid::build(&tree, id).map_err(|e| cannot(id, e))?;
        if !kernel::validity(&part.body).ok() {
            return Err(cannot(id, "the solid is not sound"));
        }
        let lumps = part.body.lumps().map_err(|e| cannot(id, e))?.len();
        if lumps != 1 {
            return Err(cannot(id, format!("its solid is in {lumps} pieces")));
        }
        let front = match s.name.as_str() {
            "" => String::new(),
            name => format!("{name}/"),
        };
        let named = |copy: usize| {
            let tail = match copy {
                0 => String::new(),
                n => format!(".{}", n + 1),
            };
            (part.faces.iter())
                .map(|r| Name {
                    text: format!("{front}{}{tail}", r.text),
                    exact: r.exact,
                })
                .collect()
        };
        for (i, m) in others.iter().enumerate() {
            let to = matrix(&after(m, &inverse(first)));
            let body = kernel::transform_matrix(&part.body, to).map_err(|e| cannot(id, e))?;
            out.push(Lowered {
                body,
                faces: named(i + 1),
            });
        }
        // The first last: `part` is done with.
        let at = out.len() - others.len();
        out.insert(
            at,
            Lowered {
                faces: named(0),
                body: part.body,
            },
        );
    }
    if out.is_empty() {
        return Err(cannot(id, "it has no solid"));
    }
    only_once(&mut out);
    Ok(out)
}

/// Names that more than one face has are nobody's.
pub fn only_once(all: &mut [Lowered]) {
    let mut seen: BTreeMap<&str, u32> = BTreeMap::new();
    for n in all.iter().flat_map(|l| &l.faces) {
        *seen.entry(&n.text).or_default() += 1;
    }
    let twice: BTreeSet<String> = (seen.into_iter())
        .filter(|(_, n)| *n > 1)
        .map(|(text, _)| text.to_owned())
        .collect();
    for n in all.iter_mut().flat_map(|l| &mut l.faces) {
        n.exact &= !twice.contains(&n.text);
    }
}

/// An imported solid: the kernel's feature, what it calls each face, and the
/// names those stand for.
pub struct Linked {
    pub kind: FeatureKind,
    pub links: Arc<Vec<Vec<String>>>,
    pub names: Vec<(String, Name)>,
}

/// `l` as a feature of a kernel document. `of` goes in front of its names.
///
/// # Errors
/// When the kernel does not read back what it wrote.
pub fn linked(l: &Lowered, id: &str, of: &str) -> Result<Linked, Fault> {
    let text = step_text(id, &[(id.to_owned(), &l.body)])?;
    let read = kernel::step_import(&text).map_err(|e| cannot(id, e))?;
    let [one] = read.bodies.as_slice() else {
        return Err(cannot(id, "it is not one solid in a file"));
    };
    if !one.closed || one.refused.is_some() {
        return Err(cannot(id, "it is not a closed solid in a file"));
    }
    let from = same_faces(&one.body, &l.body).map_err(|e| cannot(id, e))?;
    // A name of its own for each face, so that the kernel has nothing to number.
    let link = |f: usize| format!("{f}/{}", l.faces[from[f]].text);
    let mut links = vec![String::new(); from.len()];
    let mut names = Vec::new();
    for (f, source) in from.iter().enumerate() {
        let n = &l.faces[*source];
        let at = one.face_numbers.as_ref().map_or(f, |k| k[f]);
        if let Some(place) = links.get_mut(at) {
            place.clone_from(&link(f));
        }
        let twice = from.iter().filter(|s| *s == source).count() > 1;
        names.push((
            link(f),
            Name {
                text: format!("{of}{}", n.text),
                exact: n.exact && !twice,
            },
        ));
    }
    Ok(Linked {
        kind: FeatureKind::Import {
            file: format!("{id}.step"),
            step: Arc::from(text),
            components: Vec::new(),
            skip: Vec::new(),
            records: None,
            body_index: None,
        },
        links: Arc::new(vec![links]),
        names,
    })
}

/// For each face of `copy`, the face of `of` it is: the one whose area and
/// middle are its own.
fn same_faces(copy: &Body, of: &Body) -> Result<Vec<usize>, String> {
    const NEAR: f64 = 1e-3;
    let all = |b: &Body| {
        let faces = b.faces(NEAR).map_err(|e| e.to_string())?;
        let mut out = vec![None; b.face_count()];
        for f in faces {
            out[f.index] = Some((f.area, from_vec3(f.centroid)));
        }
        out.into_iter()
            .collect::<Option<Vec<(f64, V3)>>>()
            .ok_or_else(|| "a face of it cannot be measured".to_owned())
    };
    let (theirs, ours) = (all(copy)?, all(of)?);
    if theirs.len() != ours.len() {
        return Err(format!(
            "its {} faces became {} in a file",
            ours.len(),
            theirs.len()
        ));
    }
    let mut out = Vec::new();
    for (area, at) in theirs {
        // In shares of what a file may move, one for the area and one for the
        // place. The two sides of a very thin tube are both within it, and only
        // one of them is as good as the same.
        let off = |i: usize| {
            let (a, p) = ours[i];
            ((a - area).abs() / (1e-4 * a.max(1.0))).max(dist(p, at) / (10.0 * NEAR))
        };
        let mut near: Vec<(f64, usize)> = (0..ours.len())
            .map(|i| (off(i), i))
            .filter(|(o, _)| *o <= 1.0)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let clear = match near.as_slice() {
            [(best, one), (next, _), ..] => (best * 100.0 < *next).then_some(*one),
            [(_, one)] => Some(*one),
            [] => None,
        };
        match clear.filter(|i| !out.contains(i)) {
            Some(i) => out.push(i),
            None => return Err("its faces cannot be told apart in a file".to_owned()),
        }
    }
    Ok(out)
}

/// What came of each component, by its id.
type Kept<T> = RefCell<BTreeMap<String, Result<Rc<T>, Fault>>>;

/// What a part is made with: the components, built when something asks for them,
/// and the solids that are there already.
pub struct Components<'a> {
    given: Given<'a>,
    lowered: Kept<Vec<Lowered>>,
    built: Kept<Built>,
}

impl<'a> Components<'a> {
    pub fn new(given: Given<'a>) -> Components<'a> {
        Components {
            given,
            lowered: RefCell::default(),
            built: RefCell::default(),
        }
    }

    /// The digests of the font files a sketch may name.
    pub fn fonts(&self) -> &BTreeMap<String, String> {
        &self.given.fonts
    }

    /// What the tool `r` stands for: a component, another part or a file.
    ///
    /// # Errors
    /// That it was not sent, or cannot be built.
    pub fn of(&self, r: &Reference) -> Result<Rc<Vec<Lowered>>, Fault> {
        if r.kind == RefKind::Component {
            return self.solids(&r.name);
        }
        let known = self.given.others.get(&r.name).cloned();
        let what = "there is no part and no imported body of that name";
        known.unwrap_or_else(|| Err(Fault::lost(r, what)))
    }

    /// # Errors
    /// That it was not sent, or cannot be built.
    pub fn solids(&self, id: &str) -> Result<Rc<Vec<Lowered>>, Fault> {
        let shape = self.given.components.iter().find(|s| s.id == id);
        let shape = shape.ok_or_else(|| cannot(id, "its shape was not sent"))?;
        let mut all = self.lowered.borrow_mut();
        let known = all.entry(id.to_owned());
        known.or_insert_with(|| lower(shape).map(Rc::new)).clone()
    }

    /// The component as a finished part of its own.
    ///
    /// # Errors
    /// That it was not sent, or cannot be built.
    pub fn part(&self, id: &str) -> Result<Rc<Built>, Fault> {
        let solids = self.solids(id)?;
        let mut all = self.built.borrow_mut();
        let known = all.entry(id.to_owned());
        known
            .or_insert_with(|| document(id, &solids).map(Rc::new))
            .clone()
    }
}

/// The solids as a part that has nothing else, whose names are their own.
fn document(id: &str, solids: &[Lowered]) -> Result<Built, Fault> {
    let all = solids.iter().map(|l| linked(l, id, ""));
    let all = all.collect::<Result<Vec<Linked>, Fault>>()?;
    imported(id, FIRST, all)
}

/// Builds `shape` and says what it is.
///
/// # Errors
/// That the component is not available, and why.
pub fn shape(shape: &ComponentShape) -> Result<ShapeBuilt, Fault> {
    let solids = lower(shape)?;
    let built = document(&shape.id, &solids)?;
    Ok(ShapeBuilt {
        bodies: built.bodies_sent()?,
        named: (built.named()?.into_iter())
            .filter(|n| n.kind != RefKind::Vertex)
            .collect(),
        frames: built.face_frames(),
    })
}

impl Built {
    /// Where each face is that has a lasting name and either a normal or an
    /// axis.
    fn face_frames(&self) -> Vec<FaceFrame> {
        let scene = self.scene(&self.index);
        let mut out = Vec::new();
        for (b, named) in self.index.bodies.iter().enumerate() {
            for (f, n) in named.faces.iter().enumerate().filter(|(_, n)| n.exact) {
                let frame = scene.flat((b, f)).or_else(|| on_round(&scene, (b, f)));
                out.extend(frame.map(|f| FaceFrame {
                    face: n.text.clone(),
                    frame: f.wire(),
                }));
            }
        }
        out.sort_by(|a, b| a.face.cmp(&b.face));
        out
    }
}

/// A frame on a round wall where it starts, above its axis.
fn on_round(scene: &Scene<'_>, (b, f): (usize, usize)) -> Option<Frame> {
    let body = &scene.at(b).body;
    let FaceSurface::Cylinder { radius, .. } = kernel::face_surface(body, f)? else {
        return None;
    };
    let internal = kernel::cylinder_face(body, f)?.internal;
    let line = scene.round_axis((b, f))?;
    let up = squared(Y, line.along).or_else(|| squared(X, line.along))?;
    let corners = body.topology();
    let ends = (0..corners.edge_count())
        .filter(|e| corners.edge_faces(*e).contains(&f))
        .filter_map(|e| corners.edge_vertices(e))
        .flatten()
        .filter_map(|v| body.vertex_point(v as usize));
    let start = ends
        .map(|p| dot(from_vec3(p), line.along))
        .fold(f64::INFINITY, f64::min);
    let start = if start.is_finite() {
        start
    } else {
        dot(middle(scene.at(b), f)?, line.along)
    };
    let on_axis = add(
        line.point,
        scale(line.along, start - dot(line.point, line.along)),
    );
    let z = if internal { neg(up) } else { up };
    Some(Frame {
        origin: add(on_axis, scale(up, radius)),
        x: line.along,
        y: cross(z, line.along),
        z,
    })
}
