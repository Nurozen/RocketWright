//! Export warnings, `RW-W300` to `RW-W349`.
//!
//! The rows live here and not in `rw-model`'s table so they stay out of the
//! WASM build. `rw-model`'s `Diagnostic::new` looks a code up in its own
//! table and treats one it does not know as an error, so export diagnostics
//! are built with [`warning`], which takes the severity from [`CODES`].
//!
//! A warning never blocks an export (R6.4).
//!
//! [`export_warnings`] finds every warning of one export but the STEP
//! volume mismatch, from the model, the plan and two facts per solid that
//! only its evaluation gives ([`SolidFacts`]). It is pure: the session calls
//! it once every solid is checked and before anything is written.
//! [`step_volume`] judges the STEP volume mismatch (`RW-W305`) per solid,
//! as the STEP backend measures it, and calls a gross one an error.

use rw_model::FinCrossSection;
use rw_model::diag::{CodeInfo, Diagnostic, Severity};
use rw_model::{EvalComponent, EvalShape, EvaluatedModel};

use crate::place::Placement;
use crate::plan::{ExportPlan, PartFormat, PlannedSolid};
use crate::produce::revolved::section;
use crate::tree::{contour_box, contour_mm, contour_moved, mm};

macro_rules! codes {
    ($( $konst:ident = $code:literal, $slug:literal, $summary:literal; )*) => {
        $( #[doc = $summary] pub const $konst: &str = $code; )*
        /// Every code this crate owns, sorted.
        pub const CODES: &[CodeInfo] = &[
            $( CodeInfo { code: $code, slug: $slug, severity: Severity::Warning, summary: $summary }, )*
        ];
    };
}

codes! {
    W_THIN_WALL = "RW-W300", "export-thin-wall", "An exported part has a wall, plate or fin thinner than the minimum wall (`min_wall`, 0.8 mm unless set), so it may not print.";
    W_TOO_BIG = "RW-W301", "export-too-big", "An exported solid in print placement is larger than the printer bed (`bed`, 256 x 256 x 256 mm unless set).";
    W_LOOSE_PARTS = "RW-W302", "export-loose-parts", "An exported solid is more than one connected piece: the parts of a merge do not touch, or a component's own parts meet with no material between them.";
    W_FLAT_OUTLINE = "RW-W303", "export-flat-outline", "A fin with a shaped cross-section was written as a flat outline (DXF or SVG), which carries the planform only.";
    W_SEALED_CAVITY = "RW-W304", "export-sealed-cavity", "An exported part encloses a sealed cavity, which a printer fills with support or trapped material.";
    W_STEP_VOLUME = "RW-W305", "export-step-volume-mismatch", "A STEP solid's volume differs from the mesh of the same part by more than the tolerance allows.";
    W_BED_ROW = "RW-W306", "export-bed-row", "The solids of one 3MF file in print placement are laid out in one row along X that is longer than the printer bed (`bed`, 256 x 256 x 256 mm unless set).";
    W_OWN_VALUES = "RW-W307", "export-own-values", "A component of the rocket gives the exported custom part values of its own, and the file has those of the part's document.";
}

/// Looks a code up in [`CODES`].
/// cite: n/a table lookup, no physics
#[must_use]
pub fn code_info(code: &str) -> Option<&'static CodeInfo> {
    CODES.iter().find(|c| c.code == code)
}

/// A diagnostic for one of this crate's codes, with the severity of its row
/// (a code that is not in [`CODES`] is reported as a warning too, never as an
/// error: nothing here may block an export). `component` is the id of the
/// component the finding is about; it becomes the JSON pointer `/c/<id>`.
/// cite: n/a constructor, no physics
#[must_use]
pub fn warning(code: &str, component: Option<&str>, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: code_info(code).map_or(Severity::Warning, |c| c.severity),
        path: component.map(|id| format!("/c/{id}")),
        file: None,
        line: None,
        col: None,
        message: message.into(),
        hint: None,
    }
}

