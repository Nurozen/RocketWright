//! Flat outlines for cutting (R5.3, R5.4): the 2D region a laser or router
//! follows, for the parts that are cut from sheet.
//!
//! - A ring, bulkhead or engine block is its outer circle, its bore, and one
//!   contour per cutter that passes through it, read from the very solid
//!   tree its mesh and STEP file are made of, so every instance's outline
//!   holds that instance's own cuts and no other's. Circles the model
//!   defines as circles stay [`Contour2::Circle`], so a writer emits a
//!   `CIRCLE` entity or an arc command and never a polygon.
//! - A fin is one closed outline of planform plus tab. Its cross-section is
//!   not represented; a shaped section is reported as approximated.
//!
//! Millimetres, origin at the lower-left corner of the part's bounding box,
//! y up; a fin has its chord along +X and its span along +Y, tab at the
//! bottom. A disc is seen along the body axis with body +Y to the right and
//! body +Z up, so a hole at roll 90 degrees is above the centre.
//!
//! # Callers
//!
//! [`outline`] is the one entry point; it takes what a planner holds (the
//! evaluated model and the chord tolerance in a [`ProduceCtx`], the
//! component found by its id, and the solid tree of one of its instances in
//! the body frame, cuts and slots made) and gives that solid's [`Outline`].
//!
//! - `plan.rs` calls it for each solid of a flat component, with the tree it
//!   puts in [`crate::plan::PlannedSolid::tree`] (before a part that rests as
//!   built is carried back to its part frame), and stores the result in
//!   [`crate::plan::PlannedSolid::outline`]. For DXF and SVG an
//!   error ends the plan (naming the component with
//!   [`SolidError::for_component`] when it is not named yet); for the other
//!   formats the outline only feeds a preview, so an error leaves `None`.
//!   [`is_flat`] decides beforehand whether to ask at all.
//! - `export_parts.rs` (in `rw-project`) does not call it. It takes
//!   `PlannedSolid::outline` from the plan, hands it to
//!   [`crate::write::dxf::dxf`] or [`crate::write::svg::svg`] with
//!   `ExportOptions::tolerance_mm`, writes the text, and copies the writer's
//!   census into `files[].entities`. A missing outline for an outline format
//!   is a planner bug, reported as an internal error.
//!
//! # Holes, pieces, and what a drawing cannot hold
//!
//! A drawing ([`Outline`]) is one region per separate piece: an outer
//! contour and the holes inside it. A part a cut goes right through (a
//! ring cutter that leaves the middle of a ring as a ring of its own) is
//! one drawing of every piece, the inner pieces inside the holes of the
//! outer ones (finding C9), as its mesh is one file of every piece. Every
//! contour of a disc is a circle: its rim, its bore, and each cutter's
//! outer and inner circle. Where those circles leave material is read from
//! the solid, not assumed, so a cutter that swallows the bore widens it and
//! one wider than the rim narrows the rim. What a set of circles cannot
//! draw is refused with a typed error, never drawn wrong or dropped (R1.3):
//!
//! - a hole that crosses or touches the outer edge, the bore, or another
//!   hole (circles that cross, so a contour that is not a circle):
//!   [`SolidErrorKind::Unsupported`];
//! - a cut that does not pass right through (a blind pocket), or is not
//!   round and parallel to the body axis (a cutter turned off the axis, a
//!   fin, a cone): [`SolidErrorKind::Unsupported`] too, since the 2D
//!   formats cannot hold it;
//! - a cut child of a fin set: [`SolidErrorKind::Unsupported`]; a fin
//!   outline does not show cuts.
//!
//! "Touches" means within [`CUT_REACH_MM`], the margin the cut producer
//! uses. A cut instance that removes nothing from this instance (clear of
//! the disc along the axis, outside its rim, or inside its bore) is not in
//! the tree, since [`crate::produce::cut::cut_children`] leaves it out; one
//! that is there anyway is left out here by the same test. Cutters in the
//! tree are already extended past the faces they reach, so a hole through
//! the disc runs past both of its faces.
//!
//! [`Contour2::Circle`]: crate::tree::Contour2::Circle

