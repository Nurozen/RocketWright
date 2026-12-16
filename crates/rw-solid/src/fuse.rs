//! Merging a selection into one solid (R2.3).
//!
//! Parts that are meant to fuse must end up as one connected part, and parts
//! that only touch (a fin root resting on a tube) would not: the union of
//! two solids that share a face but no volume is still two pieces to a
//! slicer. So each child is extended into its parent by the fuse depth
//! before the union:
//! - a fin's root is dropped straight down along its whole chord, leaving
//!   the planform above the root unchanged; its tab goes through the wall as
//!   it is;
//! - a rail button's base is sunk into the parent;
//! - a launch lug is joined by a rib half its outer diameter wide, along its
//!   length, from its wall down to the fuse depth; its bore stays clear;
//! - an inner part whose outer diameter is the bore of the part round it (a
//!   coupler, ring or bulkhead in its tube, a motor mount in its rings) is
//!   joined to it by a band reaching into both walls.
//!
//! On a tapered or curved parent (a transition, a nose cone, a tank's dome)
//! each extension follows the parent: it reaches past the surface and is cut
//! back to the fuse depth below it at every station, so it is never short of
//! the surface and never in the bore, and it stops at the parent's ends.
//!
//! A merge always uses every instance, is named `<first-id>-merged`, and
//! stands on its aft end in `print` placement. Parts that still do not touch
//! leave more than one connected part: the export succeeds and reports the
//! count. Parts that touch only along a line or at a point cannot be one
//! solid and are a typed error naming both.
//!
//! How a caller uses this file:
//! 1. [`merge`] builds the union tree of a selection ([`Merged`]). Nothing
//!    is evaluated.
//! 2. [`Merged::place`] gives the transform into the file's frame, and
//!    [`Merged::coaxial_radius_mm`] the radius the segment count comes from.
//! 3. After the mesh backend has evaluated the placed tree,
//!    [`check_merged`] turns a line contact into its typed error, and the
//!    export takes the expected topology from the mesh
//!    ([`crate::plan::ExportPlan::settle`]): its connected parts and its
//!    shells, sealed cavities a cut made among them.
//!
//! A child of any other kind (a tube fin, a nose shoulder in the next tube)
//! is merged as it is.

use rw_geom::contours::fin_root;
use rw_geom::meridian::{model_outer, model_radius_at};
use rw_model::{AnchorKind, EvalComponent, EvalShape};

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::check::twin_triangles;
use crate::mesh::{MeshOptions, MeshSolid, evaluate};
use crate::place::{Placement, Rest, print_place_tree};
use crate::plan::Topology;
use crate::produce::small::{host_radius_mm, spool_up};
use crate::produce::{
    ProduceCtx, apply_cuts, apply_tab_slots, axis_instances, on_body_axis, produce,
};
use crate::tree::{
    Contour2, IDENTITY, Mat34, Node, Op, Region2, Seg2, apply, compose, mm, snap_angle, snap_mm,
    translation,
};

/// Deepest a child is ever extended into its parent, millimetres.
pub const MAX_FUSE_DEPTH_MM: f64 = 1.0;

/// What a merged solid is called after its first component: `-merged`.
pub const MERGED_SUFFIX: &str = "-merged";

/// The sentence of the error for parts that touch but share no volume.
pub const NO_SHARED_VOLUME: &str =
    "these parts share no volume; they cannot be merged into one solid";

/// How close a point must be to a part's surface to be on it, millimetres,
/// when a shared edge is traced back to the parts it belongs to. The edge
/// is read from positions rounded to f32, so the bound also grows with the
/// size of the solid ([`TOUCH_REL`]).
const TOUCH_TOL_MM: f64 = 1.0e-3;
/// [`TOUCH_TOL_MM`] is at least this fraction of the largest coordinate:
/// eight times what rounding to f32 can move a position.
const TOUCH_REL: f64 = 1.0e-6;
/// How many shared edges are traced back before giving up on naming the
/// parts.
const MAX_TRACED_EDGES: usize = 32;

/// The fuse depth for a parent whose wall is `wall_mm` thick (`None` for a
/// solid parent): half the wall, at most [`MAX_FUSE_DEPTH_MM`], and that
/// maximum for a solid parent. It never reaches the parent's bore.
/// cite: n/a fuse depth rule, no physics
#[must_use]
pub fn fuse_depth_mm(wall_mm: Option<f64>) -> f64 {
    match wall_mm {
        Some(wall) if wall > 0.0 => (wall / 2.0).min(MAX_FUSE_DEPTH_MM),
        _ => MAX_FUSE_DEPTH_MM,
    }
}

/// The wall thickness of a parent of this shape, millimetres, as
/// [`fuse_depth_mm`] takes it: half the difference of the diameters of a
/// tube or ring, the `thickness` of a nose cone or transition, the `wall`
/// of a tank. `None` for a solid parent: a bulkhead, a part with no bore or
/// no thickness, a wall that fills the part.
/// cite: n/a wall thickness from stated diameters, no physics
#[must_use]
pub fn wall_mm(shape: &EvalShape) -> Option<f64> {
    let (wall, radius) = match shape {
        EvalShape::BodyTube { od, id, .. }
        | EvalShape::InnerTube { od, id, .. }
        | EvalShape::Coupler { od, id, .. }
        | EvalShape::CenteringRing { od, id, .. }
        | EvalShape::EngineBlock { od, id, .. }
        | EvalShape::LaunchLug { od, id, .. }
        | EvalShape::TubeFinSet { od, id, .. } => (mm(0.5 * (od - id)), mm(0.5 * od)),
        EvalShape::NoseCone { od, thickness, .. } => (mm(*thickness), mm(0.5 * od)),
        EvalShape::Transition {
            fore_od,
            aft_od,
            thickness,
            ..
        } => (mm(*thickness), mm(0.5 * fore_od.max(*aft_od))),
        EvalShape::Tank { od, wall, .. } => (mm(*wall), mm(0.5 * od)),
        _ => return None,
    };
    // A negated comparison also turns away NaN.
    if !(wall > 0.0 && wall < radius) {
        return None;
    }
    Some(wall)
}

/// A merged selection as one tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    /// The solid's name and file stem: `<first-id>-merged`.
    pub name: String,
    /// The union, in the body frame, named as the solid is. Its operands are
    /// the members: every body of every instance of every component, each
    /// with its component as `source`, and after each fused child instance
    /// its extension into the parent.
    pub tree: Node,
    /// The components in it, first selected first.
    pub component_ids: Vec<String>,
    /// Cut children subtracted across all members.
    pub cuts: u32,
    /// Tab slots cut across all members (none for a fin set that is itself a
    /// member).
    pub tab_slots: u32,
    /// Expected topology before evaluation: one solid, and one shell plus
    /// the members' sealed cavities. An export replaces it with the
    /// evaluated mesh's counts ([`crate::plan::ExportPlan::settle`]).
    pub expect: Topology,
    /// The largest radius about the body axis among the members,
    /// millimetres: what the solid's segment count is taken from. `None`
    /// when no member is coaxial with the body.
    pub coaxial_radius_mm: Option<f64>,
    /// The side the solid rests on in `print` placement: always its aft end.
    pub rest: Rest,
}

impl Merged {
    /// The transform into the file's frame (`PlannedSolid::place`): the
    /// identity for `design` placement; for `print`, the solid stood on its
    /// aft end, resting on `z = 0` and centred on the X and Y origin (R2.5).
    /// The aft end is the largest body-frame `x` any member reaches.
    /// cite: n/a print placement, no physics
    pub fn place(&self, placement: Placement) -> Result<Mat34, SolidError> {
        match placement {
            Placement::Design => Ok(IDENTITY),
            Placement::Print => print_place_tree(self.rest, &self.tree),
        }
    }
}

/// The name of the solid a merge of a selection starting with `first_id`
/// gives: `<first-id>-merged`.
/// cite: n/a naming rule, no physics
#[must_use]
pub fn merged_name(first_id: &str) -> String {
    format!("{first_id}{MERGED_SUFFIX}")
}

