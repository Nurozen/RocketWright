//! Cuts (R1.6): every `cut = true` child is subtracted from its parent, at
//! every instance of the child, before anything else is done with the
//! parent. The cutter is the child's solid as the viewport subtracts it (so
//! material inside a cutter's bore stays), extended at least 1 mm past every
//! face of the parent it reaches or crosses, so no cutter face is coplanar
//! with a parent face. The extension exists in the export only.
//!
//! What "a face it reaches" means here. Nothing is evaluated to decide it;
//! the parent is known by what bounds it:
//! - its box in the body frame, so its two end planes along the body axis;
//! - when it is one revolve about an axis along X, the smallest and largest
//!   radius of its meridian, so its outer surface and its bore.
//!
//! No material of the parent lies beyond those, so a cutter pushed past them
//! removes exactly what the model's cutter removes. A cutter end that stops
//! inside the parent (a blind pocket) is left where it is. A parent face
//! inside those bounds (a step, a shoulder) is not looked for: a cutter that
//! ends flush with one is subtracted as built.
//!
//! Only a cutter that is itself a revolve about an axis along X is extended:
//! a disc, a ring or a tube, on the body axis or beside it. Its flat ends are
//! pushed along X; when it shares the parent's axis its outer surface and its
//! bore are pushed along the radius. Any other cutter (a fin, a part turned
//! off the axis) is subtracted as built.
//!
//! Tangency is not an extension case: a hole whose side only touches the
//! parent's bore or outer surface along a line has no face to push, and
//! the wall it leaves there has no thickness, so the part is no solid. Such
//! a hole (to within [`CUT_REACH_MM`]) is a [`SolidErrorKind::ZeroThickness`]
//! error naming the parent and the cut.

use rw_geom::det;
use rw_model::EvalComponent;

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::sample::contour_polygon;
use crate::produce::{ProduceCtx, produce};
use crate::tree::{
    Bbox, Contour2, IDENTITY, Mat34, Node, Op, Point2, Seg2, bounds, compose, contour_box, snap_mm,
};

/// How far a cutter runs past a parent face it reaches, millimetres.
pub const CUT_OVERSHOOT_MM: f64 = 1.0;

/// How close a cutter's face may stop short of a parent face and still reach
/// it, millimetres. Tree lengths are rounded to 1e-6 mm one by one, so two
/// faces the model puts in one plane can differ by a few of those; and a
/// skin of the parent thinner than this is below the finest chord tolerance
/// a request may ask for. The same margin decides that a cutter lies clear
/// of its parent.
pub const CUT_REACH_MM: f64 = 1.0e-3;

/// How far a profile point may be from a profile's extreme and still lie on
/// the flat face there, millimetres.
const ON_FACE_MM: f64 = 1.0e-9;

/// How far the X axis may tilt (as a direction component) and still count as
/// the axis of a revolve along X.
const AXIS_TILT_TOL: f64 = 1.0e-9;

/// Subtracts every cut child of `parent` from `tree` (R1.6).
///
/// Contract, for the caller that wires this into `produce::apply_cuts`:
/// - `tree` is one body of one instance of `parent` in the body frame, as
///   [`crate::produce::Part::body_at`] gives it: millimetres, +X aft from the
///   nose tip. It must not be in a print placement or in the part frame of a
///   fin, because cutters are placed in the body frame.
/// - The cut children are the components of `ctx.model` with `cut = true`
///   whose `parent` is `parent.id`, in model order. Each is built by
///   [`crate::produce::produce`], so a cutter with a bore removes its wall
///   and leaves what is inside the bore. A cut child with cut children of
///   its own is refused (see Errors).
/// - With no cutter to apply, `tree` comes back unchanged (the same node)
///   with a count of 0. Otherwise the result is a node named
///   `<tree.id>/cut` with `tree.source`, holding [`Op::Difference`] with
///   `tree` as its base, untouched, and one cutter per body per instance of
///   each cut child, named `<tree.id>/cut/<child body id>-<n>`, `n` the
///   instance from 1 (`ring_fwd/cut/vents-2`), with the child as its
///   `source`. Nodes below a cutter are named `<cutter id>/<their id>`.
/// - The count is the number of cut child instances with a cutter in the
///   difference. An instance that cannot remove anything, because its box
///   lies clear of the parent's (touching counts as clear), is left out and
///   not counted.
/// - Cutters are extended by [`CUT_OVERSHOOT_MM`] past the parent's ends,
///   outer surface and bore where they come within [`CUT_REACH_MM`] of them
///   (see the module text). The base is never changed, so the part's box and
///   stated dimensions are those of `tree`.
/// - Nothing is evaluated here. Whether the cut leaves one connected part is
///   for the mesh check: a ring-shaped cutter through a disc leaves two.
///
/// Errors: a cut child that has no solid (a kind that is not exportable, a
/// disc with no diameter, a producer that is not built yet) fails the whole
/// part with the producer's error kind, naming the parent (the part asked
/// for) as the component and the cut in the message ("its cut `vents` has
/// no solid: ...") and as the node (`<tree.id>/cut/<node>`, the node the
/// producer named or else the child's id, so [`SolidError::in_cut`] holds);
/// a cut is never dropped silently. A cut child that has a cut
/// child of its own (a cut attached to a cut tube's inner anchor) is
/// [`SolidErrorKind::Unsupported`], naming that inner cut: the model gives
/// it no single meaning (mass takes its volume off the rocket as for any
/// cut, while the viewport's cut preview leaves it out because its parent
/// is a cutter), so neither subtracting it from the cutter nor ignoring it
/// would be the model's solid (C5). A cut beside the parent's
/// axis that only touches its bore or outer surface along a line (to within
/// [`CUT_REACH_MM`]) leaves a wall of no thickness: a
/// [`SolidErrorKind::ZeroThickness`] error naming the parent as the
/// component and the cutter as the node. A `tree` with no bounds is
/// [`SolidErrorKind::InvalidTree`].
/// cite: n/a boolean difference of extended child solids, no physics
pub fn cut_children(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    tree: Node,
) -> Result<(Node, u32), SolidError> {
    cut_children_as(ctx, parent, tree, true)
}