/// What the evaluation of one planned solid found, in the order of
/// [`ExportPlan::solids`]: never the plan's guess, since a cut can split a
/// part or seal a hole inside it (findings C9, C10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolidFacts {
    /// Size in the file's frame, millimetres.
    pub size_mm: [f64; 3],
    /// Connected parts of the checked solid.
    pub parts: u32,
    /// Closed shells of the checked solid, over all its parts: one each,
    /// plus one per sealed cavity.
    pub shells: u32,
}

/// The warnings of one export and what it only approximates.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExportWarnings {
    /// Grouped by code, each group in the plan's solid order.
    pub diagnostics: Vec<Diagnostic>,
    /// One sentence per approximation (`ExportOut.approximated`).
    pub approximated: Vec<String>,
}

/// Millimetres for a message: at most three decimals, no trailing zeros.
fn mm_text(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

fn size_text(v: [f64; 3]) -> String {
    v.map(mm_text).join(" x ")
}

/// A thickness in metres below the minimum wall in millimetres, compared in
/// micrometres so a value equal to the limit as written is never flagged.
fn thinner(metres: f64, min_wall_mm: f64) -> bool {
    metres > 0.0 && (metres * 1.0e6).round() < (min_wall_mm * 1.0e3).round()
}

/// The model dimensions the thin-wall rule reads (R6.2): `(field path under
/// the component, what it is, metres)`. Parameters only, never the mesh, so
/// the sharp edges of a shaped fin section are not flagged. A zero
/// thickness or bore means solid and is not a wall.
fn walls(c: &EvalComponent) -> Vec<(&'static str, &'static str, f64)> {
    let tube = |od: f64, id: f64| (id > 0.0).then_some(("id", "tube wall", (od - id) / 2.0));
    let mut v: Vec<Option<(&'static str, &'static str, f64)>> = Vec::new();
    match &c.shape {
        EvalShape::BodyTube { od, id, .. }
        | EvalShape::InnerTube { od, id, .. }
        | EvalShape::Coupler { od, id, .. }
        | EvalShape::LaunchLug { od, id, .. }
        | EvalShape::TubeFinSet { od, id, .. } => v.push(tube(*od, *id)),
        EvalShape::CenteringRing { length, od, id } | EvalShape::EngineBlock { length, od, id } => {
            v.push(Some(("length", "plate thickness", *length)));
            v.push((*id > 0.0).then_some(("id", "ring width", (od - id) / 2.0)));
        }
        EvalShape::Bulkhead { length, .. } => {
            v.push(Some(("length", "plate thickness", *length)));
        }
        EvalShape::NoseCone {
            thickness,
            shoulder,
            ..
        } => {
            v.push(Some(("thickness", "shell thickness", *thickness)));
            if let Some(s) = shoulder {
                v.push(Some(("shoulder/thickness", "shoulder wall", s.thickness)));
            }
        }
        EvalShape::Transition {
            thickness,
            fore_shoulder,
            aft_shoulder,
            ..
        } => {
            v.push(Some(("thickness", "shell thickness", *thickness)));
            if let Some(s) = fore_shoulder {
                v.push(Some((
                    "fore_shoulder/thickness",
                    "fore shoulder wall",
                    s.thickness,
                )));
            }
            if let Some(s) = aft_shoulder {
                v.push(Some((
                    "aft_shoulder/thickness",
                    "aft shoulder wall",
                    s.thickness,
                )));
            }
        }
        EvalShape::Tank { wall, .. } => v.push(Some(("wall", "tank wall", *wall))),
        EvalShape::TrapezoidalFinSet { fins, .. }
        | EvalShape::EllipticalFinSet { fins, .. }
        | EvalShape::FreeformFinSet { fins, .. } => {
            v.push(Some(("thickness", "fin thickness", fins.thickness)));
        }
        // Not checked: the walls of a custom part are in its document, not in
        // the rocket. One is not exported from here either.
        EvalShape::Part(_) => {}
        // A button has no wall, and the rest no solid.
        EvalShape::RailButton { .. }
        | EvalShape::Parachute { .. }
        | EvalShape::Streamer { .. }
        | EvalShape::ShockCord { .. }
        | EvalShape::MassComponent { .. } => {}
    }
    v.into_iter().flatten().collect()
}

/// The section of a planar fin set, `None` for every other kind.
fn fin_section(c: &EvalComponent) -> Option<FinCrossSection> {
    match &c.shape {
        EvalShape::TrapezoidalFinSet { fins, .. }
        | EvalShape::EllipticalFinSet { fins, .. }
        | EvalShape::FreeformFinSet { fins, .. } => Some(fins.cross_section),
        _ => None,
    }
}

const fn section_name(s: FinCrossSection) -> &'static str {
    match s {
        FinCrossSection::Square => "square",
        FinCrossSection::Rounded => "rounded",
        FinCrossSection::Airfoil => "airfoil",
        FinCrossSection::Wedge => "wedge",
    }
}

