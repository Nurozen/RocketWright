//! The plan after evaluation (`ExportPlan::settle`) on the printable kit
//! (`fixtures/printable-kit`) and variants of it: where a part a cut has
//! changed rests in `print` placement (finding C6), the per-solid shell
//! counts the STEP guard compares with (C10), and how a merge of one set
//! is reported. Every case goes through `plan`, the mesh backend and
//! `settle`, as the session does.

use rw_model::{EvalOptions, EvaluatedModel, SourceSet, eval, parse_source_with_warnings};
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::{BuildCaps, ExportPlan, Instances, PartFormat, PartRequest, Placement, plan};

const KIT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/printable-kit/rocket.rw.toml"
));

/// How far a face that rests on the bed may be from `z = 0`: a micrometre.
const ON_BED_MM: f64 = 1.0e-3;

fn model_of(text: &str) -> EvaluatedModel {
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("kit source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    let model = eval(&set, &EvalOptions::default());
    let errors: Vec<_> = model
        .diagnostics
        .iter()
        .filter(|d| d.code.starts_with("RW-E"))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    model
}

/// The kit with `extra` appended.
fn kit_plus(extra: &str) -> EvaluatedModel {
    model_of(&format!("{KIT}\n{extra}"))
}

/// A cut disc of diameter `od` and `length` millimetres, flush with the
/// `face` (`fore` or `aft`) of `target`.
fn trim(id: &str, target: &str, face: &str, od: f64, length: f64) -> String {
    format!(
        "[c.{id}]\ntype = \"bulkhead\"\nattach = {{ to = \"{target}.{face}\", at = \"{face}\" }}\n\
         cut = true\nlength = \"{length} mm\"\nod = \"{od} mm\"\n"
    )
}

fn request(ids: &[&str], tolerance_mm: f64) -> PartRequest {
    PartRequest {
        components: ids.iter().map(|s| (*s).to_string()).collect(),
        tolerance: Some(tolerance_mm / 1000.0),
        ..PartRequest::default()
    }
}

/// `plan`, every solid evaluated, then `settle`: what every export path
/// writes from.
fn settled(model: &EvaluatedModel, request: &PartRequest) -> (ExportPlan, Vec<MeshSolid>) {
    let mut p = plan(model, request, BuildCaps::default()).unwrap_or_else(|e| panic!("{e}"));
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
    (p, meshes)
}

fn lowest(mesh: &MeshSolid) -> f64 {
    mesh.positions
        .iter()
        .map(|p| p[2])
        .fold(f64::INFINITY, f64::min)
}

/// C6 (X7, A11): a cut that takes off the face a part stands on leaves it
/// on the bed, however shallow the cut and whatever the tolerance: a planar
/// face is exact in the mesh, so it is never mistaken for faceting.
#[test]
fn a_shallow_trim_of_the_face_a_part_stands_on_rests_on_the_bed() {
    for tolerance in [0.001, 0.01, 0.1, 1.0] {
        for depth in [0.002, 0.5, 0.9, 1.5, 3.0] {
            let what = format!("trim {depth} mm at tolerance {tolerance} mm");
            let model = kit_plus(&trim("trim", "bulkhead", "aft", 94.0, depth));
            let (p, meshes) = settled(&model, &request(&["bulkhead"], tolerance));
            let mesh = &meshes[0];
            assert!(lowest(mesh).abs() <= ON_BED_MM, "{what}: {:?}", mesh.bbox);
            assert!(
                mesh.bbox.min[2].abs() <= ON_BED_MM,
                "{what}: {:?}",
                mesh.bbox
            );
            let height = mesh.bbox.max[2] - mesh.bbox.min[2];
            assert!((height - (6.0 - depth)).abs() <= 1.0e-6, "{what}: {height}");
            // The placement carries the shift, so STEP lowers the same.
            let placed = rw_solid::tree::bounds(&p.solids[0].tree, &p.solids[0].place).unwrap();
            assert!(
                (placed.min[2] + depth).abs() <= 1.0e-6,
                "{what}: the planned box starts {depth} mm under the bed: {placed:?}"
            );
        }
    }
}

/// The other end and another kind: a ring trimmed on its aft face stands on
/// what is left; a bulkhead trimmed on its fore face does not move.
#[test]
fn a_trim_of_either_end_leaves_the_part_on_the_bed() {
    let model = kit_plus(&trim("trim", "ring_aft", "aft", 94.0, 0.5));
    let (_, meshes) = settled(&model, &request(&["ring_aft"], 1.0));
    assert!(
        lowest(&meshes[0]).abs() <= ON_BED_MM,
        "{:?}",
        meshes[0].bbox
    );

    let model = kit_plus(&trim("trim", "bulkhead", "fore", 94.0, 0.5));
    let (_, meshes) = settled(&model, &request(&["bulkhead"], 1.0));
    assert_eq!(lowest(&meshes[0]), 0.0, "{:?}", meshes[0].bbox);
    let height = meshes[0].bbox.max[2] - meshes[0].bbox.min[2];
    assert!((height - 5.5).abs() <= 1.0e-6, "{height}");
}

/// A 3MF of several parts: each trimmed part rests on the bed, and the row
/// is laid out again from the settled boxes.
#[test]
fn every_trimmed_solid_of_a_3mf_rests_on_the_bed() {
    let model = kit_plus(&format!(
        "{}\n{}",
        trim("trim", "bulkhead", "aft", 94.0, 0.5),
        trim("trim2", "ring_aft", "aft", 94.0, 0.25)
    ));
    let mut r = request(&["bulkhead", "ring_aft"], 1.0);
    r.format = PartFormat::ThreeMf;
    let (p, meshes) = settled(&model, &r);
    assert_eq!(p.files.len(), 1);
    for m in &meshes {
        assert!(lowest(m).abs() <= ON_BED_MM, "{:?}", m.bbox);
    }
}

/// `design` placement never moves a part.
#[test]
fn design_placement_keeps_a_trimmed_part_where_the_model_has_it() {
    let model = kit_plus(&trim("trim", "bulkhead", "aft", 94.0, 0.5));
    let mut r = request(&["bulkhead"], 1.0);
    r.placement = Some(Placement::Design);
    let (p, meshes) = settled(&model, &r);
    assert_eq!(p.solids[0].place, rw_solid::tree::IDENTITY);
    // The bulkhead runs from 272 to 278 mm; the trim takes 277.5 to 278.
    assert!(
        (meshes[0].bbox.max[0] - 277.5).abs() <= 1.0e-6,
        "{:?}",
        meshes[0].bbox
    );
}

/// The kit with its vents replaced by `cuts` (TOML of one or more cut
/// components, each attached to `ring_fwd`).
fn kit_vents(cuts: &str) -> EvaluatedModel {
    let vents = &KIT[KIT.find("[c.vents]").unwrap()..KIT.find("[c.boattail]").unwrap()];
    model_of(&KIT.replacen(vents, &format!("{cuts}\n"), 1))
}

/// A cut disc (bulkhead) in `ring_fwd`: `od`, `length`, `offset` from the
/// ring's fore face and `radial`, millimetres.
fn ring_hole(id: &str, od: f64, length: f64, offset: f64, radial: f64) -> String {
    format!(
        "[c.{id}]\ntype = \"bulkhead\"\nattach = {{ to = \"ring_fwd.fore\", at = \"fore\", \
         offset = \"{offset} mm\", radial = \"{radial} mm\" }}\ncut = true\n\
         length = \"{length} mm\"\nod = \"{od} mm\"\n"
    )
}

/// The coaxial groove of finding C9: the ring falls into two rings.
const GROOVE: &str = "[c.groove]\ntype = \"centering_ring\"\n\
    attach = { to = \"ring_fwd.fore\", at = \"fore\" }\ncut = true\n\
    length = \"6 mm\"\nod = \"70 mm\"\nid = \"60 mm\"\n";

/// X12: the shells of each connected solid come from the mesh, sorted, and
/// not only their total; a cavity belongs to the piece whose material holds
/// it, even when that piece sits in another's bore.
#[test]
fn settle_counts_the_shells_of_each_solid() {
    let one = |model: &EvaluatedModel, ids: &[&str], merge: bool| {
        let mut r = request(ids, 0.01);
        r.merge = merge;
        let (p, _) = settled(model, &r);
        let s = &p.solids[0];
        (s.expect.solids, s.expect.shells, s.shells_per_solid.clone())
    };
    // The kit's ring: one solid, one shell.
    let kit = kit_vents(&ring_hole("vents", 18.0, 6.0, 0.0, 33.0));
    assert_eq!(one(&kit, &["ring_fwd"], false), (1, 1, vec![1]));
    // Two sealed holes inside the ring: one solid, three shells.
    let sealed = kit_vents(&format!(
        "{}\n{}",
        ring_hole("a", 6.0, 2.0, 2.0, 33.0),
        ring_hole("b", 6.0, 2.0, 2.0, -33.0)
    ));
    assert_eq!(one(&sealed, &["ring_fwd"], false), (1, 3, vec![3]));
    // Split into two rings: two solids, one shell each.
    let split = kit_vents(GROOVE);
    assert_eq!(one(&split, &["ring_fwd"], false), (2, 2, vec![1, 1]));
    // Split, with a sealed hole in the inner ring (radius 19 to 30): the
    // outer ring's box holds the hole too, but its material does not.
    let inner = kit_vents(&format!(
        "{GROOVE}\n{}",
        ring_hole("pocket", 6.0, 2.0, 2.0, 24.0)
    ));
    assert_eq!(one(&inner, &["ring_fwd"], false), (2, 3, vec![1, 2]));
    // And in the outer ring (radius 35 to 47) instead.
    let outer = kit_vents(&format!(
        "{GROOVE}\n{}",
        ring_hole("pocket", 6.0, 2.0, 2.0, 41.0)
    ));
    assert_eq!(one(&outer, &["ring_fwd"], false), (2, 3, vec![1, 2]));
    // One in each: [2, 2]. Shared out by boxes alone, the outer ring's box
    // would take both ([1, 3]).
    let both = kit_vents(&format!(
        "{GROOVE}\n{}\n{}",
        ring_hole("pocket", 6.0, 2.0, 2.0, 24.0),
        ring_hole("pocket2", 6.0, 2.0, 2.0, -41.0)
    ));
    assert_eq!(one(&both, &["ring_fwd"], false), (2, 4, vec![2, 2]));
    // A merge of two parts that do not touch, two cavities in the first
    // and none in the second: [1, 3], never [2, 2].
    assert_eq!(
        one(&sealed, &["ring_fwd", "ring_aft"], true),
        (2, 4, vec![1, 3])
    );
}

/// The pieces of a split part keep their places relative to each other: in
/// `print` placement the plan says how many of them do not reach the bed.
#[test]
fn settle_counts_the_pieces_that_hang_above_the_bed() {
    // The groove leaves two rings side by side on the bed.
    let split = kit_vents(GROOVE);
    let (p, _) = settled(&split, &request(&["ring_fwd"], 0.01));
    assert_eq!(p.solids[0].pieces_off_bed, 0);
    // A 2 mm disc right through the body tube: the fore piece starts 2 mm
    // above the aft one.
    let body = kit_plus(
        "[c.split]\ntype = \"bulkhead\"\ncut = true\nod = \"200 mm\"\nlength = \"2 mm\"\n\
         attach = { to = \"coupler.fore\", at = \"fore\", offset = \"10 mm\" }\n",
    );
    let (p, meshes) = settled(&body, &request(&["body"], 0.01));
    assert_eq!(p.solids[0].expect.solids, 2);
    assert_eq!(p.solids[0].pieces_off_bed, 1);
    assert!(lowest(&meshes[0]).abs() <= ON_BED_MM);
    // In `design` placement nothing is said about a bed.
    let mut r = request(&["body"], 0.01);
    r.placement = Some(Placement::Design);
    let (p, _) = settled(&body, &r);
    assert_eq!(p.solids[0].pieces_off_bed, 0);
}

/// A merge always holds every instance (R2.4), so its options say so.
#[test]
fn a_merge_reports_every_instance() {
    let model = model_of(KIT);
    let mut r = request(&["fins"], 0.01);
    r.merge = true;
    let p = plan(&model, &r, BuildCaps::default()).unwrap();
    assert_eq!(p.options.instances, Instances::All);
    assert_eq!(p.solids.len(), 1);
    assert_eq!(p.solids[0].instance, None);
    // Without merge the request's choice stands.
    let p = plan(&model, &request(&["fins"], 0.01), BuildCaps::default()).unwrap();
    assert_eq!(p.options.instances, Instances::One);
}

/// A merge with several constructions keeps the evaluation that chose its
/// tree, so the export evaluates it once: it is the mesh a fresh
/// evaluation gives, handed out once, and only for the options it was made
/// with.
#[test]
fn a_merge_hands_its_chosen_evaluation_to_the_export() {
    let model = model_of(KIT);
    let request = PartRequest {
        merge: true,
        ..request(&["body", "fins"], 0.05)
    };
    let mut p = plan(&model, &request, BuildCaps::default()).unwrap_or_else(|e| panic!("{e}"));
    let tolerance_mm = p.options.tolerance_mm;
    let solid = &mut p.solids[0];
    assert!(solid.constructions.len() > 1);
    let opts = MeshOptions {
        tolerance_mm,
        segments: solid.segments,
    };
    let other = MeshOptions {
        segments: solid.segments + 1,
        ..opts
    };
    let mut copy = solid.clone();
    assert!(copy.take_evaluated(&other).is_none());
    let kept = solid.take_evaluated(&opts).expect("the chosen evaluation");
    assert_eq!(kept, evaluate(&solid.placed(), &opts).unwrap());
    assert!(solid.take_evaluated(&opts).is_none());
}
