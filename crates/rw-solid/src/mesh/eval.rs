//! The tree walk of the mesh backend.
//!
//! [`build`] turns each node into a kernel solid, depth first: a leaf is
//! sampled ([`crate::mesh::sample`]) and built, a transform moves its child,
//! a boolean folds its operands in the order the tree lists them.
//! [`evaluate`] then takes the triangles out, checks them and measures them.
//! An error is tagged with the innermost node that failed and the component
//! it came from.
//!
//! Segment counts. A revolve about the tree's body axis takes
//! [`MeshOptions::segments`]; any other revolve takes
//! `circle_segments` of its own largest radius. The body frame is that of
//! the first node, from the root down, that is not a transform: transforms
//! at the root (a placement on the print bed) move the whole solid and never
//! change how it is sampled, so a part has the same triangles in `design`
//! and in `print` placement. Below that node a revolve is about the body
//! axis when the transforms down to it keep the X axis where it is (none, a
//! shift along X, a roll about X, a turn end for end).

use rw_geom::segments::circle_segments;

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::check::{bounds, check_closed, part_count, signed_volume, surface_area};
use crate::mesh::kernel::{MIN_REVOLVE_SEGMENTS, Solid};
use crate::mesh::{MeshOptions, MeshSolid, loft, sample};
use crate::tree::{IDENTITY, Mat34, Node, Op, compose, is_rigid};

/// How far a transform's rotation may be from exactly rigid.
const RIGID_TOL: f64 = 1.0e-9;
/// How far the X axis may tilt (as a direction component) and still be the
/// body axis.
const AXIS_TILT_TOL: f64 = 1.0e-9;
/// How far the X axis may shift sideways, millimetres, and still be the body
/// axis. Tree lengths are rounded to 1e-6 mm.
const AXIS_SHIFT_TOL_MM: f64 = 1.0e-7;

/// Evaluates a tree to a closed, checked triangle mesh, or an error that
/// names the node and component that failed. There is no partial result.
///
/// The result has f64 positions, u32 indexes, outward winding, a positive
/// volume, its surface area, bounding box and connected-part count, and has
/// passed [`crate::mesh::check::check_closed`]. A tree that leaves nothing
/// (a cut that removes the whole part) is an error.
/// cite: n/a evaluation of a solid tree with the kernel, no physics
pub fn evaluate(node: &Node, opts: &MeshOptions) -> Result<MeshSolid, SolidError> {
    let solid = build(node, opts)?;
    let measured = (|| {
        if solid.is_empty() {
            return Err(SolidError::new(
                SolidErrorKind::NotExportable,
                "the solid has no volume: nothing is left of it",
            ));
        }
        let (positions, triangles) = solid.to_mesh()?;
        check_closed(&positions, &triangles)?;
        let parts = part_count(&positions, &triangles)?;
        let Some(bbox) = bounds(&positions) else {
            return Err(SolidError::new(
                SolidErrorKind::CheckFailed,
                "the mesh has no positions",
            ));
        };
        Ok(MeshSolid {
            volume: signed_volume(&positions, &triangles),
            area: surface_area(&positions, &triangles),
            bbox,
            parts,
            positions,
            triangles,
        })
    })();
    measured.map_err(|e: SolidError| e.in_node(node))
}

/// Builds the kernel solid of `node` without exporting or checking it: the
/// recursive step of [`evaluate`].
/// cite: n/a evaluation of a solid tree with the kernel, no physics
pub fn build(node: &Node, opts: &MeshOptions) -> Result<Solid, SolidError> {
    if !(opts.tolerance_mm.is_finite() && opts.tolerance_mm > 0.0) {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            format!(
                "the chord tolerance must be positive, not {} mm",
                opts.tolerance_mm
            ),
        ));
    }
    if opts.segments < MIN_REVOLVE_SEGMENTS {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            format!(
                "a full turn needs at least {MIN_REVOLVE_SEGMENTS} segments, not {}",
                opts.segments
            ),
        ));
    }
    build_in(node, opts, None)
}