/// [`cut_children`] for a piece a merge adds to join `parent` to another
/// part (a band, a block, a rib) rather than for a body of `parent`
/// itself: the same cutters, extended past the piece's faces as they would
/// be past the part's, but a cutter that only touches a face of the piece
/// is no refusal. Those faces are the merge's own, buried in the parts it
/// joins, and the part's own tangency is judged when its body is cut.
/// cite: n/a boolean difference of extended child solids, no physics
pub fn cut_children_of_piece(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    tree: Node,
) -> Result<(Node, u32), SolidError> {
    cut_children_as(ctx, parent, tree, false)
}

/// [`cut_children`], refusing a tangent cutter only when `tangency` is set.
fn cut_children_as(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    tree: Node,
    tangency: bool,
) -> Result<(Node, u32), SolidError> {
    let children: Vec<&EvalComponent> = ctx
        .model
        .components
        .iter()
        .filter(|c| c.cut && c.parent.as_deref() == Some(parent.id.as_str()))
        .collect();
    if children.is_empty() {
        return Ok((tree, 0));
    }
    let Some(extent) = Extent::of(&tree) else {
        return Err(SolidError::new(
            SolidErrorKind::InvalidTree,
            "the part has no bounds to cut from",
        )
        .in_node(&tree));
    };

    let mut cutters = Vec::new();
    let mut count: u32 = 0;
    for child in children {
        if let Some(inner) = ctx
            .model
            .components
            .iter()
            .find(|c| c.cut && c.parent.as_deref() == Some(child.id.as_str()))
        {
            return Err(SolidError::new(
                SolidErrorKind::Unsupported,
                format!(
                    "the cut `{inner}` is attached inside the cut `{child}`, and a cut of a cut \
                     has no single meaning (its mass is taken off the rocket, while the 3D view \
                     leaves it out), so `{parent}` cannot be exported with it: attach `{inner}` \
                     to `{parent}` itself",
                    inner = inner.id,
                    child = child.id,
                    parent = parent.id,
                ),
            )
            .for_component(inner.id.clone()));
        }
        // The part asked for is the parent: the error names it, and says
        // which of its cuts failed.
        let part = produce(ctx, child).map_err(|e| {
            let message = format!("its cut `{}` has no solid: {}", child.id, e.message);
            let node = format!("{}/cut/{}", tree.id, e.node.as_deref().unwrap_or(&child.id));
            SolidError {
                message,
                component: Some(parent.id.clone()),
                node: Some(node),
                ..e
            }
        })?;
        for (n, m) in part.instances.iter().enumerate() {
            let mut applied = false;
            for body in &part.bodies {
                let name = format!("{}/cut/{}-{}", tree.id, body.id, n + 1);
                if let Some(node) =
                    cutter(&extent, body, m, &name, &child.id, &parent.id, tangency)?
                {
                    cutters.push(node);
                    applied = true;
                }
            }
            count += u32::from(applied);
        }
    }
    if cutters.is_empty() {
        return Ok((tree, 0));
    }
    let cut = Node {
        id: format!("{}/cut", tree.id),
        source: tree.source.clone(),
        op: Op::Difference {
            base: Box::new(tree),
            cutters,
        },
    };
    Ok((cut, count))
}

/// What bounds the parent: none of its material lies outside these.
#[derive(Debug, Clone, PartialEq)]
struct Extent {
    /// Its box in the body frame.
    bbox: Bbox,
    /// When it is one revolve about an axis along X.
    ring: Option<Ring>,
}

