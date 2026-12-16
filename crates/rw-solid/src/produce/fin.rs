//! Fins (R1.9): one flat fin of a trapezoidal, elliptical or freeform set,
//! planform and tab as one solid.
//!
//! A `square` section is one extrude of the fin outline, tab included.
//!
//! Every other section is a loft through span stations
//! (`rw_geom::section_typed`): two for a trapezoid, one per span sample for
//! an elliptical fin, one per corner height for a freeform one. Each
//! station's section follows the section rule mass uses, with the chord
//! fraction taken at that station, so the profile scales with the local
//! chord while the thickness stays the fin's. All stations share one segment
//! list and one set of sample parameters:
//! - `wedge`: three lines;
//! - `airfoil`: the trailing-edge line, the upper curve and the lower curve;
//! - `rounded`: two flats and two half-round arcs. A fin whose chord is not
//!   above its thickness at some station (every elliptical fin, near its
//!   tip) has no flat there: its section is an ellipse of the chord by the
//!   thickness, and every station is drawn as two sampled halves instead.
//!
//! The rules the model leaves open:
//! - A planform that comes to a point is cut a tenth of the tolerance short
//!   of it along the span, because a section with no chord is not a section.
//! - A freeform outline that is notched is lofted over its envelope (the
//!   whole chordwise extent at each height, which is the chord the model
//!   takes the section over) and then cut down to the outline: the loft
//!   intersected with the outline's extrude. Where the outline runs along
//!   the envelope the extrude is given corners at the loft's stations, so
//!   the two surfaces share their edges exactly.
//! - A freeform outline that is stepped (its leading or trailing edge jumps
//!   at some height) is one loft below the step and another above it,
//!   united: no one ruled surface passes the jump. The two meet in the
//!   step's plane, over what both sections cover there.
//! - The tab is always a flat plate of the fin's thickness. So that it is
//!   one part with a shaped root, the loft gains a copy of its root section
//!   a little below the root line (half the tab's height, at most 0.5 mm),
//!   kept only inside the tab: the two then share volume and nothing is
//!   added outside the tab.

use std::f64::consts::TAU;

use rw_geom::contours::{fin_outline, fin_root, host_radius};
use rw_geom::section_typed::{section_contour, section_params_between, span_stations};
use rw_model::{EvalComponent, EvalFinCommon, EvalShape, FinCrossSection};

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::sample::ARC_END_TOL_MM;
use crate::place::Rest;
use crate::plan::Topology;
use crate::produce::{Part, ProduceCtx};
use crate::tree::{
    Contour2, IDENTITY, LoftSection, Mat34, Node, Op, Point2, Region2, Seg2, compose, contour_mm,
    mm, rot_x, rot_y, snap_angle, snap_mm, translation,
};

/// How far a cutter reaches past what it cuts, millimetres.
const OVERSHOOT_MM: f64 = 1.0;

/// Deepest the root section is copied below the root line to join a tab,
/// millimetres.
const MAX_TAB_JOIN_MM: f64 = 0.5;

/// Lengths within this of each other are one length, millimetres: twice the
/// grid a tree is rounded to.
const SNAP_MM: f64 = 2.0e-6;

/// How far inside the end of a tab that ends inside the root the loft's
/// copy below the root line is cut back, millimetres (a quarter of the tab,
/// if that is less), so that no face of the loft lies in the plane of the
/// tab's end face. Not for an airfoil: its copy is also cut down to the
/// plate's faces, and with its end cut off the plate's end the STEP kernel
/// wrote a solid that read back about 0.1 % larger (the `rw-occt-sys`
/// sweep), while the mesh kernel joins it on the end without fault.
const TAB_CUT_INSET_MM: f64 = 0.1;

/// A tab end this close to a corner of the root section on the plate's
/// faces is put on it, millimetres: the reach a cut or a slot end has
/// (`cut::CUT_REACH_MM`). Closer than an STL file's f32 step the two cannot
/// both be written.
const FEATURE_SNAP_MM: f64 = 1.0e-3;

