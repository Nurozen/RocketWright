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

use std::f64::consts::PI;

use rw_geom::contours::component_contours;
use rw_geom::det;
use rw_geom::meridian::{Cavity, model_openings, model_volume};
use rw_geom::segments::circle_segments;
use rw_model::{ComponentType, EvalComponent, EvalShape};

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::sample::{ARC_END_TOL_MM, contour_polygon};
use crate::place::rest_for;
use crate::plan::{MAX_TOLERANCE_MM, MIN_TOLERANCE_MM, Topology};
use crate::produce::revolved::meridian;
use crate::produce::{Part, ProduceCtx, axis_instances, on_body_axis};
use crate::tree::{
    Contour2, Node, Op, Point2, Seg2, contour_box, contour_crossing, contour_mm, contour_moved, mm,
};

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
/// diameter); [`SolidErrorKind::InvalidTree`] when a region of its section
/// does not close, or is not a closed outline once in millimetres. No
/// region is ever given without the others.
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
    let contours = meridian(ctx, c)?;
    if contours.is_empty() {
        return Err(SolidError::new(
            SolidErrorKind::NotExportable,
            "the part has no volume: it needs a length and an outer diameter",
        )
        .for_component(c.id.clone()));
    }
    let station = mm(c.x_fore);
    let several = contours.len() > 1;
    let mut bodies = Vec::with_capacity(contours.len());
    let mut expect = Vec::with_capacity(contours.len());
    let mut radius: f64 = 0.0;
    let (mut volume, mut area) = (0.0, 0.0);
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
        if let Some(at) = contour_crossing(&profile) {
            return Err(crossing_error(c, at).at_node(id));
        }
        let polygon = contour_polygon(&profile, ctx.tolerance_mm).map_err(|e| e.at_node(&id))?;
        match section_topology(&polygon) {
            Ok(topology) => expect.push(topology),
            Err(e) => return Err(e.at_node(id)),
        }
        let (v, a) = swept(&polygon);
        volume += v;
        area += a;
        radius = radius.max(contour_box(&profile).1[1]);
        bodies.push(Node::new(id, Some(&c.id), Op::Revolve { profile }));
    }
    holds_the_model(c, volume, area, radius, ctx.tolerance_mm)?;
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
fn section_topology(polygon: &[Point2]) -> Result<Topology, SolidError> {
    let (outer, cavities) = axis_runs(polygon);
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

/// The volume (mm^3) and surface area (mm^2) of the solid a
/// counter-clockwise section polygon sweeps about `y = 0`, edge by edge:
/// each edge sweeps a frustum (its volume signed by the edge's direction,
/// as in [`axis_runs`]) and a band of the frustum's side.
fn swept(polygon: &[Point2]) -> (f64, f64) {
    let n = polygon.len();
    let (mut volume, mut area) = (0.0, 0.0);
    for k in 0..n {
        let (a, b) = (polygon[k], polygon[(k + 1) % n]);
        volume -= (b[0] - a[0]) * (a[1] * a[1] + a[1] * b[1] + b[1] * b[1]);
        area += (a[1] + b[1]) * det::hypot(b[0] - a[0], b[1] - a[1]);
    }
    (PI / 3.0 * volume, PI * area)
}

/// The volume (mm^3), surface area (mm^2) and largest radius (mm) of what
/// the sections `contours` (metres, as `rw-geom` gives them) sweep once a
/// mesh backend samples them at `tol_mm`.
fn sections_swept(contours: &[Contour2], tol_mm: f64) -> Result<(f64, f64, f64), SolidError> {
    let (mut volume, mut area, mut radius) = (0.0, 0.0, 0.0_f64);
    for contour in contours {
        let profile = contour_mm(contour);
        let (v, a) = swept(&contour_polygon(&profile, tol_mm)?);
        volume += v;
        area += a;
        radius = radius.max(contour_box(&profile).1[1]);
    }
    Ok((volume, area, radius))
}

/// R3.4 before any mesh is built: `None` when sections that sweep `volume`
/// (mm^3) over `area` (mm^2) to a largest radius `radius` (mm) hold the
/// model's volume of `c` (`rw_geom::meridian::model_volume`, the twin of
/// what mass uses) to within `2 x tol_mm x area`, whatever number of
/// segments about the axis the part is given at or above its own
/// (`circle_segments` of its largest radius); else the model's volume and
/// the bound. Turned into `n` segments a section keeps
/// `n sin(2 pi / n) / (2 pi)` of its swept volume and area exactly (a
/// regular polygon for each circle), so the mesh's volume lies between that
/// share of `volume` and `volume`; both ends are held to the bound. A kind
/// with no model volume here (a tank, whose cavity is the model's own
/// capsule) always holds.
fn misfit(
    c: &EvalComponent,
    volume: f64,
    area: f64,
    radius: f64,
    tol_mm: f64,
) -> Option<(f64, f64)> {
    let model = model_volume(&c.shape, c.x_fore)? * 1.0e9;
    let n = f64::from(circle_segments(radius, tol_mm));
    let share = n * det::sin(2.0 * PI / n) / (2.0 * PI);
    let bound = 2.0 * tol_mm * area * share;
    let worst = (volume - model).abs().max((volume * share - model).abs());
    (worst > bound).then_some((model, bound))
}

/// The form of the cavity ends of a nose cone or transition (C4, plan
/// deviation 34), decided once per part so that a part has one shape at
/// every tolerance and in every format: the mesh, the B-rep and the outline
/// all take their section from [`crate::produce::revolved::section`], which
/// asks this.
///
/// [`Cavity::Offset`], the plain analytic offset carried on to the end
/// planes, is the shape a designer draws: an ordinary boattail's cavity is
/// one cone, with no short bore where the model holds the cavity's radius
/// over the last fraction of a millimetre. It is chosen whenever its section
/// closes, leaves the model's pieces, opens and closes the same end planes
/// as the model's own cavity at the part's station ([`same_openings`]),
/// never crosses itself ([`offset_never_crosses`]) and holds the model's
/// volume within R3.4's bound at the finest tolerance an export may ask
/// ([`MIN_TOLERANCE_MM`]), so at every one. Everything the model decides is
/// decided at the part's own station (`x_fore`), as the model decides it.
/// Where it does not (a steep or thick wall whose offset runs far past an
/// end plane, a blunt narrow end whose offset loops, a short ogive whose
/// circle misses the aft plane) the part takes [`Cavity::Model`], the
/// model's held cavity, which is what mass and the display use. The
/// requested tolerance plays no part, so a finer export of the same part is
/// the same shape, sampled more finely; [`holds_the_model`] then still holds
/// it to the bound at that tolerance. Deciding at the default tolerance
/// instead would leave a blunt transition (a Haack series widening aft,
/// 2.5 mm wall) with an offset 640 mm^3 off the model: inside the default's
/// bound, and refused at 0.005 mm where the model's form passes. Every
/// other kind has no such cavity and gets [`Cavity::Offset`], which it
/// ignores.
/// cite: n/a choice between two typed cavities by the R3.4 volume bound, no physics
#[must_use]
pub fn cavity_form(c: &EvalComponent) -> Cavity {
    if !matches!(
        c.shape,
        EvalShape::NoseCone { .. } | EvalShape::Transition { .. }
    ) {
        return Cavity::Offset;
    }
    let tol = MIN_TOLERANCE_MM / 1000.0;
    let plain = component_contours(&c.shape, tol, Cavity::Offset, c.x_fore);
    let held = component_contours(&c.shape, tol, Cavity::Model, c.x_fore);
    let holds = plain.ok().is_some_and(|contours| {
        !contours.is_empty()
            && held
                .is_ok_and(|held| same_pieces(&contours, &held) && same_hollows(&contours, &held))
            && model_openings(&c.shape, c.x_fore).is_some_and(|m| same_openings(&contours, m))
            && sections_swept(&contours, MIN_TOLERANCE_MM)
                .is_ok_and(|(v, a, r)| misfit(c, v, a, r, MIN_TOLERANCE_MM).is_none())
    });
    if holds && offset_never_crosses(&c.shape, c.x_fore) {
        Cavity::Offset
    } else {
        Cavity::Model
    }
}

/// Tolerances, mm, from the finest an export may ask to the coarsest, at
/// which the plain offset is sampled to see whether it crosses itself.
const CROSSING_TOLERANCES_MM: [f64; 5] = [MIN_TOLERANCE_MM, 0.01, 0.1, 0.3, MAX_TOLERANCE_MM];

/// True when the plain offset section of `shape` crosses itself at none of
/// [`CROSSING_TOLERANCES_MM`]. The offset of a wall thicker than a blunt
/// bend loops back on itself there: a mesh fills the loop by its winding
/// and a face cannot be made of it, so such an offset is never chosen,
/// however little volume the loop holds.
fn offset_never_crosses(shape: &EvalShape, station: f64) -> bool {
    CROSSING_TOLERANCES_MM.iter().all(|&tol| {
        component_contours(shape, tol / 1000.0, Cavity::Offset, station)
            .is_ok_and(|contours| contours.iter().all(|c| contour_crossing(c).is_none()))
    })
}

/// The refusal of a section that crosses itself at `at` (mm, body frame):
/// the model's own cavity folds over a bend tighter than the wall is thick,
/// so no format can hold it as the model has it.
fn crossing_error(c: &EvalComponent, at: Point2) -> SolidError {
    SolidError::new(
        SolidErrorKind::Unsupported,
        format!(
            "its section crosses itself {:.3} mm from the axis at station {:.3} mm, where the \
             inside of the wall folds over a bend tighter than the wall is thick, so it cannot be \
             built as one solid and nothing was written; a thinner wall or a less blunt shape \
             can be exported",
            at[1], at[0]
        ),
    )
    .for_component(c.id.clone())
}

/// True when two sections of one part are the same connected pieces: as
/// many regions, each over the same run of the axis (a shoulder joined to
/// the wall in one and standing apart in the other is one region against
/// two). The plain offset may stand in for the model's cavity only when it
/// leaves the part in the pieces the model has: a volume within the
/// bound can still weld on a shoulder the model holds apart, or part one
/// it joins.
fn same_pieces(a: &[Contour2], b: &[Contour2]) -> bool {
    let runs = |cs: &[Contour2]| -> Vec<[f64; 2]> {
        cs.iter()
            .map(|c| {
                let (lo, hi) = contour_box(c);
                [lo[0], hi[0]]
            })
            .collect()
    };
    let (ra, rb) = (runs(a), runs(b));
    ra.len() == rb.len()
        && ra
            .iter()
            .zip(&rb)
            .all(|(p, q)| (p[0] - q[0]).abs() <= 1.0e-9 && (p[1] - q[1]).abs() <= 1.0e-9)
}

/// True when two sections of one part leave the same empty regions inside
/// them: as many, each running from the same end planes and each next to
/// the axis or not as in the other ([`hollows`]). Ends that open the same
/// way and the same solid pieces are not enough: a plain offset that fills
/// a web between two open shoulders leaves two blind sockets where the
/// model has one passage right through.
fn same_hollows(a: &[Contour2], b: &[Contour2]) -> bool {
    matches!((hollows(a), hollows(b)), (Some(x), Some(y)) if x == y)
}

/// One empty region inside a section: whether it reaches the fore and the
/// aft end plane, and whether it lies on the axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Hollow {
    fore: bool,
    aft: bool,
    axis: bool,
}