/// `<id>-part<n>` or `<id>-<k>-part<n>`: the part number of one separate
/// body of a component, `None` for any other solid.
fn part_number(solid: &PlannedSolid) -> Option<u32> {
    let [_] = &solid.component_ids[..] else {
        return None;
    };
    let (_, n) = solid.name.rsplit_once("-part")?;
    n.parse().ok()
}

/// What one separate body of a shell is, from where it lies along the axis
/// (millimetres from the nose tip): a shoulder lies wholly past an end of
/// the shaped length.
fn body_label(c: &EvalComponent, lo: f64, hi: f64) -> &'static str {
    const EPS: f64 = 1.0e-6;
    let (fore, aft) = (c.x_fore * 1.0e3, c.x_aft * 1.0e3);
    match &c.shape {
        EvalShape::NoseCone { .. } if lo >= aft - EPS => "shoulder",
        EvalShape::NoseCone { .. } => "shell",
        EvalShape::Transition { .. } if hi <= fore + EPS => "fore shoulder",
        EvalShape::Transition { .. } if lo >= aft - EPS => "aft shoulder",
        EvalShape::Transition { .. } => "wall",
        _ => "body",
    }
}

/// The loose-parts warning of a component the producer split into separate
/// bodies (deviation 3): one per component instance, naming each joint, the
/// station where one body ends and the next begins with no material
/// between them.
fn split_bodies(model: &EvaluatedModel, plan: &ExportPlan, out: &mut Vec<Diagnostic>) {
    let mut done: Vec<(&str, Option<u32>)> = Vec::new();
    for solid in &plan.solids {
        if part_number(solid).is_none() {
            continue;
        }
        let id = solid.component_ids[0].as_str();
        if done.contains(&(id, solid.instance)) {
            continue;
        }
        done.push((id, solid.instance));
        let Some(c) = model.components.iter().find(|c| c.id == id) else {
            continue;
        };
        // Its bodies fore to aft, with their extent along the axis in the
        // body frame: body `n` is region `n` of the section the producer
        // revolved (`produce::revolved::section`), read from the section
        // and not from the planned tree, which a placement or a cut moves.
        let Ok(regions) = section(c, plan.options.tolerance_mm) else {
            continue;
        };
        let station = mm(c.x_fore);
        let mut bodies: Vec<(&str, f64, f64)> = plan
            .solids
            .iter()
            .filter(|s| s.instance == solid.instance && s.component_ids[..] == [id.to_string()])
            .filter_map(|s| {
                let region = regions.get(usize::try_from(part_number(s)?).ok()?.checked_sub(1)?)?;
                let (lo, hi) = contour_box(&contour_moved(&contour_mm(region), [station, 0.0]));
                Some((s.name.as_str(), lo[0], hi[0]))
            })
            .collect();
        bodies.sort_by(|a, b| a.1.total_cmp(&b.1));
        if bodies.len() < 2 {
            continue;
        }
        let joints: Vec<String> = bodies
            .windows(2)
            .map(|w| {
                let (a, b) = (w[0], w[1]);
                let gap = b.1 - a.2;
                let at = if gap.abs() < 1.0e-6 {
                    format!("x = {} mm from the nose tip", mm_text(a.2))
                } else {
                    format!(
                        "x = {} to {} mm from the nose tip (a {} mm gap)",
                        mm_text(a.2),
                        mm_text(b.1),
                        mm_text(gap)
                    )
                };
                format!(
                    "its {} ({}) and {} ({}) meet at {at} with no material joining them",
                    body_label(c, a.1, a.2),
                    a.0,
                    body_label(c, b.1, b.2),
                    b.0
                )
            })
            .collect();
        let names: Vec<&str> = bodies.iter().map(|b| b.0).collect();
        out.push(
            warning(
                W_LOOSE_PARTS,
                Some(id),
                format!(
                    "`{id}` is {} separate pieces, written one per solid ({}): {}",
                    bodies.len(),
                    names.join(", "),
                    joints.join("; ")
                ),
            )
            .with_hint(
                "glue them on assembly, or make them overlap in the model (e.g. a shoulder od past the shell's inner wall, or a thicker shell)",
            ),
        );
    }
}