/// Unions the components `ids` (already expanded with children, in selection
/// order) into one tree in the body frame.
///
/// - Every instance of each component is in the union (R2.4), each body as
///   its own operand; nothing is evaluated.
/// - Cut children are subtracted from each member
///   ([`crate::produce::apply_cuts`]).
/// - When `tab_slots` is set, a member gets a slot for the tab of each fin
///   attached to it, grown by `slot_clearance_mm`, except for fin sets that
///   are themselves members ([`crate::produce::apply_tab_slots`]): those
///   keep their tabs through the wall.
/// - A member whose parent is also a member is extended into it by the fuse
///   depth ([`extend`]). A fin's root is dropped along its whole chord.
/// - The result is named `<first-id>-merged` and rests on its aft end.
///
/// An id listed twice is taken once. Errors: no ids
/// ([`SolidErrorKind::InvalidRequest`]); an id the model does not have
/// ([`SolidErrorKind::UnknownComponent`]); a cut, a kind that cannot be
/// exported or a part with no volume ([`SolidErrorKind::NotExportable`]);
/// and whatever a producer or a hook returns, each naming its component.
///
/// Members that do not touch stay separate parts of the one solid; whether
/// members touch without sharing volume is only known after evaluation
/// ([`check_merged`]).
/// cite: n/a boolean union of fused child solids, no physics
pub fn merge(
    ctx: &ProduceCtx<'_>,
    ids: &[String],
    tab_slots: bool,
    slot_clearance_mm: f64,
) -> Result<Merged, SolidError> {
    let mut members: Vec<&EvalComponent> = Vec::with_capacity(ids.len());
    for id in ids {
        if members.iter().any(|c| c.id == *id) {
            continue;
        }
        let Some(c) = ctx.model.components.iter().find(|c| c.id == *id) else {
            return Err(SolidError::new(
                SolidErrorKind::UnknownComponent,
                "the model has no component with this id",
            )
            .for_component(id.clone()));
        };
        if c.cut {
            return Err(SolidError::new(
                SolidErrorKind::NotExportable,
                "a cut is removed from its parent and is not exported as a part",
            )
            .for_component(id.clone()));
        }
        members.push(c);
    }
    let Some(first) = members.first() else {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            "a merge needs at least one component id",
        ));
    };
    let name = merged_name(&first.id);
    let component_ids: Vec<String> = members.iter().map(|c| c.id.clone()).collect();

    let mut operands: Vec<Node> = Vec::new();
    let mut cuts = 0u32;
    let mut slots = 0u32;
    let mut cavities = 0u32;
    let mut radius: Option<f64> = None;
    for c in &members {
        let named = |e: SolidError| {
            if e.component.is_some() {
                e
            } else {
                e.for_component(c.id.clone())
            }
        };
        let parent = c
            .parent
            .as_deref()
            .and_then(|p| members.iter().find(|m| m.id == p));
        // A fin with a shaped section reaches into its parent through its
        // own loft (`fin_set_fused`); every other child gets `extension`.
        // On a tapered or curved parent that loft reaches past the deepest
        // point of the surface under the root and is then cut back
        // ([`FusedTrim`]).
        let trim = parent.and_then(|p| FusedTrim::of(ctx, p, c));
        let fused = parent.and_then(|p| {
            let depth = trim
                .as_ref()
                .map_or(fuse_depth_mm(wall_mm(&p.shape)), |t| t.reach);
            crate::produce::fin::fin_set_fused(ctx, c, snap_mm(depth))
        });
        let trim = trim.filter(|_| fused.is_some());

        let extended = fused.is_none();
        let part = match fused {
            Some(part) => {
                let mut part = part?;
                if let Some(p) = parent
                    && let Some(ends) = flush_ends(ctx, p, c)
                {
                    // On a tapered parent the block reaches as deep as the
                    // loft, and the trim cuts both back.
                    let depth = trim
                        .as_ref()
                        .map_or_else(|| snap_mm(fuse_depth_mm(wall_mm(&p.shape))), |t| t.reach);
                    for body in &mut part.bodies {
                        let fin = std::mem::replace(body, placeholder());
                        *body = squared(fin, &ends, depth, ends.thickness);
                    }
                }
                part
            }
            None => produce(ctx, c)?,
        };
        if let Some(r) = part.coaxial_radius_mm {
            radius = Some(radius.map_or(r, |known| known.max(r)));
        }
        for (i, m) in part.instances.iter().enumerate() {
            // A cutter or a slot that reaches two bodies of one instance is
            // still one cutter and one slot.
            let mut instance_cuts = 0u32;
            let mut instance_slots = 0u32;
            for (k, expect) in part.expect.iter().enumerate() {
                let Some(tree) = part.body_at(k, i) else {
                    return Err(named(SolidError::new(
                        SolidErrorKind::InvalidTree,
                        "the part has no body or no instance to merge",
                    )));
                };
                let (tree, n) = apply_cuts(ctx, c, tree).map_err(named)?;
                instance_cuts = instance_cuts.max(n);
                let tree = if tab_slots {
                    let (tree, n) =
                        apply_tab_slots(ctx, c, tree, slot_clearance_mm, &component_ids)
                            .map_err(named)?;
                    instance_slots = instance_slots.max(n);
                    tree
                } else {
                    tree
                };
                cavities = cavities.saturating_add(expect.shells.saturating_sub(expect.solids));
                let tree = match &trim {
                    Some(t) => t.apply(tree, m, &format!("{}/trim-{}", c.id, i + 1)),
                    None => tree,
                };
                operands.push(sourced(tree, &c.id));
            }
            if extended
                && let Some(parent) = parent
                && let Some(extra) = extension(parent, c, m, &format!("{}/fuse-{}", c.id, i + 1))
            {
                // A lug stands on a tube along a line, the two round
                // surfaces tangent there: the exact kernel cannot fuse
                // those two directly. The lug and its rib are fused first,
                // which buries that line, and the tube then meets only the
                // rib's flat sides. On a tapered or curved parent the lug
                // touches it at a point at most, and the rib cut back to
                // the parent's surface fuses with both in one step.
                if matches!(c.shape, EvalShape::LaunchLug { .. })
                    && !matches!(extra.op, Op::Difference { .. })
                    && let Some(lug) = operands.pop()
                {
                    operands.push(Node::new(
                        format!("{}/fused-{}", c.id, i + 1),
                        Some(&c.id),
                        Op::Union(vec![lug, extra]),
                    ));
                } else {
                    operands.push(extra);
                }
            }
            cuts = cuts.saturating_add(instance_cuts);
            slots = slots.saturating_add(instance_slots);
        }
        operands.extend(inner_bands(&members, c));
    }
    if operands.is_empty() {
        return Err(SolidError::new(
            SolidErrorKind::NotExportable,
            "the selection has no solid to merge",
        )
        .for_component(first.id.clone()));
    }
    Ok(Merged {
        tree: Node::new(name.clone(), Some(&first.id), Op::Union(operands)),
        name,
        component_ids,
        cuts,
        tab_slots: slots,
        expect: Topology {
            solids: 1,
            shells: 1u32.saturating_add(cavities),
        },
        coaxial_radius_mm: radius,
        rest: Rest::AftDown,
    })
}

/// Extends `tree`, one placed instance of `child` in the body frame, into
/// `parent` by the fuse depth, so that their union is one connected part
/// (R2.3). The result is the union of `tree` and the extension, named
/// `<tree id>/fused`; a child with no extension comes back unchanged.
///
/// This has the signature of the hook [`crate::produce::apply_fuse`].
/// [`merge`] does the same from the instance transforms it already has, so
/// a caller of [`merge`] never calls this. Here the instance's transform is
/// read from `tree`: the node `<id>/instance-<n>` that
/// [`crate::produce::Part::body_at`] wraps a moved instance in, also under
/// the bases of differences; a tree without one is taken to be in the part
/// frame already.
///
/// Rules:
/// - a fin (trapezoidal, elliptical, freeform): a block the fin's thickness
///   wide under the whole root chord, from the root down by the fuse depth.
///   The planform above the root and the tab are untouched;
/// - a rail button: a disc of the base's diameter under the foot, from the
///   foot down to the fuse depth below the parent's outer surface (further
///   by any gap the model leaves between the foot and the surface);
/// - a launch lug: a rib half the lug's outer diameter wide, along the
///   lug's whole length, from the middle of the lug's wall under its axis
///   down to the fuse depth below the parent's outer surface. It stays
///   below the bore, so the bore is clear;
/// - any other child: none.
///
/// The parent's outer surface is the one the model draws and places parts
/// on (`rw_geom::meridian::model_outer`). Where it is one radius under the
/// whole child (a tube), the extension stops the fuse depth below that
/// radius; on a tapered or curved parent it is cut back to the fuse depth
/// below the surface at every station, and to the parent's ends. A
/// lug's instance transform is a shift off the body axis; the rib points
/// from the lug's axis towards the body axis.
///
/// cite: n/a fuse extension of a child into its parent, no physics
pub fn extend(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    child: &EvalComponent,
    tree: Node,
) -> Result<Node, SolidError> {
    // Nothing is sampled here; the context is the hook's.
    let _ = ctx;
    let frame = instance_frame(&tree);
    let Some(extra) = extension(parent, child, &frame, &format!("{}/fuse", tree.id)) else {
        return Ok(tree);
    };
    Ok(Node {
        id: format!("{}/fused", tree.id),
        source: tree.source.clone().or_else(|| Some(child.id.clone())),
        op: Op::Union(vec![tree, extra]),
    })
}

/// The transform of the instance wrapper in `tree`, or the identity.
fn instance_frame(tree: &Node) -> Mat34 {
    match &tree.op {
        Op::Transform { m, child } if tree.id.starts_with(&format!("{}/instance-", child.id)) => *m,
        Op::Difference { base, .. } => instance_frame(base),
        _ => IDENTITY,
    }
}

/// `tree` with `id` as its source when it has none.
fn sourced(mut tree: Node, id: &str) -> Node {
    if tree.source.is_none() {
        tree.source = Some(id.to_string());
    }
    tree
}

