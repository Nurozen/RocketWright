//! Fins (R1.9): one flat fin of a trapezoidal, elliptical or freeform set,
//! planform and tab as one solid.
//!
//! A `square` section on a straight-edged planform is one extrude of the fin
//! outline. Every other case is a loft through span stations whose sections
//! follow `rw-geom`'s section definitions (the ones mass uses), with the
//! chord fraction taken at each station; the tab is always a flat plate of
//! the fin's thickness, joined to the shaped root.
//!
//! Built so far: a `square` trapezoidal fin. Shaped sections and the
//! elliptical and freeform planforms answer
//! [`SolidErrorKind::NotImplemented`].

use std::f64::consts::TAU;

use rw_geom::contours::fin_outline;
use rw_model::{EvalComponent, EvalFinCommon, EvalShape, FinCrossSection};

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::sample::ARC_END_TOL_MM;
use crate::place::Rest;
use crate::plan::Topology;
use crate::produce::{Part, ProduceCtx};
use crate::tree::{
    IDENTITY, Mat34, Node, Op, Region2, compose, contour_mm, mm, rot_x, rot_y, snap_angle, snap_mm,
    translation,
};

/// One fin of a fin set, flat, with an instance transform per fin (roll,
/// root radius, station, cant).
/// cite: n/a extrude or loft of rw-geom's fin outline and sections (they cite their definitions there)
pub fn fin_set(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let (fins, root_chord) = match &c.shape {
        EvalShape::TrapezoidalFinSet {
            fins, root_chord, ..
        } => (fins, *root_chord),
        EvalShape::EllipticalFinSet { .. } | EvalShape::FreeformFinSet { .. } => {
            return Err(SolidError::new(
                SolidErrorKind::NotImplemented,
                "elliptical and freeform fins are not built yet: only a trapezoidal fin can be exported",
            ));
        }
        other => {
            return Err(SolidError::new(
                SolidErrorKind::NotExportable,
                format!("a {} is not a fin set", other.component_type().name()),
            ));
        }
    };
    if fins.cross_section != FinCrossSection::Square {
        return Err(SolidError::new(
            SolidErrorKind::NotImplemented,
            "rounded, airfoil and wedge fin sections are not built yet: only a square section can be exported",
        ));
    }
    let thickness = mm(fins.thickness);
    // A thickness that is not a number is no thickness either.
    if thickness.is_nan() || thickness <= 0.0 {
        return Err(SolidError::new(
            SolidErrorKind::NotExportable,
            "the fin has no volume: it needs a thickness",
        ));
    }
    let Some(outline) = fin_outline(&c.shape, ctx.tolerance_mm / 1000.0) else {
        return Err(SolidError::new(
            SolidErrorKind::NotExportable,
            "the fin has no single outline: it needs a span and an area, and a tab must hang from the root chord",
        ));
    };
    let region = Region2 {
        outer: contour_mm(&outline),
        holes: Vec::new(),
    };
    let plate_id = format!("{}/plate", c.id);
    if let Err(e) = region.validate(ARC_END_TOL_MM) {
        return Err(SolidError::new(
            SolidErrorKind::InvalidTree,
            format!("the fin outline is not a closed outline once in millimetres: {e}"),
        )
        .at_node(plate_id));
    }
    // The extrude runs from z = 0 up; the part frame has the plate centred
    // on the fin's plane.
    let plate = Node::new(
        plate_id,
        Some(&c.id),
        Op::Extrude {
            region,
            height: thickness,
        },
    );
    let body = Node::new(
        c.id.clone(),
        Some(&c.id),
        Op::Transform {
            m: translation([0.0, 0.0, -0.5 * thickness]),
            child: Box::new(plate),
        },
    );
    Ok(Part {
        id: c.id.clone(),
        bodies: vec![body],
        expect: vec![Topology::SIMPLE],
        instances: fin_instances(ctx, c, fins, mm(root_chord)),
        rest: Rest::AsBuilt,
        coaxial_radius_mm: None,
    })
}

/// The outer radius of the body the fin stands on, millimetres: half the
/// outer diameter of a parent that is a cylinder, and otherwise the radius
/// the model gives the fin's `root_le` anchor (its parent's surface at the
/// root leading edge).
fn root_radius_mm(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> f64 {
    let parent = c
        .parent
        .as_deref()
        .and_then(|p| ctx.model.components.iter().find(|q| q.id == p));
    match parent.map(|p| &p.shape) {
        Some(
            EvalShape::BodyTube { od, .. }
            | EvalShape::InnerTube { od, .. }
            | EvalShape::Coupler { od, .. }
            | EvalShape::Tank { od, .. },
        ) => mm(0.5 * od),
        _ => c
            .anchors
            .iter()
            .find(|a| a.name == "root_le")
            .map_or(0.0, |a| mm(a.r)),
    }
}

/// Part frame to body frame for each fin of the set, in model order: cant
/// about the span axis through the root mid-chord, out to the root radius,
/// roll about the body axis, then along to the root leading edge's station.
/// Positive cant turns the chord from +X towards -Z on a fin at roll 0
/// (docs/frames.md). Every angle is rounded and its rotation rebuilt here.
fn fin_instances(
    ctx: &ProduceCtx<'_>,
    c: &EvalComponent,
    fins: &EvalFinCommon,
    root_chord_mm: f64,
) -> Vec<Mat34> {
    let station = mm(c.x_fore);
    let pivot = 0.5 * root_chord_mm;
    let cant = snap_angle(fins.cant);
    let canted = if cant == 0.0 {
        IDENTITY
    } else {
        compose(
            &translation([pivot, 0.0, 0.0]),
            &compose(&rot_y(cant), &translation([-pivot, 0.0, 0.0])),
        )
    };
    let on_root = compose(&translation([0.0, root_radius_mm(ctx, c), 0.0]), &canted);
    let one = |roll: f64, offset: [f64; 3]| {
        let shift = translation([
            snap_mm(station + mm(offset[0])),
            mm(offset[1]),
            mm(offset[2]),
        ]);
        compose(&shift, &compose(&rot_x(snap_angle(roll)), &on_root))
    };
    // The model lists one instance per fin; a model that does not is spread
    // evenly round the body from its first roll.
    let count = fins.count.max(1);
    if c.instances.len() == count as usize {
        return c
            .instances
            .iter()
            .map(|i| one(c.roll + i.roll, i.offset))
            .collect();
    }
    let start = c.roll + c.instances.first().map_or(0.0, |i| i.roll);
    (0..count)
        .map(|k| one(start + TAU * f64::from(k) / f64::from(count), [0.0; 3]))
        .collect()
}
