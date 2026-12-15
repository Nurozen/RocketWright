//! The export plan: from a model and a request to the solids and files an
//! export will write, before any geometry is evaluated.
//!
//! [`plan`] resolves the selection (ids, children, merge, instances), fills
//! every default, builds one solid tree per output solid, and lays the solids
//! out into files. It evaluates nothing and writes nothing: `rw-project`
//! takes the plan, evaluates each tree with a backend, checks it, and only
//! then writes. A dry run stops after evaluation.

use serde::{Deserialize, Serialize};

use rw_model::{Diagnostic, EvaluatedModel};

use crate::error::SolidError;
use crate::place::Placement;
use crate::tree::{Mat34, Node, Region2};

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
    /// fuse extensions already in it.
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

/// Plans the export of `request` from `model`.
///
/// Errors (R6.3): an unknown component id; a kind that cannot be exported or
/// a part with no volume; an option out of range; a format that cannot hold
/// the selection; STEP in a build without it (`caps.step`); an empty
/// selection.
/// cite: n/a selection and layout of solid trees (producers cite their shapes)
pub fn plan(
    model: &EvaluatedModel,
    request: &PartRequest,
    caps: BuildCaps,
) -> Result<ExportPlan, SolidError> {
    let _ = (model, request, caps);
    Err(SolidError::not_implemented("plan::plan"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Contour2, IDENTITY, Op, quarter_turns_y};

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