/// The radial bounds of a revolve about an axis along X.
#[derive(Debug, Clone, PartialEq)]
struct Ring {
    /// Where the axis crosses the body frame's YZ plane.
    axis: [f64; 2],
    /// The smallest radius of the meridian: the bore, or 0.
    inner: f64,
    /// The largest radius of the meridian.
    outer: f64,
    /// The meridian as a polygon with body-frame `x` (see [`meridian_in_body`]):
    /// the outer surface and the bore station by station, which a tapered
    /// or curved part needs to tell where a cutter meets them.
    outline: Vec<Point2>,
}

impl Extent {
    fn of(tree: &Node) -> Option<Extent> {
        let bbox = bounds(tree, &IDENTITY)?;
        let ring = revolve_along_x(tree, &IDENTITY, true).map(|(m, profile)| {
            let (lo, hi) = contour_box(profile);
            Ring {
                axis: [m[1][3], m[2][3]],
                inner: lo[1].max(0.0),
                outer: hi[1],
                outline: meridian_in_body(&m, profile),
            }
        });
        Some(Extent { bbox, ring })
    }
}

/// The profile of `node` and its frame in the frame `m` maps from, when
/// `node` is a revolve under transforms that keep its axis along X (either
/// way). `through_cuts` also looks at the base of a difference, whose bounds
/// are still bounds of what is left of it.
fn revolve_along_x<'a>(
    node: &'a Node,
    m: &Mat34,
    through_cuts: bool,
) -> Option<(Mat34, &'a Contour2)> {
    match &node.op {
        Op::Revolve { profile } => keeps_x(m).then_some((*m, profile)),
        Op::Transform { m: own, child } => revolve_along_x(child, &compose(m, own), through_cuts),
        Op::Difference { base, .. } if through_cuts => revolve_along_x(base, m, true),
        _ => None,
    }
}

/// True when `m` keeps the X direction, either way round.
fn keeps_x(m: &Mat34) -> bool {
    (m[0][0].abs() - 1.0).abs() <= AXIS_TILT_TOL
        && m[0][1].abs() <= AXIS_TILT_TOL
        && m[0][2].abs() <= AXIS_TILT_TOL
        && m[1][0].abs() <= AXIS_TILT_TOL
        && m[2][0].abs() <= AXIS_TILT_TOL
}

/// One body of one instance of a cut child as a cutter in the body frame,
/// extended where it reaches the parent's bounds, or `None` when it lies
/// clear of the parent and removes nothing. A hole that only touches the
/// parent's bore or outer surface is an error ([`tangent_to`]).
fn cutter(
    extent: &Extent,
    body: &Node,
    m: &Mat34,
    name: &str,
    child: &str,
    parent: &str,
    tangency: bool,
) -> Result<Option<Node>, SolidError> {
    // A cutter with no bounds holds no solid: it stays in, so that
    // evaluation names it, rather than vanishing here.
    if let Some(boxed) = bounds(body, m)
        && clear_of(&boxed, &extent.bbox)
    {
        return Ok(None);
    }
    let mut solid = match revolve_along_x(body, m, false) {
        Some((to_body, profile)) => {
            let Some(out) = extended(extent, &to_body, profile) else {
                return Ok(None);
            };
            if let Some(face) = tangent_to(extent, &to_body, profile).filter(|_| tangency) {
                return Err(SolidError::new(
                    SolidErrorKind::ZeroThickness,
                    format!(
                        "the cut `{child}` only touches the {face} of `{parent}` along a \
                         line, which leaves a wall of no thickness there, so the part is not \
                         a solid"
                    ),
                )
                .for_component(parent)
                .at_node(name));
            }
            reprofiled(body, out)
        }
        None => body.clone(),
    };
    prefix_ids(&mut solid, &format!("{name}/"));
    if *m == IDENTITY {
        solid.id = name.to_string();
        return Ok(Some(solid));
    }
    Ok(Some(Node {
        id: name.to_string(),
        source: Some(child.to_string()),
        op: Op::Transform {
            m: *m,
            child: Box::new(solid),
        },
    }))
}

/// Which surface of the parent a cutter that is a revolve beside the
/// parent's axis only touches, if any: its outer surface touching the bore
/// from outside, or the parent's outer surface from inside, to within
/// [`CUT_REACH_MM`]. Either leaves a wall of no thickness along the line
/// they share, which no mesh or file holds as a solid (two surfaces meeting
/// at one edge), so it is refused rather than written as a part that
/// fails the check. A cutter on the parent's axis has its faces pushed past
/// the parent's instead ([`extended`]).
///
/// It is judged station by station over the run of the axis the cutter and
/// the parent share, not against the parent's largest and smallest
/// radius: on a tapered or curved part a cutter whose far side reaches the
/// part's largest radius somewhere else, or crosses the wall where they
/// meet, cuts an ordinary notch. Touching means the gap between the two
/// surfaces stays within the reach over a length of the axis, or comes to
/// it at a station and turns back without crossing.
fn tangent_to(extent: &Extent, to_body: &Mat34, profile: &Contour2) -> Option<&'static str> {
    let ring = extent.ring.as_ref()?;
    let offset = [to_body[1][3] - ring.axis[0], to_body[2][3] - ring.axis[1]];
    let off_axis = det::hypot(offset[0], offset[1]);
    if off_axis <= CUT_REACH_MM {
        return None;
    }
    let cutter = meridian_in_body(to_body, profile);
    let gaps = gaps(ring, &cutter, off_axis);
    // The bore, where the part has one: the cutter's near side against it.
    let bore: Vec<Gap> = gaps
        .iter()
        .filter(|g| g.bore.is_some())
        .map(|g| Gap {
            ends: g.bore.unwrap_or_default(),
            ..*g
        })
        .collect();
    if touches(&bore) {
        return Some("bore");
    }
    touches(&gaps).then_some("outer surface")
}