/// What `child` gains to reach into `parent`, in the body frame: the solid
/// in the child's part frame moved by `frame`, the instance's transform.
/// `None` for a child that has no extension.
///
/// On a parent whose surface is one radius under the whole child (a tube)
/// the extension is a block, a disc or a rib down to the fuse depth below
/// that radius. On a tapered or curved parent (a transition, a nose cone, a
/// tank's dome) the same block reaches down past the surface and is then
/// cut back to the fuse depth below the surface at every station
/// ([`Surface::core`]): it follows the parent, never short of its surface
/// and never into its bore, and stops at the parent's ends.
fn extension(
    parent: &EvalComponent,
    child: &EvalComponent,
    frame: &Mat34,
    id: &str,
) -> Option<Node> {
    let depth = snap_mm(fuse_depth_mm(wall_mm(&parent.shape)));
    let surface = Surface::of(parent);
    match &child.shape {
        EvalShape::TrapezoidalFinSet { fins, .. }
        | EvalShape::EllipticalFinSet { fins, .. }
        | EvalShape::FreeformFinSet { fins, .. } => {
            // The root as the fin, its outline and its slot take it
            // (`rw_geom::contours::fin_root`): a freeform outline normalised
            // once (repeated and closing points dropped), its points on the
            // base line (C11).
            let [lo, hi] = fin_root(&child.shape)?;
            let root = [mm(lo), mm(hi)];
            let thickness = mm(fins.thickness);
            let Some(surface) = surface else {
                return root_drop(&child.id, root, thickness, depth, frame, id);
            };
            let run = RootRun::of(frame, root);
            if surface.level(run.stations) {
                return root_drop(&child.id, root, thickness, depth, frame, id);
            }
            let (along, stations) = run.clipped(surface.span())?;
            let low = surface.lowest(stations)? - depth;
            if low >= run.radius {
                // Buried deeper than the fuse depth along all of it.
                return None;
            }
            let reach = snap_mm(run.radius - (low - CORE_MARGIN_MM).max(CORE_FLOOR_MM));
            let raw = root_drop(
                &child.id,
                along,
                thickness,
                reach,
                frame,
                &format!("{id}/raw"),
            )?;
            let core = surface.core(stations, depth, thickness, &child.id, id)?;
            Some(trimmed(&child.id, raw, core, id))
        }
        EvalShape::RailButton { od, .. } => {
            let host = host_radius_mm(Some(parent), child);
            let base = if child.radial > 0.0 {
                mm(child.radial)
            } else {
                host
            };
            let foot = mm(0.5 * od);
            let centre = apply(frame, [0.0, 0.0, 0.0])[0];
            let stations = [centre - foot, centre + foot];
            match surface {
                Some(surface) if !surface.level(stations) => {
                    let (_, stations) = clip(stations, stations, surface.span())?;
                    let low = surface.lowest(stations)? - depth;
                    if low >= base {
                        return None;
                    }
                    let reach = snap_mm(base - (low - CORE_MARGIN_MM).max(CORE_FLOOR_MM));
                    let raw = base_drop(&child.id, foot, reach, frame, &format!("{id}/raw"))?;
                    let core = surface.core(stations, depth, 2.0 * foot, &child.id, id)?;
                    Some(trimmed(&child.id, raw, core, id))
                }
                _ => {
                    let gap = (base - host).max(0.0);
                    base_drop(&child.id, foot, snap_mm(gap + depth), frame, id)
                }
            }
        }
        EvalShape::LaunchLug {
            length,
            od,
            id: bore,
        } => {
            let station = mm(child.x_fore);
            let lug = Lug {
                along: [station, station + mm(*length)],
                outer: mm(0.5 * od),
                bore: mm(0.5 * bore.min(*od)).max(0.0),
            };
            match surface {
                Some(surface) if !surface.level(lug.along) => {
                    let (along, stations) = clip(lug.along, lug.along, surface.span())?;
                    let low = surface.lowest(stations)? - depth;
                    let lug = Lug { along, ..lug };
                    if low >= lug_top(&lug, frame) {
                        // Buried deeper than the fuse depth along all of it.
                        return None;
                    }
                    let raw = lug_rib(
                        &child.id,
                        &lug,
                        snap_mm((low - CORE_MARGIN_MM).max(CORE_FLOOR_MM)),
                        frame,
                        &format!("{id}/raw"),
                    )?;
                    let core = surface.core(stations, depth, 2.0 * lug.outer, &child.id, id)?;
                    Some(trimmed(&child.id, raw, core, id))
                }
                _ => {
                    let surface = host_radius_mm(Some(parent), child);
                    lug_rib(&child.id, &lug, surface - depth, frame, id)
                }
            }
        }
        _ => None,
    }
}

/// How far below the deepest point an extension must reach before the
/// parent's core cuts it back, millimetres: past the surface, so the cut,
/// not the block's own floor, is what is left.
const CORE_MARGIN_MM: f64 = 1.0;

/// The least radius a block cut back by the core is ever built down to,
/// millimetres: it stays off the body axis.
const CORE_FLOOR_MM: f64 = 0.01;

/// Two radii of a parent's surface this close are one radius, millimetres.
const LEVEL_MM: f64 = 1.0e-9;

/// `raw` less the parent's core: what is left of an extension above the
/// fuse depth below the parent's surface.
fn trimmed(source: &str, raw: Node, core: Node, id: &str) -> Node {
    Node::new(
        id,
        Some(source),
        Op::Difference {
            base: Box::new(raw),
            cutters: vec![core],
        },
    )
}

/// `along` (a run in some frame) and `stations` (the same run as body-frame
/// stations, the same direction) clipped to `span`, in step. `None` when
/// nothing of the run is on the span.
fn clip(along: [f64; 2], stations: [f64; 2], span: [f64; 2]) -> Option<([f64; 2], [f64; 2])> {
    let [s0, s1] = stations;
    let lo = s0.min(s1).max(span[0]);
    let hi = s0.max(s1).min(span[1]);
    if hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    if (s1 - s0).abs() < LEVEL_MM {
        return Some((along, [lo, hi]));
    }
    // The run's own coordinate at a station, by the linear map between them.
    let at = |x: f64| snap_mm(along[0] + (x - s0) / (s1 - s0) * (along[1] - along[0]));
    let (a, b) = (at(lo), at(hi));
    Some(([a.min(b), a.max(b)], [lo, hi]))
}

/// A fin's root as the body frame has it: the stations of its two ends and
/// the radius it stands at.
struct RootRun {
    /// The root in the fin's frame, `[lo, hi]` along its chord.
    along: [f64; 2],
    /// The stations the ends of the root are at.
    stations: [f64; 2],
    /// How far the root's middle is from the body axis.
    radius: f64,
}

impl RootRun {
    fn of(frame: &Mat34, along: [f64; 2]) -> RootRun {
        let p0 = apply(frame, [along[0], 0.0, 0.0]);
        let p1 = apply(frame, [along[1], 0.0, 0.0]);
        let mid = apply(frame, [0.5 * (along[0] + along[1]), 0.0, 0.0]);
        RootRun {
            along,
            stations: [p0[0], p1[0]],
            radius: (mid[1] * mid[1] + mid[2] * mid[2]).sqrt(),
        }
    }

    /// The root (in the fin's frame) and its stations, on `span` only.
    fn clipped(&self, span: [f64; 2]) -> Option<([f64; 2], [f64; 2])> {
        clip(self.along, self.stations, span)
    }
}

/// A parent's outer surface as the model draws it and places parts on it
/// ([`model_outer`]), in the body frame, millimetres: `[station, radius]`,
/// fore to aft, with vertical steps at shoulders.
struct Surface(Vec<[f64; 2]>);

impl Surface {
    /// `None` for a parent with no outline (a fin, a part with no length).
    fn of(parent: &EvalComponent) -> Option<Surface> {
        let points: Vec<[f64; 2]> = model_outer(&parent.shape)
            .iter()
            .map(|p| [mm(parent.x_fore + p[0]), mm(p[1])])
            .collect();
        (points.len() >= 2).then_some(Surface(points))
    }

    /// The first and last station.
    fn span(&self) -> [f64; 2] {
        [self.0[0][0], self.0[self.0.len() - 1][0]]
    }

    /// The radius at `x`, as the model reads it ([`model_radius_at`]).
    fn at(&self, x: f64) -> Option<f64> {
        model_radius_at(&self.0, x)
    }

    /// The outline over `stations`: its two ends and every point between.
    fn over(&self, stations: [f64; 2]) -> Option<Vec<[f64; 2]>> {
        let [a, b] = [stations[0].min(stations[1]), stations[0].max(stations[1])];
        let mut points = vec![[a, self.at(a)?]];
        points.extend(self.0.iter().filter(|p| p[0] > a && p[0] < b).copied());
        points.push([b, self.at(b)?]);
        Some(points)
    }

    /// True when the surface is one radius all along `stations`, all of
    /// which are on it: a tube, or the straight part of a body.
    fn level(&self, stations: [f64; 2]) -> bool {
        self.over(stations).is_some_and(|points| {
            let r0 = points[0][1];
            points.iter().all(|p| (p[1] - r0).abs() <= LEVEL_MM)
        })
    }

    /// The least radius along `stations`.
    fn lowest(&self, stations: [f64; 2]) -> Option<f64> {
        Some(
            self.over(stations)?
                .iter()
                .fold(f64::INFINITY, |r, p| r.min(p[1])),
        )
    }

    /// The parent's core under `stations`, widened by `reach` either way and
    /// kept on the span: everything nearer the axis than `depth` below the
    /// surface, a revolve of the outline moved in by `depth`. What it cuts
    /// from an extension is in the parent's wall past the fuse depth, in its
    /// bore, or under it; what it leaves is the extension's part above the
    /// fuse depth, which follows the surface at every station.
    fn core(
        &self,
        stations: [f64; 2],
        depth: f64,
        reach: f64,
        source: &str,
        id: &str,
    ) -> Option<Node> {
        self.core_profile(stations, depth, reach, None, source, id)
    }

    /// [`Self::core`], not kept on the span: past the parent's ends it
    /// reaches out to `beyond`, so it takes all of what it cuts there.
    fn core_beyond(
        &self,
        stations: [f64; 2],
        depth: f64,
        reach: f64,
        beyond: f64,
        source: &str,
        id: &str,
    ) -> Option<Node> {
        self.core_profile(stations, depth, reach, Some(beyond), source, id)
    }

