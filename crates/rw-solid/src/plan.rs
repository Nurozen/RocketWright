//! The export plan: from a model and a request to the solids and files an
//! export will write, before any geometry is evaluated.
//!
//! [`plan`] resolves the selection (ids, children, merge, instances), fills
//! every default, builds one solid tree per output solid, and lays the solids
//! out into files. It evaluates nothing and writes nothing: `rw-project`
//! takes the plan, evaluates each tree with a backend, checks it, and only
//! then writes. A dry run stops after evaluation.

use serde::{Deserialize, Serialize};

use rw_geom::segments::{MIN_CIRCLE_SEGMENTS, circle_segments};
use rw_model::{AnchorKind, ComponentType, Diagnostic, EvalComponent, EvalShape, EvaluatedModel};

use crate::error::{SolidError, SolidErrorKind};
use crate::fuse::merge;
use crate::mesh::check::shell_count;
use crate::mesh::eval::body_axis_radius_mm;
use crate::mesh::{MeshOptions, MeshSolid};
use crate::outline::{Outline, is_flat, outline};
use crate::place::{
    Placement, Rest, bed_offsets, flat_floor, print_place_tree, real_bounds, rest_shift,
};
use crate::produce::{ProduceCtx, apply_cuts, apply_tab_slots, exportable, no_solid, produce};
use crate::tree::{Bbox, IDENTITY, Mat34, Node, Op, bounds, compose, mm, snap_mm, translation};

/// Default chord tolerance (R3.2), millimetres.
pub const DEFAULT_TOLERANCE_MM: f64 = 0.01;
/// Smallest chord tolerance a request may set, millimetres.
pub const MIN_TOLERANCE_MM: f64 = 0.001;
/// Largest chord tolerance a request may set, millimetres.
pub const MAX_TOLERANCE_MM: f64 = 1.0;
/// Largest tab-slot clearance per side (R1.8), millimetres.
pub const MAX_SLOT_CLEARANCE_MM: f64 = 2.0;
/// Default minimum wall for the thin-wall warning (R6.2), millimetres.
pub const DEFAULT_MIN_WALL_MM: f64 = 0.8;
/// Default printer bed (R6.2), millimetres.
pub const DEFAULT_BED_MM: [f64; 3] = [256.0, 256.0, 256.0];
/// Gap between the bounding boxes of neighbouring solids on the bed of one
/// 3MF file (R2.5), millimetres.
pub const BED_GAP_MM: f64 = 10.0;
/// How far above `z = 0` a piece's lowest point may be and still be on the
/// bed in `print` placement, millimetres: a micrometre.
pub const ON_BED_MM: f64 = 1.0e-3;

/// A file format a part can be exported to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartFormat {
    #[default]
    Stl,
    #[serde(rename = "3mf")]
    ThreeMf,
    Step,
    Dxf,
    Svg,
}

impl PartFormat {
    /// Every format, in the order surfaces list them.
    pub const ALL: [PartFormat; 5] = [
        PartFormat::Stl,
        PartFormat::ThreeMf,
        PartFormat::Step,
        PartFormat::Dxf,
        PartFormat::Svg,
    ];

    /// The identifier and file extension: `stl`, `3mf`, `step`, `dxf`, `svg`.
    /// cite: n/a format name table, no physics
    #[must_use]
    pub const fn ext(self) -> &'static str {
        match self {
            PartFormat::Stl => "stl",
            PartFormat::ThreeMf => "3mf",
            PartFormat::Step => "step",
            PartFormat::Dxf => "dxf",
            PartFormat::Svg => "svg",
        }
    }

    /// True when one file of this format can hold several solids (3MF). Every
    /// other format takes one solid per file (R7.2).
    /// cite: n/a format capability table, no physics
    #[must_use]
    pub const fn holds_several_solids(self) -> bool {
        matches!(self, PartFormat::ThreeMf)
    }

    /// True for the flat outline formats (DXF, SVG).
    /// cite: n/a format capability table, no physics
    #[must_use]
    pub const fn is_outline(self) -> bool {
        matches!(self, PartFormat::Dxf | PartFormat::Svg)
    }
}

/// Which instances of a multi-instance component are exported (R2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Instances {
    /// One instance.
    #[default]
    One,
    /// Every instance as its own solid, named `<id>-<n>` from 1.
    All,
}

/// What the caller asked for. It mirrors the export tool's options (R7.1)
/// with lengths already parsed to SI metres, like the model; `None` means
/// "use the default". `dry_run` and the path are the caller's business and
/// are not here.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PartRequest {
    /// Component ids, in selection order. Empty means the whole rocket, which
    /// [`plan`] refuses and [`plan_rocket`] plans.
    pub components: Vec<String>,
    pub format: PartFormat,
    /// Also export the parts mounted on and inside each selected component
    /// (R2.2).
    pub include_children: bool,
    /// Union the whole selection into one solid named after the first id
    /// (R2.3).
    pub merge: bool,
    pub instances: Instances,
    /// Default [`Placement::Print`].
    pub placement: Option<Placement>,
    /// Chord tolerance in metres. Default [`DEFAULT_TOLERANCE_MM`].
    pub tolerance: Option<f64>,
    /// Cut a slot in a parent for each fin tab (R1.8). Default on.
    pub tab_slots: Option<bool>,
    /// Slot clearance per side in metres. Default 0.
    pub slot_clearance: Option<f64>,
    /// Minimum wall in metres. Default [`DEFAULT_MIN_WALL_MM`].
    pub min_wall: Option<f64>,
    /// Printer bed `[x, y, z]` in metres. Default [`DEFAULT_BED_MM`].
    pub bed: Option<[f64; 3]>,
}

/// What this build can do, decided by the caller, which knows how it was
/// compiled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BuildCaps {
    /// The STEP backend is linked in.
    pub step: bool,
}

/// The options an export used, defaults filled in, millimetres (R6.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportOptions {
    pub placement: Placement,
    pub tolerance_mm: f64,
    pub tab_slots: bool,
    pub slot_clearance_mm: f64,
    pub instances: Instances,
    pub merge: bool,
    pub include_children: bool,
    pub min_wall_mm: f64,
    pub bed_mm: [f64; 3],
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions {
            placement: Placement::Print,
            tolerance_mm: DEFAULT_TOLERANCE_MM,
            tab_slots: true,
            slot_clearance_mm: 0.0,
            instances: Instances::One,
            merge: false,
            include_children: false,
            min_wall_mm: DEFAULT_MIN_WALL_MM,
            bed_mm: DEFAULT_BED_MM,
        }
    }
}

/// How many solids and shells a finished solid is expected to have. The
/// B-rep guards and the STEP read-back compare against these counts. A
/// producer gives its guess; [`ExportPlan::settle`] replaces it with the
/// evaluated mesh's counts before anything is written, since a cut can split
/// a part or seal a hole inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topology {
    /// Connected solids: 1, or more for a part a cut goes right through and
    /// a merge whose parts do not touch.
    pub solids: u32,
    /// Closed shells over all the solids: one per solid plus one per sealed
    /// cavity (a tank alone has 2). A total, so a merge of a sealed tank
    /// with a part it does not touch still has one expected count.
    pub shells: u32,
}

impl Topology {
    /// One solid bounded by one shell: every part without a sealed cavity.
    pub const SIMPLE: Topology = Topology {
        solids: 1,
        shells: 1,
    };
}

