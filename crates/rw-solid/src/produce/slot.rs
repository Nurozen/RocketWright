//! Tab slots (R1.8): a parent tube, nose cone or transition gets one slot for
//! the tab of each fin instance attached to it. The cutter is the tab's
//! placed box, grown by the clearance on each side: its inner face at the
//! fin's root radius less the tab height and the clearance, its outer face
//! 1 mm past the parent's largest outer radius. A zero-height tab makes no
//! slot, and neither does a fin set merged into the same solid.
//!
//! The box is built in the fin's part frame (chord along +X from the root
//! leading edge, span along +Y from the root, thickness centred on `z = 0`)
//! and moved by the same instance transform the fin producer gives that fin
//! ([`crate::produce::fin`]): cant about the span axis through the root
//! mid-chord, out to the root radius, roll about the body axis, along to the
//! station. So a slot follows its fin's cant, and only what the tab, grown
//! by the clearance, occupies is removed.
//!
//! The result is `tree` as the base of one [`Op::Difference`] named
//! `<tree id>/slotted`, with a cutter per slot named
//! `<parent>/slot/<fin set>-<n>` (`n` is the fin's instance, from 1) whose
//! source is the fin set. The given tree is not changed in any way, so cuts
//! already in it stay as they are.

use rw_geom::contours::fin_root;
use rw_model::{EvalComponent, EvalShape};

use crate::error::{SolidError, SolidErrorKind};
use crate::produce::ProduceCtx;
use crate::produce::fin::fin_placement;
use crate::produce::revolved::section;
use crate::tree::{
    Bbox, Contour2, IDENTITY, Mat34, Node, Op, Region2, Seg2, bounds, compose, contour_box,
    contour_mm, mm, snap_mm, translation,
};

/// How far a slot cutter runs outward past the parent's surface, millimetres.
pub const SLOT_OVERSHOOT_MM: f64 = 1.0;

/// A slot end this close to an end face of the parent, millimetres, reaches
/// it: the wall it would leave is no wall, and the slot is run out through
/// the end instead (F5: no cutter face flush with a face of the part).
const END_REACH_MM: f64 = 1.0e-3;

/// A tab end this close to an end of the root chord, metres, is at it: the
/// rule `rw_geom::contours::fin_outline` builds the tab with.
const ROOT_END_MERGE_M: f64 = 1.0e-9;

