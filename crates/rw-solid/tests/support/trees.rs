//! The committed trees: the set of shapes whose evaluated bytes
//! `tests/tree_hashes.rs` pins and whose B-rep programs `tests/brep.rs`
//! snapshots. Eight are JSON files under `tests/trees/`; five are fins the
//! producer builds from the printable kit.
//!
//! Mount it beside `support/case.rs`, `support/fixtures.rs` and
//! `support/fin.rs`, as `mod case`, `mod fixtures` and `mod fin`.
#![allow(dead_code)]

use rw_model::{EvalShape, FinCrossSection};
use rw_solid::mesh::MeshOptions;

use crate::case::Case;
use crate::fin::{common, elliptical, kit_with_fin_shape, notched, produced, stepped};
use crate::fixtures::{TOL, kit};

/// The files of `tests/trees/`, each a [`Case`] named for its file's stem.
const FILES: [(&str, &str); 8] = [
    (
        "difference_cylinder_cutter",
        include_str!("../trees/difference_cylinder_cutter.json"),
    ),
    (
        "extrude_with_hole",
        include_str!("../trees/extrude_with_hole.json"),
    ),
    ("fin_can", include_str!("../trees/fin_can.json")),
    (
        "intersection_half_cylinder",
        include_str!("../trees/intersection_half_cylinder.json"),
    ),
    (
        "revolve_line_arc",
        include_str!("../trees/revolve_line_arc.json"),
    ),
    (
        "revolve_sampled",
        include_str!("../trees/revolve_sampled.json"),
    ),
    (
        "transform_placed",
        include_str!("../trees/transform_placed.json"),
    ),
    (
        "union_overlapping",
        include_str!("../trees/union_overlapping.json"),
    ),
];

/// How the built fins are sampled.
const FIN_OPTIONS: MeshOptions = MeshOptions {
    tolerance_mm: TOL,
    segments: 32,
};

/// The stems of the listed files, sorted.
pub fn file_names() -> Vec<&'static str> {
    let mut names: Vec<&str> = FILES.iter().map(|(name, _)| *name).collect();
    names.sort_unstable();
    names
}

/// Every committed tree, sorted by name.
pub fn cases() -> Vec<Case> {
    let mut cases: Vec<Case> = FILES.iter().map(|(name, _)| file(name)).collect();
    cases.extend(fins());
    cases.sort_by(|a, b| a.name.cmp(&b.name));
    cases
}

/// The case of `tests/trees/<name>.json`.
pub fn file(name: &str) -> Case {
    let (_, text) = FILES
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("no tests/trees/{name}.json"));
    let case = Case::from_json(text).unwrap_or_else(|e| panic!("tests/trees/{name}.json: {e}"));
    assert_eq!(case.name, name, "tests/trees/{name}.json has another name");
    case
}

/// The five lofted fins, as the producer builds them now. The golden hashes
/// and the B-rep snapshots of these names pin them.
fn fins() -> Vec<Case> {
    let body = |shape: EvalShape| produced(&kit_with_fin_shape(shape)).bodies.remove(0);
    let trees = vec![
        // The kit's airfoil fin: one loft, a line and two sampled curves.
        ("loft_airfoil_fin", produced(&kit()).bodies.remove(0)),
        // Three lines at each of an elliptical fin's stations.
        (
            "loft_elliptical_wedge_fin",
            body(elliptical(common(FinCrossSection::Wedge, 0.003, None))),
        ),
        // A rounded fin whose chord falls below its thickness, with a tab:
        // sampled halves, the root copy, its cutters and the tab's plate.
        (
            "loft_rounded_tab_fin",
            body(EvalShape::TrapezoidalFinSet {
                fins: common(FinCrossSection::Rounded, 0.006, Some([0.004, 0.02, 0.01])),
                root_chord: 0.04,
                tip_chord: 0.002,
                span: 0.06,
                sweep: 0.03,
            }),
        ),
        // Lines and arcs over a notched outline, cut down to it.
        (
            "loft_notched_rounded_fin",
            body(notched(common(FinCrossSection::Rounded, 0.003, None))),
        ),
        // A loft on each side of a step, united.
        (
            "loft_stepped_wedge_fin",
            body(stepped(common(FinCrossSection::Wedge, 0.003, None))),
        ),
    ];
    trees
        .into_iter()
        .map(|(name, tree)| Case {
            name: name.to_string(),
            options: FIN_OPTIONS,
            tree,
        })
        .collect()
}
