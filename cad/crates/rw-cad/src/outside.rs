//! Solids a part is made with and did not make: another part of the project,
//! and what a STEP file holds. Both come in as a component of the rocket does
//! ([`crate::typed`]), with a name on every face.

use std::collections::BTreeMap;
use std::rc::Rc;

use rw_part::worker::{BodyRead, BodyReport, ComponentShape};
use solidcraft_kernel::{self as kernel, Body};

use crate::build::{Built, Status};
use crate::fault::{Code, Fault};
use crate::look::face_shape;
use crate::names::Name;
use crate::typed::{Lowered, only_once};
use crate::vector::{V3, from_vec3};

/// The kernel gives the middle of a face to this, in mm.
const MEASURE: f64 = 1e-3;

/// How finely the place and the size of a face are told apart in its name, in
/// mm and mm^2. No round number: sizes people choose are round, and one that is
/// half way between two steps would go to either side by its last bit.
const STEP: f64 = 0.001_37;

/// The most that is passed on of what the kernel says about a file.
const NOTES: usize = 20;

/// The solids of one thing, or why it has none.
pub type Solids = Result<Rc<Vec<Lowered>>, Fault>;

/// What a part is made with besides its own features.
#[derive(Clone, Default)]
pub struct Given<'a> {
    /// The components of the rocket it names, where they sit in its axes.
    pub components: &'a [ComponentShape],
    /// Other parts and the bodies of files, by id.
    pub others: BTreeMap<String, Solids>,
    /// The digests of the project's font files by their names
    /// ([`crate::fonts`]).
    pub fonts: BTreeMap<String, String>,
}

impl<'a> From<&'a [ComponentShape]> for Given<'a> {
    fn from(components: &'a [ComponentShape]) -> Given<'a> {
        Given {
            components,
            others: BTreeMap::new(),
            fonts: BTreeMap::new(),
        }
    }
}

/// The bodies of the part `id`, each face with the name it has there.
///
/// # Errors
/// When a feature of it fails, or it has no body: what is left of a part is not
/// the part that was meant.
pub fn of_part(id: &str, built: &Built) -> Result<Vec<Lowered>, Fault> {
    for o in &built.outcomes {
        if let Status::Failed(e) = &o.status {
            let what = format!("the part `{id}` does not build: {}: {}", o.id, e.message);
            return Err(Fault::new(Code::Depends, what));
        }
    }
    if built.state.bodies.is_empty() {
        let what = format!("the part `{id}` has no body");
        return Err(Fault::new(Code::Depends, what));
    }
    let both = built.state.bodies.iter().zip(&built.index.bodies);
    Ok(both
        .map(|(b, named)| Lowered {
            body: b.body.clone(),
            faces: named.faces.clone(),
        })
        .collect())
}

/// What a STEP file holds.
pub struct FromFile {
    pub solids: Rc<Vec<Lowered>>,
    pub read: BodyRead,
}

/// Reads a STEP file. A solid that is in several pieces becomes several.
///
/// # Errors
/// When the file has no solid, or one that is open or not sound: a part is never
/// made with less than the file holds.
pub fn of_file(file: &[u8]) -> Result<FromFile, Fault> {
    // The format is ASCII. A program that wrote a name in Latin-1 is forgiven.
    let text = match std::str::from_utf8(file) {
        Ok(text) => text.to_owned(),
        Err(_) => file.iter().map(|b| char::from(*b)).collect(),
    };
    let unread = |why: String| Fault::input(format!("the file cannot be read as STEP: {why}"));
    let found = kernel::step_import(&text).map_err(|e| unread(e.to_string()))?;
    if found.bodies.is_empty() {
        let said = found.warnings.first().map(|w| format!(": {w}"));
        let what = format!("there is no solid in the file{}", said.unwrap_or_default());
        return Err(Fault::input(what));
    }
    let mut solids = Vec::new();
    let mut bodies = Vec::new();
    let mut surfaces: BTreeMap<String, u32> = BTreeMap::new();
    for one in &found.bodies {
        let bad = |why: String| Fault::input(format!("`{}` in the file {why}", one.name));
        if let Some(why) = &one.refused {
            return Err(bad(format!("cannot be made whole: {why}")));
        }
        if !one.closed {
            return Err(bad("is a surface, not a closed solid".to_owned()));
        }
        if !kernel::validity(&one.body).ok() {
            return Err(bad("is not a sound solid".to_owned()));
        }
        for body in one.body.lumps().map_err(|e| bad(e.to_string()))? {
            let mass = kernel::measure_mass(&body).map_err(|e| bad(e.to_string()))?;
            if !mass.volume.is_finite() || mass.volume <= 0.0 {
                return Err(bad("is inside out".to_owned()));
            }
            let bounds = body.exact_bounds().map_err(|e| bad(e.to_string()))?;
            bodies.push(BodyReport {
                name: (bodies.len() + 1).to_string(),
                label: one.name.clone(),
                volume: mass.volume,
                area: mass.area,
                center: from_vec3(mass.centroid),
                min: from_vec3(bounds.min),
                max: from_vec3(bounds.max),
            });
            for f in 0..body.face_count() {
                let kind = face_shape(&body, f).unwrap_or("other");
                *surfaces.entry(kind.to_owned()).or_default() += 1;
            }
            let faces = by_place(&body).map_err(bad)?;
            solids.push(Lowered { body, faces });
        }
    }
    only_once(&mut solids);
    let corner = |of: fn(&BodyReport) -> V3, pick: fn(f64, f64) -> f64| {
        let all = bodies.iter().map(of);
        all.reduce(|a, b| [0, 1, 2].map(|i| pick(a[i], b[i])))
            .unwrap_or_default()
    };
    Ok(FromFile {
        solids: Rc::new(solids),
        read: BodyRead {
            volume: bodies.iter().map(|b| b.volume).sum(),
            area: bodies.iter().map(|b| b.area).sum(),
            min: corner(|b| b.min, f64::min),
            max: corner(|b| b.max, f64::max),
            bodies,
            surfaces,
            notes: found.warnings.into_iter().take(NOTES).collect(),
        },
    })
}

/// A name for each face made of where it is and how large. A file has no history
/// to name a face by, and its place in the file says nothing once another file
/// takes its place: so a face that stayed keeps its name, and one that moved is
/// lost and not another one.
fn by_place(body: &Body) -> Result<Vec<Name>, String> {
    let mut out = vec![None; body.face_count()];
    for f in body.faces(MEASURE).map_err(|e| e.to_string())? {
        let kind = face_shape(body, f.index).unwrap_or("other");
        let steps = |x: f64| (x / STEP).round() as i64;
        let at = from_vec3(f.centroid).map(steps);
        let said = format!("{kind} {} {at:?}", steps(f.area));
        let hash = blake3::hash(said.as_bytes()).to_hex();
        out[f.index] = Some(Name {
            text: format!("{kind} {}", &hash[..8]),
            exact: true,
        });
    }
    (out.into_iter().collect::<Option<Vec<Name>>>())
        .ok_or_else(|| "has a face that cannot be measured".to_owned())
}