/// The meridian `profile` of a revolve along X as a polygon, its `x` moved
/// into the body frame by `to_body` (which keeps X, either way round).
/// Curves are sampled at a tenth of [`CUT_REACH_MM`], so the polygon is
/// within that of the surface. Empty when the profile does not sample.
fn meridian_in_body(to_body: &Mat34, profile: &Contour2) -> Vec<Point2> {
    contour_polygon(profile, 0.1 * CUT_REACH_MM)
        .map(|poly| {
            poly.into_iter()
                .map(|p| [to_body[0][0].signum() * p[0] + to_body[0][3], p[1]])
                .collect()
        })
        .unwrap_or_default()
}

/// The gap between a cutter beside the parent's axis and the parent, over
/// one stretch of the axis between two corners of either meridian, at the
/// stretch's two ends. On a stretch both meridians are straight, so each
/// gap runs straight between its ends.
#[derive(Debug, Clone, Copy)]
struct Gap {
    /// The stretch, body-frame `x`.
    span: [f64; 2],
    /// The parent's outer radius less the cutter's far side.
    ends: [f64; 2],
    /// The cutter's near side less the parent's bore, where the part has a
    /// bore over this stretch.
    bore: Option<[f64; 2]>,
    /// The cutter's near side less the parent's outer radius: at least 0
    /// where the cutter stands clear beside the part.
    clear: [f64; 2],
    /// The parent's bore less the cutter's far side, where the part has a
    /// bore: at least 0 where the cutter lies inside it.
    inside: Option<[f64; 2]>,
}

/// The [`Gap`]s over the run of the axis the two meridians share, fore to
/// aft; `off_axis` is the cutter's axis from the parent's.
fn gaps(ring: &Ring, cutter: &[Point2], off_axis: f64) -> Vec<Gap> {
    let span = |poly: &[Point2]| {
        poly.iter()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], p| {
                [lo.min(p[0]), hi.max(p[0])]
            })
    };
    let (a, b) = (span(&ring.outline), span(cutter));
    let (lo, hi) = (a[0].max(b[0]), a[1].min(b[1]));
    if hi.is_nan() || lo.is_nan() || hi <= lo {
        return Vec::new();
    }
    let mut xs: Vec<f64> = ring
        .outline
        .iter()
        .chain(cutter)
        .map(|p| p[0])
        .filter(|x| *x > lo && *x < hi)
        .chain([lo, hi])
        .collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    let mut out = Vec::with_capacity(xs.len());
    for w in xs.windows(2) {
        let [x0, x1] = [w[0], w[1]];
        let mid = 0.5 * (x0 + x1);
        let (Some(outer), Some(far)) = (
            edge_at(&ring.outline, mid, true),
            edge_at(cutter, mid, true),
        ) else {
            continue;
        };
        let ends = [x0, x1].map(|x| line_at(outer, x) - (off_axis + line_at(far, x)));
        let inner =
            edge_at(&ring.outline, mid, false).filter(|inner| line_at(*inner, mid) > CUT_REACH_MM);
        let bore =
            inner.map(|inner| [x0, x1].map(|x| (off_axis - line_at(far, x)) - line_at(inner, x)));
        let clear = [x0, x1].map(|x| (off_axis - line_at(far, x)) - line_at(outer, x));
        let inside =
            inner.map(|inner| [x0, x1].map(|x| line_at(inner, x) - (off_axis + line_at(far, x))));
        out.push(Gap {
            span: [x0, x1],
            ends,
            bore,
            clear,
            inside,
        });
    }
    out
}

/// The edge of the closed polygon `poly` that crosses the station `x` with
/// the greatest (`upper`) or least radius there, as its two ends; `None`
/// when no edge crosses it.
fn edge_at(poly: &[Point2], x: f64, upper: bool) -> Option<[Point2; 2]> {
    let n = poly.len();
    let mut best: Option<([Point2; 2], f64)> = None;
    for i in 0..n {
        let (p, q) = (poly[i], poly[(i + 1) % n]);
        if !(p[0].min(q[0]) < x && x < p[0].max(q[0])) {
            continue;
        }
        let y = line_at([p, q], x);
        if best.is_none_or(|(_, b)| if upper { y > b } else { y < b }) {
            best = Some(([p, q], y));
        }
    }
    best.map(|(e, _)| e)
}

