//! Custom parts in the rocket: what a component of `type = "part"` comes to,
//! and in what order components are placed so that it can be worked out.
//!
//! A part's row may depend on the shape and place of other components
//! ([`super::USES_COMPONENT`]), and its own length moves what is attached to
//! it. So a component a part is made with is placed before the part, as an
//! attachment is placed before what hangs on it, and so is what a part is
//! mounted on. A part that hangs on something it is also cut with has no place
//! to start from: it is `cyclic`.

use std::collections::{BTreeMap, BTreeSet};

use rw_units::QtyRaw;
use serde_json::Value;

use super::mount::{mount_of, mounted_on};
use super::{
    LockedPart, Overrides, PartLock, Resolver, USES_COMPONENT, USES_PART, digest, rounded,
};
use crate::anchors::extent;
use crate::attach::Tree;
use crate::diag::{self, Diagnostic};
use crate::expr::Val;
use crate::shape::Fields;
use crate::types::{
    AnchorKind, Component, ComponentKind, CustomPart, EvalComponent, EvalInstance, EvalParam,
    EvalShape, ParamValue, PartBox, PartRow, PartStatus, PlacedPart,
};

/// What a component looks like to a part that is made with it: its shape and
/// place, and the components that cut it.
pub(crate) struct Look<'a> {
    pub shape: &'a EvalShape,
    pub x_fore: f64,
    pub radial: f64,
    pub roll: f64,
    pub instances: &'a [EvalInstance],
    /// What decides how far out it stands, when it does not say so itself
    /// ([`ground`]).
    pub ground: Option<Value>,
    /// In order along the axis.
    pub cuts: Vec<&'a str>,
}

/// Gives the look of a component, `None` when there is none of that id.
pub(crate) type LookOf<'a> = dyn Fn(&str) -> Option<Look<'a>> + 'a;

/// What the radius is made from at which a component without one stands on its
/// body: a fin set, and whatever else is on a surface at radius 0. Who makes the
/// solid finds that radius on the outline of the body (`host_radius` of
/// `rw-geom`), under the middle of the component. `holders`: the shape and the
/// station of what it is attached to, and of what holds that, outwards.
///
/// `None` for all others, whose keys are as they were before this was in them.
pub(crate) fn ground<'a>(
    shape: &EvalShape,
    x_fore: f64,
    on_surface: bool,
    holders: impl Iterator<Item = (&'a EvalShape, f64)>,
) -> Option<Value> {
    let fins = matches!(
        shape,
        EvalShape::TrapezoidalFinSet { .. }
            | EvalShape::EllipticalFinSet { .. }
            | EvalShape::FreeformFinSet { .. }
    );
    if !fins && !on_surface {
        return None;
    }
    // To a picometre, as in [`solid_digest`].
    let holders = holders.map(|(s, x)| (s, ((x - x_fore) * 1e12).round() / 1e12));
    let holders: Vec<(&EvalShape, f64)> = holders.collect();
    // The same all along a tube, however long that is. Past its end, and on a
    // cone, it is a matter of where.
    if let Some((EvalShape::BodyTube { od, length, .. }, x)) = holders.first()
        && *x <= 0.0
        && extent(shape) <= x + length
    {
        return serde_json::to_value(od).ok();
    }
    serde_json::to_value(holders).ok()
}

/// The look of a component of an evaluated model.
pub(super) fn look_in<'a>(components: &'a [EvalComponent], id: &str) -> Option<Look<'a>> {
    let find = |id: &str| components.iter().find(|c| c.id == id);
    let c = find(id)?;
    let holders = std::iter::successors(Some(c), |c| find(c.parent.as_deref()?));
    let on_surface = c.containment == AnchorKind::Surface && c.radial <= 0.0;
    Some(Look {
        shape: &c.shape,
        ground: ground(
            &c.shape,
            c.x_fore,
            on_surface,
            holders.skip(1).map(|h| (&h.shape, h.x_fore)),
        ),
        x_fore: c.x_fore,
        radial: c.radial,
        roll: c.roll,
        instances: &c.instances,
        cuts: (c.children.iter())
            .filter(|k| find(k).is_some_and(|k| k.cut))
            .map(String::as_str)
            .collect(),
    })
}

