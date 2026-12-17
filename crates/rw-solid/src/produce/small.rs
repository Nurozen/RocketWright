//! Small parts off the body axis: `launch_lug`, `rail_button` and the tubes
//! of a `tube_fin_set`.
//!
//! - A launch lug and a tube fin are thick-walled tubes (R1.10): one revolve
//!   of `rw-geom`'s typed tube meridian, built as [`super::revolved`] builds
//!   a tube, its axis along +X with the body-frame station in the profile.
//!   An instance transform is the shift from the body axis to the tube's
//!   own axis, so the tube is the same at any roll.
//! - A rail button is a spool (base, neck, flange) revolved about its own
//!   axis, built standing on its base: axis along +Z, foot on `z = 0`, which
//!   is how it rests on the bed (R2.5). An instance transform stands it on
//!   the body surface pointing outwards at its roll.
//!
//! Where the parts sit follows the model's geometry (`rw_geom::build`), so an
//! export sits where the viewport draws the part: the component's `radial`
//! when the model gives one, and otherwise the radius of the surface the
//! model stands it on (`surface_radius_mm`, also past the end of its
//! parent), plus half the tube's diameter for a lug or a tube fin.

use rw_geom::contours::host_radius;
use rw_geom::det;
use rw_geom::meridian::{model_outer, model_radius_at};
use rw_model::{EvalComponent, EvalShape};

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::sample::ARC_END_TOL_MM;
use crate::place::rest_for;
use crate::plan::Topology;
use crate::produce::revolved::meridian;
use crate::produce::{Part, ProduceCtx, on_body_axis};
use crate::tree::{
    Mat34, Node, Op, compose, contour_box, contour_mm, contour_moved, mm, quarter_turns_y, rot_x,
    snap_angle, snap_mm, translation,
};

/// A launch lug: a thick-walled tube beside the body, its axis `radial` out
/// from the body axis at the component's roll.
///
/// One body, a bare revolve in the part frame with the body-frame station in
/// its profile, named `<id>`; an instance transform per model instance that
/// shifts it out to its axis ([`tube_instances`]). Errors:
/// [`SolidErrorKind::InvalidRequest`] when `c` is not a launch lug;
/// [`SolidErrorKind::NotExportable`] when it has no material.
/// cite: n/a thick-walled tube as a revolved rectangle, no physics
pub fn launch_lug(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let EvalShape::LaunchLug { od, .. } = &c.shape else {
        return Err(wrong_kind("launch_lug", c));
    };
    let radial = tube_axis_radius_mm(ctx, c, *od);
    tube_part(ctx, c, tube_instances(c, radial, None))
}

/// A rail button: a spool (base, neck, flange) standing on the body.
///
/// One body (two when the neck has no diameter and so joins nothing: the
/// base, then the flange, `<id>-part<n>`), each the spool's revolve turned so
/// its axis is +Z with the foot on `z = 0`. An instance transform per model
/// instance stands it on the body: the axis along the body frame's +Y turned
/// by the roll, the foot at the base radius ([`button_base_radius_mm`]), the
/// spool centred on the component's mid station. Errors as [`launch_lug`].
/// cite: n/a revolve of the spool profile, no physics
pub fn rail_button(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let EvalShape::RailButton { .. } = &c.shape else {
        return Err(wrong_kind("rail_button", c));
    };
    let rest = rest_for(&c.shape)?;
    let contours = meridian(ctx, c)?;
    if contours.is_empty() {
        return Err(SolidError::new(
            SolidErrorKind::NotExportable,
            "the part has no volume: it needs a height and an outer diameter",
        ));
    }
    let several = contours.len() > 1;
    let mut bodies = Vec::with_capacity(contours.len());
    for (k, contour) in contours.iter().enumerate() {
        let profile = contour_mm(contour);
        let id = if several {
            format!("{}-part{}", c.id, k + 1)
        } else {
            c.id.clone()
        };
        if let Err(e) = profile.validate(ARC_END_TOL_MM) {
            return Err(SolidError::new(
                SolidErrorKind::InvalidTree,
                format!("the spool is not a closed outline once in millimetres: {e}"),
            )
            .at_node(id));
        }
        let spool = Node::new(format!("{id}/spool"), Some(&c.id), Op::Revolve { profile });
        bodies.push(Node::new(
            id,
            Some(&c.id),
            Op::Transform {
                m: spool_up(),
                child: Box::new(spool),
            },
        ));
    }
    let base = button_base_radius_mm(ctx, c);
    let station = mm(0.5 * (c.x_fore + c.x_aft));
    // Part frame to the frame of a button at roll 0: the spool's +Z becomes
    // the body frame's +Y, its foot at the base radius on the mid station.
    let local = compose(&translation([station, base, 0.0]), &Z_TO_Y);
    let one = |roll: f64, offset: [f64; 3]| {
        let shift = translation(offset.map(|v| snap_mm(mm(v))));
        compose(&shift, &compose(&rot_x(snap_angle(roll)), &local))
    };
    let instances = if c.instances.is_empty() {
        vec![one(c.roll, [0.0; 3])]
    } else {
        c.instances
            .iter()
            .map(|i| one(c.roll + i.roll, i.offset))
            .collect()
    };
    Ok(Part {
        id: c.id.clone(),
        expect: vec![Topology::SIMPLE; bodies.len()],
        bodies,
        instances,
        rest,
        coaxial_radius_mm: None,
    })
}