/// `tree`, the solid of `parent` in the body frame, with a slot for every fin
/// tab that enters it; and the number of slots cut. Fin sets in `merged` get
/// none.
///
/// Contract, for the caller ([`crate::produce::apply_tab_slots`]):
/// - `tree` is one body of `parent` in the body frame (what
///   [`crate::produce::Part::body_at`] gives), after its cuts. It is called
///   only when the `tab_slots` option is on.
/// - `clearance_mm` is `slot_clearance` in millimetres: each slot is longer
///   and wider than the tab by twice the clearance and deeper by the
///   clearance. Negative or not finite is an
///   [`SolidErrorKind::InvalidRequest`] error; the upper limit is the
///   request's to check.
/// - A slot is cut for each instance of each fin set whose parent is
///   `parent`, that is not a cut, is not listed in `merged`, has a tab with a
///   height and a length that hangs from its root chord, and has a
///   thickness; and whose cutter reaches `tree` (so of a nose cone's shell
///   and shoulder, each body gets the slots that enter it).
/// - With no slot the tree comes back as it was given, with 0. Otherwise
///   the result is an [`Op::Difference`] named `<tree id>/slotted` with
///   `tree` as its base, unchanged, and the cutters in model order (fin sets
///   as the model lists them, then instances). [`crate::tree::bounds`] of
///   the result is that of `tree`.
/// - A slot that reaches an end face of `tree` on an uncanted fin is run
///   1 mm out through that end.
///
/// cite: n/a boolean difference of tab footprints, no physics
pub fn tab_slots(
    ctx: &ProduceCtx<'_>,
    parent: &EvalComponent,
    tree: Node,
    clearance_mm: f64,
    merged: &[String],
) -> Result<(Node, u32), SolidError> {
    if !(clearance_mm.is_finite() && clearance_mm >= 0.0) {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            "the slot clearance must be zero or more",
        )
        .for_component(parent.id.clone()));
    }
    let clearance = snap_mm(clearance_mm);
    let tabbed: Vec<(&EvalComponent, Tab)> = ctx
        .model
        .components
        .iter()
        .filter(|f| f.parent.as_deref() == Some(parent.id.as_str()))
        .filter(|f| !f.cut && !merged.contains(&f.id))
        .filter_map(|f| tab_of(f).map(|tab| (f, tab)))
        .collect();
    if tabbed.is_empty() {
        return Ok((tree, 0));
    }
    let Some(outer) = outer_radius_mm(ctx, parent) else {
        return Ok((tree, 0));
    };
    let Some(body) = bounds(&tree, &IDENTITY) else {
        return Err(SolidError::new(
            SolidErrorKind::InvalidTree,
            "the solid has no bounds to cut tab slots in",
        )
        .in_node(&tree));
    };

    let mut cutters = Vec::new();
    for (fin, tab) in tabbed {
        // Where the fin producer puts each fin, so the slot is where its tab
        // goes.
        let Some((frames, root)) = fin_placement(ctx, fin) else {
            continue;
        };
        // Outer face: 1 mm past the parent's largest outer radius, measured
        // in the fin's frame, whose `y = 0` is at the root radius.
        let top = snap_mm(outer + SLOT_OVERSHOOT_MM - root);
        for (k, frame) in frames.iter().enumerate() {
            let id = format!("{}/slot/{}-{}", parent.id, fin.id, k + 1);
            let Some(cutter) = cutter(&id, &fin.id, frame, &tab, clearance, top, &body) else {
                continue;
            };
            if bounds(&cutter, &IDENTITY).is_some_and(|b| overlap(&b, &body)) {
                cutters.push(cutter);
            }
        }
    }
    if cutters.is_empty() {
        return Ok((tree, 0));
    }
    let Ok(count) = u32::try_from(cutters.len()) else {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            "there are too many fin tabs to cut slots for",
        )
        .for_component(parent.id.clone()));
    };
    let slotted = Node {
        id: format!("{}/slotted", tree.id),
        source: tree.source.clone(),
        op: Op::Difference {
            base: Box::new(tree),
            cutters,
        },
    };
    Ok((slotted, count))
}

/// The tab of one fin in the fin's part frame, millimetres.
struct Tab {
    /// The tab's fore and aft ends along the chord, from the root leading
    /// edge.
    fore: f64,
    aft: f64,
    /// How far the tab reaches below the root.
    height: f64,
    /// The fin's thickness, which is the tab's.
    thickness: f64,
}

/// The tab a fin of this set is built with, by the rules of
/// `rw_geom::contours::fin_outline`: none without a height and a length, an
/// end within a nanometre of an end of the root run
/// (`rw_geom::contours::fin_root`) is at it, and a tab that shares no length
/// of the root run is no tab of this fin. A fin with no thickness has no
/// tab either.
fn tab_of(c: &EvalComponent) -> Option<Tab> {
    let fins = match &c.shape {
        EvalShape::TrapezoidalFinSet { fins, .. }
        | EvalShape::EllipticalFinSet { fins, .. }
        | EvalShape::FreeformFinSet { fins, .. } => fins,
        _ => return None,
    };
    let [r0, r1] = fin_root(&c.shape)?;
    let t = fins.tab.as_ref()?;
    // Negated comparisons also turn away NaN.
    if !(t.height > 0.0 && t.length > 0.0 && fins.thickness > 0.0) {
        return None;
    }
    let (mut a, mut b) = (t.offset, t.offset + t.length);
    if !(a.is_finite() && b.is_finite() && r0.is_finite() && r1.is_finite()) {
        return None;
    }
    if (a - r0).abs() <= ROOT_END_MERGE_M {
        a = r0;
    }
    if (b - r1).abs() <= ROOT_END_MERGE_M {
        b = r1;
    }
    if b.min(r1) - a.max(r0) <= ROOT_END_MERGE_M {
        return None;
    }
    let tab = Tab {
        fore: mm(a),
        aft: mm(b),
        height: mm(t.height),
        thickness: mm(fins.thickness),
    };
    // On the millimetre grid the tab must still have a size.
    (tab.aft > tab.fore && tab.height > 0.0 && tab.thickness > 0.0).then_some(tab)
}