/// One output solid, ready for a backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedSolid {
    /// The file stem and object name: `<id>`, `<id>-<n>` for one of several
    /// instances, `<id>-part<k>` for one of a component's separate bodies,
    /// `<id>-<n>-part<k>` for both, `<first-id>-merged` for a merge.
    pub name: String,
    /// The components whose material is in this solid, first selected first.
    pub component_ids: Vec<String>,
    /// The instance number, from 1, when the solid is one of several
    /// instances of its component.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<u32>,
    /// The solid in the body frame, millimetres, with cuts, tab slots and
    /// fuse extensions already in it. One exception: in `print` placement a
    /// part that rests as built (a single fin, a rail button) is the
    /// producer's own part, flat or standing, with no instance transform.
    pub tree: Node,
    /// Moves the tree into the file's frame: the identity for `design`
    /// placement; for `print`, the part stood or laid on `z = 0` and centred
    /// on the X and Y origin, by its planned box until
    /// [`ExportPlan::settle`] corrects it for a box a cut changed. A 3MF
    /// build-item offset is not part of it ([`PlannedFile::offsets_mm`]).
    pub place: Mat34,
    /// Segment count for every revolve about the body axis in this solid:
    /// the count of the largest coaxial radius in its file (R3.2).
    pub segments: u32,
    /// Cut children subtracted (instances counted).
    pub cuts: u32,
    /// Tab slots cut.
    pub tab_slots: u32,
    /// The flat outline, when the part is flat (R5.3): millimetres, origin at
    /// the lower-left corner of its bounding box, a fin's tab at the bottom.
    /// Read from this solid's own tree, so it holds this instance's cuts,
    /// and every piece when a cut goes right through it (C9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    /// The producer's expected counts until [`ExportPlan::settle`], the
    /// evaluated mesh's after it.
    pub expect: Topology,
    /// Closed shells of each connected solid of the evaluated mesh, in
    /// ascending order: one per solid plus the sealed cavities inside
    /// its material ([`mesh_pieces`]). Empty until [`ExportPlan::settle`];
    /// after it, `expect.solids` entries summing to `expect.shells`. The
    /// STEP guard holds the exact solid's own list, sorted, to this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shells_per_solid: Vec<u32>,
    /// In `print` placement, after [`ExportPlan::settle`]: how many of the
    /// solid's connected pieces do not reach the bed (lowest point more
    /// than a micrometre above `z = 0`). The pieces of one solid keep their
    /// places relative to each other (finding C9), so all but the lowest
    /// can hang in the air. Zero before `settle` and in `design` placement.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pieces_off_bed: u32,
    /// For a merge (R2.3), its constructions in order
    /// ([`crate::fuse::Merged::constructions`]); `tree` is the one the mesh
    /// formats use ([`crate::fuse::mesh_choice`]). A STEP backend tries
    /// them in the same order and uses the first that passes its own
    /// checks. Empty for every other solid.
    #[serde(skip)]
    pub constructions: Vec<Node>,
    /// For a merge whose construction [`crate::fuse::mesh_choice`] chose by
    /// evaluating it: that evaluation, with the options and place it was
    /// made with. [`PlannedSolid::take_evaluated`] hands it to the export.
    #[serde(skip)]
    pub evaluated: Option<(MeshOptions, Mat34, MeshSolid)>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl PlannedSolid {
    /// The tree moved into the file's frame by [`PlannedSolid::place`]: what
    /// a backend evaluates.
    /// cite: n/a tree wrapper, no physics
    #[must_use]
    pub fn placed(&self) -> Node {
        self.tree.clone().moved(self.place)
    }

    /// The evaluation of [`PlannedSolid::placed`] the plan already made,
    /// when it was made with `opts` at the solid's current place; `None`
    /// otherwise, and on every later call.
    /// cite: n/a cache of an evaluation, no physics
    pub fn take_evaluated(&mut self, opts: &MeshOptions) -> Option<MeshSolid> {
        match self.evaluated.take() {
            Some((made_with, place, mesh)) if made_with == *opts && place == self.place => {
                Some(mesh)
            }
            _ => None,
        }
    }
}

/// One file an export will write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedFile {
    /// The bare file name, `<stem>.<ext>`. The stem is the solid's name, or
    /// the first selected id when one 3MF file holds several solids.
    pub name: String,
    /// Indexes into [`ExportPlan::solids`], in the order they are written.
    pub solids: Vec<usize>,
    /// One offset per entry of `solids`: where a 3MF build item puts the
    /// object, so neighbours sit [`BED_GAP_MM`] apart along +X. All zero for
    /// every other format and for `design` placement.
    pub offsets_mm: Vec<[f64; 3]>,
}

/// A part that was asked for, directly or as a child, and left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    pub id: String,
    /// One sentence saying why.
    pub reason: String,
}

/// Whether a format can be written for this selection by this build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatAvailability {
    pub format: PartFormat,
    pub writable: bool,
    /// Why not, when `writable` is false ("DXF and SVG require flat parts",
    /// "This build cannot write STEP").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Everything an export will do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportPlan {
    pub solids: Vec<PlannedSolid>,
    pub files: Vec<PlannedFile>,
    pub skipped: Vec<Skipped>,
    /// What the output only approximates, one sentence each (a shaped fin
    /// section written as a flat outline).
    pub approximated: Vec<String>,
    pub options: ExportOptions,
    /// One entry per [`PartFormat::ALL`], for this selection.
    pub formats: Vec<FormatAvailability>,
    /// Warnings known before evaluation (thin wall). Warnings that need the
    /// evaluated solid (too big, loose parts) are added by the caller.
    pub diagnostics: Vec<Diagnostic>,
}

/// Why STEP, DXF and SVG cannot be written for the whole rocket (R2.1).
pub const REASON_PARTS_ONLY: &str = "This format holds chosen parts, not the whole rocket";
/// Why a rocket with no component that has a solid exports nothing (R7.5).
pub const NO_SOLID_IN_ROCKET: &str = "the rocket has no component with a solid to export";
/// The file stem of a whole-rocket export (R7.5): `rocket.stl`, `rocket.3mf`.
pub const ROCKET_STEM: &str = "rocket";

/// Why DXF and SVG cannot be written for a selection that is not flat.
pub const REASON_NOT_FLAT: &str = "DXF and SVG require flat parts";
/// Why STEP cannot be written by a build without its backend.
pub const REASON_NO_STEP: &str = "This build cannot write STEP";

