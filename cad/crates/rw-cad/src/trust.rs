//! Checks on what the kernel hands back.
//!
//! A kernel can answer with a sound-looking solid that is not the one asked
//! for. Nothing here knows the right shape, but every operation has limits it
//! cannot leave: a cut only takes away and stays inside what was there, a round
//! moves no more material than its size and its edges allow, a union leaves no
//! more bodies than it was given. A result outside them is refused as not
//! trusted.
//!
//! Volumes are integrated exactly, which costs as much as building the
//! features, so extrusions, revolutions and holes are not weighed; blends,
//! booleans of bodies, intersections and everything that sweeps, lofts,
//! hollows, splits or moves are, because there a wrong answer most often fits
//! in the box of the right one. A
//! pattern of features can add, cut and split at once, so of it only
//! the solids themselves are checked.

use rw_part::document::FeatureKind as Kind;
use solidcraft_doc::{ModelBody, ModelState};
use solidcraft_kernel as kernel;

use crate::fault::{Code, Fault};
use crate::vector::{V3, from_vec3};

/// A body that passed, kept while it stays the same.
#[derive(Clone, Debug)]
pub struct Measured {
    /// The kernel's name of the body.
    pub name: String,
    body: kernel::Body,
    pub min: V3,
    pub max: V3,
}

/// What the feature asked for, as far as the checks need it.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    pub kind: Kind,
    /// The `operation` of the features that have one.
    pub operation: &'a str,
    /// The radius or distance of a fillet or chamfer.
    pub size: f64,
    /// Copies of features rather than of bodies.
    pub of_features: bool,
    pub keep_tools: bool,
    pub tools: usize,
    /// Copies are joined into the bodies they are made from.
    pub join: bool,
    /// A transform that leaves the bodies and moves copies.
    pub copy: bool,
    /// How many bodies a transform or a deletion is given.
    pub bodies: usize,
    /// A shell whose walls lie inside the body.
    pub inside: bool,
    /// For faces that are moved: whether they go out of the material.
    pub outward: Option<bool>,
    /// For a fillet: what its sharp edges may cost beyond the square of its radius
    /// along each, in mm³.
    pub sharp: f64,
}

impl Measured {
    pub fn is_same(&self, other: &Measured) -> bool {
        self.body.same(&other.body)
    }

    /// Its volume, area and centre. The kernel integrates a body once and keeps
    /// what it found.
    ///
    /// # Errors
    /// A body without a positive volume, or one that cannot be integrated.
    pub fn mass(&self) -> Result<kernel::MassMeasure, Fault> {
        let mass = kernel::measure_mass(&self.body).map_err(|e| suspect(e.to_string()))?;
        if !mass.volume.is_finite() || mass.volume <= 0.0 {
            return Err(suspect(format!("a volume of {} mm³", mass.volume)));
        }
        Ok(mass)
    }
}

pub fn suspect(what: impl std::fmt::Display) -> Fault {
    Fault::new(Code::NotTrusted, format!("result not trusted: {what}"))
}

/// Checks and boxes every body of `state`, taking unchanged ones from `before`, and refuses a body that is not a sound solid.
///
/// # Errors
/// What is wrong with the first bad body.
pub fn measure(state: &ModelState, before: &[Measured]) -> Result<Vec<Measured>, Fault> {
    let one = |b: &ModelBody| {
        if let Some(m) = before.iter().find(|m| m.body.same(&b.body)) {
            let name = b.name.clone();
            return Ok(Measured { name, ..m.clone() });
        }
        let validity = kernel::validity(&b.body);
        if let Err(e) = &validity.record {
            return Err(suspect(format!("the solid is not sound ({e})")));
        }
        if !validity.ok() {
            return Err(suspect("the solid is not sound"));
        }
        let bounds = b.body.exact_bounds().map_err(|e| suspect(e.to_string()))?;
        Ok(Measured {
            name: b.name.clone(),
            body: b.body.clone(),
            min: from_vec3(bounds.min),
            max: from_vec3(bounds.max),
        })
    };
    state.bodies.iter().map(one).collect()
}

/// What is left out has not changed.
fn total(m: &[Measured], others: &[Measured]) -> Result<f64, Fault> {
    let changed = m.iter().filter(|m| !others.iter().any(|o| m.is_same(o)));
    changed.map(|m| Ok(m.mass()?.volume)).sum()
}

