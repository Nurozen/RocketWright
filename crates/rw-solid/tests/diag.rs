//! Export warnings (`rw_solid::diag::export_warnings`) of settled plans of
//! the printable kit (`fixtures/printable-kit`) and variants of it: what
//! the loose-parts warning (`RW-W302`) says about pieces that keep their
//! design places, and the row of a 3MF file that is longer than the bed
//! (`RW-W306`).

use rw_model::{
    Diagnostic, EvalOptions, EvaluatedModel, SourceSet, eval, parse_source_with_warnings,
};
use rw_solid::diag::{SolidFacts, W_BED_ROW, W_LOOSE_PARTS, export_warnings};
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::{BuildCaps, ExportPlan, PartFormat, PartRequest, Placement, plan};

const KIT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/printable-kit/rocket.rw.toml"
));

fn model_of(text: &str) -> EvaluatedModel {
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("kit source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    let model = eval(&set, &EvalOptions::default());
    assert!(
        model
            .diagnostics
            .iter()
            .all(|d| !d.code.starts_with("RW-E")),
        "{:#?}",
        model.diagnostics
    );
    model
}

/// The kit with its vents replaced by `cuts`.
fn kit_vents(cuts: &str) -> EvaluatedModel {
    let vents = &KIT[KIT.find("[c.vents]").unwrap()..KIT.find("[c.boattail]").unwrap()];
    model_of(&KIT.replacen(vents, &format!("{cuts}\n"), 1))
}

/// The coaxial groove of finding C9: the forward ring falls into two rings.
const GROOVE: &str = "[c.groove]\ntype = \"centering_ring\"\n\
    attach = { to = \"ring_fwd.fore\", at = \"fore\" }\ncut = true\n\
    length = \"6 mm\"\nod = \"70 mm\"\nid = \"60 mm\"\n";

/// A 2 mm disc right through the body tube, 10 mm into the coupler.
const SPLIT_BODY: &str = "[c.split]\ntype = \"bulkhead\"\ncut = true\nod = \"200 mm\"\n\
    length = \"2 mm\"\nattach = { to = \"coupler.fore\", at = \"fore\", offset = \"10 mm\" }\n";

fn request(ids: &[&str], format: PartFormat) -> PartRequest {
    PartRequest {
        components: ids.iter().map(|s| (*s).to_string()).collect(),
        format,
        ..PartRequest::default()
    }
}

/// Plan, evaluate, settle, and the warnings, as the session finds them.
fn warnings(model: &EvaluatedModel, request: &PartRequest) -> Vec<Diagnostic> {
    let mut p: ExportPlan =
        plan(model, request, BuildCaps::default()).unwrap_or_else(|e| panic!("{e}"));
    let mut meshes: Vec<MeshSolid> = p
        .solids
        .iter()
        .map(|s| {
            let opts = MeshOptions {
                tolerance_mm: p.options.tolerance_mm,
                segments: s.segments,
            };
            evaluate(&s.placed(), &opts).unwrap_or_else(|e| panic!("{}: {e}", s.name))
        })
        .collect();
    p.settle(&mut meshes).unwrap_or_else(|e| panic!("{e}"));
    let facts: Vec<SolidFacts> = p
        .solids
        .iter()
        .zip(&meshes)
        .map(|(s, m)| SolidFacts {
            size_mm: m.bbox.size(),
            parts: m.parts,
            shells: s.expect.shells,
        })
        .collect();
    export_warnings(model, &p, &facts, request.format).diagnostics
}

fn with<'a>(diags: &'a [Diagnostic], code: &str) -> Vec<&'a Diagnostic> {
    diags.iter().filter(|d| d.code == code).collect()
}

const HANGS: &str = "keep their places in the design";

/// A part a cut splits along its axis, in print placement: the upper piece
/// keeps its place 2 mm above the lower one, and RW-W302 says so, in every
/// mesh format.
#[test]
fn loose_pieces_above_the_bed_are_named_in_the_warning() {
    let model = model_of(&format!("{KIT}\n{SPLIT_BODY}"));
    for format in [PartFormat::Stl, PartFormat::ThreeMf] {
        let d = warnings(&model, &request(&["body"], format));
        let loose = with(&d, W_LOOSE_PARTS);
        assert_eq!(loose.len(), 1, "{d:#?}");
        let m = &loose[0].message;
        assert!(m.contains("2 separate pieces"), "{m}");
        assert!(
            m.contains(HANGS) && m.contains("1 of them hangs above the bed"),
            "{m}"
        );
        assert!(m.contains("written together in one file"), "{m}");
        // The pieces of one part are not parts of their own: no option
        // writes them apart, so the hint offers supports only.
        let hint = loose[0].hint.as_deref().unwrap();
        assert!(hint.contains("supports"), "{hint}");
        assert!(!hint.contains("separate parts"), "{hint}");
    }
    // In design placement there is no bed to speak of.
    let mut r = request(&["body"], PartFormat::Stl);
    r.placement = Some(Placement::Design);
    let d = warnings(&model, &r);
    let loose = with(&d, W_LOOSE_PARTS);
    assert_eq!(loose.len(), 1);
    assert!(!loose[0].message.contains(HANGS), "{}", loose[0].message);
}