/// Plans the export of `request` from `model`.
///
/// The selection is the ids of `request.components` in the order given, an
/// id listed twice taken once. With `include_children` (R2.2) each selected
/// component is followed by the parts mounted on it and inside it
/// ([`children_of`]): surface and inner children, recursively, never the
/// axial chain, in station order (deviation 6). A child that is a cut is
/// already in its parent and is left out without a word; a child of a kind
/// with no solid, or whose solid has no volume, is left out and listed in
/// [`ExportPlan::skipped`] with a reason.
/// - Without `merge`, each component gives its own solids (R2.4): one
///   instance, or with `instances = all` every instance, named `<id>-<n>`
///   from 1 when the component has several; and one solid per separate body
///   of each, `<id>-part<k>` (deviation 3), `<id>-<n>-part<k>` for both.
///   Each has its cut children subtracted (R1.6) and, unless `tab_slots` is
///   off, a slot for each fin tab that enters it (R1.8).
/// - With `merge`, the whole selection, children included, is one solid
///   named `<first-id>-merged` ([`crate::fuse::merge`]): every instance of
///   every component, children extended into parents that are also
///   selected, and no slot for a fin set that is in the merge. The caller
///   must run [`crate::fuse::check_merged`] on the evaluated mesh.
///
/// Every solid is planned before evaluation: its expected counts are the
/// producer's and its `print` placement rests its planned box. The caller
/// evaluates every solid and then calls [`ExportPlan::settle`], which takes
/// both from the evaluated meshes.
///
/// Files (R7.2): one per solid, named after it, except 3MF, which holds every
/// solid in one file named after the first id (or the merged solid), the
/// solids set out along +X in `print` placement, [`BED_GAP_MM`] apart, in
/// selection order with children after their parent (R2.5). Coaxial solids
/// that share a file share the segment count of the largest radius among
/// them (R3.2); a solid alone in its file takes the count of its
/// component's largest radius. [`ExportPlan::placed_bounds`] gives each
/// solid's box in its file, the build-item offset included.
///
/// Errors (R6.3): an unknown component id; a cut, a kind that cannot be
/// exported or a part with no volume asked for by id; an option out of
/// range; a format that cannot hold the selection, children included; STEP
/// in a build without it (`caps.step`); an empty selection; two solids that
/// would be written under one file name.
///
/// A solid's tree is in the body frame, with one exception: in `print`
/// placement a part that rests as built (a single fin, a rail button) is
/// the producer's own flat part, with no instance transform and so no cant
/// (R1.9). Its cuts and slots are made in the body frame at that instance
/// and carried back into the part frame with it, so they are still there.
/// cite: n/a selection and layout of solid trees (producers cite their shapes)
pub fn plan(
    model: &EvaluatedModel,
    request: &PartRequest,
    caps: BuildCaps,
) -> Result<ExportPlan, SolidError> {
    let options = filled_options(request)?;
    let format = request.format;
    if request.components.is_empty() {
        return Err(if format == PartFormat::Stl {
            SolidError::new(
                SolidErrorKind::InvalidRequest,
                "no component ids were given: the whole rocket is not exported as parts",
            )
        } else {
            SolidError::new(
                SolidErrorKind::WrongFormat,
                format!(
                    "{} export needs component ids: it holds parts, not the whole rocket",
                    format.ext()
                ),
            )
        });
    }

    let ctx = ProduceCtx {
        model,
        tolerance_mm: options.tolerance_mm,
    };
    let selected = selection(model, &request.components)?;
    let (selected, skipped) = if options.include_children {
        with_children(&ctx, &selected)?
    } else {
        (selected, Vec::new())
    };
    let kinds: Vec<ComponentType> = selected.iter().map(|c| c.shape.component_type()).collect();
    // A merged solid is never a flat part, whatever went into it.
    let formats = format_availability(if options.merge { &[] } else { &kinds }, caps);
    if format.is_outline() {
        if options.merge {
            return Err(SolidError::new(
                SolidErrorKind::WrongFormat,
                format!("{REASON_NOT_FLAT}, not a merged solid"),
            ));
        }
        if let Some(c) = selected.iter().find(|c| !is_flat(c.shape.component_type())) {
            return Err(SolidError::new(
                SolidErrorKind::WrongFormat,
                format!(
                    "{REASON_NOT_FLAT} (a fin, centering ring, bulkhead or engine block), not a {}",
                    c.shape.component_type().name()
                ),
            )
            .for_component(c.id.clone()));
        }
    }
    if format == PartFormat::Step && !caps.step {
        return Err(SolidError::new(
            SolidErrorKind::StepUnavailable,
            REASON_NO_STEP,
        ));
    }

    let mut solids: Vec<PlannedSolid> = Vec::new();
    // Each solid's largest radius about the body axis, when it is coaxial.
    let mut coaxial: Vec<Option<f64>> = Vec::new();
    if options.merge {
        let ids: Vec<String> = selected.iter().map(|c| c.id.clone()).collect();
        let (solid, radius) = merged_solid(&ctx, &ids, &options)?;
        solids.push(solid);
        coaxial.push(radius);
    } else {
        for component in &selected {
            for (solid, radius) in component_solids(&ctx, component, &options, format)? {
                solids.push(solid);
                coaxial.push(radius);
            }
        }
    }
    if solids.is_empty() {
        return Err(no_body());
    }

    let files = if format.holds_several_solids() {
        share_segments(&mut solids, &coaxial, options.tolerance_mm);
        let offsets_mm = if solids.len() > 1 && options.placement == Placement::Print {
            let boxes = solids
                .iter()
                .map(|s| {
                    bounds(&s.tree, &s.place).ok_or_else(|| {
                        let e = SolidError::new(
                            SolidErrorKind::InvalidTree,
                            "the solid has no bounds to lay out on the bed",
                        );
                        match s.component_ids.first() {
                            Some(id) => e.for_component(id.clone()),
                            None => e,
                        }
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            bed_offsets(&boxes)?
        } else {
            vec![[0.0; 3]; solids.len()]
        };
        // A merged solid's file carries its name; any other 3MF is named
        // after the first selected id, however many solids it holds.
        let stem = match solids.first() {
            Some(merged) if options.merge => merged.name.clone(),
            _ => first_id(&selected),
        };
        vec![PlannedFile {
            name: format!("{stem}.{}", format.ext()),
            solids: (0..solids.len()).collect(),
            offsets_mm,
        }]
    } else {
        solids
            .iter()
            .enumerate()
            .map(|(k, s)| PlannedFile {
                name: format!("{}.{}", s.name, format.ext()),
                solids: vec![k],
                offsets_mm: vec![[0.0; 3]],
            })
            .collect()
    };
    // Two files of one name would overwrite each other: `nose-part1` beside
    // the first body of `nose`.
    for (k, file) in files.iter().enumerate() {
        if files
            .iter()
            .take(k)
            .any(|earlier| earlier.name == file.name)
        {
            return Err(SolidError::new(
                SolidErrorKind::InvalidRequest,
                format!(
                    "two of the selected parts would both be written as {}: export them in separate calls",
                    file.name
                ),
            ));
        }
    }

    Ok(ExportPlan {
        solids,
        files,
        skipped,
        approximated: Vec::new(),
        options,
        formats,
        diagnostics: Vec::new(),
    })
}

/// Plans the export of the whole rocket (R7.5): the request of a call that
/// named no component, `request.components` empty.
///
/// Every component that is not a cut, in model order, gives its solids as
/// [`plan`] gives them for one component exported on its own, in `design`
/// placement and with every instance (`fins-1` to `fins-4`): its cut
/// children subtracted and, unless `tab_slots` is off, a slot for each fin
/// tab that enters it, so every solid sits where the model puts it, in the
/// body frame in millimetres (+X aft from the nose tip). A component of a
/// kind with no solid (a parachute, a mass component), or whose solid has
/// no volume, is left out and listed in [`ExportPlan::skipped`] with a
/// reason, as a child of a part export is; a cut is in its parent and is
/// never listed. Any other producer error, a cut that leaves a surface of
/// no thickness among them, is the plan's error, naming the component.
///
/// The solids go into one file, `rocket.stl` or `rocket.3mf`, with no
/// build-item offset, their coaxial solids sharing the segment count of the
/// largest radius among them (R3.2). The caller writes an STL file as every
/// solid's triangles under one header, a 3MF file as one object per solid.
///
/// Options: `tolerance`, `tab_slots`, `slot_clearance` and `min_wall` act as
/// for parts. The whole rocket is always every instance in `design`
/// placement and never merged or widened by children, so `merge`,
/// `include_children` or `print` placement is an `InvalidRequest`, and
/// `instances` is ignored. `bed` is filled in but never used: the too-big
/// warning is for `print` placement (R6.2).
///
/// Errors: ids in `request.components`; STEP, DXF or SVG, which hold chosen
/// parts only (R2.1, `WrongFormat`); a rocket with no component that has a
/// solid ([`NO_SOLID_IN_ROCKET`], `NotExportable` with no component); an
/// option out of range.
/// cite: n/a selection and layout of solid trees (producers cite their shapes)
pub fn plan_rocket(
    model: &EvaluatedModel,
    request: &PartRequest,
    caps: BuildCaps,
) -> Result<ExportPlan, SolidError> {
    let refuse = |message: &str| SolidError::new(SolidErrorKind::InvalidRequest, message);
    if !request.components.is_empty() {
        return Err(refuse(
            "component ids were given: plan them as parts, not as the whole rocket",
        ));
    }
    let format = request.format;
    if !matches!(format, PartFormat::Stl | PartFormat::ThreeMf) {
        return Err(SolidError::new(
            SolidErrorKind::WrongFormat,
            format!(
                "{} export needs component ids: it holds parts, not the whole rocket",
                format.ext()
            ),
        ));
    }
    if request.merge {
        return Err(refuse(
            "the whole rocket is one solid per component and is never merged",
        ));
    }
    if request.include_children {
        return Err(refuse(
            "the whole rocket already holds every component's children",
        ));
    }
    if request.placement == Some(Placement::Print) {
        return Err(refuse(
            "the whole rocket is exported where the model puts it (design placement)",
        ));
    }
    let mut options = filled_options(request)?;
    options.placement = Placement::Design;
    options.instances = Instances::All;

    let ctx = ProduceCtx {
        model,
        tolerance_mm: options.tolerance_mm,
    };
    let mut solids: Vec<PlannedSolid> = Vec::new();
    let mut coaxial: Vec<Option<f64>> = Vec::new();
    let mut skipped: Vec<Skipped> = Vec::new();
    for component in model.components.iter().filter(|c| !c.cut) {
        let kind = component.shape.component_type();
        if !exportable(kind) {
            skipped.push(Skipped {
                id: component.id.clone(),
                reason: no_solid_reason(&component.shape),
            });
            continue;
        }
        match component_solids(&ctx, component, &options, format) {
            Ok(made) => {
                for (solid, radius) in made {
                    solids.push(solid);
                    coaxial.push(radius);
                }
            }
            Err(e)
                if e.kind == SolidErrorKind::NotExportable
                    && !e.in_cut()
                    && e.component.as_deref().is_none_or(|id| id == component.id) =>
            {
                skipped.push(Skipped {
                    id: component.id.clone(),
                    reason: sentence(&e.message),
                });
            }
            Err(e) if e.component.is_some() => return Err(e),
            Err(e) => return Err(e.for_component(component.id.clone())),
        }
    }
    if solids.is_empty() {
        return Err(SolidError::new(
            SolidErrorKind::NotExportable,
            NO_SOLID_IN_ROCKET,
        ));
    }
    share_segments(&mut solids, &coaxial, options.tolerance_mm);
    let files = vec![PlannedFile {
        name: format!("{ROCKET_STEM}.{}", format.ext()),
        solids: (0..solids.len()).collect(),
        offsets_mm: vec![[0.0; 3]; solids.len()],
    }];
    let formats = PartFormat::ALL
        .iter()
        .map(|&f| {
            let reason = match f {
                PartFormat::Stl | PartFormat::ThreeMf => None,
                PartFormat::Step if !caps.step => Some(REASON_NO_STEP),
                _ => Some(REASON_PARTS_ONLY),
            };
            FormatAvailability {
                format: f,
                writable: reason.is_none(),
                reason: reason.map(str::to_string),
            }
        })
        .collect();
    Ok(ExportPlan {
        solids,
        files,
        skipped,
        approximated: Vec::new(),
        options,
        formats,
        diagnostics: Vec::new(),
    })
}

/// Gives the coaxial solids of one file the segment count of the largest
/// radius among them (R3.2), so that solids that meet on the body axis
/// meet facet to facet. `coaxial` holds each solid's radius about the body
/// axis, `None` for a solid off it, which keeps its own count.
fn share_segments(solids: &mut [PlannedSolid], coaxial: &[Option<f64>], tolerance_mm: f64) {
    let largest = coaxial
        .iter()
        .flatten()
        .copied()
        .fold(None, |a: Option<f64>, r| {
            Some(a.map_or(r, |known| known.max(r)))
        });
    if let Some(r) = largest {
        let shared = circle_segments(r, tolerance_mm);
        for (solid, own) in solids.iter_mut().zip(coaxial) {
            if own.is_some() {
                solid.segments = shared;
            }
        }
    }
}

impl ExportPlan {
    /// The box of each solid in the frame of the file that holds it, in
    /// [`ExportPlan::solids`] order: its tree's bounds once placed
    /// ([`crate::tree::bounds`] of [`PlannedSolid::place`]), moved by its
    /// 3MF build-item offset. Nothing is evaluated, so for a curved outline
    /// the box may be a little larger than the mesh's, and a cut that takes
    /// off a face is not seen ([`ExportPlan::settle`] is what sees it). For
    /// a revolve stood on the bed it is the mesh's box. `None` for a solid
    /// with no bounds or in no file.
    /// cite: n/a bounding boxes moved by build-item offsets, no physics
    #[must_use]
    pub fn placed_bounds(&self) -> Vec<Option<Bbox>> {
        let mut offsets: Vec<Option<[f64; 3]>> = vec![None; self.solids.len()];
        for file in &self.files {
            for (&index, offset) in file.solids.iter().zip(&file.offsets_mm) {
                if let Some(slot) = offsets.get_mut(index) {
                    *slot = Some(*offset);
                }
            }
        }
        self.solids
            .iter()
            .zip(offsets)
            .map(|(s, offset)| {
                let b = bounds(&s.tree, &s.place)?;
                let d = offset?;
                Some(Bbox {
                    min: [0, 1, 2].map(|k| b.min[k] + d[k]),
                    max: [0, 1, 2].map(|k| b.max[k] + d[k]),
                })
            })
            .collect()
    }

    /// Takes from each solid's evaluation what only the evaluation knows,
    /// and is the one place every export path takes it (STL, 3MF, STEP,
    /// DXF and SVG, the preview, the dry run, the whole rocket).
    /// `meshes[k]` is the mesh backend's evaluation of
    /// `self.solids[k].placed()`; call this once, after every solid is
    /// evaluated and before any file is encoded.
    ///
    /// - [`PlannedSolid::expect`] becomes the mesh's: its connected parts
    ///   and its closed shells. A cut that splits a part, or seals a hole
    ///   inside it, changes both, as does a merge of parts that do not touch
    ///   (findings C9, C10, deviation 37). The STEP guard then holds the
    ///   exact solid to an independent evaluation instead of to the
    ///   producer's guess.
    /// - In `print` placement, a solid that a cut has pulled away from a
    ///   face of its planned box ([`crate::place::real_bounds`]) is moved
    ///   back onto the bed and centred (R2.5, finding C6), a planar bottom
    ///   face to the micrometre at any tolerance: the shift goes
    ///   into [`PlannedSolid::place`], so STEP lowers the same placement,
    ///   and into the mesh, which is moved by it. A 3MF file of several
    ///   solids is laid out again from the real boxes. A solid whose box no
    ///   cut changed is not touched, so its bytes stay what they were.
    ///
    /// Errors: `meshes` not one per solid; a mesh whose shells cannot be
    /// counted (the check of [`crate::mesh::evaluate`] already passed it, so
    /// this does not happen), named after the solid's first component.
    /// cite: n/a bookkeeping of evaluated counts and boxes, no physics
    pub fn settle(&mut self, meshes: &mut [MeshSolid]) -> Result<(), SolidError> {
        if meshes.len() != self.solids.len() {
            return Err(SolidError::new(
                SolidErrorKind::InvalidTree,
                "the export has a different number of meshes and planned solids",
            ));
        }
        let print = self.options.placement == Placement::Print;
        let tolerance_mm = self.options.tolerance_mm;
        let mut boxes = Vec::with_capacity(meshes.len());
        for (solid, mesh) in self.solids.iter_mut().zip(meshes.iter_mut()) {
            let named = |e: SolidError| match (e.component.is_some(), solid.component_ids.first()) {
                (false, Some(id)) => e.for_component(id.clone()),
                _ => e,
            };
            let shells = shell_count(&mesh.positions, &mesh.triangles).map_err(named)?;
            let pieces = mesh_pieces(&mesh.positions, &mesh.triangles).map_err(named)?;
            let mut each: Vec<u32> = pieces.iter().map(|p| p.shells).collect();
            each.sort_unstable();
            if each.len() != mesh.parts as usize || each.iter().sum::<u32>() != shells {
                return Err(named(SolidError::new(
                    SolidErrorKind::CheckFailed,
                    "the solid's shells could not be shared out among its pieces",
                )));
            }
            let planned = bounds(&solid.tree, &solid.place).ok_or_else(|| {
                named(SolidError::new(
                    SolidErrorKind::InvalidTree,
                    "the solid has no bounds to place on the bed",
                ))
            })?;
            solid.expect = Topology {
                solids: mesh.parts,
                shells,
            };
            solid.shells_per_solid = each;
            solid.pieces_off_bed = 0;
            let floor = flat_floor(&mesh.positions, &mesh.triangles, mesh.bbox.min[2]);
            let mut real = real_bounds(&planned, &mesh.bbox, tolerance_mm, floor);
            if print {
                let shift = rest_shift(&planned, &real);
                if shift != [0.0; 3] {
                    solid.place = compose(&translation(shift), &solid.place);
                    for v in solid.place.iter_mut().flatten() {
                        *v += 0.0;
                    }
                    let by = |p: [f64; 3]| [0, 1, 2].map(|a| p[a] + shift[a]);
                    for p in &mut mesh.positions {
                        *p = by(*p);
                    }
                    mesh.bbox = Bbox {
                        min: by(mesh.bbox.min),
                        max: by(mesh.bbox.max),
                    };
                    real = Bbox {
                        min: by(real.min),
                        max: by(real.max),
                    };
                }
                let off = |p: &MeshPiece| p.min_z + shift[2] > ON_BED_MM;
                solid.pieces_off_bed =
                    u32::try_from(pieces.iter().filter(|p| off(p)).count()).unwrap_or(u32::MAX);
            }
            boxes.push(real);
        }
        if print {
            for file in &mut self.files {
                if file.solids.len() > 1 {
                    let held: Vec<Bbox> = file
                        .solids
                        .iter()
                        .filter_map(|&k| boxes.get(k).copied())
                        .collect();
                    file.offsets_mm = bed_offsets(&held)?;
                }
            }
        }
        Ok(())
    }
}

/// One connected solid of an evaluated mesh: what [`mesh_pieces`] finds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshPiece {
    /// Closed shells that bound it: its outside, plus one per sealed
    /// cavity inside its material.
    pub shells: u32,
    /// Its lowest `z`, millimetres.
    pub min_z: f64,
}

/// The connected solids of a closed mesh (finding C10), one entry per
/// outer shell in the order of each one's first triangle, with the sealed
/// cavities each one holds.
///
/// Shells are joined as [`crate::mesh::check::shell_count`] joins them: two
/// triangles are in one shell when one has an edge and the other the same
/// edge reversed. A shell whose signed volume is positive bounds a solid
/// from outside; any other is a cavity, and belongs to the smallest outer
/// shell around it: the one of least volume whose winding number at a
/// corner of the cavity is one. Winding numbers are sums of the solid
/// angles of the triangles (Van Oosterom and Strackee), so a piece that sits
/// in another's bore (two rings a cut separates) is not inside it.
///
/// Errors: an index out of range, an edge with no reversed twin, or a
/// cavity no outer shell holds; the check of [`crate::mesh::evaluate`] has
/// already passed every mesh this is asked about, so they do not happen.
/// cite: n/a connected components and winding numbers of a closed mesh, no physics
pub fn mesh_pieces(
    positions: &[[f64; 3]],
    triangles: &[[u32; 3]],
) -> Result<Vec<MeshPiece>, SolidError> {
    let failed = |m: &str| SolidError::new(SolidErrorKind::CheckFailed, m.to_string());
    let corner = |i: u32| positions.get(i as usize).copied();
    let n = triangles.len();
    if triangles.iter().flatten().any(|&i| corner(i).is_none()) {
        return Err(failed("a triangle names a vertex the mesh does not have"));
    }
    // Directed edges, sorted, so a twin is found by search.
    let mut edges: Vec<(u64, usize)> = Vec::with_capacity(n * 3);
    for (t, [a, b, c]) in triangles.iter().enumerate() {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            edges.push(((u64::from(*from) << 32) | u64::from(*to), t));
        }
    }
    edges.sort_unstable();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for &(key, t) in &edges {
        let twin = key.rotate_left(32);
        let at = edges.partition_point(|(k, _)| *k < twin);
        let Some(&(k, other)) = edges.get(at) else {
            return Err(failed(
                "the mesh is not closed: an edge has no opposite edge",
            ));
        };
        if k != twin {
            return Err(failed(
                "the mesh is not closed: an edge has no opposite edge",
            ));
        }
        let (a, b) = (root(&mut parent, t), root(&mut parent, other));
        if a != b {
            parent[a.max(b)] = a.min(b);
        }
    }
    // Shells in the order of their first triangle.
    struct Shell {
        triangles: Vec<usize>,
        six_volume: f64,
        min: [f64; 3],
        max: [f64; 3],
    }
    let mut slot = vec![usize::MAX; n];
    let mut shells: Vec<Shell> = Vec::new();
    for (t, tri) in triangles.iter().enumerate() {
        let r = root(&mut parent, t);
        let [a, b, c] = tri.map(|i| corner(i).unwrap_or_default());
        if slot[r] == usize::MAX {
            slot[r] = shells.len();
            shells.push(Shell {
                triangles: Vec::new(),
                six_volume: 0.0,
                min: a,
                max: a,
            });
        }
        let s = &mut shells[slot[r]];
        s.triangles.push(t);
        for p in [a, b, c] {
            for (k, v) in p.iter().enumerate() {
                s.min[k] = s.min[k].min(*v);
                s.max[k] = s.max[k].max(*v);
            }
        }
    }
    // Each volume is measured from the shell's own first corner, so a small
    // shell far from the origin keeps its sign.
    for s in &mut shells {
        let o = triangles[s.triangles[0]].map(|i| corner(i).unwrap_or_default())[0];
        let rel = |p: [f64; 3]| [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
        s.six_volume = s
            .triangles
            .iter()
            .map(|&t| {
                let [a, b, c] = triangles[t].map(|i| rel(corner(i).unwrap_or_default()));
                triple(a, b, c)
            })
            .sum();
    }
    let outer: Vec<usize> = (0..shells.len())
        .filter(|&k| shells[k].six_volume > 0.0)
        .collect();
    let mut pieces: Vec<MeshPiece> = outer
        .iter()
        .map(|&k| MeshPiece {
            shells: 1,
            min_z: shells[k].min[2],
        })
        .collect();
    for cavity in (0..shells.len()).filter(|&k| shells[k].six_volume <= 0.0) {
        let p = corner(triangles[shells[cavity].triangles[0]][0]).unwrap_or_default();
        let holds = |k: usize| {
            let s = &shells[k];
            if (0..3).any(|a| p[a] < s.min[a] || p[a] > s.max[a]) {
                return false;
            }
            let mut omega = 0.0;
            for &t in &s.triangles {
                let [a, b, c] = triangles[t].map(|i| {
                    let q = corner(i).unwrap_or_default();
                    [q[0] - p[0], q[1] - p[1], q[2] - p[2]]
                });
                let (la, lb, lc) = (len(a), len(b), len(c));
                let den = la * lb * lc + dot(a, b) * lc + dot(a, c) * lb + dot(b, c) * la;
                omega += 2.0 * rw_geom::det::atan2(triple(a, b, c), den);
            }
            (omega / (4.0 * std::f64::consts::PI)).abs() > 0.5
        };
        let owner = (0..outer.len())
            .filter(|&j| holds(outer[j]))
            .min_by(|&x, &y| {
                shells[outer[x]]
                    .six_volume
                    .total_cmp(&shells[outer[y]].six_volume)
            });
        let Some(j) = owner else {
            return Err(failed("a shell is inside out and no solid encloses it"));
        };
        pieces[j].shells += 1;
    }
    Ok(pieces)
}

fn triple(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn len(a: [f64; 3]) -> f64 {
    rw_geom::det::sqrt(dot(a, a))
}

/// The first selected id.
fn first_id(selected: &[&EvalComponent]) -> String {
    selected.first().map(|c| c.id.clone()).unwrap_or_default()
}

/// The components `ids` name, in that order, an id listed twice taken once.
/// Errors: an id the model does not have; a cut; a kind with no solid.
fn selection<'a>(
    model: &'a EvaluatedModel,
    ids: &[String],
) -> Result<Vec<&'a EvalComponent>, SolidError> {
    let mut selected: Vec<&EvalComponent> = Vec::with_capacity(ids.len());
    for id in ids {
        if selected.iter().any(|c| c.id == *id) {
            continue;
        }
        let Some(component) = model.components.iter().find(|c| c.id == *id) else {
            return Err(SolidError::new(
                SolidErrorKind::UnknownComponent,
                "the model has no component with this id",
            )
            .for_component(id.clone()));
        };
        let kind = component.shape.component_type();
        if component.cut {
            return Err(SolidError::new(
                SolidErrorKind::NotExportable,
                "a cut is removed from its parent and is not exported as a part",
            )
            .for_component(id.clone()));
        }
        if !exportable(kind) {
            return Err(
                SolidError::new(SolidErrorKind::NotExportable, no_solid(&component.shape))
                    .for_component(id.clone()),
            );
        }
        selected.push(component);
    }
    Ok(selected)
}

/// The selection with the children of each selected component after it
/// (R2.2), and the children left out with a reason each. A component
/// already in the list is not taken again, so a child also named by id
/// keeps its first place. A child of a kind with no solid, or whose solid has
/// no volume, is skipped; any other producer error is the plan's error.
fn with_children<'a>(
    ctx: &ProduceCtx<'a>,
    selected: &[&'a EvalComponent],
) -> Result<(Vec<&'a EvalComponent>, Vec<Skipped>), SolidError> {
    let mut out: Vec<&'a EvalComponent> = Vec::with_capacity(selected.len());
    let mut skipped: Vec<Skipped> = Vec::new();
    for &parent in selected {
        if !out.iter().any(|c| c.id == parent.id) {
            out.push(parent);
        }
        for child in children_of(ctx.model, parent) {
            let known =
                out.iter().any(|c| c.id == child.id) || skipped.iter().any(|s| s.id == child.id);
            if known {
                continue;
            }
            let kind = child.shape.component_type();
            if !exportable(kind) {
                skipped.push(Skipped {
                    id: child.id.clone(),
                    reason: no_solid_reason(&child.shape),
                });
                continue;
            }
            match produce(ctx, child) {
                Ok(_) => out.push(child),
                Err(e) if e.kind == SolidErrorKind::NotExportable && !e.in_cut() => {
                    skipped.push(Skipped {
                        id: child.id.clone(),
                        reason: sentence(&e.message),
                    })
                }
                Err(e) => return Err(e),
            }
        }
    }
    Ok((out, skipped))
}

/// The parts mounted on and inside `parent` (R2.2): every component whose
/// chain of parents reaches `parent` through surface and inner links only,
/// so never the next section of the axial chain, and never through a cut
/// (a cut is in its parent already, and what hangs from it with it). In
/// station order, fore first, a tie kept in model order (deviation 6: the
/// kit's `body` gives `lug`, `bulkhead`, `coupler`, `fins`, `fins_airfoil`,
/// `mount`, `ring_fwd`, `button`, `ring_aft`, with its parachute `chute`
/// among them at its station; the cut `vents` is not there). Kinds with no
/// solid are in the list; the caller decides what to do with them.
/// cite: n/a walk of the component tree, no physics
#[must_use]
pub fn children_of<'a>(
    model: &'a EvaluatedModel,
    parent: &EvalComponent,
) -> Vec<&'a EvalComponent> {
    let find = |id: &str| model.components.iter().find(|c| c.id == id);
    let under = |c: &EvalComponent| -> bool {
        let mut at = c;
        // A parent chain longer than the model has components is a loop.
        for _ in 0..model.components.len() {
            if at.cut || at.containment == AnchorKind::Axial {
                return false;
            }
            match at.parent.as_deref() {
                Some(p) if p == parent.id => return true,
                Some(p) => match find(p) {
                    Some(up) => at = up,
                    None => return false,
                },
                None => return false,
            }
        }
        false
    };
    let mut found: Vec<&EvalComponent> = model
        .components
        .iter()
        .filter(|c| c.id != parent.id && under(c))
        .collect();
    // Stations on the 1e-6 mm grid, so last-bit noise in the model never
    // reorders two parts the model puts at one station.
    found.sort_by(|a, b| snap_mm(mm(a.x_fore)).total_cmp(&snap_mm(mm(b.x_fore))));
    found
}

