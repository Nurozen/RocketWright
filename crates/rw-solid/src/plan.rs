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
use rw_model::{ComponentType, Diagnostic, EvalComponent, EvaluatedModel};

use crate::error::{SolidError, SolidErrorKind};
use crate::fuse::merge;
use crate::outline::{is_flat, outline};
use crate::place::{Placement, Rest, bed_offsets, print_place_tree};
use crate::produce::{ProduceCtx, apply_cuts, apply_tab_slots, exportable, produce};
use crate::tree::{IDENTITY, Mat34, Node, Op, Region2, bounds, contour_box, mm};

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
    /// [`plan`] refuses: that path stays with the existing exporter.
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
/// B-rep guards and the STEP read-back compare against these counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topology {
    /// Connected solids: 1, except a merge whose parts do not touch, where
    /// the caller fills in the count the mesh evaluation found.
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
    /// instances, `<id>-part<n>` for one of a component's separate bodies,
    /// `<first-id>-merged` for a merge.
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
    /// on the X and Y origin. A 3MF build-item offset is not part of it
    /// ([`PlannedFile::offsets_mm`]).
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Region2>,
    pub expect: Topology,
}

impl PlannedSolid {
    /// The tree moved into the file's frame by [`PlannedSolid::place`]: what
    /// a backend evaluates.
    /// cite: n/a tree wrapper, no physics
    #[must_use]
    pub fn placed(&self) -> Node {
        self.tree.clone().moved(self.place)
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

/// Why DXF and SVG cannot be written for a selection that is not flat.
pub const REASON_NOT_FLAT: &str = "DXF and SVG require flat parts";
/// Why STEP cannot be written by a build without its backend.
pub const REASON_NO_STEP: &str = "This build cannot write STEP";

/// Plans the export of `request` from `model`.
///
/// The selection is the ids of `request.components` in the order given, an
/// id listed twice taken once.
/// - Without `merge`, each component gives its own solid (one per separate
///   body), one instance of it (R2.4), with its cut children subtracted
///   (R1.6) and, unless `tab_slots` is off, a slot for each fin tab that
///   enters it (R1.8).
/// - With `merge`, the whole selection is one solid named
///   `<first-id>-merged` ([`crate::fuse::merge`]): every instance of every
///   component, children extended into parents that are also selected, and
///   no slot for a fin set that is in the merge. Its [`PlannedSolid::expect`]
///   counts one solid until the caller has evaluated it
///   ([`crate::fuse::expect_after`]), and the caller must run
///   [`crate::fuse::check_merged`] on the evaluated mesh.
///
/// Files (R7.2): one per solid, named after it, except 3MF, which holds every
/// solid in one file named after the first id (or the merged solid), the
/// solids set out along +X in `print` placement. Coaxial solids that share a
/// file share the segment count of the largest radius among them (R3.2).
///
/// Errors (R6.3): an unknown component id; a cut, a kind that cannot be
/// exported or a part with no volume; an option out of range; a format that
/// cannot hold the selection; STEP in a build without it (`caps.step`); an
/// empty selection; two solids that would be written under one file name.
///
/// Not built yet, and answered with [`SolidErrorKind::NotImplemented`]:
/// `include_children`, and `instances = all` without `merge`.
///
/// A solid's tree is in the body frame, with one exception: in `print`
/// placement a part that rests as built (a single fin, a rail button) is
/// the producer's own flat part, with no instance transform and so no cant
/// (R1.9).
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
    not_built_yet(request)?;

    let selected = selection(model, &request.components)?;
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

    let ctx = ProduceCtx {
        model,
        tolerance_mm: options.tolerance_mm,
    };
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
        // One file: its coaxial solids share one count (R3.2).
        let largest = coaxial
            .iter()
            .flatten()
            .copied()
            .fold(None, |a: Option<f64>, r| {
                Some(a.map_or(r, |known| known.max(r)))
            });
        if let Some(r) = largest {
            let shared = circle_segments(r, options.tolerance_mm);
            for (solid, own) in solids.iter_mut().zip(&coaxial) {
                if own.is_some() {
                    solid.segments = shared;
                }
            }
        }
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
        skipped: Vec::new(),
        approximated: Vec::new(),
        options,
        formats,
        diagnostics: Vec::new(),
    })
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
            return Err(SolidError::new(
                SolidErrorKind::NotExportable,
                format!("a {} has no solid to export", kind.name()),
            )
            .for_component(id.clone()));
        }
        selected.push(component);
    }
    Ok(selected)
}