/// Whether the material grew and whether it shrank, and by how much.
fn weigh(before: &[Measured], after: &[Measured]) -> Result<(bool, bool, f64), Fault> {
    let (v0, v1) = (total(before, after)?, total(after, before)?);
    let slack = 1e-6 * v0.max(v1).max(1.0);
    Ok((v1 > v0 + slack, v1 < v0 - slack, (v1 - v0).abs()))
}

fn bounds(m: &[Measured]) -> Option<(V3, V3)> {
    let mut all = m.iter().map(|m| (m.min, m.max));
    let first = all.next()?;
    Some(all.fold(first, |(lo, hi), (a, b)| {
        let lo = [0, 1, 2].map(|i| lo[i].min(a[i]));
        let hi = [0, 1, 2].map(|i| hi[i].max(b[i]));
        (lo, hi)
    }))
}

/// True when `inner` is inside `outer`, but for rounding.
fn inside(inner: Option<(V3, V3)>, outer: Option<(V3, V3)>) -> bool {
    let (Some((a, b)), Some((lo, hi))) = (inner, outer) else {
        return inner.is_none();
    };
    // Bounds of curved faces are good to about this much.
    let slack = 1e-3;
    (0..3).all(|i| a[i] >= lo[i] - slack && b[i] <= hi[i] + slack)
}

/// Refuses a new or changed body with more material than its own box holds.
fn fills_its_box(before: &[Measured], after: &[Measured]) -> Result<(), Fault> {
    for m in after
        .iter()
        .filter(|a| !before.iter().any(|b| a.is_same(b)))
    {
        let room: f64 = (0..3).map(|i| m.max[i] - m.min[i]).product();
        let volume = m.mass()?.volume;
        if volume > room * (1.0 + 1e-6) + 1e-6 {
            return Err(suspect(format!("{volume:.3} mm³ in a box of {room:.3}")));
        }
    }
    Ok(())
}