/// The tubes of a tube fin set (R1.10): one tube in the part frame, as a
/// launch lug is built, with an instance transform per tube. The model's
/// instances are used when there is one per tube; otherwise the tubes are
/// spread evenly round the body from the first instance's roll, as the
/// model's geometry spreads them. Errors as [`launch_lug`].
/// cite: n/a thick-walled tube as a revolved rectangle, no physics
pub fn tube_fin_set(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let EvalShape::TubeFinSet { count, od, .. } = &c.shape else {
        return Err(wrong_kind("tube_fin_set", c));
    };
    let radial = tube_axis_radius_mm(ctx, c, *od);
    tube_part(ctx, c, tube_instances(c, radial, Some(*count)))
}

/// Spool axis +X to +Z, exactly: the turn that stands a rail button on its
/// foot, the same turn [`crate::fuse`] gives the base's extension.
/// cite: n/a rigid transform, no physics
#[must_use]
pub fn spool_up() -> Mat34 {
    quarter_turns_y(-1)
}

/// `(x, y, z)` to `(x, z, -y)`, exactly: a quarter turn about +X that sends
/// +Z to +Y.
const Z_TO_Y: Mat34 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, -1.0, 0.0, 0.0],
];

/// The station of the middle of `c`'s length, metres: where the model
/// finds the surface a lug, a tube fin or a rail button stands on.
fn middle_of(c: &EvalComponent) -> f64 {
    match &c.shape {
        EvalShape::LaunchLug { length, .. } | EvalShape::TubeFinSet { length, .. } => {
            c.x_fore + 0.5 * length
        }
        _ => 0.5 * (c.x_fore + c.x_aft),
    }
}

/// The outer radius of the parent's own surface under the middle of `c`,
/// millimetres: the parent's outline at that station
/// (`rw_geom::meridian::model_outer`), so a lug, a tube fin or a rail
/// button on a nose or a transition has the surface under its middle. Where
/// the parent's outline does not reach that station, the radius the model
/// gives `c`'s `fore` anchor less `anchor_lift_mm` (the model puts a lug's
/// and a tube fin's anchors on the tube's axis, half its diameter out). 0
/// with no parent and no anchor. This is the surface a merge reaches into;
/// where `c` stands is [`surface_radius_mm`], the model's own rule, which
/// differs where `c`'s middle lies past the end of its parent.
/// cite: n/a parent surface radius from the model's outline, no physics
#[must_use]
pub fn host_radius_mm(parent: Option<&EvalComponent>, c: &EvalComponent) -> f64 {
    let middle = middle_of(c);
    if let Some(r) = parent.and_then(|p| model_radius_at(&model_outer(&p.shape), middle - p.x_fore))
    {
        return mm(r);
    }
    let lift = match &c.shape {
        EvalShape::LaunchLug { od, .. } | EvalShape::TubeFinSet { od, .. } => mm(0.5 * od),
        _ => 0.0,
    };
    c.anchors
        .iter()
        .find(|a| a.name == "fore")
        .map_or(0.0, |a| snap_mm(mm(a.r) - lift))
}

