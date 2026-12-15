//! Producers: one function per exportable component kind that builds the
//! solid tree of one component from the evaluated model and `rw-geom`'s typed
//! contours (R1.4).
//!
//! A producer returns a [`Part`]: the trees of one instance in the part
//! frame, and the transform of each instance into the body frame. The part
//! frame is fixed per family so that [`crate::place`] can stand a part up
//! with one rule:
//! - revolved parts (tubes, rings, bulkheads, nose cones, transitions, tanks,
//!   launch lugs, the tubes of a tube fin set): the part's axis is +X, fore
//!   towards -X;
//! - fins: flat, chord along +X (leading edge first), span along +Y from the
//!   root at `y = 0`, the tab below it, thickness centred on `z = 0`; no cant
//!   and a straight root. Cant enters only through the instance transforms;
//! - rail buttons: axis along +Z, base on `z = 0`.
//!
//! Lengths become millimetres here, once, through [`crate::tree::mm`];
//! angles go through [`crate::tree::snap_angle`] and every rotation is
//! rebuilt from its angle with the deterministic rotations of
//! [`crate::tree`].
//!
//! Three hooks change a finished tree. They are called by [`mod@crate::plan`] in
//! this order, and return the tree unchanged until their step lands:
//! [`apply_cuts`] (R1.6), [`apply_tab_slots`] (R1.8), [`apply_fuse`] (R2.3).

pub mod cut;
pub mod fin;
pub mod revolved;
pub mod shell;
pub mod slot;
pub mod small;

use rw_model::{ComponentType, EvalComponent, EvaluatedModel};

use crate::error::{SolidError, SolidErrorKind};
use crate::place::Rest;
use crate::plan::Topology;
use crate::tree::{Mat34, Node};

/// What every producer and hook is given.
#[derive(Debug, Clone, Copy)]
pub struct ProduceCtx<'a> {
    pub model: &'a EvaluatedModel,
    /// Chord tolerance, millimetres: sampled curves are asked of `rw-geom`
    /// at this tolerance.
    pub tolerance_mm: f64,
}

/// One component as solid trees.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// The component's id.
    pub id: String,
    /// One tree per connected body of one instance, fore to aft, in the part
    /// frame. Nearly always one; a nose cone whose shell and shoulder do not
    /// share material gives two, and they are never unioned.
    pub bodies: Vec<Node>,
    /// The expected topology of each body, in the same order.
    pub expect: Vec<Topology>,
    /// Part frame to body frame, one per instance in model order.
    pub instances: Vec<Mat34>,
    /// The side the part rests on in `print` placement.
    pub rest: Rest,
    /// The largest radius of the part about the body axis, millimetres, when
    /// it is coaxial with the body: what R3.2's shared segment count is
    /// taken from. `None` for a part off the axis (a fin, a lug, a button).
    pub coaxial_radius_mm: Option<f64>,
}

/// The kinds that can be exported as parts (R1.5).
pub const EXPORTABLE: &[ComponentType] = &[
    ComponentType::NoseCone,
    ComponentType::BodyTube,
    ComponentType::Transition,
    ComponentType::TrapezoidalFinSet,
    ComponentType::EllipticalFinSet,
    ComponentType::FreeformFinSet,
    ComponentType::TubeFinSet,
    ComponentType::InnerTube,
    ComponentType::Coupler,
    ComponentType::CenteringRing,
    ComponentType::Bulkhead,
    ComponentType::EngineBlock,
    ComponentType::LaunchLug,
    ComponentType::RailButton,
    ComponentType::Tank,
];

/// True when components of this kind can be exported as parts. Parachutes,
/// streamers, shock cords and mass components cannot: asked for by id they
/// are an error, and as children they are skipped with a reason.
/// cite: n/a exportable kind table, no physics
#[must_use]
pub fn exportable(kind: ComponentType) -> bool {
    EXPORTABLE.contains(&kind)
}