/// One gap between materials at a slab of a section: its radii at the
/// slab's fore station, at its aft station, and whether it lies on the
/// axis.
type Gap = ([f64; 2], [f64; 2], bool);

/// The empty regions inside the section `contours` (metres), sorted:
/// everything between the axis and the outermost material at a station
/// that is not material, joined across stations where it overlaps. Space
/// narrower than the finest tolerance an export may ask is no space. The
/// outlines are cut at every corner's station, so between two of those a
/// station meets the same edges in the same order and each gap between
/// them changes linearly; two gaps of neighbouring slabs are one region
/// when they overlap on the station between. `None` when a contour does
/// not sample.
fn hollows(contours: &[Contour2]) -> Option<Vec<Hollow>> {
    const WIDE_MM: f64 = MIN_TOLERANCE_MM;
    let mut edges: Vec<(Point2, Point2)> = Vec::new();
    for c in contours {
        let poly = contour_polygon(&contour_mm(c), MIN_TOLERANCE_MM).ok()?;
        for (k, p) in poly.iter().enumerate() {
            edges.push((*p, poly[(k + 1) % poly.len()]));
        }
    }
    let mut xs: Vec<f64> = edges.iter().map(|(p, _)| p[0]).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    if xs.len() < 2 {
        return Some(Vec::new());
    }
    // Each slab's gaps: at its fore and aft station, and whether it lies on
    // the axis.
    let mut slabs: Vec<Vec<Gap>> = Vec::with_capacity(xs.len() - 1);
    for w in xs.windows(2) {
        let (x0, x1) = (w[0], w[1]);
        let at = |(p, q): &(Point2, Point2), x: f64| {
            let t = (x - p[0]) / (q[0] - p[0]);
            p[1] + t * (q[1] - p[1])
        };
        let mut cross: Vec<(f64, f64, f64)> = edges
            .iter()
            .filter(|(p, q)| p[0].min(q[0]) <= x0 && p[0].max(q[0]) >= x1 && p[0] != q[0])
            .map(|e| (at(e, 0.5 * (x0 + x1)), at(e, x0), at(e, x1)))
            .collect();
        cross.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut gaps = Vec::new();
        // Below the first crossing, then between material and material.
        let mut below = (0.0, 0.0, 0.0, true);
        for (k, c) in cross.iter().enumerate() {
            if k % 2 == 0 {
                let (lo0, lo1, axis) = (below.1, below.2, below.3);
                if c.1 - lo0 > WIDE_MM || c.2 - lo1 > WIDE_MM {
                    gaps.push(([lo0, c.1], [lo1, c.2], axis));
                }
            } else {
                below = (c.0, c.1, c.2, false);
            }
        }
        slabs.push(gaps);
    }
    // Union-find over every gap of every slab.
    let mut first = Vec::with_capacity(slabs.len());
    let mut n = 0usize;
    for s in &slabs {
        first.push(n);
        n += s.len();
    }
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for i in 1..slabs.len() {
        for (a, ga) in slabs[i - 1].iter().enumerate() {
            for (b, gb) in slabs[i].iter().enumerate() {
                let (lo, hi) = (ga.1[0].max(gb.0[0]), ga.1[1].min(gb.0[1]));
                if hi - lo > WIDE_MM {
                    let (ra, rb) = (
                        root(&mut parent, first[i - 1] + a),
                        root(&mut parent, first[i] + b),
                    );
                    parent[ra] = rb;
                }
            }
        }
    }
    let last = slabs.len() - 1;
    let mut regions: Vec<(usize, Hollow)> = Vec::new();
    for (i, s) in slabs.iter().enumerate() {
        for (k, g) in s.iter().enumerate() {
            let r = root(&mut parent, first[i] + k);
            let at = match regions.iter().position(|(id, _)| *id == r) {
                Some(at) => at,
                None => {
                    regions.push((
                        r,
                        Hollow {
                            fore: false,
                            aft: false,
                            axis: false,
                        },
                    ));
                    regions.len() - 1
                }
            };
            let h = &mut regions[at].1;
            h.fore |= i == 0;
            h.aft |= i == last;
            h.axis |= g.2;
        }
    }
    let mut out: Vec<Hollow> = regions.into_iter().map(|(_, h)| h).collect();
    out.sort();
    Some(out)
}