/// The largest outer radius of the parent about its own axis, millimetres:
/// the top of its typed meridian. `None` for a kind with no meridian or a
/// part with no material.
fn outer_radius_mm(ctx: &ProduceCtx<'_>, parent: &EvalComponent) -> Option<f64> {
    let radius = section(parent, ctx.tolerance_mm)
        .ok()?
        .iter()
        .map(|c| contour_box(&contour_mm(c)).1[1])
        .fold(f64::NEG_INFINITY, f64::max);
    (radius.is_finite() && radius > 0.0).then_some(radius)
}

/// The cutter of one slot: the tab's box in the fin's part frame, grown by
/// the clearance, from its inner face up to `top`, under the fin's `frame`.
/// `None` when the box has no size (a root that stands outside `top`).
fn cutter(
    id: &str,
    fin_id: &str,
    frame: &Mat34,
    tab: &Tab,
    clearance: f64,
    top: f64,
    body: &Bbox,
) -> Option<Node> {
    let mut x0 = snap_mm(tab.fore - clearance);
    let mut x1 = snap_mm(tab.aft + clearance);
    let y0 = snap_mm(-(tab.height + clearance));
    let half = snap_mm(0.5 * tab.thickness + clearance);
    let height = snap_mm(tab.thickness + 2.0 * clearance);
    if !(top > y0 && x1 > x0 && height > 0.0) {
        return None;
    }
    // An uncanted fin's chord is the body axis, so the slot's ends are
    // parallel to the parent's end faces. An end that reaches one is run
    // 1 mm out through it, where there is nothing to remove, so that no
    // cutter face lies on a face of the part (F5). A canted slot's ends
    // cross an end face at an angle and are left as they are.
    if frame[0][0] == 1.0 && frame[0][1] == 0.0 && frame[0][2] == 0.0 {
        let station = frame[0][3];
        if station + x0 <= body.min[0] + END_REACH_MM {
            x0 = x0.min(snap_mm(body.min[0] - SLOT_OVERSHOOT_MM - station));
        }
        if station + x1 >= body.max[0] - END_REACH_MM {
            x1 = x1.max(snap_mm(body.max[0] + SLOT_OVERSHOOT_MM - station));
        }
    }
    let corners = [[x1, y0], [x1, top], [x0, top], [x0, y0]];
    let region = Region2 {
        outer: Contour2::Path {
            start: [x0, y0],
            segs: corners.into_iter().map(|to| Seg2::Line { to }).collect(),
        },
        holes: Vec::new(),
    };
    let boxed = Node::new(
        format!("{id}/box"),
        Some(fin_id),
        Op::Extrude { region, height },
    );
    // The extrude runs from z = 0 up; the fin's plane is the middle of the
    // slot's width.
    Some(Node::new(
        id,
        Some(fin_id),
        Op::Transform {
            m: compose(frame, &translation([0.0, 0.0, -half])),
            child: Box::new(boxed),
        },
    ))
}

/// True when the two boxes share a volume.
fn overlap(a: &Bbox, b: &Bbox) -> bool {
    (0..3).all(|k| a.min[k] < b.max[k] && b.min[k] < a.max[k])
}