/// One fin of a fin set, flat, with an instance transform per fin (roll,
/// root radius, station, cant).
/// cite: n/a extrude or loft of rw-geom's fin outline and sections (they cite their definitions there)
pub fn fin_set(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Result<Part, SolidError> {
    fin_set_into(ctx, c, None)
}

/// [`fin_set`] for a merge (R2.3), with the fin reaching `depth_mm` (the
/// fuse depth) below its root line along the whole root, so that it reaches
/// into its parent; built in the fin's own frame, before any instance
/// transform moves it.
///
/// A fin with a shaped section has its root section carried straight down
/// as part of its own loft. A block under it (what `fuse` gives other
/// children) would have flat faces on the section's surface (a rounded
/// fin's flats, a hair inside an airfoil's thickest part), and once moved
/// by a canted fin's transform the kernel leaves those almost-shared faces
/// pinched, which reads as parts that share no volume. A canted square fin
/// is united with that block here, where their shared faces are exact.
/// `None` for a square fin without cant: `fuse` adds its block, as it
/// always has.
/// cite: n/a extrude or loft of rw-geom's fin outline and sections (they cite their definitions there)
pub fn fin_set_fused(
    ctx: &ProduceCtx<'_>,
    c: &EvalComponent,
    depth_mm: f64,
) -> Option<Result<Part, SolidError>> {
    let shaped = match &c.shape {
        EvalShape::TrapezoidalFinSet { fins, .. }
        | EvalShape::EllipticalFinSet { fins, .. }
        | EvalShape::FreeformFinSet { fins, .. } => {
            fins.cross_section != FinCrossSection::Square || snap_angle(fins.cant) != 0.0
        }
        _ => false,
    };
    (shaped && depth_mm > 0.0).then(|| fin_set_into(ctx, c, Some(depth_mm)))
}

fn fin_set_into(
    ctx: &ProduceCtx<'_>,
    c: &EvalComponent,
    fuse_mm: Option<f64>,
) -> Result<Part, SolidError> {
    let fins = match &c.shape {
        EvalShape::TrapezoidalFinSet { fins, .. }
        | EvalShape::EllipticalFinSet { fins, .. }
        | EvalShape::FreeformFinSet { fins, .. } => fins,
        other => {
            return Err(SolidError::new(
                SolidErrorKind::NotExportable,
                format!("a {} is not a fin set", other.component_type().name()),
            ));
        }
    };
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
    let body = if fins.cross_section == FinCrossSection::Square {
        let plate = square_fin(c, &outline, thickness)?;
        let root = root_run_mm(&c.shape);
        match fuse_mm.map(snap_mm) {
            Some(depth) if depth > 0.0 && root[1] > root[0] => {
                let half = 0.5 * thickness;
                let block = cuboid(
                    format!("{}/fuse", c.id),
                    &c.id,
                    [root[0], -depth, -half],
                    [root[1], 0.0, half],
                );
                let plate = Node {
                    id: format!("{}/plate-fin", c.id),
                    ..plate
                };
                Node::new(c.id.clone(), Some(&c.id), Op::Union(vec![plate, block]))
            }
            _ => plate,
        }
    } else {
        shaped_fin(ctx, c, fins, fuse_mm)?
    };
    let root = root_run_mm(&c.shape);
    Ok(Part {
        id: c.id.clone(),
        bodies: vec![body],
        expect: vec![Topology::SIMPLE],
        instances: fin_instances(c, fins, 0.5 * (root[0] + root[1]), root_radius_mm(ctx, c)),
        rest: Rest::AsBuilt,
        coaxial_radius_mm: None,
    })
}

fn invalid(message: impl Into<String>) -> SolidError {
    SolidError::new(SolidErrorKind::InvalidTree, message)
}

/// A flat plate: the fin outline, tab included, extruded by the thickness
/// and centred on the fin's plane.
fn square_fin(c: &EvalComponent, outline: &Contour2, thickness: f64) -> Result<Node, SolidError> {
    let region = Region2 {
        outer: contour_mm(outline),
        holes: Vec::new(),
    };
    let plate_id = format!("{}/plate", c.id);
    if let Err(e) = region.validate(ARC_END_TOL_MM) {
        return Err(invalid(format!(
            "the fin outline is not a closed outline once in millimetres: {e}"
        ))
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
    Ok(Node::new(
        c.id.clone(),
        Some(&c.id),
        Op::Transform {
            m: translation([0.0, 0.0, -0.5 * thickness]),
            child: Box::new(plate),
        },
    ))
}

/// The ends of the root run along the chord, millimetres
/// (`rw_geom::contours::fin_root`, the rule the outline and the model take
/// the root by): 0 and the root chord, and for a freeform outline the least
/// and greatest `x` of its points on the root.
fn root_run_mm(shape: &EvalShape) -> [f64; 2] {
    fin_root(shape).map_or([0.0, 0.0], |[a, b]| [mm(a), mm(b)])
}

/// One station of a shaped fin, millimetres.
#[derive(Debug, Clone, Copy)]
struct Station {
    y: f64,
    x_le: f64,
    chord: f64,
    /// The chord in metres, as `rw-geom` draws the section from it.
    chord_m: f64,
}

impl Station {
    fn x_te(&self) -> f64 {
        self.x_le + self.chord
    }
}

/// The plane of a section at span `y` whose leading edge is at `x_le`: the
/// section's `u` runs along +X (the chord) and its `v` along +Z (the
/// thickness).
fn span_frame(x_le: f64, y: f64) -> Mat34 {
    [
        [1.0, 0.0, 0.0, x_le],
        [0.0, 0.0, -1.0, y],
        [0.0, 1.0, 0.0, 0.0],
    ]
}

/// A box from `lo` to `hi`, as an extrude along +Z.
fn cuboid(id: String, source: &str, lo: [f64; 3], hi: [f64; 3]) -> Node {
    let plate = Node::new(
        format!("{id}/plate"),
        Some(source),
        Op::Extrude {
            region: Region2 {
                outer: lines(&[
                    [lo[0], lo[1]],
                    [hi[0], lo[1]],
                    [hi[0], hi[1]],
                    [lo[0], hi[1]],
                ]),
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

/// A closed path of lines through `points`.
fn lines(points: &[Point2]) -> Contour2 {
    Contour2::Path {
        start: points[0],
        segs: points[1..]
            .iter()
            .map(|to| Seg2::Line { to: *to })
            .chain(std::iter::once(Seg2::Line { to: points[0] }))
            .collect(),
    }
}

/// The tab as `(fore end, aft end, height)`, millimetres, by the rule
/// `rw_geom::contours::fin_outline` builds it with: none without a height
/// and a length, an end within a grid step of an end of the root taken to
/// be at it.
fn tab_mm(fins: &EvalFinCommon, root: [f64; 2]) -> Option<(f64, f64, f64)> {
    let t = fins
        .tab
        .as_ref()
        .filter(|t| t.height > 0.0 && t.length > 0.0)?;
    let (mut a, mut b, h) = (mm(t.offset), mm(t.offset + t.length), mm(t.height));
    if (a - root[0]).abs() <= SNAP_MM {
        a = root[0];
    }
    if (b - root[1]).abs() <= SNAP_MM {
        b = root[1];
    }
    (h > 0.0 && b > a).then_some((a, b, h))
}

/// Where along the chord (from the leading edge, millimetres) a section of
/// `chord` has a corner on one of the plate faces `z = +-half`, short of its
/// ends: the ends of a rounded section's flats. The ends of the chord are
/// left out: a tab end there keeps the rule of [`tab_mm`], so that a tab
/// that overlaps the root by a hair is not moved to only touch it.
fn faces_meet_mm(section: &Contour2, chord: f64, half: f64) -> Vec<f64> {
    let Contour2::Path { start, segs } = section else {
        return Vec::new();
    };
    let mut corners = vec![*start];
    for seg in segs {
        match seg {
            Seg2::Sampled { points, .. } => corners.extend(points.iter().copied()),
            other => corners.extend(other.end()),
        }
    }
    let (lo, hi) = (SNAP_MM, chord - SNAP_MM);
    let mut out: Vec<f64> = corners
        .iter()
        .filter(|p| (p[1].abs() - half).abs() <= SNAP_MM && p[0] > lo && p[0] < hi)
        .map(|p| p[0])
        .collect();
    out.sort_by(f64::total_cmp);
    out.dedup();
    out
}

/// A fin with a `rounded`, `airfoil` or `wedge` section: the loft through
/// its span stations (one on each side of a step), cut down to the outline
/// where the planform needs it, and joined to its tab. `fuse_mm` carries
/// the root section that far below the root line along the whole root
/// ([`fin_set_fused`]).
fn shaped_fin(
    ctx: &ProduceCtx<'_>,
    c: &EvalComponent,
    fins: &EvalFinCommon,
    fuse_mm: Option<f64>,
) -> Result<Node, SolidError> {
    let id = &c.id;
    let kind = fins.cross_section;
    let tol_m = ctx.tolerance_mm / 1000.0;
    let no_span = || {
        SolidError::new(
            SolidErrorKind::NotExportable,
            "the fin has no volume: it needs a span and a chord",
        )
    };
    let spans = span_stations(&c.shape, tol_m).ok_or_else(no_span)?;
    // The stations of each loft on the millimetre grid. Two that land on
    // one height are one station, and a loft left with one station is none.
    let mut runs: Vec<Vec<Station>> = Vec::new();
    for run in spans.runs() {
        let mut stations: Vec<Station> = Vec::with_capacity(run.len());
        for s in run {
            let station = Station {
                y: mm(s.y),
                x_le: mm(s.x_le),
                chord: mm(s.chord),
                chord_m: s.chord,
            };
            if station.chord > 0.0 && stations.last().is_none_or(|l| station.y > l.y) {
                stations.push(station);
            }
        }
        if stations.len() >= 2 {
            runs.push(stations);
        }
    }
    let Some(root) = runs.first().map(|run| run[0]) else {
        return Err(no_span());
    };
    let chords = runs.iter().flatten().map(|s| s.chord_m);
    let (least, most) = chords.fold((f64::INFINITY, 0.0_f64), |(lo, hi), c| {
        (lo.min(c), hi.max(c))
    });
    let params = section_params_between(kind, least, most, fins.thickness, tol_m);
    let section_at = |station: &Station, y: f64, node: &str| -> Result<LoftSection, SolidError> {
        let contour =
            section_contour(kind, station.chord_m, fins.thickness, &params).ok_or_else(|| {
                invalid("a fin section cannot be drawn at one of its stations").at_node(node)
            })?;
        Ok(LoftSection {
            frame: span_frame(station.x_le, y),
            contour: contour_mm(&contour),
        })
    };

    // Half the tab's thickness, as the sections have it: the height of a
    // flat of a rounded section and of a wedge's trailing edge.
    let half = mm(0.5 * fins.thickness);
    let tab = tab_mm(fins, root_run_mm(&c.shape))
        .filter(|_| root.y == 0.0)
        .map(|(a, b, h)| {
            // A tab end a hair from where the root section reaches the
            // plate's faces (the end of a rounded section's flat) is put on
            // it: the plate's corner would otherwise stand proud of the
            // section by far less than any file can hold.
            let contour = section_contour(kind, root.chord_m, fins.thickness, &params);
            let meets = contour.map_or_else(Vec::new, |s| {
                faces_meet_mm(&contour_mm(&s), root.chord, half)
            });
            let snap = |x: f64| {
                meets
                    .iter()
                    .map(|m| root.x_le + m)
                    .find(|m| (x - m).abs() <= FEATURE_SNAP_MM)
                    .map_or(x, snap_mm)
            };
            (snap(a), snap(b), h)
        })
        .filter(|(a, b, _)| b > a);
    // How far the root section is copied below the root line.
    // Kept along the whole root down to `fuse`; below that, only inside
    // the tab.
    let fuse = fuse_mm.filter(|d| *d > 0.0 && root.y == 0.0).map(snap_mm);
    let join = match (
        tab.map(|(_, _, h)| snap_mm((0.5 * h).min(MAX_TAB_JOIN_MM))),
        fuse,
    ) {
        (Some(j), Some(d)) => Some(j.max(d)),
        (j, d) => j.or(d),
    };
    let notched = !spans.planform.is_empty();
    // The loft is the fin when nothing is cut from it or joined to it.
    let bare = !notched && tab.is_none();
    let lofts_id = if bare {
        id.clone()
    } else {
        format!("{id}/loft")
    };
    let mut lofts: Vec<Node> = Vec::with_capacity(runs.len());
    for (k, run) in runs.iter().enumerate() {
        let node_id = if runs.len() == 1 {
            lofts_id.clone()
        } else {
            format!("{id}/loft-{k}")
        };
        let mut sections: Vec<LoftSection> = Vec::with_capacity(run.len() + 1);
        if let (0, Some(depth)) = (k, join) {
            sections.push(section_at(&root, -depth, &node_id)?);
        }
        for station in run {
            sections.push(section_at(station, station.y, &node_id)?);
        }
        lofts.push(Node::new(node_id, Some(id), Op::Loft { sections }));
    }
    // A stepped outline: the lofts on either side of each step, which share
    // the part of the step's plane that both sections cover.
    let mut blade = if lofts.len() == 1 {
        lofts.remove(0)
    } else {
        Node::new(lofts_id, Some(id), Op::Union(lofts))
    };
    if notched {
        let stations: Vec<Station> = runs.iter().flatten().copied().collect();
        let drop = join.map(|depth| depth + OVERSHOOT_MM);
        let trim = planform_prism(id, &spans.planform, &stations, drop, half)?;
        let trimmed_id = if tab.is_none() {
            id.clone()
        } else {
            format!("{id}/trimmed")
        };
        blade = Node::new(trimmed_id, Some(id), Op::Intersection(vec![blade, trim]));
    }
    let (Some((a, b, height)), Some(depth)) = (tab, join) else {
        return Ok(blade);
    };

    // Below the root line the loft is kept only inside the tab: what lies
    // fore of it, aft of it and (an airfoil is 1.0003 of the thickness at
    // its thickest) proud of its faces is cut away. A cutter is left out
    // where the tab reaches the end of the root section, so no cutter face
    // is flush with the section's edge.
    //
    // Where the tab ends inside the root, the cut stops a little inside the
    // tab's end (`TAB_CUT_INSET_MM`), never on it. Cut at the end itself,
    // the loft's cut face would lie in the plane of the plate's end face,
    // facing the same way, and the mesh kernel's union of two such faces can
    // leave a triangle of no area along the root line (a wedge whose tab
    // starts under the tip's leading edge did). The plate holds the strip
    // in between anyway, so the union is the same solid.
    //
    // A tab that overhangs an end of the root would hold that end of the
    // section, below the root line, inside the plate: a rounded end touching
    // the plate's faces, or a wedge's full-thickness trailing corners lying
    // on them, which an exact fuse leaves open or loses. So there the loft
    // is cut back below the root line to `inset` inside the end, into the
    // part of the section the plate holds anyway; the union is the same
    // solid.
    let reach = 2.0 * half + OVERSHOOT_MM;
    let (y0, y1) = (-(depth + OVERSHOOT_MM), 0.0);
    // Fore and aft of the tab the loft is kept down to the fuse depth.
    let y_ends = fuse.map_or(y1, |d| -d);
    let (x0, x1) = (root.x_le - OVERSHOOT_MM, root.x_te() + OVERSHOOT_MM);
    let inset = (2.0 * half).min(0.25 * (root.x_te() - root.x_le));
    // Inside the root, the cut stops this far inside the tab's end; an
    // airfoil's on it (see `TAB_CUT_INSET_MM`).
    let step = if kind == FinCrossSection::Airfoil {
        0.0
    } else {
        TAB_CUT_INSET_MM.min(0.25 * (b - a))
    };
    let below = y_ends > y0 + OVERSHOOT_MM;
    let fore = if !below || (a - root.x_le).abs() <= SNAP_MM {
        None
    } else if a > root.x_le {
        Some(snap_mm(a + step))
    } else {
        Some(snap_mm(root.x_le + inset))
    };
    let aft = if !below || (b - root.x_te()).abs() <= SNAP_MM {
        None
    } else if b < root.x_te() {
        Some(snap_mm(b - step))
    } else {
        Some(snap_mm(root.x_te() - inset))
    };
    let mut cutters: Vec<Node> = Vec::new();
    if let Some(fore) = fore {
        cutters.push(cuboid(
            format!("{id}/root-fore"),
            id,
            [x0, y0, -reach],
            [fore, y_ends, reach],
        ));
    }
    if let Some(aft) = aft {
        cutters.push(cuboid(
            format!("{id}/root-aft"),
            id,
            [aft, y0, -reach],
            [x1, y_ends, reach],
        ));
    }
    if kind == FinCrossSection::Airfoil {
        cutters.push(cuboid(
            format!("{id}/root-over"),
            id,
            [x0, y0, half],
            [x1, y1, reach],
        ));
        cutters.push(cuboid(
            format!("{id}/root-under"),
            id,
            [x0, y0, -reach],
            [x1, y1, -half],
        ));
    }
    if !cutters.is_empty() {
        blade = Node::new(
            format!("{id}/blade"),
            Some(id),
            Op::Difference {
                base: Box::new(blade),
                cutters,
            },
        );
    }
    let plate = cuboid(format!("{id}/tab"), id, [a, -height, -half], [b, 0.0, half]);
    Ok(Node::new(
        id.clone(),
        Some(id),
        Op::Union(vec![blade, plate]),
    ))
}

/// The extrude a loft over the envelope of a notched outline is cut down
/// with: the outline (metres, counter-clockwise), thick enough to
/// hold any section.
///
/// The loft's leading and trailing edges run along the outline wherever
/// the outline is its own envelope. So that the two surfaces share those
/// edges exactly and do not cross each other at the scale of the grid, each
/// corner of the outline that sits on a station's leading or trailing edge
/// takes that station's numbers, and an edge of the outline that passes
/// through a station's leading or trailing edge gets a corner there.
///
/// `drop` is how far below the root line the loft's copy of the root
/// section must survive (a tab is being joined): the outline's edges on the
/// root line are let down by that much.
fn planform_prism(
    id: &str,
    planform: &[Point2],
    stations: &[Station],
    drop: Option<f64>,
    half: f64,
) -> Result<Node, SolidError> {
    let node_id = format!("{id}/outline");
    // The corner of a station's leading or trailing edge that `x` is at.
    let edge_of = |station: &Station, x: f64| {
        if (x - station.x_le).abs() <= SNAP_MM {
            Some(station.x_le)
        } else if (x - station.x_te()).abs() <= SNAP_MM {
            Some(station.x_te())
        } else {
            None
        }
    };
    let corners: Vec<Point2> = planform
        .iter()
        .map(|p| {
            let (x, y) = (mm(p[0]), mm(p[1]));
            // Two stations share a height at a step.
            let mut at = stations.iter().filter(|s| (s.y - y).abs() <= SNAP_MM);
            match at.clone().next() {
                Some(first) => [at.find_map(|s| edge_of(s, x)).unwrap_or(x), first.y],
                None => [x, y],
            }
        })
        .collect();
    let n = corners.len();
    let mut outline: Vec<Point2> = Vec::with_capacity(2 * n);
    let mut push = |p: Point2| {
        if outline.last() != Some(&p) {
            outline.push(p);
        }
    };
    for i in 0..n {
        let (p, q) = (corners[i], corners[(i + 1) % n]);
        push(p);
        if p[1] == q[1] {
            // An edge on the root line, travelled aft: let down for the tab.
            if let Some(depth) = drop
                && p[1] == 0.0
                && q[0] > p[0]
            {
                push([p[0], -depth]);
                push([q[0], -depth]);
            }
            continue;
        }
        let (low, high) = (p[1].min(q[1]), p[1].max(q[1]));
        let mut added: Vec<Point2> = stations
            .iter()
            .filter(|s| s.y > low && s.y < high)
            .filter_map(|s| {
                let x = p[0] + (q[0] - p[0]) * ((s.y - p[1]) / (q[1] - p[1]));
                edge_of(s, x).map(|x| [x, s.y])
            })
            .collect();
        if q[1] < p[1] {
            added.reverse();
        }
        for v in added {
            push(v);
        }
    }
    while outline.len() > 1 && outline.first() == outline.last() {
        outline.pop();
    }
    if outline.len() < 3 {
        return Err(invalid("the fin outline has fewer than three corners").at_node(node_id));
    }
    let region = Region2 {
        outer: lines(&outline),
        holes: Vec::new(),
    };
    if let Err(e) = region.validate(ARC_END_TOL_MM) {
        return Err(invalid(format!(
            "the fin outline is not a closed outline once in millimetres: {e}"
        ))
        .at_node(node_id));
    }
    let reach = 2.0 * half + OVERSHOOT_MM;
    let plate = Node::new(
        format!("{node_id}/plate"),
        Some(id),
        Op::Extrude {
            region,
            height: 2.0 * reach,
        },
    );
    Ok(Node::new(
        node_id,
        Some(id),
        Op::Transform {
            m: translation([0.0, 0.0, -reach]),
            child: Box::new(plate),
        },
    ))
}

/// The radius the fins of `c` stand at, millimetres: the outer radius of
/// the body they sit on at the middle of their root, as the model finds it
/// for drawing and mass (`rw_geom::contours::host_radius`). On a cone it is
/// the cone's radius there, not its base radius.
fn root_radius_mm(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> f64 {
    let mid = fin_root(&c.shape).map_or(0.0, |[a, b]| 0.5 * (a + b));
    mm(host_radius(&ctx.model.components, c, c.x_fore + mid))
}

/// Where each fin of the set `c` goes: its part frame to the body frame, in
/// model order, and the radius its root stands at, millimetres. The fin
/// producer, its slot ([`crate::produce::slot`]) and so a merge all place
/// the fin by this one rule. `None` for a component that is not a fin set.
pub(crate) fn fin_placement(ctx: &ProduceCtx<'_>, c: &EvalComponent) -> Option<(Vec<Mat34>, f64)> {
    let fins = match &c.shape {
        EvalShape::TrapezoidalFinSet { fins, .. }
        | EvalShape::EllipticalFinSet { fins, .. }
        | EvalShape::FreeformFinSet { fins, .. } => fins,
        _ => return None,
    };
    let root = root_run_mm(&c.shape);
    let radius = root_radius_mm(ctx, c);
    Some((
        fin_instances(c, fins, 0.5 * (root[0] + root[1]), radius),
        radius,
    ))
}

/// Part frame to body frame for each fin of the set, in model order: cant
/// about the span axis through the root mid-chord, out to the root radius,
/// roll about the body axis, then along to the root leading edge's station.
/// Positive cant turns the chord from +X towards -Z on a fin at roll 0
/// (docs/frames.md). Every angle is rounded and its rotation rebuilt here.
fn fin_instances(c: &EvalComponent, fins: &EvalFinCommon, pivot: f64, radius: f64) -> Vec<Mat34> {
    let station = mm(c.x_fore);
    let cant = snap_angle(fins.cant);
    let canted = if cant == 0.0 {
        IDENTITY
    } else {
        compose(
            &translation([pivot, 0.0, 0.0]),
            &compose(&rot_y(cant), &translation([-pivot, 0.0, 0.0])),
        )
    };
    let on_root = compose(&translation([0.0, radius, 0.0]), &canted);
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