/// True when the section `contours` (metres, fore end at `x = 0`) opens
/// its fore and aft end planes where the model's cavity does (`model`, the
/// radii of [`model_openings`], metres) and closes them where it does: an
/// end is open when the least radius of the material on it is more than
/// the finest tolerance an export may ask ([`MIN_TOLERANCE_MM`]), so that a
/// cavity the model closes to the last bit is closed. A plain offset that
/// has no cavity where the model holds a bore through the part, or opens
/// an end the model's cavity closes, is another part whatever its volume.
fn same_openings(contours: &[Contour2], model: [f64; 2]) -> bool {
    let open = |r: f64| r * 1000.0 > MIN_TOLERANCE_MM;
    let corners: Vec<Point2> = contours
        .iter()
        .flat_map(|c| match c {
            Contour2::Path { start, segs } => std::iter::once(*start)
                .chain(segs.iter().filter_map(Seg2::end))
                .collect(),
            Contour2::Circle { .. } => Vec::new(),
        })
        .collect();
    let lo = corners.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let hi = corners
        .iter()
        .map(|p| p[0])
        .fold(f64::NEG_INFINITY, f64::max);
    // The least radius on an end plane, from the corners on it.
    let least = |x: f64| {
        corners
            .iter()
            .filter(|p| (p[0] - x).abs() <= 1.0e-12)
            .map(|p| p[1])
            .fold(f64::INFINITY, f64::min)
    };
    open(least(lo)) == open(model[0]) && open(least(hi)) == open(model[1])
}