/// Pieces that all stand on the bed (two rings side by side) are loose but
/// do not hang; drawn flat, they are one drawing.
#[test]
fn loose_pieces_on_the_bed_and_in_a_drawing_do_not_hang() {
    let model = kit_vents(GROOVE);
    let d = warnings(&model, &request(&["ring_fwd"], PartFormat::Stl));
    let loose = with(&d, W_LOOSE_PARTS);
    assert_eq!(loose.len(), 1, "{d:#?}");
    assert!(!loose[0].message.contains(HANGS), "{}", loose[0].message);
    for format in [PartFormat::Dxf, PartFormat::Svg] {
        let d = warnings(&model, &request(&["ring_fwd"], format));
        let loose = with(&d, W_LOOSE_PARTS);
        assert_eq!(loose.len(), 1, "{format:?}: {d:#?}");
        let m = &loose[0].message;
        assert!(m.contains("drawn together in one drawing"), "{m}");
        assert!(!m.contains(HANGS), "{m}");
    }
}

/// A merge whose members do not touch, stood aft end down: the forward
/// ring keeps its place 88 mm above the aft one.
#[test]
fn a_merge_of_parts_that_do_not_touch_says_which_hang() {
    let model = model_of(KIT);
    let mut r = request(&["ring_fwd", "ring_aft"], PartFormat::Stl);
    r.merge = true;
    let d = warnings(&model, &r);
    let loose = with(&d, W_LOOSE_PARTS);
    assert_eq!(loose.len(), 1, "{d:#?}");
    let m = &loose[0].message;
    assert!(m.contains("do not touch"), "{m}");
    assert!(m.contains("1 of them hangs above the bed"), "{m}");
    // Each member of a merge is a part of its own and can be exported so.
    let hint = loose[0].hint.as_deref().unwrap();
    assert!(hint.contains("separate parts or add supports"), "{hint}");
}

/// R2.5 lays the solids of a 3MF file in one row along +X; a row longer
/// than the bed is RW-W306, naming the bed and the row's length.
#[test]
fn a_row_longer_than_the_bed_is_warned() {
    let model = model_of(KIT);
    // Ø98 body, Ø94 coupler, Ø94 bulkhead: 98 + 94 + 94 + 2 x 10 = 306 mm.
    let ids = ["body", "coupler", "bulkhead"];
    let d = warnings(&model, &request(&ids, PartFormat::ThreeMf));
    let row = with(&d, W_BED_ROW);
    assert_eq!(row.len(), 1, "{d:#?}");
    assert_eq!(
        row[0].message,
        "the 3 solids of body.3mf lie in one row 306 mm long along X, longer than the 256 x 256 x 256 mm bed"
    );
    assert_eq!(row[0].path.as_deref(), Some("/c/body"));
    // No part is too big on its own.
    assert!(with(&d, "RW-W301").is_empty(), "{d:#?}");

    // A bed that holds the row, a row that fits, design placement, and STL
    // (one file per part): no row warning.
    let mut wide = request(&ids, PartFormat::ThreeMf);
    wide.bed = Some([0.31, 0.256, 0.256]);
    assert!(with(&warnings(&model, &wide), W_BED_ROW).is_empty());
    let two = request(&["ring_fwd", "ring_aft"], PartFormat::ThreeMf);
    assert!(with(&warnings(&model, &two), W_BED_ROW).is_empty());
    let mut design = request(&ids, PartFormat::ThreeMf);
    design.placement = Some(Placement::Design);
    assert!(with(&warnings(&model, &design), W_BED_ROW).is_empty());
    assert!(
        with(
            &warnings(&model, &request(&ids, PartFormat::Stl)),
            W_BED_ROW
        )
        .is_empty()
    );
}

#[test]
fn a_merge_split_by_its_parents_own_shoulder_names_the_parent() {
    let model = model_of(
        "[c.tr]\ntype = \"transition\"\nshape = \"conical\"\nlength = \"100 mm\"\n\
         fore_od = \"100 mm\"\naft_od = \"60 mm\"\nthickness = \"2 mm\"\n\
         aft_shoulder = { length = \"50 mm\", od = \"56 mm\", thickness = \"2 mm\" }\n\
         [c.lug]\ntype = \"launch_lug\"\nlength = \"20 mm\"\nod = \"10 mm\"\nid = \"8 mm\"\n\
         attach = { to = \"tr.fore\", at = \"fore\", offset = \"40 mm\" }\n",
    );
    let mut r = request(&["tr", "lug"], PartFormat::Stl);
    r.merge = true;
    let found = warnings(&model, &r);
    let w = found
        .iter()
        .find(|d| d.code == W_LOOSE_PARTS)
        .expect("RW-W302");
    assert!(
        w.message
            .contains("2 separate pieces because `tr` alone is 2 pieces"),
        "{}",
        w.message
    );
    assert!(
        w.hint
            .as_deref()
            .is_some_and(|h| h.starts_with("glue them")),
        "{:?}",
        w.hint
    );
}