/// Every warning of one export but the STEP volume mismatch (R6.2), and
/// what it approximates. `facts` has one entry per planned solid; `format`
/// is the export's.
///
/// - Thin wall (`RW-W300`): a model dimension of an exported component
///   below `plan.options.min_wall_mm` (0 turns it off), once per component
///   and dimension.
/// - Too big (`RW-W301`): in `print` placement, a solid larger than the bed
///   along any axis. Not for DXF or SVG, which are drawings for a cutter.
/// - Loose parts (`RW-W302`): a solid with more than one connected part
///   (a merge whose parts do not all touch, a part a cut goes right
///   through), and a component written as separate bodies, naming each
///   joint. In `print` placement it says when pieces keep their design
///   places above the bed ([`PlannedSolid::pieces_off_bed`]); a DXF or SVG
///   draws the pieces together.
/// - Flat outline (`RW-W303`): a DXF or SVG of a fin whose section is not
///   square, which is also listed in `approximated`.
/// - Sealed cavity (`RW-W304`): a solid whose evaluation has more closed
///   shells than parts, a cavity its producer made or one a cut sealed.
/// - Bed row (`RW-W306`): in `print` placement, a file of several solids
///   (3MF) whose row along +X (R2.5) is longer than the bed, naming the
///   bed and the row's length.
///
/// cite: n/a export warnings, rule table of R6.2
#[must_use]
pub fn export_warnings(
    model: &EvaluatedModel,
    plan: &ExportPlan,
    facts: &[SolidFacts],
    format: PartFormat,
) -> ExportWarnings {
    let outline = matches!(format, PartFormat::Dxf | PartFormat::Svg);
    let o = &plan.options;
    let mut ids: Vec<&str> = Vec::new();
    for id in plan.solids.iter().flat_map(|s| &s.component_ids) {
        if !ids.contains(&id.as_str()) {
            ids.push(id);
        }
    }
    let components: Vec<&EvalComponent> = ids
        .iter()
        .filter_map(|id| model.components.iter().find(|c| c.id == *id))
        .collect();
    let mut out = ExportWarnings::default();

    // RW-W300.
    if o.min_wall_mm > 0.0 {
        for c in &components {
            for (field, what, metres) in walls(c) {
                if thinner(metres, o.min_wall_mm) {
                    let mut d = warning(
                        W_THIN_WALL,
                        Some(&c.id),
                        format!(
                            "`{}`: {what} {} mm is under the minimum wall of {} mm",
                            c.id,
                            mm_text(metres * 1.0e3),
                            mm_text(o.min_wall_mm)
                        ),
                    )
                    .with_hint(
                        "thicken it if your printer needs it; pass min_wall to set the limit (0 turns the check off)",
                    );
                    d.path = Some(format!("/c/{}/{field}", c.id));
                    out.diagnostics.push(d);
                }
            }
        }
    }

    // RW-W301.
    if o.placement == Placement::Print && !outline {
        for (solid, f) in plan.solids.iter().zip(facts) {
            let id = solid.component_ids.first().map(String::as_str);
            out.diagnostics
                .extend(too_big(&solid.name, id, f.size_mm, o.bed_mm));
        }
    }

    // RW-W302.
    for (solid, f) in plan.solids.iter().zip(facts) {
        if f.parts > 1 {
            // A merge whose members do not touch, or one part that its
            // cuts go right through: the pieces stay in its one file.
            let together = if outline {
                "the pieces are drawn together in one drawing"
            } else {
                "the pieces are written together in one file"
            };
            let own = own_pieces(model, plan, solid, f.parts);
            let (why, hint) = if let Some((id, n)) = own {
                (
                    format!(" because `{id}` alone is {n} pieces with no material joining them"),
                    "glue them on assembly, or make them overlap in the model (e.g. a shoulder od past the shell's inner wall, or a thicker shell)",
                )
            } else if solid.component_ids.len() > 1 {
                (
                    apart(&solid.component_ids),
                    "export them without merge, one part each, or move them so they overlap",
                )
            } else if solid.cuts > 0 {
                (
                    format!(" because its cuts go right through it; {together}"),
                    "move or shrink the cut in the model if the part should stay in one piece",
                )
            } else {
                (
                    String::new(),
                    "glue them on assembly, or change the model so they overlap",
                )
            };
            // In print placement the pieces keep their places relative to
            // each other, so only the lowest is sure to reach the bed.
            let hang = match solid.pieces_off_bed {
                0 => String::new(),
                _ if outline || o.placement != Placement::Print => String::new(),
                1 => {
                    "; the pieces keep their places in the design, so 1 of them hangs above the bed"
                        .to_string()
                }
                n => format!(
                    "; the pieces keep their places in the design, so {n} of them hang above the bed"
                ),
            };
            // Only the members of a merge are parts of their own; the
            // pieces of one part cannot be written apart.
            let hint = if hang.is_empty() {
                hint.to_string()
            } else if own.is_none() && solid.component_ids.len() > 1 {
                format!(
                    "{hint}; to print them, export the pieces as separate parts or add supports"
                )
            } else {
                format!("{hint}; to print them as they are, add supports")
            };
            out.diagnostics.push(
                warning(
                    W_LOOSE_PARTS,
                    solid.component_ids.first().map(String::as_str),
                    format!("`{}` is {} separate pieces{why}{hang}", solid.name, f.parts),
                )
                .with_hint(hint),
            );
        }
    }
    split_bodies(model, plan, &mut out.diagnostics);

    // RW-W303.
    if outline {
        for c in &components {
            let Some(section) = fin_section(c).filter(|s| *s != FinCrossSection::Square) else {
                continue;
            };
            let name = section_name(section);
            out.approximated.push(format!(
                "{}: {name} section written as its flat planform",
                c.id
            ));
            let mut d = warning(
                W_FLAT_OUTLINE,
                Some(&c.id),
                format!(
                    "`{}`: the {} outline holds the planform only, not its {name} section",
                    c.id,
                    format.ext().to_ascii_uppercase()
                ),
            )
            .with_hint(
                "shape the section after cutting, or export stl, 3mf or step for the shaped fin",
            );
            d.path = Some(format!("/c/{}/cross_section", c.id));
            out.diagnostics.push(d);
        }
    }

    // RW-W304.
    if !outline {
        for (solid, f) in plan.solids.iter().zip(facts) {
            let cavities = f.shells.saturating_sub(f.parts);
            if cavities > 0 {
                out.diagnostics.push(
                    warning(
                        W_SEALED_CAVITY,
                        solid.component_ids.first().map(String::as_str),
                        format!(
                            "`{}` encloses {} sealed {}",
                            solid.name,
                            cavities,
                            if cavities == 1 { "cavity" } else { "cavities" }
                        ),
                    )
                    .with_hint(
                        "a printer fills it with infill or traps support inside; print it in parts, or add a drain hole as a cut in the model",
                    ),
                );
            }
        }
    }
    // RW-W306.
    if o.placement == Placement::Print && !outline {
        let boxes = plan.placed_bounds();
        for file in plan.files.iter().filter(|f| f.solids.len() > 1) {
            let row = file
                .solids
                .iter()
                .filter_map(|&k| boxes.get(k).copied().flatten())
                .fold(None, |row: Option<(f64, f64)>, b| {
                    Some(row.map_or((b.min[0], b.max[0]), |(lo, hi)| {
                        (lo.min(b.min[0]), hi.max(b.max[0]))
                    }))
                });
            let Some((lo, hi)) = row else { continue };
            let first = file
                .solids
                .first()
                .and_then(|&k| plan.solids.get(k))
                .and_then(|s| s.component_ids.first())
                .map(String::as_str);
            let row = bed_row(&file.name, first, file.solids.len(), hi - lo, o.bed_mm);
            out.diagnostics.extend(row);
        }
    }
    out
}