/// What a component looks like from outside, for a part that is cut with it
/// or drawn from it: its shape, the components that cut it, and where they all
/// sit, which for fins is where their body has its surface. Not its mass, its name or its finish.
pub(crate) fn shape_digest(look: &LookOf<'_>, id: &str) -> Option<String> {
    let mut out = String::new();
    describe(look, id, &mut out)?;
    Some(digest("rw-shape", [out.as_str()]))
}

fn describe(look: &LookOf<'_>, id: &str, out: &mut String) -> Option<()> {
    let c = look(id)?;
    let place = (c.x_fore, c.radial, c.roll, c.instances);
    let made = match c.shape {
        // Its key says what it is, and its corner where that is.
        EvalShape::Part(p) => {
            let corner = p.solid.as_ref().map(|s| s.min);
            match p.mounted() {
                Some(pose) => serde_json::to_value(((&p.key, corner, pose), place)),
                None => serde_json::to_value(((&p.key, corner), place)),
            }
        }
        // A tuple of five, as it was before a part could be placed: the keys
        // of rows already kept depend on it.
        shape => serde_json::to_value((shape, place.0, place.1, place.2, place.3)),
    };
    canonical(&made.ok()?, out);
    if let Some(ground) = &c.ground {
        canonical(ground, out);
    }
    for cut in c.cuts {
        describe(look, cut, out);
    }
    Some(())
}

/// What the faces of a component are made by, told from its fore end: its shape
/// and what cuts it. A component that only slides along the rocket keeps it.
pub(crate) fn solid_digest(look: &LookOf<'_>, id: &str) -> Option<String> {
    let c = look(id)?;
    let mut out = String::new();
    let mut add = |c: &Look<'_>, from: f64| {
        // To a picometre: the last bits of a difference are the stations'.
        let x = ((c.x_fore - from) * 1e12).round() / 1e12;
        let made = serde_json::to_value((c.shape, x, c.radial, c.roll, c.instances));
        canonical(&made.ok()?, &mut out);
        if let Some(ground) = &c.ground {
            canonical(ground, &mut out);
        }
        Some(())
    };
    add(&c, c.x_fore)?;
    for cut in &c.cuts {
        add(&look(cut)?, c.x_fore);
    }
    Some(digest("rw-solid", [out.as_str()]))
}

/// JSON with sorted keys and numbers of [`super::KEY_DIGITS`] digits.
fn canonical(v: &Value, out: &mut String) {
    use std::fmt::Write;
    match v {
        Value::Number(n) => {
            let x = n.as_f64().unwrap_or(f64::NAN);
            let _ = write!(out, "{:?},", rounded(x, super::KEY_DIGITS));
        }
        Value::Array(items) => {
            out.push('[');
            items.iter().for_each(|v| canonical(v, out));
            out.push(']');
        }
        Value::Object(m) => {
            let sorted: BTreeMap<&String, &Value> = m.iter().collect();
            out.push('{');
            for (k, v) in sorted {
                let _ = write!(out, "{k:?}:");
                canonical(v, out);
            }
            out.push('}');
        }
        other => {
            let _ = write!(out, "{other},");
        }
    }
}

/// The components the part `document` is made with, itself or through the parts
/// it is made with.
fn tools<'l>(lock: &'l PartLock, document: &'l str) -> BTreeSet<&'l str> {
    let mut out = BTreeSet::new();
    let (mut open, mut seen) = (vec![document], BTreeSet::new());
    while let Some(d) = open.pop() {
        if !seen.insert(d) {
            continue;
        }
        for u in lock.parts.get(d).into_iter().flat_map(|p| &p.uses) {
            if let Some(other) = u.strip_prefix(USES_PART) {
                open.push(other);
            } else {
                out.extend(u.strip_prefix(USES_COMPONENT));
            }
        }
    }
    out
}

