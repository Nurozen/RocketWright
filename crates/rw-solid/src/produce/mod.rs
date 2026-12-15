//! Producers: one function per exportable component kind that builds the
//! solid tree of one component from the evaluated model and `rw-geom`'s typed
//! contours (R1.4).
//!
//! A producer returns a [`Part`]: the trees of one instance in the part
//! frame, and the transform of each instance into the body frame. The part
//! frame is fixed per family so that [`crate::place`] can stand a part up
//! with one rule:
//! - revolved parts (tubes, rings, bulkheads, nose cones, transitions, tanks,
//!   launch lugs, the tubes of a tube fin set): the part's axis is +X and
//!   `x` is already the body-frame station, fore towards -X. An instance
//!   transform is then only the shift off the body axis ([`axis_instances`]),
//!   and a part on the axis has the identity: its tree carries no transform,
//!   so its aft end stays one exact number and stands on exactly `z = 0`;
//! - fins: flat, chord along +X (leading edge first), span along +Y from the
//!   root at `y = 0`, the tab below it, thickness centred on `z = 0`; no cant
//!   and a straight root. Cant enters only through the instance transforms;
//! - rail buttons: axis along +Z, base on `z = 0`.
//!
//! Lengths become millimetres here, once, through [`crate::tree::mm`];
//! angles go through [`crate::tree::snap_angle`] and every rotation is
//! rebuilt from its angle with the deterministic rotations of
//! [`crate::tree`]. Nothing here reads a rotation, a sine or a cosine that
//! model evaluation computed.
//!
//! Three hooks change a finished tree, in this order: [`apply_cuts`]
//! (R1.6), [`apply_tab_slots`] (R1.8), [`apply_fuse`] (R2.3). [`mod@crate::plan`]
//! calls the first two for a part exported on its own; [`mod@crate::fuse`]
//! calls them for each member of a merge and extends the members itself.

pub mod cut;
pub mod fin;
pub mod revolved;
pub mod shell;
pub mod slot;
pub mod small;

use rw_geom::det;
use rw_model::{ComponentType, EvalComponent, EvaluatedModel};

use crate::error::{SolidError, SolidErrorKind};
use crate::place::Rest;
use crate::plan::Topology;
use crate::tree::{IDENTITY, Mat34, Node, Op, mm, snap_angle, snap_mm, translation};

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

impl Part {
    /// Body `body` of instance `instance` (both from 0) in the body frame:
    /// the body itself when the instance transform is the identity, and
    /// otherwise the body under a transform node named
    /// `<body id>/instance-<n>`, `n` from 1. `None` when there is no such
    /// body or instance.
    /// cite: n/a tree wrapper, no physics
    #[must_use]
    pub fn body_at(&self, body: usize, instance: usize) -> Option<Node> {
        let node = self.bodies.get(body)?.clone();
        let m = *self.instances.get(instance)?;
        if m == IDENTITY {
            return Some(node);
        }
        Some(Node {
            id: format!("{}/instance-{}", node.id, instance + 1),
            source: node.source.clone(),
            op: Op::Transform {
                m,
                child: Box::new(node),
            },
        })
    }
}

/// Part frame to body frame for every instance of a part that is built on
/// its own axis at its own station (a tube, a ring, a disc), in model order:
/// a pure shift, since such a part looks the same at any roll. The shift is
/// the model's instance offset plus the component's radial offset turned by
/// the instance's roll, `Rx(roll) (0, radial, 0)`, on the 1e-6 mm grid. A
/// part on the body axis gets the identity.
/// cite: n/a instance placement, `p_body = Rx(roll) p_local + offset` (docs/frames.md)
#[must_use]
pub fn axis_instances(c: &EvalComponent) -> Vec<Mat34> {
    let radial = mm(c.radial);
    let one = |roll: f64, offset: [f64; 3]| {
        let (sin, cos) = det::sin_cos(snap_angle(c.roll + roll));
        translation([
            snap_mm(mm(offset[0])),
            snap_mm(radial * cos + mm(offset[1])),
            snap_mm(radial * sin + mm(offset[2])),
        ])
    };
    if c.instances.is_empty() {
        return vec![one(0.0, [0.0; 3])];
    }
    c.instances.iter().map(|i| one(i.roll, i.offset)).collect()
}