/// `RW-W301` for a solid as large as `size_mm`, when `bed_mm` is smaller.
/// cite: n/a export warnings, rule table of R6.2
#[must_use]
pub fn too_big(
    name: &str,
    component: Option<&str>,
    size_mm: [f64; 3],
    bed_mm: [f64; 3],
) -> Option<Diagnostic> {
    let over: Vec<&str> = ["x", "y", "z"]
        .into_iter()
        .zip(size_mm.iter().zip(&bed_mm))
        .filter(|(_, (size, bed))| **size > **bed + 1.0e-6)
        .map(|(axis, _)| axis)
        .collect();
    if over.is_empty() {
        return None;
    }
    let message = format!(
        "`{name}` is {} mm, larger than the {} mm bed along {}",
        size_text(size_mm),
        size_text(bed_mm),
        over.join(" and ")
    );
    Some(warning(W_TOO_BIG, component, message).with_hint(
        "pass bed with your printer's size, or split the part in the model; the file is written anyway",
    ))
}

/// `RW-W306` for the `solids` of `file` in a row `length_mm` long, when that is
/// longer than the bed.
/// cite: n/a export warnings, rule table of R6.2
#[must_use]
pub fn bed_row(
    file: &str,
    component: Option<&str>,
    solids: usize,
    length_mm: f64,
    bed_mm: [f64; 3],
) -> Option<Diagnostic> {
    if length_mm <= bed_mm[0] + 1.0e-6 {
        return None;
    }
    let message = format!(
        "the {solids} solids of {file} lie in one row {} mm long along X, longer than the {} mm bed",
        mm_text(length_mm),
        size_text(bed_mm)
    );
    Some(warning(W_BED_ROW, component, message).with_hint(
        "pass bed with your printer's size, move some parts to the next plate in your slicer, or export fewer parts per file; the file is written anyway",
    ))
}