/// The order to place components in.
pub(crate) struct PlaceOrder {
    pub ids: Vec<String>,
    /// Parts made with something whose place depends on the part itself.
    pub cyclic: BTreeSet<String>,
    /// Parts mounted on such a thing.
    pub mounted_in_circle: BTreeSet<String>,
}

/// `tree.order`, with what a part is made with, and mounted on, before the
/// part.
pub(crate) fn place_order(
    tree: &Tree,
    components: &BTreeMap<String, Component>,
    lock: &PartLock,
) -> PlaceOrder {
    struct Walk<'a> {
        tree: &'a Tree,
        components: &'a BTreeMap<String, Component>,
        lock: &'a PartLock,
        done: BTreeSet<&'a str>,
        out: PlaceOrder,
    }
    impl<'a> Walk<'a> {
        /// What `id` hangs on.
        fn hangs_on(&self, id: &str) -> impl Iterator<Item = &'a str> + use<'a> {
            let node = self.tree.nodes.get(id);
            let target = node.and_then(|n| n.target.as_ref()).map(|t| t.0.as_str());
            let parent = node.and_then(|n| n.parent.as_deref());
            target.into_iter().chain(parent)
        }

        /// What the mount of `id` names.
        fn mounted_on(&self, id: &str) -> Option<&'a str> {
            mounted_on(mount_of(self.components.get(id)?)?)
        }

        /// What `id` is made with, and what cuts that, which is part of how it
        /// looks. Nothing for a component that is no custom part.
        fn made_with(&self, id: &str) -> Vec<&'a str> {
            let Some(ComponentKind::Part(p)) = self.components.get(id).map(|c| &c.kind) else {
                return Vec::new();
            };
            let mut out: Vec<&'a str> = tools(self.lock, &p.document).into_iter().collect();
            let mut at = 0;
            while let Some(tool) = out.get(at) {
                for child in self.tree.children(tool) {
                    // By way of the map, for a name that lives as long.
                    if let Some((child, c)) = self.components.get_key_value(child)
                        && c.is_cut()
                        && !out.contains(&child.as_str())
                    {
                        out.push(child);
                    }
                }
                at += 1;
            }
            out
        }

        /// Whether `from` has to be placed after `to`.
        fn waits_for(&self, from: &'a str, to: &str) -> bool {
            let (mut open, mut seen) = (vec![from], BTreeSet::new());
            while let Some(id) = open.pop() {
                if id == to {
                    return true;
                }
                if seen.insert(id) {
                    open.extend(self.hangs_on(id));
                    open.extend(self.mounted_on(id));
                    open.extend(self.made_with(id));
                }
            }
            false
        }

        /// The attachments are a tree, so every circle goes through something
        /// a part is made with or mounted on. Leaving those steps out leaves an
        /// order.
        fn visit(&mut self, id: &'a str) {
            if !self.tree.nodes.contains_key(id) || !self.done.insert(id) {
                return;
            }
            for on in self.hangs_on(id) {
                self.visit(on);
            }
            for tool in self.made_with(id) {
                if self.waits_for(tool, id) {
                    self.out.cyclic.insert(id.to_owned());
                } else {
                    self.visit(tool);
                }
            }
            if let Some(on) = self.mounted_on(id) {
                if self.waits_for(on, id) {
                    self.out.mounted_in_circle.insert(id.to_owned());
                } else {
                    self.visit(on);
                }
            }
            self.out.ids.push(id.to_owned());
        }
    }
    let mut walk = Walk {
        tree,
        components,
        lock,
        done: BTreeSet::new(),
        out: PlaceOrder {
            ids: Vec::new(),
            cyclic: BTreeSet::new(),
            mounted_in_circle: BTreeSet::new(),
        },
    };
    for id in &tree.order {
        walk.visit(id);
    }
    walk.out
}

/// What the evaluation of one component knows of custom parts.
pub(crate) struct Known<'a> {
    pub lock: &'a PartLock,
    /// The components placed so far.
    pub look: &'a LookOf<'a>,
    pub cyclic: bool,
}