/// A producer's message as one sentence: a capital first letter and a full
/// stop.
/// [`no_solid`] for a list a person reads: the kind's name in plain words.
fn no_solid_reason(shape: &EvalShape) -> String {
    let text = no_solid(shape);
    sentence(&match shape {
        // It holds an id, which keeps its spelling.
        EvalShape::Part(_) => text,
        _ => text.replace('_', " "),
    })
}

fn sentence(message: &str) -> String {
    let mut chars = message.chars();
    let mut out: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

/// The solids of one component exported on its own, each with its largest
/// radius about the body axis when it is coaxial: one solid per separate
/// body of the component's first instance, or of every instance with
/// `instances = all`, with cuts and tab slots applied.
fn component_solids(
    ctx: &ProduceCtx<'_>,
    component: &EvalComponent,
    options: &ExportOptions,
    format: PartFormat,
) -> Result<Vec<(PlannedSolid, Option<f64>)>, SolidError> {
    let id = &component.id;
    let named = |e: SolidError| {
        if e.component.is_some() {
            e
        } else {
            e.for_component(id.clone())
        }
    };
    let kind = component.shape.component_type();
    let part = produce(ctx, component)?;
    // The flat outline is what DXF and SVG write, so there it must exist;
    // for a mesh or STEP it only feeds a preview and may be missing. Each
    // solid's is read from that solid's own tree, so an instance's outline
    // holds the cuts its solid holds (C2).
    let flat_of = |tree: &Node| -> Result<Option<Outline>, SolidError> {
        if !is_flat(kind) {
            Ok(None)
        } else if format.is_outline() {
            outline(ctx, component, tree).map(Some).map_err(named)
        } else {
            Ok(outline(ctx, component, tree).ok())
        }
    };

    let instances = match options.instances {
        Instances::One => 1,
        Instances::All => part.instances.len(),
    };
    let several_instances = instances > 1;
    let several_bodies = part.bodies.len() > 1;
    // A part that rests as built (a fin, a rail button) is printed as the
    // producer made it, in its part frame.
    let as_built = options.placement == Placement::Print && part.rest == Rest::AsBuilt;
    // The radius a solid's count is taken from (R3.2): the largest about
    // the body axis of the part and of every operand in its tree, a cutter
    // larger than the part included (C8), or about its own axis when it is
    // a lone revolve off the body's.
    let radius_of = |tree: &Node| match (part.coaxial_radius_mm, body_axis_radius_mm(tree)) {
        (Some(own), Some(tree)) => Some(own.max(tree)),
        (own, tree) => own.or(tree),
    };
    let mut solids = Vec::with_capacity(instances * part.bodies.len());
    for i in 0..instances {
        for (k, expect) in part.expect.iter().enumerate() {
            let mut name = id.clone();
            if several_instances {
                name.push_str(&format!("-{}", i + 1));
            }
            if several_bodies {
                name.push_str(&format!("-part{}", k + 1));
            }
            // Cuts and slots are placed in the body frame, so they are made
            // on the body at this instance whatever the placement.
            let Some(in_body) = part.body_at(k, i) else {
                return Err(named(no_body()));
            };
            let (tree, cuts) = apply_cuts(ctx, component, in_body.clone()).map_err(named)?;
            let (tree, tab_slots) = if options.tab_slots {
                apply_tab_slots(ctx, component, tree, options.slot_clearance_mm, &[])
                    .map_err(named)?
            } else {
                (tree, 0)
            };
            let flat = flat_of(&tree)?;
            let tree = if as_built {
                let (Some(flat_part), Some(m)) = (part.bodies.get(k), part.instances.get(i)) else {
                    return Err(named(no_body()));
                };
                if cuts == 0 && tab_slots == 0 {
                    flat_part.clone()
                } else {
                    into_part_frame(tree, &in_body, flat_part, &rigid_inverse(m)).map_err(named)?
                }
            } else {
                tree
            };
            let place = match options.placement {
                Placement::Design => IDENTITY,
                Placement::Print => print_place_tree(part.rest, &tree).map_err(named)?,
            };
            let radius = radius_of(&tree);
            let segments = radius.map_or(MIN_CIRCLE_SEGMENTS, |r| {
                circle_segments(r, options.tolerance_mm)
            });
            solids.push((
                PlannedSolid {
                    name,
                    component_ids: vec![id.clone()],
                    instance: several_instances.then(|| u32::try_from(i + 1).unwrap_or(u32::MAX)),
                    tree,
                    place,
                    segments,
                    cuts,
                    tab_slots,
                    outline: flat,
                    expect: *expect,
                    shells_per_solid: Vec::new(),
                    pieces_off_bed: 0,
                    constructions: Vec::new(),
                    evaluated: None,
                },
                part.coaxial_radius_mm.and(radius),
            ));
        }
    }
    Ok(solids)
}

/// `tree`, which the cut and slot hooks built on `in_body` (one body at one
/// instance, in the body frame), rebuilt on `flat`, the same body in its
/// part frame: `in_body` is replaced by `flat`, and every cutter the hooks
/// added is moved by `to_part`, the inverse of the instance transform. The
/// hooks keep the body they were given as the untouched base of each
/// difference they add, which is what makes this exact.
fn into_part_frame(
    tree: Node,
    in_body: &Node,
    flat: &Node,
    to_part: &Mat34,
) -> Result<Node, SolidError> {
    if tree == *in_body {
        return Ok(flat.clone());
    }
    let Node { id, source, op } = tree;
    match op {
        Op::Difference { base, cutters } => Ok(Node {
            id,
            source,
            op: Op::Difference {
                base: Box::new(into_part_frame(*base, in_body, flat, to_part)?),
                cutters: cutters.into_iter().map(|c| c.moved(*to_part)).collect(),
            },
        }),
        _ => Err(SolidError::new(
            SolidErrorKind::InvalidTree,
            "a cut or a slot is not a difference on the part it was made on",
        )
        .at_node(id)),
    }
}

/// The inverse of a rigid transform: the rotation transposed, and the
/// shift turned back by it and negated.
fn rigid_inverse(m: &Mat34) -> Mat34 {
    let mut out = IDENTITY;
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = m[c][r] + 0.0;
        }
        out[r][3] = -(0..3).map(|c| m[c][r] * m[c][3]).sum::<f64>() + 0.0;
    }
    out
}