/// Builds the part of one component: the kind dispatch. A kind that is not
/// [`exportable`] is a [`NotExportable`] error naming the component, as is a
/// part whose solid has no volume (a tube with no wall). Cut children, tab
/// slots and fuse extensions are not in the result; the hooks add them.
///
/// [`NotExportable`]: SolidErrorKind::NotExportable
/// cite: n/a dispatch to the producer of each kind (producers cite their shapes)
pub fn produce(ctx: &ProduceCtx<'_>, component: &EvalComponent) -> Result<Part, SolidError> {
    use ComponentType as T;
    let kind = component.shape.component_type();
    let part = match kind {
        T::BodyTube => revolved::body_tube(ctx, component),
        T::InnerTube => revolved::inner_tube(ctx, component),
        T::Coupler => revolved::coupler(ctx, component),
        T::CenteringRing => revolved::centering_ring(ctx, component),
        T::Bulkhead => revolved::bulkhead(ctx, component),
        T::EngineBlock => revolved::engine_block(ctx, component),
        T::NoseCone => shell::nose_cone(ctx, component),
        T::Transition => shell::transition(ctx, component),
        T::Tank => shell::tank(ctx, component),
        T::TrapezoidalFinSet | T::EllipticalFinSet | T::FreeformFinSet => {
            fin::fin_set(ctx, component)
        }
        T::TubeFinSet => small::tube_fin_set(ctx, component),
        T::LaunchLug => small::launch_lug(ctx, component),
        T::RailButton => small::rail_button(ctx, component),
        T::Parachute | T::Streamer | T::ShockCord | T::MassComponent => Err(SolidError::new(
            SolidErrorKind::NotExportable,
            format!("a {} has no solid to export", kind.name()),
        )),
    };
    part.map_err(|e| {
        if e.component.is_some() {
            e
        } else {
            e.for_component(component.id.clone())
        }
    })
}

/// Subtracts every `cut = true` child of `parent`, at every instance of the
/// child, from `tree` (R1.6), and returns the tree with the number of
/// cutters applied. Until the cut step lands the tree comes back unchanged
/// with a count of 0.
/// cite: n/a boolean difference of child solids, no physics
pub fn apply_cuts(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    tree: Node,
) -> Result<(Node, u32), SolidError> {
    let _ = (ctx, parent);
    Ok((tree, 0))
}

/// Cuts a slot in `tree`, the solid of `parent`, for the tab of every fin
/// instance attached to it (R1.8), each grown by `clearance_mm` per side, and
/// returns the tree with the number of slots cut. Fin sets listed in
/// `merged` are joined to this parent in the same solid and get no slot.
/// Until the slot step lands the tree comes back unchanged with a count of 0.
/// cite: n/a boolean difference of tab footprints, no physics
pub fn apply_tab_slots(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    tree: Node,
    clearance_mm: f64,
    merged: &[String],
) -> Result<(Node, u32), SolidError> {
    let _ = (ctx, parent, clearance_mm, merged);
    Ok((tree, 0))
}

/// Extends `tree`, one placed instance of `child` in the body frame, into
/// its parent by the fuse depth so that a merge gives one connected part
/// (R2.3): a fin's root dropped along its whole chord, a rail button's base
/// sunk, a launch lug joined by a rib. Until the merge step lands the tree
/// comes back unchanged.
/// cite: n/a fuse extension of a child into its parent, no physics
pub fn apply_fuse(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    child: &EvalComponent,
    tree: Node,
) -> Result<Node, SolidError> {
    let _ = (ctx, parent, child);
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn produce_exportable_kinds_match_the_spec() {
        let names: Vec<&str> = EXPORTABLE.iter().map(|k| k.name()).collect();
        assert_eq!(
            names,
            [
                "nose_cone",
                "body_tube",
                "transition",
                "trapezoidal_fin_set",
                "elliptical_fin_set",
                "freeform_fin_set",
                "tube_fin_set",
                "inner_tube",
                "coupler",
                "centering_ring",
                "bulkhead",
                "engine_block",
                "launch_lug",
                "rail_button",
                "tank",
            ]
        );
        let not: Vec<&str> = ComponentType::ALL
            .iter()
            .filter(|k| !exportable(**k))
            .map(|k| k.name())
            .collect();
        assert_eq!(
            not,
            ["parachute", "streamer", "shock_cord", "mass_component"]
        );
    }
}