use rw_geom::contours::fin_outline;
use rw_geom::det;
use rw_model::{ComponentType, EvalComponent};
use serde::{Deserialize, Serialize};

use crate::error::{SolidError, SolidErrorKind};
use crate::produce::ProduceCtx;
use crate::produce::cut::CUT_REACH_MM;
use crate::tree::{
    Contour2, IDENTITY, Mat34, Node, Op, Point2, Region2, Seg2, compose, contour_box, contour_mm,
    contour_moved, snap_mm,
};

/// The flat drawing of one solid: one region per separate piece, the
/// outermost first. A part in one piece is one region; a part a cut goes
/// right through has an inner piece inside a hole of an outer one
/// (finding C9). Millimetres, origin at the lower-left corner of the whole
/// drawing's box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub pieces: Vec<Region2>,
}

impl Outline {
    /// A drawing of one piece.
    /// cite: n/a constructor, no physics
    #[must_use]
    pub fn one(region: Region2) -> Outline {
        Outline {
            pieces: vec![region],
        }
    }

    /// The box of the whole drawing: of every piece's outer contour.
    /// `([0, 0], [0, 0])` for a drawing with no piece, which [`outline`]
    /// never gives.
    /// cite: n/a bounding box, no physics
    #[must_use]
    pub fn bbox(&self) -> (Point2, Point2) {
        let mut boxes = self.pieces.iter().map(|p| contour_box(&p.outer));
        let Some(first) = boxes.next() else {
            return ([0.0; 2], [0.0; 2]);
        };
        boxes.fold(first, |(lo, hi), (l, h)| {
            (
                [lo[0].min(l[0]), lo[1].min(l[1])],
                [hi[0].max(h[0]), hi[1].max(h[1])],
            )
        })
    }

    /// Every contour in drawing order, each piece's outer contour (`true`)
    /// followed by its holes (`false`).
    /// cite: n/a iteration, no physics
    pub fn contours(&self) -> impl Iterator<Item = (bool, &Contour2)> {
        self.pieces.iter().flat_map(|p| {
            std::iter::once((true, &p.outer)).chain(p.holes.iter().map(|h| (false, h)))
        })
    }
}

/// The kinds that are flat parts (R5.3). DXF or SVG of any other kind is an
/// error that names these.
pub const FLAT_KINDS: &[ComponentType] = &[
    ComponentType::TrapezoidalFinSet,
    ComponentType::EllipticalFinSet,
    ComponentType::FreeformFinSet,
    ComponentType::CenteringRing,
    ComponentType::Bulkhead,
    ComponentType::EngineBlock,
];

/// True when components of this kind have a flat outline.
/// cite: n/a flat kind table, no physics
#[must_use]
pub fn is_flat(kind: ComponentType) -> bool {
    FLAT_KINDS.contains(&kind)
}