/// The one solid of a merged selection (R2.3), with its largest radius about
/// the body axis when a member is coaxial.
fn merged_solid(
    ctx: &ProduceCtx<'_>,
    ids: &[String],
    options: &ExportOptions,
) -> Result<(PlannedSolid, Option<f64>), SolidError> {
    let merged = merge(ctx, ids, options.tab_slots, options.slot_clearance_mm)?;
    let place = merged.place(options.placement).map_err(|e| {
        match (e.component.is_some(), merged.component_ids.first()) {
            (false, Some(first)) => e.for_component(first.clone()),
            _ => e,
        }
    })?;
    // Every operand about the body axis counts, cutters included (C8).
    let axis = body_axis_radius_mm(&merged.tree);
    let radius = merged
        .coaxial_radius_mm
        .map(|r| axis.map_or(r, |a| r.max(a)));
    let segments = radius.or(axis).map_or(MIN_CIRCLE_SEGMENTS, |r| {
        circle_segments(r, options.tolerance_mm)
    });
    // The construction the mesh formats use, judged as the export will
    // evaluate it: placed, at the export's tolerance and segment count.
    let opts = MeshOptions {
        tolerance_mm: options.tolerance_mm,
        segments,
    };
    let (chosen, mesh) = crate::fuse::mesh_choice_evaluated(&merged.constructions, &place, &opts);
    let tree = merged
        .constructions
        .get(chosen)
        .cloned()
        .unwrap_or(merged.tree);
    Ok((
        PlannedSolid {
            name: merged.name,
            component_ids: merged.component_ids,
            instance: None,
            tree,
            place,
            segments,
            cuts: merged.cuts,
            tab_slots: merged.tab_slots,
            outline: None,
            expect: merged.expect,
            shells_per_solid: Vec::new(),
            pieces_off_bed: 0,
            constructions: merged.constructions,
            evaluated: mesh.map(|m| (opts, place, m)),
        },
        radius,
    ))
}

