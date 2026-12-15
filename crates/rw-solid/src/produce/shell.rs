//! Shaped shells on the body axis: `nose_cone` (with its shoulder),
//! `transition` (with its shoulders) and `tank`. Each connected region of the
//! meridian section is one revolve: a tube or cone wall is a line, a tangent
//! or secant ogive is one circular arc, every other shape is a sampled curve.
//! A part with no `thickness` is solid. Regions are never unioned: a nose
//! whose shell and shoulder share no material is two bodies.
//!
//! The meridian comes from `rw-geom`'s typed contours in metres, with `x = 0`
//! at the fore end of the shaped length (a nose's tip; a transition's fore
//! shoulder lies at `x < 0`). Here it becomes millimetres and is shifted to
//! the component's station, so the tree of a part on the body axis is one
//! bare revolve in the body frame, as in [`crate::produce::revolved`].
//!
//! Sealed cavities. A revolved section bounds one closed surface for every
//! run of its outline that leaves the axis and comes back to it, and one
//! surface in all when it never touches the axis. A tank's section runs
//! along the axis, round the cavity, along the axis again and back over the
//! outer wall: two surfaces, the outside and a cavity nothing opens. The
//! same happens to a hollow nose cone closed by a capped shoulder, and to a
//! hollow transition capped at both ends. Each body's expected topology
//! ([`Part::expect`]) is counted from its own section that way, so a sealed
//! cavity is known before any mesh is built, and the caller can warn of it
//! and hold the finished solid to the count.

use rw_geom::contours::component_contours;
use rw_model::{ComponentType, EvalComponent};

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::sample::{ARC_END_TOL_MM, contour_polygon};
use crate::place::rest_for;
use crate::plan::Topology;
use crate::produce::{Part, ProduceCtx, axis_instances, on_body_axis};
use crate::tree::{Contour2, Node, Op, Point2, contour_box, contour_mm, contour_moved, mm};

/// A nose cone with its shoulder, built tip to base.
///
/// One body per connected region of the meridian section, fore to aft, each
/// one bare revolve in the body frame (the tip at the component's station),
/// named `<id>`, or `<id>-part<n>` when there are several. There are two
/// when the shoulder shares no width of the base plane with the wall it
/// stands on (a gap between them, or the wall's inner edge exactly on the
/// shoulder's outer edge): the shell, then the shoulder. They are never
/// unioned. With no `thickness` the nose is solid. A hollow nose closed by a
/// capped shoulder encloses a sealed cavity, and its [`Part::expect`] entry
/// says two shells.
///
/// Errors: [`SolidErrorKind::InvalidRequest`] when `c` is not a nose cone;
/// [`SolidErrorKind::NotExportable`] when it has no volume (no length or no
/// diameter); [`SolidErrorKind::InvalidTree`] when its section is not a
/// closed outline once in millimetres.
/// cite: n/a revolve of rw-geom's typed nose meridian (the shapes cite their equations there)
pub fn nose_cone(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    shell_part(ctx, c, ComponentType::NoseCone)
}

/// A transition with its shoulders.
///
/// One body per connected region of the meridian section, fore to aft, each
/// one bare revolve in the body frame, named `<id>`, or `<id>-part<n>` when
/// there are several (a shoulder that shares no width of its end plane with
/// the wall is a body of its own; up to three: fore shoulder, wall, aft
/// shoulder). The component's station is the fore end of the shaped length,
/// so a fore shoulder lies before it. With no `thickness` the transition is
/// solid. A hollow one capped at both ends encloses a sealed cavity, and its
/// [`Part::expect`] entry says two shells.
///
/// Errors: as [`nose_cone`], for a component that is not a transition.
/// cite: n/a revolve of rw-geom's typed transition meridian (the shapes cite their equations there)
pub fn transition(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    shell_part(ctx, c, ComponentType::Transition)
}

/// A tank: a closed shell around a sealed cavity, so one solid with two
/// shells.
///
/// One body, one bare revolve in the body frame named `<id>`. A tank with no
/// `wall`, or one whose wall leaves no cavity, is solid and has one shell;
/// [`Part::expect`] says which.
///
/// Errors: as [`nose_cone`], for a component that is not a tank.
/// cite: n/a revolve of rw-geom's typed tank meridian, no physics
pub fn tank(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    shell_part(ctx, c, ComponentType::Tank)
}

/// The part of a shaped component of kind `kind`: one revolve per contour of
/// `rw_geom::contours::component_contours`, with each body's topology
/// counted from its section.
fn shell_part(
    ctx: &ProduceCtx<'_>,
    c: &EvalComponent,
    kind: ComponentType,
) -> Result<Part, SolidError> {
    let given = c.shape.component_type();
    if given != kind {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            format!("the {} producer was given a {}", kind.name(), given.name()),
        ));
    }
    let rest = rest_for(&c.shape)?;
    let contours = component_contours(&c.shape, ctx.tolerance_mm / 1000.0);
    if contours.is_empty() {
        return Err(SolidError::new(
            SolidErrorKind::NotExportable,
            "the part has no volume: it needs a length and an outer diameter",
        ));
    }
    let station = mm(c.x_fore);
    let several = contours.len() > 1;
    let mut bodies = Vec::with_capacity(contours.len());
    let mut expect = Vec::with_capacity(contours.len());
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
        match section_topology(&profile, ctx.tolerance_mm) {
            Ok(topology) => expect.push(topology),
            Err(e) => return Err(e.at_node(id)),
        }
        radius = radius.max(contour_box(&profile).1[1]);
        bodies.push(Node::new(id, Some(&c.id), Op::Revolve { profile }));
    }
    let instances = axis_instances(c);
    let coaxial = instances.iter().all(on_body_axis);
    Ok(Part {
        id: c.id.clone(),
        bodies,
        expect,
        instances,
        rest,
        coaxial_radius_mm: coaxial.then_some(radius),
    })
}