/// The solids of one component exported on its own, each with its largest
/// radius about the body axis when it is coaxial: one solid per separate
/// body, of the component's first instance, with cuts and tab slots applied.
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
    // for a mesh or STEP it only feeds a preview and may be missing.
    let flat = if !is_flat(kind) {
        None
    } else if format.is_outline() {
        Some(outline(ctx, component).map_err(named)?)
    } else {
        outline(ctx, component).ok()
    };

    let several = part.bodies.len() > 1;
    let mut solids = Vec::with_capacity(part.bodies.len());
    for (k, expect) in part.expect.iter().enumerate() {
        let name = if several {
            format!("{id}-part{}", k + 1)
        } else {
            id.clone()
        };
        // A part that rests as built (a fin, a rail button) is never a
        // parent, so it has no cuts and no slots; the hooks need the body
        // frame, which this path leaves out.
        let as_built = options.placement == Placement::Print && part.rest == Rest::AsBuilt;
        let (tree, cuts, tab_slots) = if as_built {
            let Some(flat_part) = part.bodies.get(k) else {
                return Err(named(no_body()));
            };
            (flat_part.clone(), 0, 0)
        } else {
            let Some(tree) = part.body_at(k, 0) else {
                return Err(named(no_body()));
            };
            let (tree, cuts) = apply_cuts(ctx, component, tree).map_err(named)?;
            let (tree, tab_slots) = if options.tab_slots {
                apply_tab_slots(ctx, component, tree, options.slot_clearance_mm, &[])
                    .map_err(named)?
            } else {
                (tree, 0)
            };
            (tree, cuts, tab_slots)
        };
        let place = match options.placement {
            Placement::Design => IDENTITY,
            Placement::Print => print_place_tree(part.rest, &tree).map_err(named)?,
        };
        // One count for every solid of the part: that of its largest radius
        // about the body axis, or about its own axis when it is off the
        // body's (R3.2).
        let radius = part.coaxial_radius_mm.or_else(|| own_radius_mm(&tree));
        let segments = radius.map_or(MIN_CIRCLE_SEGMENTS, |r| {
            circle_segments(r, options.tolerance_mm)
        });
        solids.push((
            PlannedSolid {
                name,
                component_ids: vec![id.clone()],
                instance: None,
                tree,
                place,
                segments,
                cuts,
                tab_slots,
                outline: flat.clone(),
                expect: *expect,
            },
            part.coaxial_radius_mm,
        ));
    }
    Ok(solids)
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
    let radius = merged.coaxial_radius_mm;
    let segments = radius.map_or(MIN_CIRCLE_SEGMENTS, |r| {
        circle_segments(r, options.tolerance_mm)
    });
    Ok((
        PlannedSolid {
            name: merged.name,
            component_ids: merged.component_ids,
            instance: None,
            tree: merged.tree,
            place,
            segments,
            cuts: merged.cuts,
            tab_slots: merged.tab_slots,
            outline: None,
            expect: merged.expect,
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
        instances: request.instances,
        merge: request.merge,
        include_children: request.include_children,
        min_wall_mm,
        bed_mm,
    })
}

/// The options the planner does not act on yet, each refused by name so a
/// caller never gets one solid where it asked for several. A merge always
/// takes every instance (R2.4), so `instances = all` is no different there.
fn not_built_yet(request: &PartRequest) -> Result<(), SolidError> {
    let what = if request.include_children {
        "`include_children` is not built yet: pass the id of each part"
    } else if request.instances == Instances::All && !request.merge {
        "`instances = all` is not built yet: one instance is exported"
    } else {
        return Ok(());
    };
    Err(SolidError::new(SolidErrorKind::NotImplemented, what))
}

fn no_body() -> SolidError {
    SolidError::new(
        SolidErrorKind::InvalidTree,
        "the part has no body or no instance to export",
    )
}

/// The largest radius of a tree that is one revolve under transforms alone
/// (a tube off the body axis), also when cuts or slots have been taken out
/// of it: the mesh backend revolves a lone revolve with the file's segment
/// count, and one under a difference with the count of its own radius, so
/// either way this radius gives the count the solid is built with.
fn own_radius_mm(tree: &Node) -> Option<f64> {
    match &tree.op {
        Op::Transform { child, .. } => own_radius_mm(child),
        Op::Difference { base, .. } => own_radius_mm(base),
        Op::Revolve { profile } => Some(contour_box(profile).1[1]),
        _ => None,
    }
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
    fn plan_own_radius_is_that_of_a_lone_revolve() {
        let ring = Node::new(
            "lug",
            Some("lug"),
            Op::Revolve {
                profile: Contour2::Circle {
                    center: [0.0, 4.5],
                    r: 0.5,
                },
            },
        );
        assert_eq!(own_radius_mm(&ring), Some(5.0));
        assert_eq!(
            own_radius_mm(&ring.clone().moved(quarter_turns_y(1))),
            Some(5.0)
        );
        // A cut or a slot leaves the revolve's radius what it was.
        let cut = Node::new(
            "lug/cut",
            Some("lug"),
            Op::Difference {
                base: Box::new(ring.clone().moved(quarter_turns_y(1))),
                cutters: vec![ring.clone()],
            },
        );
        assert_eq!(own_radius_mm(&cut), Some(5.0));
        let union = Node::new("u", None, Op::Union(vec![ring]));
        assert_eq!(own_radius_mm(&union), None);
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
        };
        assert_eq!(solid.placed(), tree.clone().moved(quarter_turns_y(1)));
        let json = serde_json::to_string(&solid).unwrap();
        assert!(!json.contains("instance") && !json.contains("outline"));
        assert_eq!(serde_json::from_str::<PlannedSolid>(&json).unwrap(), solid);
        let design = PlannedSolid {
            place: IDENTITY,
            ..solid
        };
        assert_eq!(design.placed().id, "ring/placed");
    }
}
