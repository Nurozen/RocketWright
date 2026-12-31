//! The rocket's own components as the CAD worker takes them: the program STEP
//! export follows ([`rw_solid::brep`]), and where each copy sits.

use std::collections::BTreeMap;

use rw_model::{EvalComponent, EvaluatedModel, PartPose};
use rw_part::worker::{ComponentShape, ComponentSolid, Motion, STAY, SolidOp, SolidProgram};
use rw_solid::produce::{ProduceCtx, apply_cuts, apply_tab_slots, produce};
use rw_solid::tree::{Mat34, compose};
use rw_solid::{Node, SolidError, SolidErrorKind, brep};

/// How far a spline of a program may be from the curve it stands for, in mm: as
/// in a STEP export that names no tolerance.
const FIT_MM: f64 = rw_solid::plan::DEFAULT_TOLERANCE_MM;

/// What of the rocket takes material out of a component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Taken {
    /// Its cuts: all that [`rw_model::parts`] has in the digest of a shape. A
    /// key would not notice more.
    Cuts,
    /// Those and the slots of fin tabs, as an export makes them.
    CutsAndSlots,
}

/// The component `id` with every copy where it sits in the axes that `to` leads
/// to from the rocket's.
///
/// # Errors
/// That it has no solid, or why it cannot be made.
pub(super) fn shape(
    model: &EvaluatedModel,
    id: &str,
    to: &Mat34,
    taken: Taken,
) -> Result<ComponentShape, SolidError> {
    let (ctx, c) = the(model, id)?;
    let part = produce(&ctx, c)?;
    let mut solids = Vec::new();
    for k in 0..part.bodies.len() {
        let front = match k {
            0 => String::new(),
            _ => format!("part{}", k + 1),
        };
        let mut plain: Vec<Motion> = Vec::new();
        for (i, m) in part.instances.iter().enumerate() {
            let Some(whole) = part.body_at(k, i) else {
                continue;
            };
            let (tree, cuts) = apply_cuts(&ctx, c, whole)?;
            let (tree, slots) = match taken {
                Taken::Cuts => (tree, 0),
                Taken::CutsAndSlots => apply_tab_slots(&ctx, c, tree, 0.0, &[])?,
            };
            if cuts + slots == 0 {
                plain.push(compose(to, m));
                continue;
            }
            // What is cut out of one copy need not be cut out of the next.
            let name = match (front.as_str(), i) {
                (_, 0) => front.clone(),
                ("", _) => format!("{}", i + 1),
                _ => format!("{front}.{}", i + 1),
            };
            solids.push(ComponentSolid {
                name,
                program: program(c, &tree)?,
                copies: vec![*to],
            });
        }
        if !plain.is_empty() {
            let front = if solids.iter().any(|s| s.name == front) {
                format!("{front}others")
            } else {
                front
            };
            solids.push(ComponentSolid {
                name: front,
                program: program(c, &part.bodies[k])?,
                copies: plain,
            });
        }
    }
    Ok(ComponentShape {
        id: id.to_owned(),
        solids,
    })
}

/// Every solid of the component `id`, copy by copy, in the rocket's axes and as
/// [`shape`] has them: for a mesh of the same shape.
pub(super) fn placed(
    model: &EvaluatedModel,
    id: &str,
    taken: Taken,
) -> Result<Vec<Node>, SolidError> {
    let (ctx, c) = the(model, id)?;
    let part = produce(&ctx, c)?;
    let mut out = Vec::new();
    for k in 0..part.bodies.len() {
        for i in 0..part.instances.len() {
            let Some(whole) = part.body_at(k, i) else {
                continue;
            };
            let (tree, _) = apply_cuts(&ctx, c, whole)?;
            out.push(match taken {
                Taken::Cuts => tree,
                Taken::CutsAndSlots => apply_tab_slots(&ctx, c, tree, 0.0, &[])?.0,
            });
        }
    }
    Ok(out)
}

fn the<'m>(
    model: &'m EvaluatedModel,
    id: &str,
) -> Result<(ProduceCtx<'m>, &'m EvalComponent), SolidError> {
    let c = (model.components.iter().find(|c| c.id == id)).ok_or_else(|| {
        SolidError::new(
            SolidErrorKind::InvalidRequest,
            format!("the rocket has no component `{id}`"),
        )
    })?;
    let ctx = ProduceCtx {
        model,
        tolerance_mm: FIT_MM,
    };
    Ok((ctx, c))
}

/// The solids of one component, copy by copy, in the rocket's axes.
pub(super) struct Each {
    pub instances: usize,
    pub bodies: usize,
    pub solids: Vec<One>,
}

