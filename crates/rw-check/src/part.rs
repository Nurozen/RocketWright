//! What a check cannot say about the custom parts placed in the rocket: one
//! that is not built has no size and no mass from its material (`RW-W151`),
//! one on the outside has no drag (`RW-W152`), and one mounted on something
//! that is not worked out is not where its mount puts it (`RW-W153`).

use rw_geom::Geometry;
use rw_geom::frames::roll_about_x;
use rw_mass::inactive_members;
use rw_model::{
    AnchorKind, Diagnostic, EvalComponent, EvalShape, EvaluatedModel, MountStatus, PartStatus,
    PlacedPart,
};

use crate::diag::{self, diag};

pub(crate) fn placed_part_diags(model: &EvaluatedModel, geometry: &Geometry) -> Vec<Diagnostic> {
    let skip = inactive_members(model);
    let mut out = Vec::new();
    for c in &model.components {
        let EvalShape::Part(p) = &c.shape else {
            continue;
        };
        if skip.contains(c.id.as_str()) {
            continue;
        }
        // A part with no key, or in a circle, has an error of its own.
        if p.status == PartStatus::Pending && p.key.is_some() {
            let missing = match p.mass {
                Some(_) => "its size and its centre of mass are",
                None => "its size and its mass are",
            };
            out.push(diag(
                diag::W_PART_PENDING,
                Some(format!("/c/{}/document", c.id)),
                format!(
                    "`{}` places the part `{}`, which is not built for these values, so \
                     {missing} not in this check",
                    c.id, p.document
                ),
                "Open the project in the app, or run a part command, to build it; then check \
                 again."
                    .into(),
            ));
        }
        if let Some(m) = &p.mount
            && m.status == MountStatus::Pending
            && p.solid.is_some()
        {
            let what = if m.face {
                format!("a face of `{}`", m.on)
            } else {
                format!("the part `{}`", m.on)
            };
            out.push(diag(
                diag::W_MOUNT_PENDING,
                Some(format!("/c/{}/mount", c.id)),
                format!(
                    "`{}` is mounted on {what}, whose place is not worked out for what the \
                     project says now, so this check has `{}` where `attach` alone puts it",
                    c.id, c.id
                ),
                "Open the project in the app, or run a part command, to work it out; then check \
                 again."
                    .into(),
            ));
        }
        if c.containment == AnchorKind::Surface || is_outside(model, geometry, c, p) {
            out.push(diag(
                diag::W_PART_DRAG,
                Some(format!("/c/{}/attach", c.id)),
                format!(
                    "`{}` is a custom part on the outside of the rocket, and its drag is not \
                     modelled",
                    c.id
                ),
                format!(
                    "The rocket will fly lower than computed. Set c.{}.override.cd if you know \
                     its drag, or place it inside.",
                    c.id
                ),
            ));
        }
    }
    out
}

/// Whether the middle of a copy of `c` is outside the airframe it is attached
/// in: a `radial` or a mount can put it there, whatever `attach` says.
fn is_outside(
    model: &EvaluatedModel,
    geometry: &Geometry,
    c: &EvalComponent,
    p: &PlacedPart,
) -> bool {
    let Some(solid) = &p.solid else { return false };
    let of = |id: &str| geometry.components.iter().find(|g| g.id == id);
    let mut up = c.parent.as_deref();
    let hull = loop {
        let Some(h) = up.and_then(|id| model.components.iter().find(|c| c.id == id)) else {
            return false;
        };
        if matches!(
            h.shape,
            EvalShape::BodyTube { .. } | EvalShape::NoseCone { .. } | EvalShape::Transition { .. }
        ) {
            break h;
        }
        up = h.parent.as_deref();
    };
    let (Some(hull), Some(own)) = (of(&hull.id), of(&c.id)) else {
        return false;
    };
    let radius = hull.outer.iter().fold(0.0_f64, |r, p| r.max(p.r));
    let pose = p.pose(c.x_fore);
    let corners = solid.corners().map(|q| pose.apply(q));
    own.instances.iter().any(|i| {
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for q in corners.iter().map(|q| roll_about_x(*q, i.roll)) {
            for k in 0..3 {
                min[k] = min[k].min(q[k] + i.offset[k]);
                max[k] = max[k].max(q[k] + i.offset[k]);
            }
        }
        let middle = [1, 2].map(|k| (min[k] + max[k]) / 2.0);
        let off = |h: &rw_geom::InstanceGeometry| {
            (middle[0] - h.offset[1]).hypot(middle[1] - h.offset[2])
        };
        radius > 0.0 && hull.instances.iter().all(|h| off(h) > radius)
    })
}