/// The share of a solid's mesh volume by which a STEP solid's volume may
/// miss R3.4's bound and still be written with `RW-W305`; past the bound by
/// more than this, the export fails.
///
/// R3.4's bound (twice the tolerance times the area) is all that faceting
/// can account for: a gap past it means the two backends built different
/// geometry. A small excess is a warning, as R9.6 says. A gap past the
/// bound by a share of the part itself means the exact solid has lost or
/// gained a piece (a fuse once kept only a fin's tab, 360 of 12,206 mm^3,
/// and passed every count check), and that file is broken. The share is
/// added to the bound rather than compared alone because the bound is
/// itself about 1% of the volume for the kit's 2.5 to 3 mm walls and
/// plates (more for thinner ones): an error at 1% alone would leave such a
/// part no warning band at all.
pub const STEP_VOLUME_BROKEN_REL: f64 = 0.01;

/// How a STEP solid's volume compares with the mesh backend's volume of the
/// same tree (R9.6).
#[derive(Debug, Clone, PartialEq)]
pub enum StepVolume {
    /// Within R3.4's bound.
    Agrees,
    /// Past the bound by no more than [`STEP_VOLUME_BROKEN_REL`] of the
    /// mesh volume: the `RW-W305` warning, naming both numbers.
    Warn(Diagnostic),
    /// Past the bound by more than that (or not a number): the sentence of
    /// an error that fails the export.
    Broken(String),
}