/// The supported kinds as one list for a message.
fn flat_kind_names() -> String {
    FLAT_KINDS
        .iter()
        .map(|k| k.name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The flat outline of `solid`, one instance of `component` (R5.3): a fin's
/// planform plus tab, or a disc's outer circle, bore and through holes (and,
/// when a cut splits it, every piece), in millimetres with the origin at the
/// lower-left corner of the box. Sampled
/// curves are asked of `rw-geom` at `ctx.tolerance_mm`.
///
/// `solid` is the instance's tree in the body frame with its cuts and slots
/// made ([`crate::produce::apply_cuts`], [`crate::produce::apply_tab_slots`]):
/// a disc's outline is read from it, so it holds exactly the holes its
/// solid holds. A fin's outline is its planform, the same at every
/// instance; a fin with a cut child is refused.
///
/// Errors, each naming the component it is about:
/// - a kind that is not flat: [`SolidErrorKind::WrongFormat`], naming the
///   supported kinds ([`FLAT_KINDS`]);
/// - a fin with no single outline: [`SolidErrorKind::NotExportable`];
/// - a disc whose tree is not a revolved rectangle under shifts, with
///   differences only: [`SolidErrorKind::WrongFormat`];
/// - a cut the region cannot hold (see the module text):
///   [`SolidErrorKind::Unsupported`];
///
/// cite: n/a outline of rw-geom's typed contours (they cite their definitions there)
pub fn outline(
    ctx: &ProduceCtx<'_>,
    component: &EvalComponent,
    solid: &Node,
) -> Result<Outline, SolidError> {
    let kind = component.shape.component_type();
    let region = match kind {
        ComponentType::TrapezoidalFinSet
        | ComponentType::EllipticalFinSet
        | ComponentType::FreeformFinSet => fin_region(ctx, component),
        ComponentType::CenteringRing | ComponentType::Bulkhead | ComponentType::EngineBlock => {
            disc_region(component, solid)
        }
        _ => Err(SolidError::new(
            SolidErrorKind::WrongFormat,
            format!(
                "DXF and SVG require flat parts ({}), not a {}",
                flat_kind_names(),
                kind.name()
            ),
        )),
    };
    region.map_err(|e| {
        if e.component.is_some() {
            e
        } else {
            e.for_component(component.id.clone())
        }
    })
}

/// The cut children of `parent`, in model order.
fn cut_kids<'a>(ctx: &ProduceCtx<'a>, parent: &EvalComponent) -> Vec<&'a EvalComponent> {
    ctx.model
        .components
        .iter()
        .filter(|c| c.cut && c.parent.as_deref() == Some(parent.id.as_str()))
        .collect()
}