/// The solids and closed shells that one meridian section gives when turned
/// about the axis `y = 0`.
///
/// The section is taken as the polygon a mesh backend revolves
/// ([`contour_polygon`], counter-clockwise). An edge with both ends on the
/// axis sweeps no surface. The other edges fall into runs, each from one
/// axis point to the next; a run sweeps one closed surface, and a section
/// that never reaches the axis sweeps one (a ring). By the divergence
/// theorem the surface of a run encloses `-pi * integral(y^2 dx)` along it:
/// positive for the outside of a solid, negative for a cavity sealed inside
/// one.
///
/// A section is one connected region, so it must be one solid; anything else
/// (two bodies that meet only at a point of the axis) is an
/// [`SolidErrorKind::InvalidTree`] error, since it cannot be written as one
/// connected solid.
fn section_topology(profile: &Contour2, tol_mm: f64) -> Result<Topology, SolidError> {
    let polygon = contour_polygon(profile, tol_mm)?;
    let (outer, cavities) = axis_runs(&polygon);
    if outer != 1 {
        return Err(SolidError::new(
            SolidErrorKind::InvalidTree,
            format!(
                "the section turns into {outer} separate bodies about the axis where one is expected"
            ),
        ));
    }
    Ok(Topology {
        solids: 1,
        shells: 1 + cavities,
    })
}

/// The closed surfaces a counter-clockwise polygon sweeps about `y = 0`, as
/// `(outsides of solids, sealed cavities)`. See [`section_topology`].
fn axis_runs(polygon: &[Point2]) -> (u32, u32) {
    let n = polygon.len();
    let on_axis = |p: &Point2| p[1] == 0.0;
    // Start at an axis point so that no run is split by the walk's own start.
    let Some(first) = polygon.iter().position(on_axis) else {
        return (1, 0);
    };
    let (mut outer, mut cavities) = (0, 0);
    // -3/pi of the volume the current run encloses. The walk starts and
    // ends at an axis point, so no run is left open.
    let mut run = 0.0;
    for k in 0..n {
        let a = polygon[(first + k) % n];
        let b = polygon[(first + k + 1) % n];
        if on_axis(&a) && on_axis(&b) {
            continue;
        }
        // The frustum the edge sweeps, signed by its direction.
        run += (b[0] - a[0]) * (a[1] * a[1] + a[1] * b[1] + b[1] * b[1]);
        if on_axis(&b) {
            if run < 0.0 {
                outer += 1;
            } else {
                cavities += 1;
            }
            run = 0.0;
        }
    }
    (outer, cavities)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_axis_runs_count_outsides_and_cavities() {
        // A ring: never on the axis, one surface.
        let ring = [[0.0, 1.0], [2.0, 1.0], [2.0, 3.0], [0.0, 3.0]];
        assert_eq!(axis_runs(&ring), (1, 0));
        // A solid cylinder: one edge on the axis, one run round the outside.
        let disc = [[0.0, 0.0], [2.0, 0.0], [2.0, 3.0], [0.0, 3.0]];
        assert_eq!(axis_runs(&disc), (1, 0));
        // The same from any start vertex.
        let turned = [[2.0, 3.0], [0.0, 3.0], [0.0, 0.0], [2.0, 0.0]];
        assert_eq!(axis_runs(&turned), (1, 0));
        // A closed can: the cavity is a run of its own, wound the other way.
        let can = [
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 2.0],
            [9.0, 2.0],
            [9.0, 0.0],
            [10.0, 0.0],
            [10.0, 3.0],
            [0.0, 3.0],
        ];
        assert_eq!(axis_runs(&can), (1, 1));
        // A cup, open at one end: the bore joins the outside, one surface.
        let cup = [
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 2.0],
            [10.0, 2.0],
            [10.0, 3.0],
            [0.0, 3.0],
        ];
        assert_eq!(axis_runs(&cup), (1, 0));
        // Two cones tip to tip: two solids that share one point.
        let cones = [[0.0, 0.0], [4.0, 0.0], [4.0, 1.0], [2.0, 0.0], [0.0, 1.0]];
        // (Not a simple polygon as a region, but it is what such a section
        // would be: the count must not call it one solid.)
        assert_eq!(axis_runs(&cones).0, 2);
    }

    #[test]
    fn shell_section_topology_rejects_two_bodies_in_one_section() {
        let line = |to: Point2| crate::tree::Seg2::Line { to };
        let can = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                line([1.0, 0.0]),
                line([1.0, 2.0]),
                line([9.0, 2.0]),
                line([9.0, 0.0]),
                line([10.0, 0.0]),
                line([10.0, 3.0]),
                line([0.0, 3.0]),
                line([0.0, 0.0]),
            ],
        };
        assert_eq!(
            section_topology(&can, 0.01),
            Ok(Topology {
                solids: 1,
                shells: 2
            })
        );
        let cones = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                line([2.0, 0.0]),
                line([4.0, 0.0]),
                line([4.0, 1.0]),
                line([2.0, 0.0]),
                line([0.0, 1.0]),
                line([0.0, 0.0]),
            ],
        };
        // Whether the outline check or the count refuses it, it is refused.
        let e = section_topology(&cones, 0.01).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree, "{e}");
    }
}