/// Compares the exact volume `step_mm3` of solid `solid` with the mesh's
/// `mesh_mm3` of the same tree against R3.4's bound `bound_mm3` (R9.6).
/// `component` is the id the warning is about.
/// cite: n/a volume comparison of two backends, R3.4's bound and R9.6
#[must_use]
pub fn step_volume(
    solid: &str,
    component: Option<&str>,
    step_mm3: f64,
    mesh_mm3: f64,
    bound_mm3: f64,
) -> StepVolume {
    let gap = (step_mm3 - mesh_mm3).abs();
    let share = gap / mesh_mm3.abs();
    let numbers = format!(
        "the exact solid of `{solid}` measures {} mm^3 and its mesh {} mm^3, {} mm^3 apart ({:.2}% of the mesh volume; the tolerance allows {} mm^3)",
        mm_text(step_mm3),
        mm_text(mesh_mm3),
        mm_text(gap),
        100.0 * share,
        mm_text(bound_mm3)
    );
    // A NaN anywhere is broken.
    if !(gap.is_finite() && share.is_finite() && bound_mm3.is_finite()) {
        return StepVolume::Broken(numbers);
    }
    if gap <= bound_mm3 {
        StepVolume::Agrees
    } else if gap <= bound_mm3 + STEP_VOLUME_BROKEN_REL * mesh_mm3.abs() {
        StepVolume::Warn(
            warning(W_STEP_VOLUME, component, numbers).with_hint(
                "the STEP file is written; check it in your CAD program, or export at a finer tolerance, and report this with the project if it persists",
            ),
        )
    } else {
        StepVolume::Broken(format!(
            "{numbers}: past the tolerance by more than {}% of the part, so the exact solid has lost or gained material",
            100.0 * STEP_VOLUME_BROKEN_REL
        ))
    }
}

/// The member of a merge that accounts for all of the solid's `parts` by
/// itself, and its own piece count: a shell whose shoulder only meets its
/// wall stays that many pieces however well the others join it.
fn own_pieces<'a>(
    model: &EvaluatedModel,
    plan: &ExportPlan,
    solid: &'a PlannedSolid,
    parts: u32,
) -> Option<(&'a str, u32)> {
    if solid.component_ids.len() < 2 {
        return None;
    }
    let mut split = solid.component_ids.iter().filter_map(|id| {
        let c = model.components.iter().find(|c| &c.id == id)?;
        let n = u32::try_from(section(c, plan.options.tolerance_mm).ok()?.len()).ok()?;
        (n > 1).then_some((id.as_str(), n))
    });
    let one = split.next()?;
    (split.next().is_none() && one.1 == parts).then_some(one)
}