    fn core_profile(
        &self,
        stations: [f64; 2],
        depth: f64,
        reach: f64,
        beyond: Option<f64>,
        source: &str,
        id: &str,
    ) -> Option<Node> {
        let span = self.span();
        let (want_a, want_b) = (snap_mm(stations[0] - reach), snap_mm(stations[1] + reach));
        let a = want_a.max(span[0]);
        let b = want_b.min(span[1]);
        let moved_in = |r: f64| snap_mm((r - depth).max(CORE_FLOOR_MM));
        let mut points: Vec<[f64; 2]> = Vec::new();
        if b > a {
            points.extend(self.over([a, b])?.iter().map(|p| [p[0], moved_in(p[1])]));
        }
        let (start, end) = match beyond.map(snap_mm) {
            Some(rb) => {
                if want_a < span[0] {
                    points.insert(0, [span[0].min(want_b), rb]);
                    points.insert(0, [want_a, rb]);
                }
                if want_b > span[1] {
                    points.push([span[1].max(want_a), rb]);
                    points.push([want_b, rb]);
                }
                (want_a, want_b)
            }
            None => (a, b),
        };
        if end.partial_cmp(&start) != Some(std::cmp::Ordering::Greater) || points.is_empty() {
            return None;
        }
        let mut segs: Vec<Seg2> = points.into_iter().map(|to| Seg2::Line { to }).collect();
        segs.push(Seg2::Line { to: [end, 0.0] });
        segs.push(Seg2::Line { to: [start, 0.0] });
        // Points that land on one another (a step of no height once moved
        // in) are one point.
        segs.dedup();
        Some(Node::new(
            format!("{id}/core"),
            Some(source),
            Op::Revolve {
                profile: Contour2::Path {
                    start: [start, 0.0],
                    segs,
                },
            },
        ))
    }
}

/// How a fin set whose root reaches into its parent through its own loft
/// (`fin_set_fused`: a shaped section, or cant) is cut back on a parent that
/// is not one radius under its root: the loft reaches `reach` below the
/// root, past the deepest point of the surface, and everything of it below
/// the root that is nearer the axis than the fuse depth below the surface,
/// or past the parent's ends, is cut off, except the tab (the model's own).
struct FusedTrim {
    /// How far the loft is carried below the root, millimetres.
    reach: f64,
    /// The block below the root that may be cut, in the fin's frame:
    /// `[x0, y0, z0]` to `[x1, 0, z1]`, and the tab it keeps.
    slab: ([f64; 3], [f64; 3]),
    tab: Option<([f64; 3], [f64; 3])>,
    /// The parent's core, in the body frame.
    core: Node,
}

impl FusedTrim {
    fn of(ctx: &ProduceCtx<'_>, parent: &EvalComponent, c: &EvalComponent) -> Option<FusedTrim> {
        let fins = match &c.shape {
            EvalShape::TrapezoidalFinSet { fins, .. }
            | EvalShape::EllipticalFinSet { fins, .. }
            | EvalShape::FreeformFinSet { fins, .. } => fins,
            _ => return None,
        };
        let surface = Surface::of(parent)?;
        let [lo, hi] = fin_root(&c.shape)?;
        let root = [mm(lo), mm(hi)];
        let (frames, _) = crate::produce::fin::fin_placement(ctx, c)?;
        let run = RootRun::of(frames.first()?, root);
        if surface.level(run.stations) {
            return None;
        }
        let depth = snap_mm(fuse_depth_mm(wall_mm(&parent.shape)));
        let thickness = mm(fins.thickness);
        // Nothing of the root on the parent: the loft keeps the plain
        // depth, and the cut takes all of it below the root.
        let low = run
            .clipped(surface.span())
            .and_then(|(_, stations)| surface.lowest(stations))
            .map_or(run.radius, |s| s - depth);
        let reach = snap_mm((run.radius - (low - CORE_MARGIN_MM).max(CORE_FLOOR_MM)).max(depth));
        let side = thickness + 1.0;
        let slab = (
            [root[0] - side, -(reach + 1.0), -side],
            [root[1] + side, 0.0, side],
        );
        let tab = fins
            .tab
            .as_ref()
            .filter(|t| t.height > 0.0 && t.length > 0.0)
            .map(|t| {
                let (a, b) = (mm(t.offset), mm(t.offset + t.length));
                ([a, -mm(t.height), -side], [b, 0.0, side])
            });
        let stations = [
            run.stations[0].min(run.stations[1]),
            run.stations[0].max(run.stations[1]),
        ];
        let core = surface.core_beyond(
            stations,
            depth,
            2.0 * side,
            run.radius + 2.0 * side,
            &c.id,
            &c.id,
        )?;
        Some(FusedTrim {
            reach,
            slab,
            tab,
            core,
        })
    }

    /// `tree`, one placed instance of the fused fin moved by `frame`, cut
    /// back.
    fn apply(&self, tree: Node, frame: &Mat34, id: &str) -> Node {
        let source = tree.source.clone();
        let src = source.as_deref();
        let source_id = src.unwrap_or(id);
        let block = |name: &str, (lo, hi): ([f64; 3], [f64; 3])| {
            cuboid(&format!("{id}/{name}"), source_id, lo, hi)
        };
        let mut under = block("slab", self.slab);
        if let Some(tab) = self.tab {
            under = Node::new(
                format!("{id}/under"),
                src,
                Op::Difference {
                    base: Box::new(under),
                    cutters: vec![block("tab", tab)],
                },
            );
        }
        let placed = Node::new(
            format!("{id}/placed"),
            src,
            Op::Transform {
                m: *frame,
                child: Box::new(under),
            },
        );
        let cutter = Node::new(
            format!("{id}/cutter"),
            src,
            Op::Intersection(vec![placed, self.core.clone()]),
        );
        Node::new(
            id,
            src,
            Op::Difference {
                base: Box::new(tree),
                cutters: vec![cutter],
            },
        )
    }
}

/// A root end this close to a parent's end is flush with it, millimetres.
const FLUSH_MM: f64 = 1.0e-3;

/// The ends of a fin's root (in its own frame, along the chord) that are
/// flush with an end of its parent; `None` when neither is.
fn flush_ends(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    c: &EvalComponent,
) -> Option<FlushEnds> {
    let surface = Surface::of(parent)?;
    let [lo, hi] = fin_root(&c.shape)?;
    let root = [mm(lo), mm(hi)];
    let (frames, _) = crate::produce::fin::fin_placement(ctx, c)?;
    let run = RootRun::of(frames.first()?, root);
    let span = surface.span();
    let on_end = |x: f64| span.iter().any(|e| (x - e).abs() <= FLUSH_MM);
    // A tab that reaches the end squares it off itself, and the notch
    // would take a corner of it.
    let tab = match &c.shape {
        EvalShape::TrapezoidalFinSet { fins, .. }
        | EvalShape::EllipticalFinSet { fins, .. }
        | EvalShape::FreeformFinSet { fins, .. } => fins
            .tab
            .as_ref()
            .filter(|t| t.height > 0.0 && t.length > 0.0)
            .map(|t| [mm(t.offset), mm(t.offset + t.length)]),
        _ => None,
    };
    let clear = |a: f64, b: f64| tab.is_none_or(|[t0, t1]| t1 <= a || t0 >= b);
    // A canted fin's end crosses the end plane at a slant, and a block
    // turned with it would stand past that plane.
    let thickness = match &c.shape {
        EvalShape::TrapezoidalFinSet { fins, .. }
        | EvalShape::EllipticalFinSet { fins, .. }
        | EvalShape::FreeformFinSet { fins, .. }
            if snap_angle(fins.cant) == 0.0 =>
        {
            mm(fins.thickness)
        }
        _ => return None,
    };
    let ends = FlushEnds {
        root,
        thickness,
        leading: on_end(run.stations[0]) && clear(root[0], root[0] + thickness),
        trailing: on_end(run.stations[1]) && clear(root[1] - thickness, root[1]),
    };
    (ends.leading || ends.trailing).then_some(ends)
}

/// Which ends of a fin's root are flush with an end of its parent.
struct FlushEnds {
    root: [f64; 2],
    thickness: f64,
    leading: bool,
    trailing: bool,
}

/// A fin body from `fin_set_fused`, in its own frame, squared off below the
/// root at a flush end (R2.3). The loft carries the root
/// section straight down into the parent's wall, and a rounded or sharp end
/// of that section would touch the parent's end plane along a line, tangent
/// to it, which the exact kernel cannot fuse. So below the root, over the
/// last three quarters of the fin's thickness, the loft is cut away and a
/// block the fin's full thickness and the fuse depth deep takes its place:
/// the parent's end plane then meets the block's flat end, as it meets a
/// square fin's. The block is in the wall but for the hair between a flat
/// root and a round tube. Both are made in the fin's own frame, before an
/// instance moves it, so their shared faces are exact.
fn squared(body: Node, ends: &FlushEnds, depth: f64, thickness: f64) -> Node {
    let source = body.source.clone().unwrap_or_else(|| body.id.clone());
    let run = snap_mm(0.75 * thickness).min(snap_mm(0.25 * (ends.root[1] - ends.root[0])));
    let half = snap_mm(0.5 * thickness);
    let wide = snap_mm(thickness + 1.0);
    let deep = snap_mm(depth + 1.0);
    let [x0, x1] = ends.root;
    let mut cuts = Vec::new();
    let mut blocks = Vec::new();
    if ends.leading {
        cuts.push(cuboid(
            &format!("{}/cut-le", body.id),
            &source,
            [x0 - 1.0, -deep, -wide],
            [snap_mm(x0 + run), 0.0, wide],
        ));
        blocks.push(cuboid(
            &format!("{}/end-le", body.id),
            &source,
            [x0, -depth, -half],
            [snap_mm(x0 + run), 0.0, half],
        ));
    }
    if ends.trailing {
        cuts.push(cuboid(
            &format!("{}/cut-te", body.id),
            &source,
            [snap_mm(x1 - run), -deep, -wide],
            [x1 + 1.0, 0.0, wide],
        ));
        blocks.push(cuboid(
            &format!("{}/end-te", body.id),
            &source,
            [snap_mm(x1 - run), -depth, -half],
            [x1, 0.0, half],
        ));
    }
    let id = body.id.clone();
    let src = body.source.clone();
    let cut = Node {
        id: format!("{id}/cut"),
        source: src.clone(),
        op: Op::Difference {
            base: Box::new(Node {
                id: format!("{id}/fused"),
                ..body
            }),
            cutters: cuts,
        },
    };
    let mut parts = vec![cut];
    parts.extend(blocks);
    Node {
        id,
        source: src,
        op: Op::Union(parts),
    }
}