/// Compares the model before and after a feature with what the feature can do.
///
/// # Errors
/// What the feature cannot have done.
pub fn check(asked: &Asked<'_>, before: &[Measured], after: &[Measured]) -> Result<(), Fault> {
    let (n0, n1) = (before.len(), after.len());
    let (b0, b1) = (bounds(before), bounds(after));
    let idle = n0 == n1 && after.iter().all(|a| before.iter().any(|b| a.is_same(b)));
    let takes_away = || {
        if !inside(b1, b0) {
            return Err(suspect("a cut added material"));
        }
        if idle {
            return Err(Fault::input("it takes nothing away"));
        }
        if n1 == 0 {
            return Err(Fault::input("it takes everything away"));
        }
        Ok(())
    };
    let puts_on = || {
        if !inside(b0, b1) {
            return Err(suspect("adding material took some away"));
        }
        if n1 > n0 {
            let what = "it does not touch a body; make it a body of its own instead";
            return Err(Fault::input(what));
        }
        Ok(())
    };
    match (asked.kind, asked.operation) {
        (Kind::Sweep | Kind::Loft | Kind::Thicken | Kind::Emboss | Kind::Helix, operation) => {
            match operation {
                "add" => puts_on()?,
                "remove" => takes_away()?,
                "intersect" if n1 == 0 => return Err(Fault::input("nothing is left of it")),
                "intersect" if !inside(b1, b0) => {
                    return Err(suspect("an intersection added material"));
                }
                "intersect" => {}
                _ if n1 <= n0 || !inside(b0, b1) => return Err(suspect("no new body was made")),
                _ => {}
            }
            let (grew, shrank, _) = weigh(before, after)?;
            match operation {
                "remove" | "intersect" if grew => Err(suspect("it added material")),
                "add" | "new_body" if shrank => Err(suspect("it took material away")),
                "add" if !grew => Err(Fault::input("it adds nothing to the part")),
                _ => fills_its_box(before, after),
            }
        }
        (Kind::Shell, _) => {
            let (grew, shrank, _) = weigh(before, after)?;
            if n1 < n0 {
                return Err(suspect("a body is gone"));
            }
            if asked.inside && (grew || !inside(b1, b0)) {
                return Err(suspect("hollowing the body out added material"));
            }
            if asked.inside && !shrank {
                return Err(Fault::input(
                    "the walls are so thick that nothing is hollow",
                ));
            }
            if !asked.inside && idle {
                return Err(suspect("nothing changed"));
            }
            Ok(())
        }
        (Kind::Draft | Kind::OffsetFace | Kind::Thread, _) => {
            if n1 != n0 {
                return Err(suspect(format!("{n0} bodies became {n1}")));
            }
            if idle {
                return Err(suspect("nothing changed"));
            }
            let (grew, shrank, _) = weigh(before, after)?;
            let wrong = match asked.outward {
                Some(true) => shrank,
                Some(false) => grew,
                None => false,
            };
            if wrong {
                return Err(suspect("the faces moved the other way"));
            }
            fills_its_box(before, after)
        }
        (Kind::Split, _) => {
            if n1 <= n0 {
                return Err(Fault::input("the plane does not go through the body"));
            }
            let (grew, shrank, _) = weigh(before, after)?;
            if grew || shrank {
                return Err(suspect("the pieces do not add up to the body"));
            }
            Ok(())
        }
        (Kind::Transform, _) => {
            let more = if asked.copy { asked.bodies } else { 0 };
            if n1 != n0 + more {
                return Err(suspect(format!("{n0} bodies became {n1}")));
            }
            let (grew, shrank, _) = weigh(before, after)?;
            if shrank || grew != asked.copy {
                return Err(suspect("moving a body changed its volume"));
            }
            Ok(())
        }
        (Kind::DeleteBody, _) => {
            if n1 == 0 {
                return Err(Fault::input("it takes everything away"));
            }
            let left = after.iter().all(|a| before.iter().any(|b| a.is_same(b)));
            if n1 + asked.bodies != n0 || !left {
                return Err(suspect("deleting a body changed another"));
            }
            Ok(())
        }
        (Kind::Extrude | Kind::Revolve, "new_body") => {
            if n1 <= n0 || !inside(b0, b1) {
                return Err(suspect("no new body was made"));
            }
            Ok(())
        }
        (Kind::Extrude | Kind::Revolve, "add") => puts_on(),
        (Kind::Extrude | Kind::Revolve, "remove") | (Kind::Hole, _) => takes_away(),
        (Kind::Extrude | Kind::Revolve, _) => {
            if !inside(b1, b0) || weigh(before, after)?.0 {
                return Err(suspect("an intersection added material"));
            }
            if n1 == 0 {
                return Err(Fault::input("nothing is left of it"));
            }
            Ok(())
        }
        (Kind::Fillet | Kind::VariableFillet | Kind::Chamfer, _) => {
            if n1 != n0 {
                return Err(suspect(format!("{n0} bodies became {n1}")));
            }
            if !inside(b1, b0) {
                return Err(suspect("rounding an edge made the part larger"));
            }
            // The most a round of this size can move is its square along every
            // edge of the part, and more on a sharp edge. A chamfer's second side
            // may be wider than its first, so it gets a generous factor.
            let mut along = 0.0;
            for m in before {
                let edges = m.body.edges(0.05).map_err(|e| suspect(e.to_string()))?;
                along += edges.iter().map(|e| e.length).sum::<f64>();
            }
            let most = asked.size * asked.size * along + asked.sharp;
            let most = if asked.kind == Kind::Chamfer {
                10.0 * most
            } else {
                most
            };
            let (_, _, moved) = weigh(before, after)?;
            if moved > most {
                return Err(suspect(format!("it moved {moved:.3} mm³ of material")));
            }
            Ok(())
        }
        (Kind::LinearPattern | Kind::CircularPattern | Kind::Mirror, _) => {
            if asked.of_features {
                return Ok(());
            }
            if asked.join {
                return if weigh(before, after)?.1 {
                    Err(suspect("joining copies took material away"))
                } else {
                    Ok(())
                };
            }
            if n1 <= n0 {
                return Err(suspect("no copy was made"));
            }
            Ok(())
        }
        (Kind::Boolean, operation) => {
            let kept = if asked.keep_tools { asked.tools } else { 0 };
            if n1 < 1 + kept {
                return Err(Fault::input("nothing is left of it"));
            }
            if operation == "union" && n1 > n0 {
                return Err(suspect("a union made more bodies"));
            }
            if weigh(before, after)?.0 && !(operation == "union" && asked.keep_tools) {
                return Err(suspect("combining bodies added material"));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}