/// The box of the row that was built from the most like `inputs`: rows do not
/// say when they were built, and those of other values are another component's.
fn last_box(part: &LockedPart, inputs: &BTreeMap<String, String>) -> Option<PartBox> {
    let mut best: Option<(usize, &PartRow)> = None;
    for r in part.rows.iter().filter(|r| r.bodies > 0) {
        let same = (r.inputs.iter()).filter(|(k, v)| inputs.get(*k) == Some(v));
        let n = same.count();
        if best.is_none_or(|(most, _)| n > most) {
            best = Some((n, r));
        }
    }
    best.map(|(_, r)| PartBox {
        min: r.min,
        max: r.max,
    })
}

/// The part the component `id` places: its values, and the row of the lock
/// they lead to. A document that is not there, or a value that cannot be read,
/// leaves it without a key: it is never taken for the part at its defaults.
pub(crate) fn place(id: &str, c: &CustomPart, known: &Known<'_>, f: &mut Fields) -> PlacedPart {
    let mut out = PlacedPart {
        document: c.document.clone(),
        params: BTreeMap::new(),
        status: PartStatus::Pending,
        key: None,
        mass: (c.mass.as_ref()).map(|m| f.at(m, &format!("c.{id}.mass"))),
        solid: None,
        last_box: None,
        mount: None,
    };
    let Some(part) = known.lock.parts.get(&c.document) else {
        let ids: Vec<String> = known.lock.parts.keys().map(|k| format!("`{k}`")).collect();
        f.diags.push(
            Diagnostic::new(
                diag::E_PART_UNKNOWN,
                format!("/c/{id}/document"),
                format!("the project has no part `{}`", c.document),
            )
            .with_hint(if ids.is_empty() {
                "make it first (part_edit with create_part), then place it".to_owned()
            } else {
                format!("use one of {}, or make it first", ids.join(", "))
            }),
        );
        return out;
    };
    let mut overrides = Overrides::new();
    let mut whole = true;
    for (name, value) in &c.params {
        let ptr = format!("/c/{id}/params/{name}");
        let Some(p) = part.params.get(name) else {
            let names: Vec<String> = part.params.keys().map(|k| format!("`{k}`")).collect();
            f.diags.push(
                Diagnostic::new(
                    diag::E_PART_PARAM,
                    ptr,
                    format!("the part `{}` has no parameter `{name}`", c.document),
                )
                .with_hint(if names.is_empty() {
                    format!("it has none; take it out (`rw set c.{id}.params.{name} --unset`)")
                } else {
                    format!(
                        "its parameters are {}; take `{name}` out (`rw set c.{id}.params.{name} \
                         --unset`), or give part_place the right one, which takes it out",
                        names.join(", ")
                    )
                }),
            );
            whole = false;
            continue;
        };
        let raw = match value {
            ParamValue::Number(x) => QtyRaw::Number(*x),
            ParamValue::Text(t) => QtyRaw::Text(t.clone()),
            ParamValue::Bool(b) => QtyRaw::Text(b.to_string()),
        };
        match f.raw(&raw, p.dim, Some(&format!("c.{id}.params.{name}")), &ptr) {
            Some(value) => {
                overrides.insert(name.clone(), Val::new(value, p.dim.dimension()));
                out.params
                    .insert(name.clone(), EvalParam { value, dim: p.dim });
            }
            None => whole = false,
        }
    }
    if !whole {
        return out;
    }
    if known.cyclic {
        out.status = PartStatus::Cyclic;
        f.diags.push(
            Diagnostic::new(
                diag::E_PART_CYCLE,
                format!("/c/{id}/document"),
                format!("`{id}` is made with a component whose place depends on `{id}` itself",),
            )
            .with_hint("attach one of them to something else, or make the part without it"),
        );
        return out;
    }
    let shape = |id: &str| shape_digest(known.look, id);
    let mut resolver = Resolver::new(known.lock, &mut f.scope, &shape);
    let found = resolver.look_up(&c.document, &overrides);
    if found.status == PartStatus::Pending {
        let inputs = resolver.inputs(&c.document, &overrides).unwrap_or_default();
        out.last_box = last_box(part, &inputs);
    }
    out.status = found.status;
    out.key = found.key;
    out.solid = found.row.map(Into::into);
    out
}