/// Builds `node`. `frame` maps the node's frame into the tree's body frame,
/// or is `None` while the walk is still in the transforms at the root.
fn build_in(node: &Node, opts: &MeshOptions, frame: Option<Mat34>) -> Result<Solid, SolidError> {
    let tol = opts.tolerance_mm;
    // The first node that is not a transform fixes the body frame.
    let body = frame.unwrap_or(IDENTITY);
    let children = |nodes: &[Node]| -> Result<Vec<Solid>, SolidError> {
        nodes
            .iter()
            .map(|n| build_in(n, opts, Some(body)))
            .collect()
    };
    let built = match &node.op {
        Op::Revolve { profile } => sample::contour_polygon(profile, tol).and_then(|polygon| {
            let segments = if keeps_body_axis(&body) {
                opts.segments
            } else {
                let radius = polygon.iter().map(|p| p[1]).fold(0.0, f64::max);
                circle_segments(radius, tol)
            };
            Solid::revolve(&[polygon], segments)
        }),
        Op::Extrude { region, height } => sample::region_polygons(region, tol)
            .and_then(|polygons| Solid::extrude(&polygons, *height)),
        Op::Loft { sections } => loft::loft_mesh(sections, tol)
            .and_then(|(positions, triangles)| Solid::from_mesh(&positions, &triangles)),
        Op::Mesh {
            positions,
            triangles,
        } => Solid::from_mesh(positions, triangles),
        Op::Transform { m, child } => {
            if !is_rigid(m, RIGID_TOL) {
                return Err(invalid("a transform is not a rotation and a shift").in_node(node));
            }
            let inner = build_in(child, opts, frame.map(|f| compose(&f, m)))?;
            inner.moved(m)
        }
        Op::Union(nodes) => {
            if nodes.is_empty() {
                return Err(invalid("a union has no parts").in_node(node));
            }
            Solid::union(&children(nodes)?)
        }
        Op::Difference { base, cutters } => {
            let base = build_in(base, opts, Some(body))?;
            base.difference(&children(cutters)?)
        }
        Op::Intersection(nodes) => {
            if nodes.is_empty() {
                return Err(invalid("an intersection has no parts").in_node(node));
            }
            Solid::intersection(&children(nodes)?)
        }
    };
    built.map_err(|e| e.in_node(node))
}

/// True when `m` leaves the X axis where it is, as a line: its direction
/// stays along X (either way) and it is not shifted sideways.
fn keeps_body_axis(m: &Mat34) -> bool {
    m[1][0].abs() <= AXIS_TILT_TOL
        && m[2][0].abs() <= AXIS_TILT_TOL
        && m[1][3].abs() <= AXIS_SHIFT_TOL_MM
        && m[2][3].abs() <= AXIS_SHIFT_TOL_MM
}

fn invalid(message: &str) -> SolidError {
    SolidError::new(SolidErrorKind::InvalidTree, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{quarter_turns_y, rot_x, rot_z, translation};

    #[test]
    fn eval_body_axis_is_the_x_axis_as_a_line() {
        assert!(keeps_body_axis(&IDENTITY));
        assert!(keeps_body_axis(&translation([120.0, 0.0, 0.0])));
        assert!(keeps_body_axis(&rot_x(0.7)));
        // End for end: +X to -X is the same line.
        assert!(keeps_body_axis(&quarter_turns_y(2)));
        assert!(keeps_body_axis(&compose(
            &translation([5.0, 0.0, 0.0]),
            &rot_x(-2.0)
        )));
        assert!(!keeps_body_axis(&translation([0.0, 0.001, 0.0])));
        assert!(!keeps_body_axis(&translation([0.0, 0.0, -49.0])));
        assert!(!keeps_body_axis(&quarter_turns_y(1)));
        assert!(!keeps_body_axis(&rot_z(0.01)));
    }
}