/// The radius of the line through `e` at the station `x`.
fn line_at(e: [Point2; 2], x: f64) -> f64 {
    let [p, q] = e;
    p[1] + (x - p[0]) * (q[1] - p[1]) / (q[0] - p[0])
}

/// True when the gaps, fore to aft, touch: they come within
/// [`CUT_REACH_MM`] of nothing and go back to the side they came from, or
/// stay within it over more than that length of the axis with no side to
/// cross to (the run reaches the end of what the two share). A gap that
/// passes from one side to the other crosses: the cutter opens the wall
/// there, however close the samples of two curved walls fall about the
/// crossing. The sides are read at the first samples beyond the reach,
/// which no sampling can put on the wrong side: the meridians are within a
/// tenth of the reach of their surfaces ([`meridian_in_body`]).
fn touches(gaps: &[Gap]) -> bool {
    let near = |g: f64| g.abs() <= CUT_REACH_MM;
    // The gap at each end of each stretch, with a break where two stretches
    // do not join.
    let mut samples: Vec<Option<(f64, f64)>> = Vec::with_capacity(3 * gaps.len());
    for (k, g) in gaps.iter().enumerate() {
        if k > 0 && gaps[k - 1].span[1] != g.span[0] {
            samples.push(None);
        }
        samples.push(Some((g.span[0], g.ends[0])));
        samples.push(Some((g.span[1], g.ends[1])));
    }
    let is_near = |s: &Option<(f64, f64)>| s.is_some_and(|(_, g)| near(g));
    let mut i = 0;
    while i < samples.len() {
        if !is_near(&samples[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < samples.len() && is_near(&samples[j + 1]) {
            j += 1;
        }
        let (Some((x0, _)), Some((x1, _))) = (samples[i], samples[j]) else {
            return false;
        };
        let before = i.checked_sub(1).and_then(|k| samples[k]);
        let after = samples.get(j + 1).copied().flatten();
        match (before, after) {
            (Some((_, b)), Some((_, a))) if (b > 0.0) == (a > 0.0) => return true,
            (Some(_), Some(_)) => {}
            _ if x1 - x0 > CUT_REACH_MM => return true,
            _ => {}
        }
        i = j + 1;
    }
    false
}

/// True when the boxes share no volume worth the name along some axis.
fn clear_of(a: &Bbox, b: &Bbox) -> bool {
    (0..3).any(|k| a.max[k] <= b.min[k] + CUT_REACH_MM || a.min[k] >= b.max[k] - CUT_REACH_MM)
}

/// Where a face at `at`, the low end of a cutter, goes: past the parent's
/// low bound `bound` when it reaches it and is not far enough past already.
fn low_target(at: f64, bound: f64) -> Option<f64> {
    let to = snap_mm(bound - CUT_OVERSHOOT_MM);
    (at <= bound + CUT_REACH_MM && at > to).then_some(to)
}

/// [`low_target`] for the high end of a cutter and the parent's high bound.
fn high_target(at: f64, bound: f64) -> Option<f64> {
    let to = snap_mm(bound + CUT_OVERSHOOT_MM);
    (at >= bound - CUT_REACH_MM && at < to).then_some(to)
}

/// The meridian of a cutter that is a revolve along X, with every flat face
/// that reaches a bound of the parent pushed past it; `to_body` maps the
/// cutter's frame into the body frame. `None` when the cutter lies clear of
/// the parent: beside its outer surface, or inside its bore.
fn extended(extent: &Extent, to_body: &Mat34, profile: &Contour2) -> Option<Contour2> {
    let (lo, hi) = contour_box(profile);
    // The parent's ends in the cutter's own x, which may run the other way.
    let shift = to_body[0][3];
    let (fore, aft) = if to_body[0][0] > 0.0 {
        (extent.bbox.min[0] - shift, extent.bbox.max[0] - shift)
    } else {
        (shift - extent.bbox.max[0], shift - extent.bbox.min[0])
    };
    let mut out = profile.clone();
    if let Some(to) = low_target(lo[0], fore) {
        out = pushed(&out, 0, lo[0], to);
    }
    if let Some(to) = high_target(hi[0], aft) {
        out = pushed(&out, 0, hi[0], to);
    }

    let Some(ring) = &extent.ring else {
        return Some(out);
    };
    let offset = [to_body[1][3] - ring.axis[0], to_body[2][3] - ring.axis[1]];
    let off_axis = det::hypot(offset[0], offset[1]);
    if off_axis > CUT_REACH_MM {
        // Another axis: no face of the cutter can lie in the parent's outer
        // surface or bore. Its reach is at most its largest radius; where
        // the parent tapers, it is judged at the stations the two share.
        let beside = off_axis - hi[1] >= ring.outer - CUT_REACH_MM;
        let in_bore = off_axis + hi[1] <= ring.inner + CUT_REACH_MM;
        let along = gaps(ring, &meridian_in_body(to_body, profile), off_axis);
        let all = |f: &dyn Fn(&Gap) -> bool| !along.is_empty() && along.iter().all(f);
        let beside = beside || all(&|g| g.clear.iter().all(|c| *c >= -CUT_REACH_MM));
        let in_bore = in_bore
            || all(&|g| {
                g.inside
                    .is_some_and(|i| i.iter().all(|c| *c >= -CUT_REACH_MM))
            });
        return (!beside && !in_bore).then_some(out);
    }
    if hi[1] <= ring.inner + CUT_REACH_MM || lo[1] >= ring.outer - CUT_REACH_MM {
        return None;
    }
    if let Some(to) = high_target(hi[1], ring.outer) {
        out = pushed(&out, 1, hi[1], to);
    }
    // A cutter's bore at or inside the parent's bore holds none of the
    // parent, so it may shrink, down to the axis.
    if lo[1] > 0.0
        && let Some(to) = low_target(lo[1], ring.inner)
    {
        let to = to.max(0.0);
        if to < lo[1] {
            out = pushed(&out, 1, lo[1], to);
        }
    }
    Some(out)
}

/// `profile` with each straight face that lies on its extreme `from` along
/// coordinate `k` (0: x, 1: radius) moved out to `to`: the face is carried
/// there on two new sides square to it, and the rest of the outline keeps
/// its shape. Where the neighbouring side already runs square to the face (a
/// tube, a disc) the corner simply moves. A profile with no straight face on
/// that extreme (a point, a curve, a circle) comes back as it is.
fn pushed(profile: &Contour2, k: usize, from: f64, to: f64) -> Contour2 {
    let Contour2::Path { start, segs } = profile else {
        return profile.clone();
    };
    // Straighten first, so that one face is one line and no two lines on the
    // extreme follow each other.
    let Contour2::Path { start, segs } = straightened(*start, segs.clone()) else {
        return profile.clone();
    };
    let on = |p: &Point2| (p[k] - from).abs() <= ON_FACE_MM;
    let moved = |p: &Point2| {
        let mut q = *p;
        q[k] = to;
        q
    };
    let mut out = Vec::with_capacity(segs.len() + 4);
    let mut at = start;
    let mut any = false;
    for seg in &segs {
        match seg {
            Seg2::Line { to: end } if on(&at) && on(end) => {
                out.push(Seg2::Line { to: moved(&at) });
                out.push(Seg2::Line { to: moved(end) });
                out.push(Seg2::Line { to: *end });
                any = true;
            }
            other => out.push(other.clone()),
        }
        if let Some(end) = seg.end() {
            at = end;
        }
    }
    if !any {
        return profile.clone();
    }
    straightened(start, out)
}

/// The path with every corner dropped at which two lines meet without
/// turning (exactly: nothing is judged straight within a tolerance), the
/// corner at `start` included.
fn straightened(start: Point2, segs: Vec<Seg2>) -> Contour2 {
    let straight = |a: Point2, b: Point2, c: Point2| {
        let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        u[0] * v[1] - u[1] * v[0] == 0.0 && u[0] * v[0] + u[1] * v[1] > 0.0
    };
    let mut start = start;
    let mut out: Vec<Seg2> = Vec::with_capacity(segs.len());
    // Where the last segment of `out` starts.
    let mut from = start;
    for seg in segs {
        if let (Seg2::Line { to: c }, Some(Seg2::Line { to: b })) = (&seg, out.last())
            && straight(from, *b, *c)
        {
            out.pop();
            out.push(seg);
            continue;
        }
        if let Some(end) = out.last().and_then(Seg2::end) {
            from = end;
        }
        out.push(seg);
    }
    // The corner at the start, between the last line and the first. A path
    // needs three sides left to stay a closed outline.
    if out.len() > 3
        && let (Some(Seg2::Line { .. }), Some(Seg2::Line { to: first })) = (out.last(), out.first())
        && straight(from, start, *first)
    {
        let first = *first;
        out.remove(0);
        out.pop();
        out.push(Seg2::Line { to: first });
        start = first;
    }
    Contour2::Path { start, segs: out }
}

/// `node`, a revolve under transforms, with another profile.
fn reprofiled(node: &Node, profile: Contour2) -> Node {
    let op = match &node.op {
        Op::Transform { m, child } => Op::Transform {
            m: *m,
            child: Box::new(reprofiled(child, profile)),
        },
        _ => Op::Revolve { profile },
    };
    Node {
        id: node.id.clone(),
        source: node.source.clone(),
        op,
    }
}

/// Puts `prefix` before the id of `node` and of every node below it, so the
/// nodes of one cutter are unique in the parent's tree.
fn prefix_ids(node: &mut Node, prefix: &str) {
    node.id.insert_str(0, prefix);
    match &mut node.op {
        Op::Transform { child, .. } => prefix_ids(child, prefix),
        Op::Union(nodes) | Op::Intersection(nodes) => {
            nodes.iter_mut().for_each(|n| prefix_ids(n, prefix));
        }
        Op::Difference { base, cutters } => {
            prefix_ids(base, prefix);
            cutters.iter_mut().for_each(|n| prefix_ids(n, prefix));
        }
        Op::Revolve { .. } | Op::Extrude { .. } | Op::Loft { .. } | Op::Mesh { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{quarter_turns_y, translation};

    fn rect(x: [f64; 2], r: [f64; 2]) -> Contour2 {
        Contour2::Path {
            start: [x[0], r[0]],
            segs: vec![
                Seg2::Line { to: [x[1], r[0]] },
                Seg2::Line { to: [x[1], r[1]] },
                Seg2::Line { to: [x[0], r[1]] },
                Seg2::Line { to: [x[0], r[0]] },
            ],
        }
    }

    fn revolve(id: &str, profile: Contour2) -> Node {
        Node::new(id, Some(id), Op::Revolve { profile })
    }

    fn ring_extent() -> Extent {
        Extent::of(&revolve("ring", rect([314.0, 320.0], [19.0, 47.0]))).unwrap()
    }

    #[test]
    fn cut_push_moves_the_corners_of_a_rectangle() {
        // The fore face closes the path, so the corner at the start goes too.
        let fore = pushed(&rect([314.0, 320.0], [0.0, 9.0]), 0, 314.0, 313.0);
        assert_eq!(contour_box(&fore), ([313.0, 0.0], [320.0, 9.0]));
        let Contour2::Path { segs, .. } = &fore else {
            panic!("a path");
        };
        assert_eq!(segs.len(), 4, "{fore:?}");
        assert!(fore.validate(1.0e-9).is_ok());

        let aft = pushed(&fore, 0, 320.0, 321.0);
        assert_eq!(contour_box(&aft), ([313.0, 0.0], [321.0, 9.0]));
        let outer = pushed(&aft, 1, 9.0, 10.0);
        assert_eq!(contour_box(&outer), ([313.0, 0.0], [321.0, 10.0]));
        let Contour2::Path { segs, .. } = &outer else {
            panic!("a path");
        };
        assert_eq!(segs.len(), 4, "{outer:?}");
        assert!(outer.validate(1.0e-9).is_ok());

        // A bore pushed to the axis leaves a solid disc.
        let disc = pushed(&rect([0.0, 6.0], [19.0, 25.0]), 1, 19.0, 0.0);
        assert_eq!(contour_box(&disc), ([0.0, 0.0], [6.0, 25.0]));
    }

    #[test]
    fn cut_push_keeps_a_cone_and_adds_a_square_stub() {
        // A frustum: its sides slope, so its end face is carried out on new
        // sides and the slope is untouched.
        let cone = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [10.0, 0.0] },
                Seg2::Line { to: [10.0, 8.0] },
                Seg2::Line { to: [0.0, 4.0] },
                Seg2::Line { to: [0.0, 0.0] },
            ],
        };
        let out = pushed(&cone, 0, 0.0, -1.0);
        assert_eq!(
            out,
            Contour2::Path {
                start: [10.0, 0.0],
                segs: vec![
                    Seg2::Line { to: [10.0, 8.0] },
                    Seg2::Line { to: [0.0, 4.0] },
                    Seg2::Line { to: [-1.0, 4.0] },
                    Seg2::Line { to: [-1.0, 0.0] },
                    Seg2::Line { to: [10.0, 0.0] },
                ],
            }
        );
        // No flat face on that extreme: nothing to push.
        let tip = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [10.0, 0.0] },
                Seg2::Line { to: [10.0, 8.0] },
                Seg2::Line { to: [0.0, 0.0] },
            ],
        };
        assert_eq!(pushed(&tip, 0, 0.0, -1.0), tip);
        let circle = Contour2::Circle {
            center: [5.0, 20.0],
            r: 2.0,
        };
        assert_eq!(pushed(&circle, 0, 3.0, 2.0), circle);
    }

    #[test]
    fn cut_extension_follows_the_faces_the_cutter_reaches() {
        let ring = ring_extent();
        let beside = translation([0.0, 0.0, 33.0]);
        let boxed = |c: Option<Contour2>| c.map(|c| contour_box(&c));
        // Flush at both ends: 1 mm past each.
        let through = extended(&ring, &beside, &rect([314.0, 320.0], [0.0, 9.0]));
        assert_eq!(boxed(through), Some(([313.0, 0.0], [321.0, 9.0])));
        // A pocket: the end inside the ring stays.
        let pocket = extended(&ring, &beside, &rect([314.0, 317.0], [0.0, 9.0]));
        assert_eq!(boxed(pocket), Some(([313.0, 0.0], [317.0, 9.0])));
        // Past by less than 1 mm, or short by a rounding step: 1 mm past.
        let near = extended(&ring, &beside, &rect([313.5, 319.999_999], [0.0, 9.0]));
        assert_eq!(boxed(near), Some(([313.0, 0.0], [321.0, 9.0])));
        // Far enough past already: untouched.
        let long = rect([300.0, 340.0], [0.0, 9.0]);
        assert_eq!(extended(&ring, &beside, &long), Some(long.clone()));
        // Off the axis, the radius is never changed.
        // Beside the ring, or inside its bore: clear.
        let outside = translation([0.0, 56.0, 0.0]);
        assert_eq!(extended(&ring, &outside, &long), None);
        let in_bore = translation([0.0, 5.0, 5.0]);
        assert_eq!(extended(&ring, &in_bore, &long), None);

        // On the ring's axis: flush outer surface and flush bore are pushed,
        // a bore well inside the ring is not (what is in it stays).
        let rebate = extended(&ring, &IDENTITY, &rect([314.0, 317.0], [40.0, 47.0]));
        assert_eq!(boxed(rebate), Some(([313.0, 40.0], [317.0, 48.0])));
        let counterbore = extended(&ring, &IDENTITY, &rect([314.0, 320.0], [19.0, 25.0]));
        assert_eq!(boxed(counterbore), Some(([313.0, 18.0], [321.0, 25.0])));
        let groove = extended(&ring, &IDENTITY, &rect([314.0, 320.0], [30.0, 35.0]));
        assert_eq!(boxed(groove), Some(([313.0, 30.0], [321.0, 35.0])));
        // A plug inside the bore, or a sleeve around the ring: clear.
        assert_eq!(
            extended(&ring, &IDENTITY, &rect([314.0, 320.0], [0.0, 19.0])),
            None
        );
        assert_eq!(
            extended(&ring, &IDENTITY, &rect([314.0, 320.0], [47.0, 50.0])),
            None
        );

        // A cutter turned end for end: its own x runs the other way.
        let turned = compose(&translation([634.0, 0.0, 33.0]), &quarter_turns_y(2));
        let back = extended(&ring, &turned, &rect([314.0, 317.0], [0.0, 9.0]));
        // Its own 314 is the body's 320, the ring's aft face.
        assert_eq!(boxed(back), Some(([313.0, 0.0], [317.0, 9.0])));
        let back = extended(&ring, &turned, &rect([317.0, 320.0], [0.0, 9.0]));
        assert_eq!(boxed(back), Some(([317.0, 0.0], [321.0, 9.0])));
    }

    #[test]
    fn cut_names_are_unique_and_carry_the_child() {
        let ring = ring_extent();
        let body = revolve("vents", rect([314.0, 320.0], [0.0, 9.0]));
        let m = translation([0.0, 0.0, 33.0]);
        let node = cutter(&ring, &body, &m, "ring/cut/vents-2", "vents", "ring", true)
            .unwrap()
            .unwrap();
        assert_eq!(node.id, "ring/cut/vents-2");
        assert_eq!(node.source.as_deref(), Some("vents"));
        let Op::Transform { m: got, child } = &node.op else {
            panic!("a moved cutter is a transform");
        };
        assert_eq!(*got, m);
        assert_eq!(child.id, "ring/cut/vents-2/vents");
        assert_eq!(child.source.as_deref(), Some("vents"));
        // Not moved: the solid itself takes the name.
        let groove = revolve("groove", rect([314.0, 320.0], [30.0, 35.0]));
        let node = cutter(
            &ring,
            &groove,
            &IDENTITY,
            "ring/cut/groove-1",
            "groove",
            "ring",
            true,
        )
        .unwrap()
        .unwrap();
        assert_eq!(node.id, "ring/cut/groove-1");
        assert!(matches!(node.op, Op::Revolve { .. }));
        // Touching the aft face from behind: clear.
        let behind = revolve("vents", rect([320.0, 326.0], [0.0, 9.0]));
        assert_eq!(
            cutter(&ring, &behind, &m, "n", "vents", "ring", true),
            Ok(None)
        );
    }

    #[test]
    fn cut_extent_sees_a_revolve_through_shifts_and_cuts() {
        let ring = revolve("ring", rect([314.0, 320.0], [19.0, 47.0]));
        let moved = ring.clone().moved(translation([0.0, 12.0, -5.0]));
        let e = Extent::of(&moved).unwrap();
        assert_eq!(
            e.ring,
            Some(Ring {
                axis: [12.0, -5.0],
                inner: 19.0,
                outer: 47.0,
                outline: vec![[314.0, 19.0], [320.0, 19.0], [320.0, 47.0], [314.0, 47.0]],
            })
        );
        let cut = Node::new(
            "ring/cut",
            Some("ring"),
            Op::Difference {
                base: Box::new(ring),
                cutters: vec![],
            },
        );
        assert!(Extent::of(&cut).unwrap().ring.is_some());
        // Stood on end, it is no longer a revolve along X.
        let stood = cut.moved(quarter_turns_y(1));
        assert_eq!(Extent::of(&stood).unwrap().ring, None);
    }
}