/// The radius, millimetres, of the surface the model stands `c` on, as the
/// viewport and mass place it (`rw_geom::contours::host_radius` at the
/// middle of `c`'s length): the parent's outline there; past its end the
/// first nose, tube or transition before `c` in model order that reaches
/// it; failing that the radius of `c`'s `fore` anchor as the model gives
/// it (on a lug's or a tube fin's axis, so the model then stands the tube
/// another half diameter out); else 0. One rule for a lug, a tube fin
/// set and a rail button, in a part alone and in the whole rocket.
/// cite: n/a placement from the model's outline, no physics
#[must_use]
pub fn surface_radius_mm(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> f64 {
    snap_mm(mm(host_radius(&ctx.model.components, c, middle_of(c))))
}

/// How far a rail button's foot is from the body axis, millimetres: the
/// component's `radial` when the model gives one, and otherwise the outer
/// radius of the body the model stands it on ([`surface_radius_mm`]).
/// cite: n/a placement from the model, no physics
#[must_use]
pub fn button_base_radius_mm(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> f64 {
    if c.radial > 0.0 {
        mm(c.radial)
    } else {
        surface_radius_mm(ctx, c)
    }
}

/// How far a lug's or a tube fin's axis is from the body axis, millimetres:
/// the component's `radial` when the model gives one, and otherwise the
/// radius the model stands it on ([`surface_radius_mm`]) plus half the
/// tube's outer diameter `od` (metres).
fn tube_axis_radius_mm(ctx: &ProduceCtx<'_>, c: &EvalComponent, od: f64) -> f64 {
    if c.radial > 0.0 {
        return mm(c.radial);
    }
    snap_mm(surface_radius_mm(ctx, c) + mm(0.5 * od))
}

/// Part frame to body frame for each tube, in model order: the shift
/// `Rx(roll) (0, radial, 0) + offset` on the 1e-6 mm grid, the tube looking
/// the same at any roll. With `count`, a model that does not list one
/// instance per tube has its tubes spread evenly from its first roll.
/// cite: n/a instance placement, `p_body = Rx(roll) p_local + offset` (docs/frames.md)
#[must_use]
pub fn tube_instances(c: &EvalComponent, radial_mm: f64, count: Option<u32>) -> Vec<Mat34> {
    let one = |roll: f64, offset: [f64; 3]| {
        let (sin, cos) = det::sin_cos(snap_angle(roll));
        translation([
            snap_mm(mm(offset[0])),
            snap_mm(radial_mm * cos + mm(offset[1])),
            snap_mm(radial_mm * sin + mm(offset[2])),
        ])
    };
    match count {
        Some(n) if c.instances.len() != n.max(1) as usize => {
            let n = n.max(1);
            let start = c.roll + c.instances.first().map_or(0.0, |i| i.roll);
            (0..n)
                .map(|k| {
                    one(
                        start + std::f64::consts::TAU * f64::from(k) / f64::from(n),
                        [0.0; 3],
                    )
                })
                .collect()
        }
        _ if c.instances.is_empty() => vec![one(c.roll, [0.0; 3])],
        _ => c
            .instances
            .iter()
            .map(|i| one(c.roll + i.roll, i.offset))
            .collect(),
    }
}

/// One thick-walled tube on its own axis with the given instances.
fn tube_part(
    ctx: &ProduceCtx<'_>,
    c: &EvalComponent,
    instances: Vec<Mat34>,
) -> Result<Part, SolidError> {
    let rest = rest_for(&c.shape)?;
    let contours = meridian(ctx, c)?;
    let Some(contour) = contours.first() else {
        return Err(SolidError::new(
            SolidErrorKind::NotExportable,
            "the part has no volume: it needs a length, an outer diameter and a wall",
        ));
    };
    let profile = contour_moved(&contour_mm(contour), [mm(c.x_fore), 0.0]);
    if let Err(e) = profile.validate(ARC_END_TOL_MM) {
        return Err(SolidError::new(
            SolidErrorKind::InvalidTree,
            format!("the meridian is not a closed outline once in millimetres: {e}"),
        )
        .at_node(c.id.clone()));
    }
    let radius = contour_box(&profile).1[1];
    let coaxial = instances.iter().all(on_body_axis);
    Ok(Part {
        id: c.id.clone(),
        bodies: vec![Node::new(
            c.id.clone(),
            Some(&c.id),
            Op::Revolve { profile },
        )],
        expect: vec![Topology::SIMPLE],
        instances,
        rest,
        coaxial_radius_mm: coaxial.then_some(radius),
    })
}

fn wrong_kind(kind: &str, c: &EvalComponent) -> SolidError {
    SolidError::new(
        SolidErrorKind::InvalidRequest,
        format!(
            "the {kind} producer was given a {}",
            c.shape.component_type().name()
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{IDENTITY, apply, is_rigid};

    #[test]
    fn small_turns_are_exact_and_rigid() {
        assert_eq!(apply(&spool_up(), [1.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
        assert_eq!(apply(&Z_TO_Y, [0.0, 0.0, 1.0]), [0.0, 1.0, 0.0]);
        assert!(is_rigid(&Z_TO_Y, 0.0));
        assert!(is_rigid(&spool_up(), 0.0));
        assert_ne!(Z_TO_Y, IDENTITY);
    }
}