/// One body of one copy, both counted from 0.
pub(super) struct One {
    pub instance: usize,
    pub body: usize,
    pub solid: ComponentSolid,
    pub cuts: u32,
    pub slots: u32,
}

/// Every copy of the component `id` as a solid of its own, as an export with
/// `instances: all` has them. `slots`: how much wider than a fin tab its slot is
/// on each side; `None` cuts none.
pub(super) fn each(
    model: &EvaluatedModel,
    id: &str,
    slots: Option<f64>,
) -> Result<Each, SolidError> {
    let (ctx, c) = the(model, id)?;
    let part = produce(&ctx, c)?;
    let mut out = Each {
        instances: part.instances.len(),
        bodies: part.bodies.len(),
        solids: Vec::new(),
    };
    for (i, m) in part.instances.iter().enumerate() {
        for (k, body) in part.bodies.iter().enumerate() {
            let Some(whole) = part.body_at(k, i) else {
                continue;
            };
            let (tree, cuts) = apply_cuts(&ctx, c, whole)?;
            let (tree, slots) = match slots {
                Some(clearance) => apply_tab_slots(&ctx, c, tree, clearance, &[])?,
                None => (tree, 0),
            };
            let (tree, at) = match cuts + slots {
                0 => (body, *m),
                _ => (&tree, STAY),
            };
            out.solids.push(One {
                instance: i,
                body: k,
                solid: ComponentSolid {
                    name: String::new(),
                    program: program(c, tree)?,
                    copies: vec![at],
                },
                cuts,
                slots,
            });
        }
    }
    Ok(out)
}

/// `tree` as the worker follows it. Its faces are named after the nodes, and a
/// face of the first copy is called the same however many copies there are.
fn program(c: &EvalComponent, tree: &Node) -> Result<SolidProgram, SolidError> {
    let program = brep::lower(tree, FIT_MM)?;
    let read = (serde_json::to_value(&program)).and_then(serde_json::from_value::<SolidProgram>);
    let mut program = read.map_err(|e| {
        SolidError::new(
            SolidErrorKind::Unsupported,
            format!("the CAD worker does not take its shape: {e}"),
        )
        .for_component(c.id.clone())
    })?;
    let copied = format!("{}/instance-", c.id);
    for op in &mut program.ops {
        if let SolidOp::Mark { node, .. } = op
            && let Some(rest) = node.strip_prefix(&copied)
        {
            let rest = rest.split_once('/').map_or("", |(_, r)| r);
            *node = match rest {
                "" => c.id.clone(),
                r => format!("{}/{r}", c.id),
            };
        }
    }
    Ok(program)
}

/// The rocket told from the station `x` (m) instead of the nose tip, so that what
/// is made of a component does not change when all of it moves along. Rounded to
/// a nanometre: a difference of two stations has bits of its own at the end.
pub(super) fn from_station(mut model: EvaluatedModel, x: f64) -> EvaluatedModel {
    let from = |v: f64| ((v - x) * 1e9).round() / 1e9 + 0.0;
    for c in &mut model.components {
        c.x_fore = from(c.x_fore);
        c.x_aft = from(c.x_aft);
        for a in &mut c.anchors {
            a.x = from(a.x);
        }
    }
    model
}

/// `m`, without the bits that composing it left at the end.
pub(super) fn settled(m: &Motion) -> Motion {
    m.map(|r| r.map(|v| (v * 1e9).round() / 1e9 + 0.0))
}

/// Each of `ids` that has a solid, in the rocket's own axes. One that has none
/// is left out: the feature that names it then says that it is not there.
pub(super) fn in_rocket<'a>(
    model: &EvaluatedModel,
    ids: impl IntoIterator<Item = &'a str>,
) -> Vec<ComponentShape> {
    let ids: BTreeMap<&str, ()> = ids.into_iter().map(|id| (id, ())).collect();
    (ids.keys())
        .filter_map(|id| shape(model, id, &STAY, Taken::Cuts).ok())
        .collect()
}

/// `p` the way the worker writes a motion, in mm.
pub(super) fn motion(p: &PartPose) -> Motion {
    [0, 1, 2].map(|i| {
        let [x, y, z] = p.turn[i];
        [x, y, z, p.at[i] * 1000.0]
    })
}

/// The way back from where `m` leads.
pub(super) fn back(m: &Motion) -> Motion {
    let turned = [0, 1, 2].map(|k| m.map(|r| r[k]));
    [0, 1, 2].map(|i| {
        let [x, y, z] = turned[i];
        let at = -(x * m[0][3] + y * m[1][3] + z * m[2][3]);
        [x, y, z, at + 0.0]
    })
}