/// Why a merged solid is in pieces, after its count: the components that
/// are apart.
fn apart(ids: &[String]) -> String {
    match ids {
        [] | [_] => String::new(),
        [a, b] => format!(" because `{a}` and `{b}` do not touch"),
        [most @ .., last] => {
            let most: Vec<String> = most.iter().map(|id| format!("`{id}`")).collect();
            format!(" because {} and `{last}` do not all touch", most.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diag_codes_are_sorted_warnings_in_the_export_block() {
        assert!(CODES.windows(2).all(|w| w[0].code < w[1].code));
        for c in CODES {
            let n: u32 = c.code.strip_prefix("RW-W").unwrap().parse().unwrap();
            assert!((300..350).contains(&n), "{} is outside W300-W349", c.code);
            assert_eq!(c.severity, Severity::Warning);
            assert!(c.slug.starts_with("export-"));
            assert!(rw_model::diag::code_info(c.code).is_none());
        }
    }

    #[test]
    fn diag_thin_wall_compares_in_micrometres() {
        assert!(thinner(0.0006, 0.8));
        assert!(!thinner(0.0008, 0.8), "equal to the limit is not thin");
        assert!(!thinner(0.0, 0.8), "zero is solid, not a wall");
        assert_eq!(mm_text(2.0), "2");
        assert_eq!(mm_text(0.6000001), "0.6");
        assert_eq!(size_text([98.0, 98.0, 240.5]), "98 x 98 x 240.5");
    }

    #[test]
    fn diag_warning_is_never_an_error() {
        let d = warning(W_LOOSE_PARTS, Some("body"), "2 connected parts");
        assert_eq!(d.code, "RW-W302");
        assert_eq!(d.severity, Severity::Warning);
        assert_eq!(d.path.as_deref(), Some("/c/body"));
        // rw-model's constructor would have called this an error.
        assert_eq!(
            Diagnostic::new(W_LOOSE_PARTS, None, "x").severity,
            Severity::Error
        );
        assert_eq!(warning("RW-W349", None, "x").severity, Severity::Warning);
        assert_eq!(code_info(W_THIN_WALL).unwrap().slug, "export-thin-wall");
    }

    #[test]
    fn diag_step_volume_past_the_bound_warns_with_both_numbers() {
        // 0.6 mm^3 apart, past a 0.5 mm^3 bound, 0.06% of the volume.
        let StepVolume::Warn(d) = step_volume("nose", Some("nose"), 1000.6, 1000.0, 0.5) else {
            panic!("not a warning");
        };
        assert_eq!(d.code, W_STEP_VOLUME);
        assert_eq!(d.severity, Severity::Warning);
        assert_eq!(d.path.as_deref(), Some("/c/nose"));
        assert!(d.message.contains("1000.6 mm^3"), "{}", d.message);
        assert!(d.message.contains("1000 mm^3"), "{}", d.message);
        assert!(d.message.contains("0.5 mm^3"), "{}", d.message);
    }

    #[test]
    fn diag_step_volume_agrees_warns_or_is_broken_by_band() {
        // Within the bound: agrees.
        assert_eq!(
            step_volume("ring_fwd", Some("ring_fwd"), 1000.4, 1000.0, 0.5),
            StepVolume::Agrees
        );
        // A fuse that kept only a fin's tab passed every count check.
        let StepVolume::Broken(m) = step_volume("fins", Some("fins"), 360.0, 12_206.0, 40.0) else {
            panic!("not broken");
        };
        assert!(m.contains("360 mm^3") && m.contains("12206 mm^3"), "{m}");
        // Past the bound by just over 1% of the part, either way.
        assert!(matches!(
            step_volume("a", None, 1016.0, 1000.0, 5.0),
            StepVolume::Broken(_)
        ));
        assert!(matches!(
            step_volume("a", None, 984.0, 1000.0, 5.0),
            StepVolume::Broken(_)
        ));
        // Past the bound by just under 1%: a warning.
        assert!(matches!(
            step_volume("a", None, 1014.0, 1000.0, 5.0),
            StepVolume::Warn(_)
        ));
        // A thin part's bound is past 1% already: within it, faceting;
        // past it, a warning band of 1% of the part still.
        assert_eq!(
            step_volume("a", None, 1030.0, 1000.0, 40.0),
            StepVolume::Agrees
        );
        assert!(matches!(
            step_volume("a", None, 1045.0, 1000.0, 40.0),
            StepVolume::Warn(_)
        ));
        assert!(matches!(
            step_volume("a", None, 1051.0, 1000.0, 40.0),
            StepVolume::Broken(_)
        ));
        assert!(matches!(
            step_volume("a", None, f64::NAN, 1000.0, 5.0),
            StepVolume::Broken(_)
        ));
    }
}