/// Whether each format of [`PartFormat::ALL`] can be written for parts of
/// these kinds by a build with these capabilities: DXF and SVG need every
/// part to be flat, STEP needs its backend.
/// cite: n/a format capability table, no physics
#[must_use]
pub fn format_availability(kinds: &[ComponentType], caps: BuildCaps) -> Vec<FormatAvailability> {
    let all_flat = !kinds.is_empty() && kinds.iter().all(|k| is_flat(*k));
    PartFormat::ALL
        .iter()
        .map(|&format| {
            let reason = match format {
                PartFormat::Step if !caps.step => Some(REASON_NO_STEP),
                PartFormat::Dxf | PartFormat::Svg if !all_flat => Some(REASON_NOT_FLAT),
                _ => None,
            };
            FormatAvailability {
                format,
                writable: reason.is_none(),
                reason: reason.map(str::to_string),
            }
        })
        .collect()
}

/// The options of `request` in millimetres with every default filled in, or
/// the error of the first one out of range.
fn filled_options(request: &PartRequest) -> Result<ExportOptions, SolidError> {
    let out_of_range = |message: String| SolidError::new(SolidErrorKind::InvalidRequest, message);
    let tolerance_mm = match request.tolerance {
        None => DEFAULT_TOLERANCE_MM,
        Some(t) => {
            let t = mm(t);
            if !(MIN_TOLERANCE_MM..=MAX_TOLERANCE_MM).contains(&t) {
                return Err(out_of_range(format!(
                    "the tolerance must be from {MIN_TOLERANCE_MM} mm to {MAX_TOLERANCE_MM} mm, not {t} mm"
                )));
            }
            t
        }
    };
    let slot_clearance_mm = match request.slot_clearance {
        None => 0.0,
        Some(c) => {
            let c = mm(c);
            if !(0.0..=MAX_SLOT_CLEARANCE_MM).contains(&c) {
                return Err(out_of_range(format!(
                    "the slot clearance must be from 0 mm to {MAX_SLOT_CLEARANCE_MM} mm, not {c} mm"
                )));
            }
            c
        }
    };
    let min_wall_mm = match request.min_wall {
        None => DEFAULT_MIN_WALL_MM,
        Some(w) => {
            let w = mm(w);
            if !(w.is_finite() && w >= 0.0) {
                return Err(out_of_range(format!(
                    "the minimum wall cannot be negative, not {w} mm"
                )));
            }
            w
        }
    };
    let bed_mm = match request.bed {
        None => DEFAULT_BED_MM,
        Some(bed) => {
            let bed = bed.map(mm);
            if !bed.iter().all(|v| v.is_finite() && *v > 0.0) {
                return Err(out_of_range(format!(
                    "every side of the bed must be more than 0 mm, not {} x {} x {} mm",
                    bed[0], bed[1], bed[2]
                )));
            }
            bed
        }
    };
    Ok(ExportOptions {
        placement: request.placement.unwrap_or_default(),
        tolerance_mm,
        tab_slots: request.tab_slots.unwrap_or(true),
        slot_clearance_mm,
        // A merge holds every instance of every member (R2.4), whatever was
        // asked, and its options say so.
        instances: if request.merge {
            Instances::All
        } else {
            request.instances
        },
        merge: request.merge,
        include_children: request.include_children,
        min_wall_mm,
        bed_mm,
    })
}