/// An empty stand-in, while a body is moved out to be rebuilt.
fn placeholder() -> Node {
    Node::new("", None, Op::Union(Vec::new()))
}

/// A box from `lo` to `hi`: an extrude along +Z of its XY rectangle, moved
/// to `lo`'s Z.
fn cuboid(id: &str, source: &str, lo: [f64; 3], hi: [f64; 3]) -> Node {
    let outer = Contour2::Path {
        start: [lo[0], lo[1]],
        segs: vec![
            Seg2::Line { to: [hi[0], lo[1]] },
            Seg2::Line { to: [hi[0], hi[1]] },
            Seg2::Line { to: [lo[0], hi[1]] },
            Seg2::Line { to: [lo[0], lo[1]] },
        ],
    };
    let plate = Node::new(
        format!("{id}/plate"),
        Some(source),
        Op::Extrude {
            region: Region2 {
                outer,
                holes: Vec::new(),
            },
            height: hi[2] - lo[2],
        },
    );
    Node::new(
        id,
        Some(source),
        Op::Transform {
            m: translation([0.0, 0.0, lo[2]]),
            child: Box::new(plate),
        },
    )
}

/// The bands that join `c`, an inner part on the body axis, to the members
/// round it whose bore its outer surface only touches (R2.3): a coupler, a
/// ring or a bulkhead in a tube, a motor mount in its rings. Each band is a
/// ring on `c`'s outer surface over the length the two share, reaching out
/// by the fuse depth of the part round it and in by `c`'s own (at most the
/// fuse depth each, half a wall), so the two share volume and neither
/// surface changes where it shows. Its section is a hexagon whose ends come
/// to a point on the surface they share, at each end of the shared length:
/// faces of one part that lie on the other's (the two touching cylinders,
/// the end faces of a ring) would leave the kernel slivers, so the band
/// meets them only along those two circles, which are corners of both. The
/// part round it is `c`'s parent, or another inner part of the same parent.
/// A part that is not inside another (a nose's shoulder in the next tube,
/// which only touches it) gets none.
fn inner_bands(members: &[&EvalComponent], c: &EvalComponent) -> Vec<Node> {
    let mut bands = Vec::new();
    if c.containment != AnchorKind::Inner {
        return bands;
    }
    let Some(outer) = inner_outer_mm(&c.shape) else {
        return bands;
    };
    let inward = fuse_depth_mm(wall_mm(&c.shape)).min(0.5 * outer);
    let Some(own) = on_axis_runs(c) else {
        return bands;
    };
    for b in members {
        if b.id == c.id {
            continue;
        }
        let around = c.parent.as_deref() == Some(b.id.as_str())
            || (b.containment == AnchorKind::Inner && b.parent.is_some() && b.parent == c.parent);
        let Some(bore) = bore_mm(&b.shape) else {
            continue;
        };
        if !around || (bore - outer).abs() > TOUCH_TOL_MM {
            continue;
        }
        let Some(theirs) = on_axis_runs(b) else {
            continue;
        };
        let outward = snap_mm(fuse_depth_mm(wall_mm(&b.shape)));
        for run in &own {
            for other in &theirs {
                let (x0, x1) = (run[0].max(other[0]), run[1].min(other[1]));
                if x1 - x0 <= TOUCH_TOL_MM {
                    continue;
                }
                // At 45 degrees, and no more than a third of the shared
                // length each way, so the hexagon keeps its flats.
                let third = (x1 - x0) / 3.0;
                let (din, dout) = (snap_mm(inward.min(third)), snap_mm(outward.min(third)));
                let profile = Contour2::Path {
                    start: [x0, outer],
                    segs: vec![
                        Seg2::Line {
                            to: [snap_mm(x0 + din), snap_mm(outer - din)],
                        },
                        Seg2::Line {
                            to: [snap_mm(x1 - din), snap_mm(outer - din)],
                        },
                        Seg2::Line { to: [x1, outer] },
                        Seg2::Line {
                            to: [snap_mm(x1 - dout), snap_mm(outer + dout)],
                        },
                        Seg2::Line {
                            to: [snap_mm(x0 + dout), snap_mm(outer + dout)],
                        },
                        Seg2::Line { to: [x0, outer] },
                    ],
                };
                let n = bands.len();
                let id = if n == 0 {
                    format!("{}/fuse", c.id)
                } else {
                    format!("{}/fuse-{}", c.id, n + 1)
                };
                bands.push(Node::new(id, Some(&c.id), Op::Revolve { profile }));
            }
        }
    }
    bands
}

/// The outer radius of an inner part a band can join, millimetres.
fn inner_outer_mm(shape: &EvalShape) -> Option<f64> {
    match shape {
        EvalShape::InnerTube { od, .. }
        | EvalShape::Coupler { od, .. }
        | EvalShape::CenteringRing { od, .. }
        | EvalShape::EngineBlock { od, .. }
        | EvalShape::Bulkhead { od, .. } => (*od > 0.0).then(|| mm(0.5 * od)),
        _ => None,
    }
}

/// The bore radius of a part an inner part can sit in, millimetres.
fn bore_mm(shape: &EvalShape) -> Option<f64> {
    match shape {
        EvalShape::BodyTube { id, .. }
        | EvalShape::InnerTube { id, .. }
        | EvalShape::Coupler { id, .. }
        | EvalShape::CenteringRing { id, .. }
        | EvalShape::EngineBlock { id, .. } => (*id > 0.0).then(|| mm(0.5 * id)),
        _ => None,
    }
}

/// The stations each instance of `c` runs over, when every instance is on
/// the body axis; `None` otherwise.
fn on_axis_runs(c: &EvalComponent) -> Option<Vec<[f64; 2]>> {
    let (fore, aft) = (mm(c.x_fore), mm(c.x_aft));
    if aft.partial_cmp(&fore) != Some(std::cmp::Ordering::Greater) || c.radial != 0.0 {
        return None;
    }
    axis_instances(c)
        .iter()
        .map(|m| on_body_axis(m).then(|| [snap_mm(fore + m[0][3]), snap_mm(aft + m[0][3])]))
        .collect()
}

/// The block under a fin's root, in the fin's part frame (chord along +X
/// from the root leading edge, the root on `y = 0`, thickness centred on
/// `z = 0`) moved by `frame`: from `root[0]` to `root[1]` along the chord,
/// `depth` down, `thickness` wide. It is built as the fin's own plate is (an
/// extrude from `z = 0`, shifted down by half the thickness, then moved), so
/// the corners the two share come out as the same numbers.
fn root_drop(
    source: &str,
    root: [f64; 2],
    thickness: f64,
    depth: f64,
    frame: &Mat34,
    id: &str,
) -> Option<Node> {
    let [x0, x1] = root;
    // Negated comparisons also turn away NaN.
    if !(x0.is_finite() && x1.is_finite() && x1 > x0 && thickness > 0.0 && depth > 0.0) {
        return None;
    }
    let outer = Contour2::Path {
        start: [x0, -depth],
        segs: vec![
            Seg2::Line { to: [x1, -depth] },
            Seg2::Line { to: [x1, 0.0] },
            Seg2::Line { to: [x0, 0.0] },
            Seg2::Line { to: [x0, -depth] },
        ],
    };
    let plate = Node::new(
        format!("{id}/plate"),
        Some(source),
        Op::Extrude {
            region: Region2 {
                outer,
                holes: Vec::new(),
            },
            height: thickness,
        },
    );
    let centred = Op::Transform {
        m: translation([0.0, 0.0, -0.5 * thickness]),
        child: Box::new(plate),
    };
    if *frame == IDENTITY {
        return Some(Node::new(id, Some(source), centred));
    }
    Some(Node::new(
        id,
        Some(source),
        Op::Transform {
            m: *frame,
            child: Box::new(Node::new(format!("{id}/centred"), Some(source), centred)),
        },
    ))
}

/// A rail button's base extension: a disc of radius `radius` (the foot's),
/// `depth` long under the foot, in the button's part frame (axis +Z, foot on
/// `z = 0`) moved by `frame`. It is built as the spool is (a revolve turned
/// up by [`spool_up`]), so its top face and the foot are the same polygon.
fn base_drop(source: &str, radius: f64, depth: f64, frame: &Mat34, id: &str) -> Option<Node> {
    // Negated comparisons also turn away NaN.
    if !(radius > 0.0 && depth > 0.0) {
        return None;
    }
    let profile = Contour2::Path {
        start: [-depth, 0.0],
        segs: vec![
            Seg2::Line { to: [0.0, 0.0] },
            Seg2::Line { to: [0.0, radius] },
            Seg2::Line {
                to: [-depth, radius],
            },
            Seg2::Line { to: [-depth, 0.0] },
        ],
    };
    let disc = Node::new(format!("{id}/disc"), Some(source), Op::Revolve { profile });
    let up = Op::Transform {
        m: spool_up(),
        child: Box::new(disc),
    };
    if *frame == IDENTITY {
        return Some(Node::new(id, Some(source), up));
    }
    Some(Node::new(
        id,
        Some(source),
        Op::Transform {
            m: *frame,
            child: Box::new(Node::new(format!("{id}/up"), Some(source), up)),
        },
    ))
}

/// A launch lug as its rib needs it, millimetres: its stations fore and
/// aft, its outer radius and its bore radius.
struct Lug {
    along: [f64; 2],
    outer: f64,
    bore: f64,
}

