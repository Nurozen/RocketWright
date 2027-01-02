//! Solids where they sit in the rocket: what `rw_part::worker::CheckSolids`
//! asks, and one STEP file of them all.
//!
//! What cannot be told is said so and why. A part that did not come out whole is
//! such a thing: a check of what is left of it says nothing of the part.

mod fit;
mod meet;
mod openings;
mod wall;

use std::collections::BTreeSet;

use rw_part::worker::{BodyReport, Meeting, Meets, Motion, STAY, SolidAnswer, SolidAsk};
use solidcraft_kernel::{self as kernel, Body};

use crate::build::{Built, Status, Warning};
use crate::fault::Fault;
use crate::result::step_text;
use crate::typed::{Lowered, check, matrix};
use crate::vector::{V3, from_vec3};

/// One body and the names of its faces.
#[derive(Clone)]
pub struct Piece {
    body: Body,
    faces: Vec<String>,
    /// Its box, where the kernel knows it.
    reach: Option<(V3, V3)>,
}

impl Piece {
    fn new(body: Body, faces: Vec<String>) -> Piece {
        let reach = body.exact_bounds().ok();
        let reach = reach.map(|b| (from_vec3(b.min), from_vec3(b.max)));
        Piece { body, faces, reach }
    }

    fn moved(&self, pose: &Motion) -> Result<Piece, String> {
        if *pose == STAY {
            return Ok(self.clone());
        }
        // The kernel keeps the order of the faces.
        let body = kernel::transform_matrix(&self.body, matrix(pose)).map_err(|e| e.to_string())?;
        Ok(Piece::new(body, self.faces.clone()))
    }

    fn face(&self, f: usize) -> String {
        self.faces.get(f).cloned().unwrap_or_default()
    }
}

/// The bodies of a source, before it is placed.
#[derive(Clone)]
pub struct Source {
    /// Why nothing can be said of it, where it did not come out.
    pub pieces: Result<Vec<Piece>, String>,
}

impl Source {
    /// The bodies of a part, or the one called `body`.
    ///
    /// # Errors
    /// That it has no such body.
    pub fn part(id: &str, built: &Built, body: Option<&str>) -> Result<Source, Fault> {
        let broken = |o: &&crate::Outcome| matches!(o.status, Status::Failed(_));
        if let Some(o) = built.outcomes.iter().find(broken) {
            let why = format!("feature `{}` of `{id}` does not build", o.id);
            return Ok(Source { pieces: Err(why) });
        }
        let all = built.state.bodies.iter().zip(&built.index.bodies);
        let wanted = all.filter(|(_, n)| body.is_none_or(|b| b == n.name));
        let pieces: Vec<Piece> = wanted
            .map(|(b, n)| {
                let faces = n.faces.iter().map(|f| f.text.clone()).collect();
                Piece::new(b.body.clone(), faces)
            })
            .collect();
        if let (true, Some(b)) = (pieces.is_empty(), body) {
            return Err(Fault::input(format!("`{id}` has no body `{b}`")));
        }
        let pieces = match pieces.is_empty() {
            true => Err(format!("`{id}` has no body")),
            false => Ok(pieces),
        };
        Ok(Source { pieces })
    }

    /// The copies of a component, or why it is not available.
    pub fn component(made: Result<Vec<Lowered>, Fault>) -> Source {
        let pieces = made.map_err(|e| e.message).map(|all| {
            (all.into_iter())
                .map(|l| Piece::new(l.body, l.faces.into_iter().map(|n| n.text).collect()))
                .collect()
        });
        Source { pieces }
    }
}

/// A source at its place.
pub struct Placed {
    pub id: String,
    pieces: Result<Vec<Piece>, String>,
}

impl Placed {
    /// # Errors
    /// That `pose` is no rigid motion.
    pub fn new(id: &str, source: &Source, pose: &Motion) -> Result<Placed, Fault> {
        check(pose).map_err(|e| Fault::input(format!("`{id}` is placed by {e}")))?;
        let pieces = source.pieces.clone().and_then(|all| {
            let moved: Result<Vec<Piece>, String> = all.iter().map(|p| p.moved(pose)).collect();
            moved.map_err(|e| format!("`{id}` cannot be placed: {e}"))
        });
        Ok(Placed {
            id: id.to_owned(),
            pieces,
        })
    }

    fn pieces(&self) -> Result<&[Piece], String> {
        self.pieces.as_deref().map_err(Clone::clone)
    }
}

/// So many pairs of bodies are compared at most: each costs two booleans.
const COMPARED: usize = 64;