fn fin_region(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Outline, SolidError> {
    if let Some(kid) = cut_kids(ctx, c).first() {
        return Err(SolidError::new(
            SolidErrorKind::Unsupported,
            format!(
                "a fin outline cannot show the cut {}: export the fin as a solid instead",
                kid.id
            ),
        ));
    }
    let Some(contour) = fin_outline(&c.shape, ctx.tolerance_mm / 1000.0) else {
        return Err(SolidError::new(
            SolidErrorKind::NotExportable,
            "the fin has no single outline: it needs a span, a chord and a tab that meets the root",
        ));
    };
    let contour = contour_mm(&contour);
    let (lo, _) = contour_box(&contour);
    Ok(Outline::one(Region2 {
        outer: snapped(&contour_moved(&contour, [-lo[0], -lo[1]])),
        holes: Vec::new(),
    }))
}

/// The box of a revolve profile when it is an axis-aligned rectangle of
/// lines (`x0, x1, r0, r1`): a flat disc or a straight round cutter.
fn rectangle(profile: &Contour2) -> Option<[f64; 4]> {
    let Contour2::Path { start, segs } = profile else {
        return None;
    };
    let (lo, hi) = contour_box(profile);
    let corner = |p: Point2| (p[0] == lo[0] || p[0] == hi[0]) && (p[1] == lo[1] || p[1] == hi[1]);
    if !corner(*start) {
        return None;
    }
    let mut at = *start;
    for s in segs {
        let Seg2::Line { to } = s else {
            return None;
        };
        if !corner(*to) || (to[0] != at[0] && to[1] != at[1]) {
            return None;
        }
        at = *to;
    }
    (lo[0] < hi[0] && lo[1] < hi[1]).then_some([lo[0], hi[0], lo[1], hi[1]])
}

/// True when `m` turns nothing: a pure shift.
fn shift_only(m: &Mat34) -> bool {
    (0..3).all(|i| (0..3).all(|j| m[i][j] == if i == j { 1.0 } else { 0.0 }))
}

/// One circle of a disc's drawing, relative to the disc's centre: its rim,
/// its bore, or one circle of a cutter.
struct Circle {
    center: Point2,
    r: f64,
    /// What it is, for messages: `None` for the rim and the bore, the
    /// cutter's `<cut id>-<instance>` otherwise.
    cut: Option<String>,
}

fn unsupported(message: String) -> SolidError {
    SolidError::new(SolidErrorKind::Unsupported, message)
}

/// The rectangle of a revolve under shifts alone, and the shift: a flat disc
/// or a straight round cutter where the tree puts it. `None` for anything
/// else (a turn, a union, a difference, a profile that is not a rectangle).
fn shifted_rectangle(node: &Node) -> Option<(Mat34, [f64; 4])> {
    let mut m = IDENTITY;
    let mut at = node;
    loop {
        match &at.op {
            Op::Transform { m: own, child } => {
                m = compose(&m, own);
                at = child;
            }
            Op::Revolve { profile } => {
                return shift_only(&m).then(|| rectangle(profile).map(|r| (m, r)))?;
            }
            _ => return None,
        }
    }
}

/// The base of a solid under its differences, and every cutter of them,
/// innermost difference first, each with its name: its id less the id of
/// the difference it is in (`vents-2` for `ring_fwd/cut/vents-2`).
fn base_and_cutters(solid: &Node) -> (&Node, Vec<(String, &Node)>) {
    let mut levels: Vec<Vec<(String, &Node)>> = Vec::new();
    let mut base = solid;
    while let Op::Difference {
        base: inner,
        cutters,
    } = &base.op
    {
        let prefix = format!("{}/", base.id);
        levels.push(
            cutters
                .iter()
                .map(|c| {
                    let name = c.id.strip_prefix(&prefix).unwrap_or(&c.id).to_string();
                    (name, c)
                })
                .collect(),
        );
        base = inner;
    }
    (base, levels.into_iter().rev().flatten().collect())
}

fn disc_region(c: &EvalComponent, solid: &Node) -> Result<Outline, SolidError> {
    let not_flat = || {
        SolidError::new(
            SolidErrorKind::WrongFormat,
            "the part is not one flat disc, so it has no flat outline",
        )
    };
    let (base, cutters) = base_and_cutters(solid);
    let (m, rect) = shifted_rectangle(base).ok_or_else(not_flat)?;
    let [x0, x1, bore, outer] = [rect[0] + m[0][3], rect[1] + m[0][3], rect[2], rect[3]];
    let axis = [m[1][3], m[2][3]];

    // The rim, the bore, then each cutter's outer and inner circle. A
    // cutter is an annulus `(inner, outer)` about its centre (a disc has an
    // inner radius of 0).
    let mut circles = vec![Circle {
        center: [0.0, 0.0],
        r: outer,
        cut: None,
    }];
    if bore > 0.0 {
        circles.push(Circle {
            center: [0.0, 0.0],
            r: bore,
            cut: None,
        });
    }
    let mut annuli: Vec<(Point2, f64, f64)> = Vec::new();
    // The cutters that reach the part: their components and node ids.
    let mut reaching: Vec<(String, String)> = Vec::new();
    for (name, cutter) in cutters {
        let Some((k, s)) = shifted_rectangle(cutter) else {
            let cut = cutter.source.as_deref().unwrap_or(&name);
            return Err(unsupported(format!(
                "the cut {cut} of {} is not a round hole parallel to the axis, which DXF and \
                 SVG cannot show",
                c.id
            )));
        };
        // The cutter as the solid subtracts it: extended past every face of
        // the part it reaches (`produce::cut`), so a hole through the part
        // runs past both its faces.
        let (cx0, cx1) = (s[0] + k[0][3], s[1] + k[0][3]);
        let center = [snap_mm(k[1][3] - axis[0]), snap_mm(k[2][3] - axis[1])];
        let d = det::hypot(center[0], center[1]);
        let r = s[3];
        // Removes nothing from this instance: left out, as the cut producer
        // leaves it out.
        if cx1 <= x0 + CUT_REACH_MM
            || cx0 >= x1 - CUT_REACH_MM
            || d >= outer + r - CUT_REACH_MM
            || d + r <= bore + CUT_REACH_MM
            || (s[2] > 0.0 && d + outer <= s[2] - CUT_REACH_MM)
        {
            continue;
        }
        if cx0 > x0 + CUT_REACH_MM || cx1 < x1 - CUT_REACH_MM {
            return Err(unsupported(format!(
                "the cut {name} does not pass through the part, so DXF and SVG cannot show it"
            )));
        }
        reaching.push((
            cutter.source.clone().unwrap_or_else(|| name.clone()),
            cutter.id.clone(),
        ));
        circles.push(Circle {
            center,
            r,
            cut: Some(name.clone()),
        });
        if s[2] > 0.0 {
            circles.push(Circle {
                center,
                r: s[2],
                cut: Some(name),
            });
        }
        annuli.push((center, s[2], r));
    }

    // No two circles may cross or touch: then every region between them is
    // bounded by whole circles.
    for (j, b) in circles.iter().enumerate() {
        for (i, a) in circles[..j].iter().enumerate() {
            let d = det::hypot(a.center[0] - b.center[0], a.center[1] - b.center[1]);
            let clear = d >= a.r + b.r + CUT_REACH_MM
                || d + b.r <= a.r - CUT_REACH_MM
                || d + a.r <= b.r - CUT_REACH_MM;
            if clear {
                continue;
            }
            return Err(unsupported(match (&a.cut, &b.cut) {
                (Some(x), Some(y)) if x == y => format!(
                    "the cut {x} is a ring too thin to draw, so the outline is not a disc with holes"
                ),
                (Some(x), Some(y)) => format!(
                    "the holes {x} and {y} overlap, so the outline is not a disc with holes"
                ),
                // The rim is the first circle, the bore the second.
                (None, Some(x)) if i == 0 => format!(
                    "the hole {x} reaches the outer edge, so the outline is not a disc with holes"
                ),
                (None, Some(x)) => format!(
                    "the hole {x} overlaps the bore, so the outline is not a disc with holes"
                ),
                // Circles are listed rim, bore, cutters, so `a` comes first.
                (Some(_) | None, None) => {
                    "the part's bore reaches its rim, so it has no flat outline".to_string()
                }
            }));
        }
    }

    // Material: inside the rim, outside the bore and outside every cutter's
    // annulus. Between circles that do not cross it changes only at a
    // circle, so it is read just inside and just outside each one.
    let inside =
        |p: Point2, center: Point2, r: f64| det::hypot(p[0] - center[0], p[1] - center[1]) < r;
    let material = |p: Point2| {
        inside(p, [0.0, 0.0], outer)
            && !(bore > 0.0 && inside(p, [0.0, 0.0], bore))
            && !annuli
                .iter()
                .any(|&(center, r_in, r_out)| inside(p, center, r_out) && !inside(p, center, r_in))
    };
    let step = 0.5 * CUT_REACH_MM;
    // `Some(true)`: the circle bounds a piece from outside; `Some(false)`:
    // it bounds a hole; `None`: it has the same side both ways and is no
    // contour (a hole inside another, a bore a cutter swallowed).
    let role: Vec<Option<bool>> = circles
        .iter()
        .map(|k| {
            let at = |r: f64| [k.center[0] + r, k.center[1]];
            match (material(at(k.r - step)), material(at(k.r + step))) {
                (true, false) => Some(true),
                (false, true) => Some(false),
                _ => None,
            }
        })
        .collect();
    // Each kept circle's parent: the smallest kept circle around it.
    let holds = |a: &Circle, b: &Circle| {
        let d = det::hypot(a.center[0] - b.center[0], a.center[1] - b.center[1]);
        a.r > b.r && d + b.r < a.r
    };
    let kept: Vec<usize> = (0..circles.len()).filter(|&k| role[k].is_some()).collect();
    let parent: Vec<Option<usize>> = (0..circles.len())
        .map(|k| {
            kept.iter()
                .copied()
                .filter(|&p| p != k && holds(&circles[p], &circles[k]))
                .min_by(|&x, &y| circles[x].r.total_cmp(&circles[y].r))
        })
        .collect();
    let depth = |mut k: usize| {
        let mut n = 0;
        while let Some(p) = parent[k] {
            n += 1;
            k = p;
        }
        n
    };
    let mut outers: Vec<usize> = kept
        .iter()
        .copied()
        .filter(|&k| role[k] == Some(true))
        .collect();
    outers.sort_by_key(|&k| depth(k));
    if outers.is_empty() {
        // The cuts took it all: a cut error, at the first cut's node.
        let mut names: Vec<&str> = reaching.iter().map(|(n, _)| n.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        let who = match names.as_slice() {
            [one] => format!("the cut {one} removes"),
            many => format!("the cuts {} remove", many.join(", ")),
        };
        let e = SolidError::new(
            SolidErrorKind::NotExportable,
            format!("{who} all of the part, so nothing is left to draw"),
        );
        return Err(match reaching.first() {
            Some((_, node)) => e.at_node(node.clone()),
            None => e,
        });
    }

    // The drawing's box starts at 0: for a disc whose rim is a contour,
    // the rim's centre sits at (outer, outer).
    let lo = outers.iter().fold([f64::INFINITY; 2], |lo, &k| {
        let c = &circles[k];
        [lo[0].min(c.center[0] - c.r), lo[1].min(c.center[1] - c.r)]
    });
    let at = |p: Point2| [snap_mm(p[0] - lo[0]), snap_mm(p[1] - lo[1])];
    let contour = |k: usize| Contour2::Circle {
        center: at(circles[k].center),
        r: circles[k].r,
    };
    let pieces: Vec<Region2> = outers
        .iter()
        .map(|&o| Region2 {
            outer: contour(o),
            holes: kept
                .iter()
                .copied()
                .filter(|&h| role[h] == Some(false) && parent[h] == Some(o))
                .map(contour)
                .collect(),
        })
        .collect();
    Ok(Outline { pieces })
}

/// The contour with every point on the 1e-6 mm grid, so that a shift by the
/// box corner leaves no last-bit noise in the written numbers.
fn snapped(contour: &Contour2) -> Contour2 {
    let at = |p: &Point2| [snap_mm(p[0]), snap_mm(p[1])];
    match contour {
        Contour2::Circle { center, r } => Contour2::Circle {
            center: at(center),
            r: *r,
        },
        Contour2::Path { start, segs } => Contour2::Path {
            start: at(start),
            segs: segs
                .iter()
                .map(|s| match s {
                    Seg2::Line { to } => Seg2::Line { to: at(to) },
                    Seg2::Arc {
                        to,
                        center,
                        radius,
                        ccw,
                    } => Seg2::Arc {
                        to: at(to),
                        center: at(center),
                        radius: *radius,
                        ccw: *ccw,
                    },
                    Seg2::Sampled {
                        points,
                        params,
                        max_dev,
                    } => Seg2::Sampled {
                        points: points.iter().map(at).collect(),
                        params: params.clone(),
                        max_dev: *max_dev + 1.0e-6,
                    },
                })
                .collect(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_flat_kinds_match_the_spec() {
        let names: Vec<&str> = FLAT_KINDS.iter().map(|k| k.name()).collect();
        assert_eq!(
            names,
            [
                "trapezoidal_fin_set",
                "elliptical_fin_set",
                "freeform_fin_set",
                "centering_ring",
                "bulkhead",
                "engine_block",
            ]
        );
        assert!(is_flat(ComponentType::Bulkhead));
        assert!(!is_flat(ComponentType::BodyTube));
        assert!(!is_flat(ComponentType::TubeFinSet));
        // Every flat kind is exportable.
        assert!(FLAT_KINDS.iter().all(|k| crate::produce::exportable(*k)));
    }

    fn rect_path(pts: &[Point2]) -> Contour2 {
        Contour2::Path {
            start: pts[0],
            segs: pts[1..]
                .iter()
                .chain(std::iter::once(&pts[0]))
                .map(|p| Seg2::Line { to: *p })
                .collect(),
        }
    }

    #[test]
    fn outline_rectangle_reads_discs_and_refuses_other_profiles() {
        let r = rect_path(&[[0.0, 19.0], [6.0, 19.0], [6.0, 47.0], [0.0, 47.0]]);
        assert_eq!(rectangle(&r), Some([0.0, 6.0, 19.0, 47.0]));
        // A cone's side is not axis-aligned.
        let cone = rect_path(&[[0.0, 0.0], [6.0, 0.0], [6.0, 40.0], [0.0, 47.0]]);
        assert_eq!(rectangle(&cone), None);
        assert_eq!(
            rectangle(&Contour2::Circle {
                center: [0.0, 0.0],
                r: 1.0
            }),
            None
        );
    }
}