/// The radius of the top of a lug's rib: the middle of the lug's wall under
/// its axis. The lug's axis is taken on the 1e-6 mm grid its dimensions are
/// on, so a lug placed 54 mm out has its rib's top at exactly 49.5 mm.
fn lug_top(lug: &Lug, frame: &Mat34) -> f64 {
    let [ty, tz] = [frame[1][3], frame[2][3]];
    let axis = snap_mm((ty * ty + tz * tz).sqrt());
    snap_mm(axis - 0.5 * (lug.outer + lug.bore))
}

/// A launch lug's rib: a block `lug.outer` wide (half the outer diameter)
/// along the lug's whole length, from `bottom` (the parent's surface less the
/// fuse depth, as a radius) up to the middle of the lug's wall under its
/// axis. `frame` is the lug's instance transform, a shift off the body axis:
/// the rib lies in the plane through the body axis and the lug's axis, under
/// the lug. `None` when the lug sits on the body axis or there is no room
/// for a rib.
fn lug_rib(source: &str, lug: &Lug, bottom: f64, frame: &Mat34, id: &str) -> Option<Node> {
    let [x0, x1] = lug.along;
    let [ty, tz] = [frame[1][3], frame[2][3]];
    let reach = (ty * ty + tz * tz).sqrt();
    let axis = snap_mm(reach);
    let top = lug_top(lug, frame);
    let half = 0.5 * lug.outer;
    // Negated comparisons also turn away NaN.
    if !(axis > 0.0 && x1 > x0 && half > 0.0 && bottom < top) {
        return None;
    }
    let outer = Contour2::Path {
        start: [x0, bottom],
        segs: vec![
            Seg2::Line { to: [x1, bottom] },
            Seg2::Line { to: [x1, top] },
            Seg2::Line { to: [x0, top] },
            Seg2::Line { to: [x0, bottom] },
        ],
    };
    let plate = Node::new(
        format!("{id}/plate"),
        Some(source),
        Op::Extrude {
            region: Region2 {
                outer,
                holes: Vec::new(),
            },
            height: 2.0 * half,
        },
    );
    let centred = Node::new(
        format!("{id}/centred"),
        Some(source),
        Op::Transform {
            m: translation([0.0, 0.0, -half]),
            child: Box::new(plate),
        },
    );
    // +Y turned to point from the body axis through the lug's axis, then
    // the lug's shift along the body.
    let (uy, uz) = (ty / reach, tz / reach);
    let turn = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, uy, -uz, 0.0],
        [0.0, uz, uy, 0.0],
    ];
    Some(Node::new(
        id,
        Some(source),
        Op::Transform {
            m: compose(&translation([frame[0][3], 0.0, 0.0]), &turn),
            child: Box::new(centred),
        },
    ))
}

/// Checks an evaluated merge for parts that touch without sharing volume.
///
/// `tree` is the merged tree as it was evaluated (`PlannedSolid::tree` or
/// `PlannedSolid::placed()`: transforms at the root are looked through),
/// `solid` its evaluation and `opts` the options it was evaluated with. Call
/// it for every merged solid, whatever the format, before a writer sees the
/// solid.
///
/// The mesh is welded as an STL file holds it (R4.8): positions rounded to
/// f32, vertices that land on one position merged, triangles that lose a
/// corner dropped, twin triangles (a skin of no thickness the welding made)
/// dropped. If every edge then still has one triangle on each side,
/// the answer is `Ok`: the parts are fused, or apart, or meet at single
/// points only, and `solid.parts` says how many there are.
///
/// Otherwise two parts meet along a line (or face to face) and the welded
/// solid is not closed. The first such edge is traced back to the operands
/// of the union it lies on, each evaluated alone with the same options:
/// - two of them: [`SolidErrorKind::NoSharedVolume`], with no component set
///   and a message that names both, `` `a` and `b`: these parts share no
///   volume; they cannot be merged into one solid ``. The names are the two
///   component ids, or the two node ids when both belong to one component
///   (two instances of it);
/// - otherwise: [`SolidErrorKind::CheckFailed`], naming the merged solid's
///   first component.
///
/// cite: n/a closed orientable mesh test (edge pairing) on welded positions, no physics
pub fn check_merged(tree: &Node, solid: &MeshSolid, opts: &MeshOptions) -> Result<(), SolidError> {
    let (positions, mut triangles) = welded(&solid.positions, &solid.triangles);
    // A skin of no thickness that the welding made (two corners a hair
    // apart now one) is what the STL writer drops too.
    let twins = twin_triangles(&triangles);
    if !twins.is_empty() {
        let mut drop = twins.into_iter().peekable();
        let mut t = 0;
        triangles.retain(|_| {
            let gone = drop.peek() == Some(&t);
            if gone {
                drop.next();
            }
            t += 1;
            !gone
        });
    }
    let shared = unpaired_edges(&triangles);
    if shared.is_empty() {
        return Ok(());
    }
    let extent = positions
        .iter()
        .flatten()
        .fold(0.0_f64, |a, v| a.max(v.abs()));
    let tol = TOUCH_TOL_MM.max(TOUCH_REL * extent);

    // Each operand of the union is evaluated at most once, and only here,
    // where the export has already failed.
    let count = operands(tree).map_or(0, <[Node]>::len);
    let mut alone: Vec<Option<Option<MeshSolid>>> = vec![None; count];
    for (a, b) in shared.iter().take(MAX_TRACED_EDGES) {
        let (Some(pa), Some(pb)) = (positions.get(*a as usize), positions.get(*b as usize)) else {
            continue;
        };
        let mid = [0, 1, 2].map(|k| 0.5 * (pa[k] + pb[k]));
        let mut on: Vec<usize> = Vec::new();
        for (k, slot) in alone.iter_mut().enumerate() {
            let mesh = slot.get_or_insert_with(|| {
                operand_alone(tree, k).and_then(|node| evaluate(&node, opts).ok())
            });
            if mesh.as_ref().is_some_and(|m| touches(m, mid, tol)) {
                on.push(k);
            }
        }
        if let (Some(&i), Some(&j), Some(nodes)) = (on.first(), on.get(1), operands(tree)) {
            let (first, second) = (&nodes[i], &nodes[j]);
            let (a, b) = match (&first.source, &second.source) {
                (Some(a), Some(b)) if a != b => (a.as_str(), b.as_str()),
                _ => (first.id.as_str(), second.id.as_str()),
            };
            return Err(SolidError::new(
                SolidErrorKind::NoSharedVolume,
                format!("`{a}` and `{b}`: {NO_SHARED_VOLUME}"),
            ));
        }
    }
    let mut e = SolidError::new(
        SolidErrorKind::CheckFailed,
        format!(
            "once its vertices are welded, the merged solid is not closed: {} edge(s) do not have one triangle on each side",
            shared.len()
        ),
    );
    e.component.clone_from(&tree.source);
    Err(e)
}

/// The operands of the union a merged tree is, looking through the
/// transforms at its root.
fn operands(tree: &Node) -> Option<&[Node]> {
    match &tree.op {
        Op::Transform { child, .. } => operands(child),
        Op::Union(nodes) => Some(nodes),
        _ => None,
    }
}

/// The merged tree with operand `k` as the only operand of its union, under
/// the same root transforms: the union stays the node that fixes the body
/// frame, so the operand is sampled exactly as it was in the merge.
fn operand_alone(tree: &Node, k: usize) -> Option<Node> {
    let op = match &tree.op {
        Op::Transform { m, child } => Op::Transform {
            m: *m,
            child: Box::new(operand_alone(child, k)?),
        },
        Op::Union(nodes) => Op::Union(vec![nodes.get(k)?.clone()]),
        _ => return None,
    };
    Some(Node {
        id: tree.id.clone(),
        source: tree.source.clone(),
        op,
    })
}

/// `v` as the nearest f32, negative zero as zero: the rounding of
/// `crate::write::stl`.
fn to_f32(v: f64) -> f32 {
    let r = v as f32;
    if r == 0.0 { 0.0 } else { r }
}

/// The mesh as an STL file holds it (the rule of `crate::write::stl`):
/// positions rounded to f32, each vertex replaced by the lowest index at its
/// rounded position, triangles that lose a corner dropped. Sorting (not
/// hashing) keeps the order of work the same on every run and target.
fn welded(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let rounded: Vec<[f32; 3]> = positions.iter().map(|p| p.map(to_f32)).collect();
    let key = |i: u32| rounded[i as usize].map(f32::to_bits);
    let count = u32::try_from(rounded.len()).unwrap_or(u32::MAX);
    let mut order: Vec<u32> = (0..count).collect();
    order.sort_unstable_by_key(|i| (key(*i), *i));
    let mut merged = vec![0u32; order.len()];
    let mut first = 0u32;
    for (at, i) in order.iter().enumerate() {
        if at == 0 || key(order[at - 1]) != key(*i) {
            first = *i;
        }
        merged[*i as usize] = first;
    }
    let kept = triangles
        .iter()
        .filter_map(|t| {
            let [a, b, c] = [
                *merged.get(t[0] as usize)?,
                *merged.get(t[1] as usize)?,
                *merged.get(t[2] as usize)?,
            ];
            (a != b && b != c && a != c).then_some([a, b, c])
        })
        .collect();
    let wide = rounded.iter().map(|p| p.map(f64::from)).collect();
    (wide, kept)
}