/// True when the transform shifts nothing sideways off the X axis.
/// cite: n/a transform test, no physics
#[must_use]
pub fn on_body_axis(m: &Mat34) -> bool {
    m[1][3] == 0.0 && m[2][3] == 0.0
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
/// child, from `tree` (R1.6), and returns the tree with the number of cut
/// child instances subtracted. `tree` is one body of one instance of
/// `parent` in the body frame ([`Part::body_at`]). With nothing to cut it
/// comes back unchanged with a count of 0; otherwise it is the base of a
/// difference named `<tree id>/cut`. The rules are [`cut::cut_children`]'s.
/// cite: n/a boolean difference of child solids, no physics
pub fn apply_cuts(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    tree: Node,
) -> Result<(Node, u32), SolidError> {
    cut::cut_children(ctx, parent, tree)
}

/// Cuts a slot in `tree`, one body of `parent` in the body frame with its
/// cuts already applied, for the tab of every fin instance attached to it
/// (R1.8), each grown by `clearance_mm` per side, and returns the tree with
/// the number of slots cut. Fin sets listed in `merged` are joined to this
/// parent in the same solid and get no slot. Call it only when the
/// `tab_slots` option is on. With no slot the tree comes back unchanged with
/// a count of 0; otherwise it is the base of a difference named
/// `<tree id>/slotted`. The rules are [`slot::tab_slots`]'s.
/// cite: n/a boolean difference of tab footprints, no physics
pub fn apply_tab_slots(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    tree: Node,
    clearance_mm: f64,
    merged: &[String],
) -> Result<(Node, u32), SolidError> {
    slot::tab_slots(ctx, parent, tree, clearance_mm, merged)
}

/// Extends `tree`, one placed instance of `child` in the body frame, into
/// its parent by the fuse depth so that a merge gives one connected part
/// (R2.3): a fin's root dropped along its whole chord, a rail button's base
/// sunk, a launch lug joined by a rib. A child with no extension comes back
/// unchanged. The rules are [`crate::fuse::extend`]'s; [`crate::fuse::merge`]
/// applies the same extensions to a whole selection.
/// cite: n/a fuse extension of a child into its parent, no physics
pub fn apply_fuse(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    child: &EvalComponent,
    tree: Node,
) -> Result<Node, SolidError> {
    crate::fuse::extend(ctx, parent, child, tree)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Contour2, apply};
    use serde_json::json;
    use std::f64::consts::{FRAC_PI_2, PI};

    /// A 6 mm disc of 18 mm diameter at station 314 mm, `radial` off the
    /// axis, with the given `(roll, offset)` instances.
    fn disc(radial: f64, roll: f64, instances: &[(f64, [f64; 3])]) -> EvalComponent {
        let instances: Vec<_> = instances
            .iter()
            .enumerate()
            .map(|(k, (roll, offset))| json!({ "index": k, "offset": offset, "roll": roll }))
            .collect();
        serde_json::from_value(json!({
            "id": "vents", "name": "vents", "parent": "ring", "children": [],
            "containment": "inner", "aero": false, "cut": true,
            "x_fore": 0.314, "x_aft": 0.32, "radial": radial, "roll": roll,
            "instances": instances, "anchors": [],
            "shape": { "type": "bulkhead", "length": 0.006, "od": 0.018 }
        }))
        .unwrap()
    }

    #[test]
    fn produce_axis_instances_are_shifts_on_the_grid() {
        // On the axis: the identity, whatever the roll.
        assert_eq!(
            axis_instances(&disc(0.0, 1.0, &[(0.3, [0.0; 3])])),
            [IDENTITY]
        );
        assert_eq!(axis_instances(&disc(0.0, 0.0, &[])), [IDENTITY]);
        // 33 mm out, three round from +Z: a quarter turn puts the first
        // exactly on Z, though cos of the rounded angle is not exactly 0.
        let third = 2.0 * PI / 3.0;
        let c = disc(
            0.033,
            0.0,
            &[
                (FRAC_PI_2, [0.0; 3]),
                (FRAC_PI_2 + third, [0.0; 3]),
                (FRAC_PI_2 + 2.0 * third, [0.0; 3]),
            ],
        );
        let m = axis_instances(&c);
        assert_eq!(m[0], translation([0.0, 0.0, 33.0]));
        assert!(
            m[0].iter()
                .flatten()
                .all(|v| *v != 0.0 || v.is_sign_positive())
        );
        assert_eq!(m[1], translation([0.0, -28.578_838, -16.5]));
        assert_eq!(m[2], translation([0.0, 28.578_838, -16.5]));
        // The component's own roll adds to each instance's, and an instance
        // offset adds to the turned radial offset.
        let c = disc(0.01, FRAC_PI_2, &[(FRAC_PI_2, [0.002, 0.0, 0.001])]);
        assert_eq!(axis_instances(&c), [translation([2.0, -10.0, 1.0])]);
        for m in axis_instances(&c) {
            assert!(!on_body_axis(&m));
        }
        assert!(on_body_axis(&translation([5.0, 0.0, 0.0])));
        assert!(!on_body_axis(&translation([0.0, 0.0, 1.0e-6])));
    }

    #[test]
    fn produce_body_at_wraps_only_a_moved_instance() {
        let body = Node::new(
            "vents",
            Some("vents"),
            Op::Revolve {
                profile: Contour2::Circle {
                    center: [317.0, 20.0],
                    r: 3.0,
                },
            },
        );
        let part = Part {
            id: "vents".into(),
            bodies: vec![body.clone()],
            expect: vec![Topology::SIMPLE],
            instances: vec![IDENTITY, translation([0.0, 0.0, 33.0])],
            rest: Rest::AftDown,
            coaxial_radius_mm: None,
        };
        assert_eq!(part.body_at(0, 0), Some(body.clone()));
        let moved = part.body_at(0, 1).unwrap();
        assert_eq!(moved.id, "vents/instance-2");
        assert_eq!(moved.source.as_deref(), Some("vents"));
        let Op::Transform { m, child } = moved.op else {
            panic!("a moved instance is a transform");
        };
        assert_eq!(apply(&m, [317.0, 0.0, 0.0]), [317.0, 0.0, 33.0]);
        assert_eq!(*child, body);
        assert_eq!(part.body_at(1, 0), None);
        assert_eq!(part.body_at(0, 2), None);
    }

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