/// What the bodies of a part have in common, for each two that do. The volume of
/// a part is that of its bodies, so this is in it twice. A body that is not
/// known to share anything is not spoken of.
pub fn counted_twice(built: &Built) -> Vec<Warning> {
    let bodies: Vec<(Piece, &str)> = (built.state.bodies.iter().zip(&built.index.bodies))
        .map(|(b, n)| (Piece::new(b.body.clone(), Vec::new()), n.name.as_str()))
        .collect();
    let all = bodies.iter().enumerate();
    let pairs = all.flat_map(|(i, b)| bodies[..i].iter().map(move |a| (a, b)));
    let mut out = Vec::new();
    let mut left = COMPARED;
    for ((a, earlier), (b, later)) in pairs.filter(|((a, _), (b, _))| meet::overlapping(a, b)) {
        if left == 0 {
            out.push(Warning {
                feature: None,
                message: format!(
                    "the part has many bodies side by side and only {COMPARED} pairs of them were \
                     compared: whether others share a volume was not looked at"
                ),
            });
            break;
        }
        left -= 1;
        let meet::Met::Overlap(volume, ..) = meet::bodies(a, b) else {
            continue;
        };
        // A rounding is not worth a word.
        if volume < 1e-3 {
            continue;
        }
        let text = |name: &str| format!("{} (`{name}`)", built.body_label(name));
        out.push(Warning {
            feature: later.split('.').next().map(str::to_owned),
            message: format!(
                "the bodies {} and {} are partly in one place: the {} mm³ they share count twice \
                 in the volume and the mass. Set `operation` to `add` to make them one body, or \
                 join them with a boolean union",
                text(earlier),
                text(later),
                (volume * 1e3).round() / 1e3,
            ),
        });
    }
    out
}

/// Solids with a name of their own each.
pub struct Scene(Vec<Placed>);

impl Scene {
    /// # Errors
    /// That two of them have one name.
    pub fn new(solids: Vec<Placed>) -> Result<Scene, Fault> {
        let mut seen = BTreeSet::new();
        match solids.iter().find(|s| !seen.insert(s.id.as_str())) {
            Some(s) => Err(Fault::input(format!("two solids are called `{}`", s.id))),
            None => Ok(Scene(solids)),
        }
    }

    fn get(&self, id: &str) -> Result<&Placed, Fault> {
        let found = self.0.iter().find(|s| s.id == id);
        found.ok_or_else(|| Fault::input(format!("no solid is called `{id}`")))
    }

    /// # Errors
    /// That it asks about something that is not there.
    pub fn answer(&self, ask: &SolidAsk) -> Result<SolidAnswer, Fault> {
        let told = match ask {
            SolidAsk::Meetings { pairs } => return self.meetings(pairs.as_deref()),
            SolidAsk::BoreFit { solid, bore } => {
                let pieces = self.get(solid)?.pieces();
                let fit = pieces.and_then(|p| fit::fit(solid, p, bore));
                fit.map(SolidAnswer::Fit)
            }
            SolidAsk::Openings { solid, face, reach } => {
                if !(reach.is_finite() && *reach > 0.0) {
                    return Err(Fault::input("an opening is looked at over no distance"));
                }
                openings::openings(&self.0, self.get(solid)?, face.as_deref(), *reach)?
                    .map(SolidAnswer::Openings)
            }
            SolidAsk::ThinnestWall { solid } => {
                let pieces = self.get(solid)?.pieces();
                let wall = pieces.and_then(|p| wall::thinnest(solid, p));
                wall.map(SolidAnswer::Wall)
            }
        };
        Ok(told.unwrap_or_else(SolidAnswer::NotChecked))
    }

    fn meetings(&self, pairs: Option<&[[String; 2]]>) -> Result<SolidAnswer, Fault> {
        let two: Vec<(&Placed, &Placed)> = match pairs {
            Some(all) => (all.iter())
                .map(|[a, b]| {
                    if a == b {
                        let what = format!("`{a}` is asked about against itself");
                        return Err(Fault::input(what));
                    }
                    Ok((self.get(a)?, self.get(b)?))
                })
                .collect::<Result<_, Fault>>()?,
            None => (self.0.iter().enumerate())
                .flat_map(|(i, a)| self.0[i + 1..].iter().map(move |b| (a, b)))
                .collect(),
        };
        let told = two.into_iter().map(|(a, b)| Meeting {
            solids: [a.id.clone(), b.id.clone()],
            how: match (a.pieces(), b.pieces()) {
                (Ok(p), Ok(q)) => meet::solids(p, q),
                (Err(why), _) | (_, Err(why)) => Meets::NotChecked { why },
            },
        });
        Ok(SolidAnswer::Meetings(told.collect()))
    }

    /// Every body where it sits as one STEP file, each named after its solid,
    /// and what each is there. The others of a solid with several have a number:
    /// `fins`, `fins.2`.
    ///
    /// # Errors
    /// Why a solid is not there to be written, that two bodies would have one
    /// name, or the kernel's words.
    pub fn step(&self, product: &str) -> Result<(String, Vec<BodyReport>), Fault> {
        let mut bodies: Vec<(String, &Body)> = Vec::new();
        let mut told = Vec::new();
        for s in &self.0 {
            for (i, p) in s.pieces().map_err(Fault::input)?.iter().enumerate() {
                let name = match i {
                    0 => s.id.clone(),
                    n => format!("{}.{}", s.id, n + 1),
                };
                if bodies.iter().any(|(n, _)| *n == name) {
                    return Err(Fault::input(format!("two solids are called `{name}`")));
                }
                let mass = kernel::measure_mass(&p.body).map_err(Fault::kernel)?;
                let (min, max) =
                    (p.reach).ok_or_else(|| Fault::kernel(format!("`{name}` has no box")))?;
                told.push(BodyReport {
                    name: name.clone(),
                    label: name.clone(),
                    volume: mass.volume,
                    area: mass.area,
                    center: from_vec3(mass.centroid),
                    min,
                    max,
                });
                bodies.push((name, &p.body));
            }
        }
        if bodies.is_empty() {
            return Err(Fault::input("there is no solid to write"));
        }
        Ok((step_text(product, &bodies)?, told))
    }
}