fn no_body() -> SolidError {
    SolidError::new(
        SolidErrorKind::InvalidTree,
        "the part has no body or no instance to export",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Contour2, quarter_turns_y};

    #[test]
    fn plan_format_names_match_the_contract() {
        let names: Vec<&str> = PartFormat::ALL.iter().map(|f| f.ext()).collect();
        assert_eq!(names, ["stl", "3mf", "step", "dxf", "svg"]);
        for f in PartFormat::ALL {
            let json = serde_json::to_string(&f).unwrap();
            assert_eq!(json, format!("\"{}\"", f.ext()));
            assert_eq!(serde_json::from_str::<PartFormat>(&json).unwrap(), f);
        }
        assert!(PartFormat::ThreeMf.holds_several_solids());
        assert!(!PartFormat::Stl.holds_several_solids());
        assert!(!PartFormat::Step.holds_several_solids());
        assert!(PartFormat::Dxf.is_outline() && PartFormat::Svg.is_outline());
        assert!(!PartFormat::ThreeMf.is_outline());
    }

    #[test]
    fn plan_defaults_match_the_spec() {
        let r = PartRequest::default();
        assert!(r.components.is_empty());
        assert_eq!(r.format, PartFormat::Stl);
        assert!(!r.include_children && !r.merge);
        assert_eq!(r.instances, Instances::One);
        assert_eq!(r.placement, None);
        assert_eq!(r.tab_slots, None);
        let o = ExportOptions::default();
        assert_eq!(o.placement, Placement::Print);
        assert_eq!(o.tolerance_mm, 0.01);
        assert!(o.tab_slots);
        assert_eq!(o.slot_clearance_mm, 0.0);
        assert_eq!(o.min_wall_mm, 0.8);
        assert_eq!(o.bed_mm, [256.0, 256.0, 256.0]);
        assert!(!BuildCaps::default().step);
        assert_eq!(Topology::SIMPLE.solids, 1);
        assert_eq!(Topology::SIMPLE.shells, 1);
    }

    #[test]
    fn plan_format_availability_follows_flatness_and_the_build() {
        use ComponentType as T;
        let writable = |kinds: &[T], step: bool| -> Vec<bool> {
            format_availability(kinds, BuildCaps { step })
                .iter()
                .map(|f| f.writable)
                .collect()
        };
        assert_eq!(
            writable(&[T::CenteringRing], false),
            [true, true, false, true, true]
        );
        assert_eq!(
            writable(&[T::BodyTube], true),
            [true, true, true, false, false]
        );
        // One part that is not flat is enough to rule the outlines out.
        assert_eq!(
            writable(&[T::TrapezoidalFinSet, T::BodyTube], true),
            [true, true, true, false, false]
        );
        assert_eq!(writable(&[], true), [true, true, true, false, false]);
        let all = format_availability(&[T::BodyTube], BuildCaps::default());
        assert_eq!(
            all.iter().map(|f| f.format).collect::<Vec<_>>(),
            PartFormat::ALL
        );
        assert_eq!(all[0].reason, None);
        assert_eq!(all[2].reason.as_deref(), Some(REASON_NO_STEP));
        assert_eq!(all[3].reason.as_deref(), Some(REASON_NOT_FLAT));
        let json = serde_json::to_string(&all[1]).unwrap();
        assert_eq!(json, r#"{"format":"3mf","writable":true}"#);
    }

    #[test]
    fn plan_filled_options_take_metres_and_give_millimetres() {
        let o = filled_options(&PartRequest::default()).unwrap();
        assert_eq!(o, ExportOptions::default());
        let o = filled_options(&PartRequest {
            placement: Some(Placement::Design),
            tolerance: Some(2.0e-5),
            tab_slots: Some(false),
            slot_clearance: Some(1.5e-4),
            min_wall: Some(0.0),
            bed: Some([0.18, 0.18, 0.18]),
            ..PartRequest::default()
        })
        .unwrap();
        assert_eq!(o.placement, Placement::Design);
        assert_eq!(o.tolerance_mm, 0.02);
        assert!(!o.tab_slots);
        assert_eq!(o.slot_clearance_mm, 0.15);
        assert_eq!(o.min_wall_mm, 0.0);
        assert_eq!(o.bed_mm, [180.0, 180.0, 180.0]);
        let e = filled_options(&PartRequest {
            tolerance: Some(2.0e-3),
            ..PartRequest::default()
        })
        .unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest);
        assert_eq!(
            e.message,
            "the tolerance must be from 0.001 mm to 1 mm, not 2 mm"
        );
    }

    #[test]
    fn plan_placed_wraps_the_tree_in_its_placement() {
        let tree = Node::new(
            "ring",
            Some("ring_fwd"),
            Op::Revolve {
                profile: Contour2::Circle {
                    center: [0.0, 30.0],
                    r: 2.0,
                },
            },
        );
        let solid = PlannedSolid {
            name: "ring_fwd".into(),
            component_ids: vec!["ring_fwd".into()],
            instance: None,
            tree: tree.clone(),
            place: quarter_turns_y(1),
            segments: 156,
            cuts: 0,
            tab_slots: 0,
            outline: None,
            expect: Topology::SIMPLE,
            shells_per_solid: Vec::new(),
            pieces_off_bed: 0,
            constructions: Vec::new(),
            evaluated: None,
        };
        assert_eq!(solid.placed(), tree.clone().moved(quarter_turns_y(1)));
        let json = serde_json::to_string(&solid).unwrap();
        assert!(!json.contains("instance") && !json.contains("outline"));
        assert!(!json.contains("shells_per_solid") && !json.contains("pieces_off_bed"));
        assert_eq!(serde_json::from_str::<PlannedSolid>(&json).unwrap(), solid);
        let design = PlannedSolid {
            place: IDENTITY,
            ..solid
        };
        assert_eq!(design.placed().id, "ring/placed");
    }
}
