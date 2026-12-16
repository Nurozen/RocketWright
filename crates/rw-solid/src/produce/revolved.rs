//! Thick-walled tubes and discs on the body axis: `body_tube`, `inner_tube`,
//! `coupler`, `centering_ring`, `bulkhead`, `engine_block`. Each is one
//! revolve of a closed meridian of lines.
//!
//! The meridian comes from `rw-geom`'s typed contours in metres with the
//! fore end at `x = 0`. Here it becomes millimetres and is shifted to the
//! component's station, so the tree of a part on the body axis is one bare
//! revolve in the body frame.

use rw_geom::contours::component_contours;
use rw_geom::segments::Contour2;
use rw_model::EvalComponent;

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::sample::ARC_END_TOL_MM;
use crate::place::rest_for;
use crate::plan::Topology;
use crate::produce::shell::cavity_form;
use crate::produce::{Part, ProduceCtx, axis_instances, on_body_axis};
use crate::tree::{Node, Op, contour_box, contour_mm, contour_moved, mm};

/// The typed meridian of `c` at the context's tolerance; see [`section`].
pub(crate) fn meridian(
    ctx: &ProduceCtx<'_>,
    c: &EvalComponent,
) -> Result<Vec<Contour2>, SolidError> {
    section(c, ctx.tolerance_mm)
}

/// The typed meridian section of `c` at the chord tolerance `tol_mm`,
/// metres, fore end at `x = 0` (`rw_geom::contours::component_contours`,
/// told the part's station so that it decides what the model decides there):
/// what every producer of a solid of revolution revolves, and so what the
/// mesh, the B-rep and the outline of the part are made of. A shelled nose
/// cone or transition gets the cavity form its part is given once, whatever
/// the tolerance ([`crate::produce::shell::cavity_form`]). A region of the
/// section that does not close is an [`SolidErrorKind::InvalidTree`] error
/// naming the component: no region of a part is ever exported without the
/// others.
/// cite: n/a dispatch to rw-geom's typed meridians (the shapes cite their equations there)
pub fn section(c: &EvalComponent, tol_mm: f64) -> Result<Vec<Contour2>, SolidError> {
    component_contours(&c.shape, tol_mm / 1000.0, cavity_form(c), c.x_fore).map_err(|e| {
        SolidError::new(
            SolidErrorKind::InvalidTree,
            format!("its section cannot be built: {e}"),
        )
        .for_component(c.id.clone())
    })
}

/// The part of a component that is a solid of revolution about its own
/// axis: one revolve per connected region of its meridian section
/// (`rw_geom::contours::component_contours`), never unioned, named `<id>`
/// or, when there are several, `<id>-part<n>` fore to aft. A component with
/// no material (a tube with no wall, no length) is a
/// [`SolidErrorKind::NotExportable`] error.
/// cite: n/a revolve of rw-geom's typed meridian (the shapes cite their equations there)
pub fn revolved_part(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    let rest = rest_for(&c.shape)?;
    let contours = meridian(ctx, c)?;
    if contours.is_empty() {
        return Err(SolidError::new(
            SolidErrorKind::NotExportable,
            "the part has no volume: it needs a length, an outer diameter and a wall",
        ));
    }
    let station = mm(c.x_fore);
    let several = contours.len() > 1;
    let mut bodies = Vec::with_capacity(contours.len());
    let mut radius: f64 = 0.0;
    for (k, contour) in contours.iter().enumerate() {
        let profile = contour_moved(&contour_mm(contour), [station, 0.0]);
        let id = if several {
            format!("{}-part{}", c.id, k + 1)
        } else {
            c.id.clone()
        };
        if let Err(e) = profile.validate(ARC_END_TOL_MM) {
            return Err(SolidError::new(
                SolidErrorKind::InvalidTree,
                format!("the meridian is not a closed outline once in millimetres: {e}"),
            )
            .at_node(id));
        }
        radius = radius.max(contour_box(&profile).1[1]);
        bodies.push(Node::new(id, Some(&c.id), Op::Revolve { profile }));
    }
    let instances = axis_instances(c);
    let coaxial = instances.iter().all(on_body_axis);
    Ok(Part {
        id: c.id.clone(),
        expect: vec![Topology::SIMPLE; bodies.len()],
        bodies,
        instances,
        rest,
        coaxial_radius_mm: coaxial.then_some(radius),
    })
}

/// A body tube: outer and inner cylinder between two end planes.
/// cite: n/a thick-walled tube as a revolved rectangle, no physics
pub fn body_tube(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    revolved_part(ctx, c)
}

/// An inner tube (motor mount or stuffer), one tree for all its instances.
/// cite: n/a thick-walled tube as a revolved rectangle, no physics
pub fn inner_tube(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    revolved_part(ctx, c)
}

/// A coupler tube.
/// cite: n/a thick-walled tube as a revolved rectangle, no physics
pub fn coupler(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    revolved_part(ctx, c)
}

/// A centering ring: a disc with a bore.
/// cite: n/a annular disc as a revolved rectangle, no physics
pub fn centering_ring(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    revolved_part(ctx, c)
}

/// A bulkhead: a solid disc.
/// cite: n/a disc as a revolved rectangle, no physics
pub fn bulkhead(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    revolved_part(ctx, c)
}

/// An engine block: a disc with a bore.
/// cite: n/a annular disc as a revolved rectangle, no physics
pub fn engine_block(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    revolved_part(ctx, c)
}