/// The edges of a mesh that do not have exactly one triangle on each side,
/// each once as `(lower index, higher index)`, ascending.
fn unpaired_edges(triangles: &[[u32; 3]]) -> Vec<(u32, u32)> {
    let mut directed: Vec<(u32, u32)> = Vec::with_capacity(triangles.len() * 3);
    for [a, b, c] in triangles {
        directed.extend([(*a, *b), (*b, *c), (*c, *a)]);
    }
    directed.sort_unstable();
    let uses = |edge: (u32, u32)| {
        let from = directed.partition_point(|e| *e < edge);
        directed[from..].iter().take_while(|e| **e == edge).count()
    };
    let mut out: Vec<(u32, u32)> = directed
        .iter()
        .filter(|(a, b)| uses((*a, *b)) != 1 || uses((*b, *a)) != 1)
        .map(|(a, b)| (*a.min(b), *a.max(b)))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// True when `p` is within `tol` of the surface of `mesh`.
fn touches(mesh: &MeshSolid, p: [f64; 3], tol: f64) -> bool {
    let outside = (0..3).any(|k| p[k] < mesh.bbox.min[k] - tol || p[k] > mesh.bbox.max[k] + tol);
    if outside {
        return false;
    }
    let corner = |i: u32| mesh.positions.get(i as usize).copied();
    mesh.triangles.iter().any(|t| {
        let (Some(a), Some(b), Some(c)) = (corner(t[0]), corner(t[1]), corner(t[2])) else {
            return false;
        };
        distance2_to_triangle(p, a, b, c) <= tol * tol
    })
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `a - s u - t v`, squared in length.
fn residual2(a: [f64; 3], s: f64, u: [f64; 3], t: f64, v: [f64; 3]) -> f64 {
    let r = [0, 1, 2].map(|k| a[k] - s * u[k] - t * v[k]);
    dot(r, r)
}

/// The squared distance from `p` to the triangle `a b c`: the closest point
/// is a corner, a point of an edge or a point of the face, found from the
/// region of the triangle's plane that `p` projects into (the Voronoi
/// regions of the corners and edges).
fn distance2_to_triangle(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return dot(ap, ap);
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return dot(bp, bp);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return residual2(ap, d1 / (d1 - d3), ab, 0.0, ac);
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return dot(cp, cp);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return residual2(ap, 0.0, ab, d2 / (d2 - d6), ac);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return residual2(ap, 1.0 - w, ab, w, ac);
    }
    let sum = va + vb + vc;
    if sum == 0.0 {
        // A triangle with no area: its corners are all there is to it.
        return dot(ap, ap).min(dot(bp, bp)).min(dot(cp, cp));
    }
    residual2(ap, vb / sum, ab, vc / sum, ac)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{apply, bounds, rot_x};
    use serde_json::json;

    const OPTS: MeshOptions = MeshOptions {
        tolerance_mm: 0.01,
        segments: 64,
    };

    /// A box from `lo` to `hi`.
    fn cuboid(id: &str, source: &str, lo: [f64; 3], hi: [f64; 3]) -> Node {
        let outer = Contour2::Path {
            start: [lo[0], lo[1]],
            segs: vec![
                Seg2::Line { to: [hi[0], lo[1]] },
                Seg2::Line { to: [hi[0], hi[1]] },
                Seg2::Line { to: [lo[0], hi[1]] },
                Seg2::Line { to: [lo[0], lo[1]] },
            ],
        };
        let plate = Node::new(
            format!("{id}/plate"),
            Some(source),
            Op::Extrude {
                region: Region2 {
                    outer,
                    holes: Vec::new(),
                },
                height: hi[2] - lo[2],
            },
        );
        Node::new(
            id,
            Some(source),
            Op::Transform {
                m: translation([0.0, 0.0, lo[2]]),
                child: Box::new(plate),
            },
        )
    }

    fn union(parts: Vec<Node>) -> Node {
        Node::new("a-merged", Some("a"), Op::Union(parts))
    }

    fn shape(v: serde_json::Value) -> EvalShape {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn fuse_depth_is_half_the_wall_up_to_a_millimetre() {
        assert_eq!(fuse_depth_mm(Some(2.0)), 1.0);
        assert_eq!(fuse_depth_mm(Some(1.5)), 0.75);
        assert_eq!(fuse_depth_mm(Some(0.4)), 0.2);
        assert_eq!(fuse_depth_mm(Some(10.0)), 1.0);
        // A solid parent.
        assert_eq!(fuse_depth_mm(None), 1.0);
        // Half the wall never reaches the bore.
        for wall in [0.1, 0.8, 2.0, 5.0] {
            assert!(fuse_depth_mm(Some(wall)) < wall);
        }
    }

    #[test]
    fn fuse_wall_is_read_from_each_parent_kind() {
        let tube = |kind: &str, od: f64, id: f64| {
            shape(json!({ "type": kind, "length": 0.1, "od": od, "id": id }))
        };
        assert_eq!(wall_mm(&tube("body_tube", 0.098, 0.094)), Some(2.0));
        assert_eq!(wall_mm(&tube("coupler", 0.094, 0.091)), Some(1.5));
        assert_eq!(wall_mm(&tube("centering_ring", 0.094, 0.038)), Some(28.0));
        // No bore: solid.
        assert_eq!(wall_mm(&tube("body_tube", 0.098, 0.0)), None);
        assert_eq!(
            wall_mm(&shape(
                json!({ "type": "bulkhead", "length": 0.006, "od": 0.094 })
            )),
            None
        );
        let nose = |thickness: f64| {
            shape(
                json!({ "type": "nose_cone", "shape": "ogive", "shape_param": 1.0,
                "length": 0.18, "od": 0.098, "thickness": thickness }),
            )
        };
        assert_eq!(wall_mm(&nose(0.0025)), Some(2.5));
        assert_eq!(wall_mm(&nose(0.0)), None);
        // A wall as thick as the part is a solid part.
        assert_eq!(wall_mm(&nose(0.049)), None);
        let transition = shape(json!({ "type": "transition", "shape": "conical",
            "shape_param": 0.0, "length": 0.06, "fore_od": 0.098, "aft_od": 0.06,
            "thickness": 0.0025 }));
        assert_eq!(wall_mm(&transition), Some(2.5));
        let tank = shape(
            json!({ "type": "tank", "length": 0.3, "od": 0.09, "wall": 0.002,
            "end_cap": "flat", "volume": 0.001, "propellant_mass": 0.5 }),
        );
        assert_eq!(wall_mm(&tank), Some(2.0));
        // The kit's body: a 2 mm wall, so a fin root goes 1 mm in.
        assert_eq!(
            fuse_depth_mm(wall_mm(&tube("body_tube", 0.098, 0.094))),
            1.0
        );
    }

    #[test]
    fn fuse_names() {
        assert_eq!(merged_name("body"), "body-merged");
    }

    #[test]
    fn fuse_root_drop_is_a_block_under_the_whole_root() {
        // A 100 mm root, 3 mm thick, 1 mm down, on a fin standing 49 mm out
        // at 130 mm along and a third of a turn round.
        let third = crate::tree::snap_angle(std::f64::consts::TAU / 3.0);
        let frame = crate::tree::compose(
            &translation([130.0, 0.0, 0.0]),
            &crate::tree::compose(&rot_x(third), &translation([0.0, 49.0, 0.0])),
        );
        let flat = root_drop("fins", [0.0, 100.0], 3.0, 1.0, &IDENTITY, "fins/fuse-1").unwrap();
        let b = bounds(&flat, &IDENTITY).unwrap();
        assert_eq!(b.min, [0.0, -1.0, -1.5]);
        assert_eq!(b.max, [100.0, 0.0, 1.5]);
        assert_eq!(flat.id, "fins/fuse-1");
        assert_eq!(flat.source.as_deref(), Some("fins"));

        let placed = root_drop("fins", [0.0, 100.0], 3.0, 1.0, &frame, "fins/fuse-2").unwrap();
        let Op::Transform { m, child } = &placed.op else {
            panic!("a placed drop is a transform");
        };
        assert_eq!(*m, frame);
        // Under the instance transform it is the same block.
        assert_eq!(child.id, "fins/fuse-2/centred");
        assert_eq!(bounds(child, &IDENTITY), Some(b));
        // The root's mid point, 1 mm down, is 48 mm from the axis.
        let p = apply(&frame, [50.0, -1.0, 0.0]);
        assert!((p[0] - 180.0).abs() < 1e-12);
        assert!(((p[1] * p[1] + p[2] * p[2]).sqrt() - 48.0).abs() < 1e-9);

        // Nothing to drop: no chord, no thickness, no depth.
        assert!(root_drop("fins", [0.0, 0.0], 3.0, 1.0, &IDENTITY, "x").is_none());
        assert!(root_drop("fins", [0.0, 100.0], 0.0, 1.0, &IDENTITY, "x").is_none());
        assert!(root_drop("fins", [0.0, 100.0], 3.0, 0.0, &IDENTITY, "x").is_none());
        assert!(root_drop("fins", [f64::INFINITY, 1.0], 3.0, 1.0, &IDENTITY, "x").is_none());
    }

    #[test]
    fn fuse_instance_frame_reads_the_instance_wrapper_only() {
        let fin = cuboid("fins", "fins", [0.0, 0.0, -1.5], [100.0, 80.0, 1.5]);
        // The fin's own centring transform is not an instance transform.
        assert_eq!(instance_frame(&fin), IDENTITY);
        let m = translation([130.0, 49.0, 0.0]);
        let placed = Node::new(
            "fins/instance-2",
            Some("fins"),
            Op::Transform {
                m,
                child: Box::new(fin.clone()),
            },
        );
        assert_eq!(instance_frame(&placed), m);
        let cut = Node::new(
            "fins/cut",
            Some("fins"),
            Op::Difference {
                base: Box::new(placed),
                cutters: vec![fin],
            },
        );
        assert_eq!(instance_frame(&cut), m);
    }

    fn component(id: &str, parent: Option<&str>, shape: serde_json::Value) -> EvalComponent {
        serde_json::from_value(json!({
            "id": id, "name": id, "parent": parent, "children": [],
            "containment": "surface", "aero": true, "cut": false,
            "x_fore": 0.31, "x_aft": 0.41, "radial": 0.0, "roll": 0.0,
            "instances": [], "anchors": [], "shape": shape
        }))
        .unwrap()
    }

    #[test]
    fn fuse_freeform_root_is_the_normalised_one() {
        // C11: an outline that closes on its first point, repeats a point
        // and puts its root's trailing point a fraction of a nanometre off
        // the base line has the root `fin_root` gives, 0 to 100 mm, as its
        // fin and its slot have.
        let body = component(
            "body",
            None,
            json!({ "type": "body_tube", "length": 0.24, "od": 0.098, "id": 0.0965 }),
        );
        let fins = component(
            "fins",
            Some("body"),
            json!({ "type": "freeform_fin_set", "count": 3, "thickness": 0.003,
                "cross_section": "square", "cant": 0.0, "fillet_radius": 0.0,
                "points": [[0.0, 0.0], [0.02, 0.05], [0.02, 0.05], [0.08, 0.05],
                    [0.1, 4.0e-10], [0.0, 0.0]] }),
        );
        assert_eq!(fin_root(&fins.shape), Some([0.0, 0.1]));
        // The fin where the model has it: its root on the body, from
        // station 310 mm, 49 mm out.
        let frame = translation([310.0, 49.0, 0.0]);
        let block = extension(&body, &fins, &frame, "fins/fuse").expect("a block");
        let b = bounds(&block, &IDENTITY).unwrap();
        assert_eq!([b.min[0], b.max[0]], [310.0, 410.0]);
        assert_eq!([b.min[1], b.max[1]], [48.625, 49.0]);
    }

    #[test]
    fn fuse_extend_adds_the_root_block_under_the_instance_transform() {
        let model = rw_model::eval(
            &rw_model::SourceSet::default(),
            &rw_model::EvalOptions::default(),
        );
        let ctx = ProduceCtx {
            model: &model,
            tolerance_mm: 0.01,
        };
        let body = component(
            "body",
            None,
            json!({ "type": "body_tube", "length": 0.24, "od": 0.098, "id": 0.0965 }),
        );
        let fins = component(
            "fins",
            Some("body"),
            json!({ "type": "trapezoidal_fin_set", "count": 3, "thickness": 0.003,
                "cross_section": "square", "cant": 0.0, "fillet_radius": 0.0,
                "root_chord": 0.1, "tip_chord": 0.04, "span": 0.08, "sweep": 0.05 }),
        );
        let m = translation([310.0, 49.0, 0.0]);
        let placed = Node::new(
            "fins/instance-1",
            Some("fins"),
            Op::Transform {
                m,
                child: Box::new(cuboid("fins", "fins", [0.0, 0.0, -1.5], [100.0, 80.0, 1.5])),
            },
        );
        let fused = extend(&ctx, &body, &fins, placed.clone()).unwrap();
        assert_eq!(fused.id, "fins/instance-1/fused");
        assert_eq!(fused.source.as_deref(), Some("fins"));
        let Op::Union(parts) = &fused.op else {
            panic!("a fused fin is a union");
        };
        assert_eq!(parts[0], placed);
        assert_eq!(parts[1].id, "fins/instance-1/fuse");
        // A 0.75 mm wall: the block goes 0.375 mm down, under the whole
        // root, in the body frame.
        let b = bounds(&parts[1], &IDENTITY).unwrap();
        assert_eq!(b.min, [310.0, 48.625, -1.5]);
        assert_eq!(b.max, [410.0, 49.0, 1.5]);
        // One part with the fin above it.
        let solid = evaluate(&fused, &OPTS).unwrap();
        assert_eq!(solid.parts, 1);
        assert!((solid.volume - (100.0 * 80.0 * 3.0 + 100.0 * 0.375 * 3.0)).abs() < 1e-9);

        // A child with no rule comes back as it was.
        let ring = component(
            "ring",
            Some("body"),
            json!({ "type": "centering_ring", "length": 0.006, "od": 0.094, "id": 0.038 }),
        );
        let tree = cuboid("ring", "ring", [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        assert_eq!(extend(&ctx, &body, &ring, tree.clone()).unwrap(), tree);
    }

    #[test]
    fn fuse_check_passes_fused_and_separate_parts() {
        // Overlapping: one part.
        let tree = union(vec![
            cuboid("a", "a", [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]),
            cuboid("b", "b", [5.0, 5.0, 5.0], [15.0, 15.0, 15.0]),
        ]);
        let solid = evaluate(&tree, &OPTS).unwrap();
        assert_eq!(solid.parts, 1);
        assert_eq!(check_merged(&tree, &solid, &OPTS), Ok(()));
        // Apart: two parts, and no error.
        let tree = union(vec![
            cuboid("a", "a", [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]),
            cuboid("b", "b", [20.0, 0.0, 0.0], [30.0, 10.0, 10.0]),
        ]);
        let solid = evaluate(&tree, &OPTS).unwrap();
        assert_eq!(solid.parts, 2);
        assert_eq!(check_merged(&tree, &solid, &OPTS), Ok(()));
    }

    #[test]
    fn line_contact_merge_is_typed_error() {
        // Two boxes that share one edge, the line x = 10, y = 10.
        let tree = union(vec![
            cuboid("a", "a", [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]),
            cuboid("b", "b", [10.0, 10.0, 0.0], [20.0, 20.0, 10.0]),
        ]);
        let solid = evaluate(&tree, &OPTS).unwrap();
        let e = check_merged(&tree, &solid, &OPTS).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::NoSharedVolume);
        assert_eq!(e.component, None);
        assert_eq!(
            e.message,
            "`a` and `b`: these parts share no volume; they cannot be merged into one solid"
        );
        // The same solid placed on the bed gives the same answer.
        let placed = tree.clone().moved(translation([-10.0, -10.0, 0.0]));
        let solid = evaluate(&placed, &OPTS).unwrap();
        let e = check_merged(&placed, &solid, &OPTS).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::NoSharedVolume);
        assert!(e.message.starts_with("`a` and `b`: "), "{e}");

        // Two instances of one component are named by their nodes.
        let tree = union(vec![
            cuboid("a/instance-1", "a", [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]),
            cuboid("a/instance-2", "a", [10.0, 10.0, 0.0], [20.0, 20.0, 10.0]),
        ]);
        let solid = evaluate(&tree, &OPTS).unwrap();
        let e = check_merged(&tree, &solid, &OPTS).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::NoSharedVolume);
        assert!(
            e.message.starts_with("`a/instance-1` and `a/instance-2`: "),
            "{e}"
        );

        // A third part fused to the first does not hide which two touch.
        let tree = union(vec![
            cuboid("a", "a", [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]),
            cuboid("c", "c", [-5.0, 2.0, 2.0], [5.0, 8.0, 8.0]),
            cuboid("b", "b", [10.0, 10.0, 0.0], [20.0, 20.0, 10.0]),
        ]);
        let solid = evaluate(&tree, &OPTS).unwrap();
        let e = check_merged(&tree, &solid, &OPTS).unwrap_err();
        assert!(e.message.starts_with("`a` and `b`: "), "{e}");
    }

    #[test]
    fn fuse_point_contact_is_two_parts_and_no_error() {
        // Two boxes that share one corner: every edge still has one
        // triangle on each side.
        let tree = union(vec![
            cuboid("a", "a", [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]),
            cuboid("b", "b", [10.0, 10.0, 10.0], [20.0, 20.0, 20.0]),
        ]);
        let solid = evaluate(&tree, &OPTS).unwrap();
        assert_eq!(solid.parts, 2);
        assert_eq!(check_merged(&tree, &solid, &OPTS), Ok(()));
    }

    #[test]
    fn fuse_weld_merges_positions_that_round_together() {
        // Two triangles whose shared corners differ below f32's reach.
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0 + 1.0e-12, 0.0, 0.0],
            [0.0, 1.0 - 1.0e-12, 0.0],
            [1.0, 1.0, 0.0],
            [-0.0, 0.0, 0.0],
        ];
        let triangles = vec![[0, 1, 2], [3, 5, 4], [0, 6, 1]];
        let (wide, kept) = welded(&positions, &triangles);
        assert_eq!(wide.len(), positions.len());
        // The third triangle lost a corner to the weld.
        assert_eq!(kept, [[0, 1, 2], [1, 5, 2]]);
        // An open sheet: the shared edge is paired, the four others are not.
        assert_eq!(unpaired_edges(&kept), [(0, 1), (0, 2), (1, 5), (2, 5)]);
        // A closed tetrahedron has none.
        let tetra = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        assert!(unpaired_edges(&tetra).is_empty());
        // The same face twice: every edge is used twice one way.
        assert_eq!(unpaired_edges(&[[0, 1, 2], [0, 1, 2]]).len(), 3);
    }

    #[test]
    fn fuse_distance_to_a_triangle_covers_face_edges_and_corners() {
        let (a, b, c) = ([0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]);
        let d2 = |p: [f64; 3]| distance2_to_triangle(p, a, b, c);
        // Over the face.
        assert_eq!(d2([1.0, 1.0, 3.0]), 9.0);
        assert_eq!(d2([1.0, 1.0, 0.0]), 0.0);
        // Beside each edge.
        assert_eq!(d2([2.0, -2.0, 0.0]), 4.0);
        assert_eq!(d2([-3.0, 2.0, 0.0]), 9.0);
        assert!((d2([3.0, 3.0, 0.0]) - 2.0).abs() < 1e-12);
        // Past each corner.
        assert_eq!(d2([-1.0, -1.0, 0.0]), 2.0);
        assert_eq!(d2([6.0, -1.0, 0.0]), 5.0);
        assert_eq!(d2([-1.0, 7.0, 0.0]), 10.0);
        // A triangle with no area.
        let flat = distance2_to_triangle([0.0, 1.0, 0.0], a, b, [8.0, 0.0, 0.0]);
        assert_eq!(flat, 1.0);
    }
}