/// R3.4 at the export's tolerance (see [`misfit`]). A part that cannot hold
/// it is a [`SolidErrorKind::CheckFailed`] error naming the component, never
/// a file that disagrees with the model: where the wall is thick against the
/// curve it follows the model's own cavity stops describing the part.
fn holds_the_model(
    c: &EvalComponent,
    volume: f64,
    area: f64,
    radius: f64,
    tol_mm: f64,
) -> Result<(), SolidError> {
    let Some((model, bound)) = misfit(c, volume, area, radius, tol_mm) else {
        return Ok(());
    };
    Err(SolidError::new(
        SolidErrorKind::CheckFailed,
        format!(
            "its wall cannot be built as the model describes it: the model gives {model:.1} mm^3 \
             and the part would hold {volume:.1} mm^3, more than the {bound:.1} mm^3 the tolerance \
             allows; a thinner wall, or a longer or less blunt shape, can be exported"
        ),
    )
    .for_component(c.id.clone()))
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
        let line = |to: Point2| Seg2::Line { to };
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
        let polygon = contour_polygon(&can, 0.01).expect("polygon");
        assert_eq!(
            section_topology(&polygon),
            Ok(Topology {
                solids: 1,
                shells: 2
            })
        );
        // Two cones tip to tip, as the polygon a backend would sweep.
        let cones = [
            [0.0, 0.0],
            [2.0, 0.0],
            [4.0, 0.0],
            [4.0, 1.0],
            [2.0, 0.0],
            [0.0, 1.0],
        ];
        let e = section_topology(&cones).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree, "{e}");
    }

    #[test]
    fn shell_swept_volume_and_area_are_the_closed_forms() {
        // A tube 10 long from radius 2 to 3: pi (9 - 4) 10, and its four
        // faces.
        let tube = [[0.0, 2.0], [10.0, 2.0], [10.0, 3.0], [0.0, 3.0]];
        let (v, a) = swept(&tube);
        assert!((v - PI * 5.0 * 10.0).abs() < 1.0e-12, "{v}");
        let faces = 2.0 * PI * 2.0 * 10.0 + 2.0 * PI * 3.0 * 10.0 + 2.0 * PI * 5.0;
        assert!((a - faces).abs() < 1.0e-12, "{a}");
        // A cone of height 4 and radius 3: pi 9 4 / 3, base and side.
        let cone = [[0.0, 0.0], [4.0, 0.0], [4.0, 3.0]];
        let (v, a) = swept(&cone);
        assert!((v - PI * 9.0 * 4.0 / 3.0).abs() < 1.0e-12, "{v}");
        assert!((a - (PI * 9.0 + PI * 3.0 * 5.0)).abs() < 1.0e-12, "{a}");
    }
}
