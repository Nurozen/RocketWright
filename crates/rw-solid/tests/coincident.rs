//! Features that coincide, or nearly do (1e-9 to 1e-2 mm apart), give a
//! checked solid of the model's volume, through the mesh backend and the
//! STL writer's f32 check, or a typed error in plain words where there is
//! no solid to give (a tangent hole: `tests/cuts.rs`).
//!
//! The model is the printable kit with the shape of `fins_airfoil`
//! replaced, so each fin has a real parent and real instances. Every test
//! name holds `fin`, so `cargo test -p rw-solid fin` runs them with the
//! other fin tests.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use rw_geom::fins::polygon_area_signed;
use rw_geom::section::section_plate_volume;
use rw_geom::section_typed::section_thickness_det;
use rw_model::{
    EvalFinCommon, EvalFinTab, EvalOptions, EvalShape, EvaluatedModel, FinCrossSection, SourceSet,
    eval, parse_source_with_warnings,
};
use rw_solid::brep::lower;
use rw_solid::fuse::check_merged;
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::place::Placement;
use rw_solid::produce::{ProduceCtx, produce};
use rw_solid::write::stl::stl;
use rw_solid::write::threemf::{ThreeMfMeta, ThreeMfObject, threemf_model};
use rw_solid::{BuildCaps, Instances, PartRequest, plan};

const FIN: &str = "fins_airfoil";

fn kit() -> EvaluatedModel {
    let text = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/printable-kit/rocket.rw.toml"
    ));
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("kit source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    eval(&set, &EvalOptions::default())
}

/// Fin data; `tab` is `[height, length, offset]` in millimetres.
fn common(
    section: FinCrossSection,
    thickness_mm: f64,
    cant: f64,
    tab: Option<[f64; 3]>,
) -> EvalFinCommon {
    EvalFinCommon {
        count: 3,
        thickness: thickness_mm / 1000.0,
        cross_section: section,
        cant,
        fillet_radius: 0.0,
        tab: tab.map(|[height, length, offset]| EvalFinTab {
            height: height / 1000.0,
            length: length / 1000.0,
            offset: offset / 1000.0,
        }),
    }
}

/// A planform of the spread, with its root chord and the chord positions of
/// its tip's leading and trailing edges, millimetres.
struct Planform {
    name: &'static str,
    root: f64,
    tip_le: f64,
    shape: fn(EvalFinCommon) -> EvalShape,
}

const PLANFORMS: [Planform; 4] = [
    // The kit's trapezoid: 100 mm root, 40 mm tip, 80 mm span, 50 mm sweep.
    Planform {
        name: "trapezoid",
        root: 100.0,
        tip_le: 50.0,
        shape: |fins| EvalShape::TrapezoidalFinSet {
            fins,
            root_chord: 0.1,
            tip_chord: 0.04,
            span: 0.08,
            sweep: 0.05,
        },
    },
    // The reported fin: a 40 mm root under a 2 mm tip whose leading edge is
    // 30 mm aft.
    Planform {
        name: "narrow-tip",
        root: 40.0,
        tip_le: 30.0,
        shape: |fins| EvalShape::TrapezoidalFinSet {
            fins,
            root_chord: 0.04,
            tip_chord: 0.002,
            span: 0.06,
            sweep: 0.03,
        },
    },
    Planform {
        name: "delta",
        root: 100.0,
        tip_le: 60.0,
        shape: |fins| EvalShape::TrapezoidalFinSet {
            fins,
            root_chord: 0.1,
            tip_chord: 0.0,
            span: 0.08,
            sweep: 0.06,
        },
    },
    Planform {
        name: "elliptical",
        root: 100.0,
        tip_le: 50.0,
        shape: |fins| EvalShape::EllipticalFinSet {
            fins,
            root_chord: 0.1,
            span: 0.08,
        },
    },
];

fn kit_with(shape: EvalShape) -> EvaluatedModel {
    let mut model = kit();
    model
        .components
        .iter_mut()
        .find(|c| c.id == FIN)
        .expect(FIN)
        .shape = shape;
    model
}

/// One fin's volume as the model has it, mm^3: the section's plate volume
/// over the model's planform, plus the tab's slab.
fn model_volume(model: &EvaluatedModel) -> f64 {
    let geometry = rw_geom::build(model);
    let g = geometry.components.iter().find(|g| g.id == FIN).expect(FIN);
    let f = g.fins.as_ref().expect("a fin set");
    let area = polygon_area_signed(&f.planform).abs();
    let plate = section_plate_volume(f.cross_section, &f.planform, area, f.span, f.thickness);
    let tab = f.tab.as_deref().map_or(0.0, polygon_area_signed).abs() * f.thickness;
    (plate + tab) * 1.0e9
}

/// The fin of `model`, flat, as a checked solid of the model's volume
/// (R3.4) that an STL file holds; or what went wrong.
fn checked_fin(model: &EvaluatedModel, tol: f64) -> Result<MeshSolid, String> {
    let ctx = ProduceCtx {
        model,
        tolerance_mm: tol,
    };
    let c = model.components.iter().find(|c| c.id == FIN).expect(FIN);
    let part = produce(&ctx, c).map_err(|e| format!("produce: {e}"))?;
    let opts = MeshOptions {
        tolerance_mm: tol,
        segments: 32,
    };
    let solid = evaluate(&part.bodies[0], &opts).map_err(|e| format!("evaluate: {e}"))?;
    if solid.parts != 1 {
        return Err(format!("{} parts", solid.parts));
    }
    let reference = model_volume(model);
    let bound = 2.0 * tol * solid.area;
    if (solid.volume - reference).abs() > bound {
        return Err(format!(
            "volume {} against the model's {reference} (bound {bound})",
            solid.volume
        ));
    }
    stl(&solid, FIN).map_err(|e| format!("stl: {e}"))?;
    Ok(solid)
}

/// Where an airfoil section is exactly the fin's thickness, as chord
/// fractions: the two crossings either side of its thickest point.
fn airfoil_full_thickness() -> [f64; 2] {
    let cross = |lo: f64, hi: f64| {
        let f = |x: f64| section_thickness_det(FinCrossSection::Airfoil, x) - 1.0;
        let (mut a, mut b) = (lo, hi);
        for _ in 0..80 {
            let m = 0.5 * (a + b);
            if (f(a) < 0.0) == (f(m) < 0.0) {
                a = m;
            } else {
                b = m;
            }
        }
        0.5 * (a + b)
    };
    [cross(0.05, 0.3), cross(0.3, 0.6)]
}

#[test]
fn fin_wedge_tab_from_under_the_tips_leading_edge_is_one_checked_solid() {
    // The reported fin: a wedge on a 40 mm root whose tab starts at 30 mm,
    // under the tip's leading edge, inside the root or past it. Its loft
    // was cut back to the tab's end exactly, in the plane of the tab's end
    // face, and the kernel's union of the two left a triangle of no area.
    let narrow = &PLANFORMS[1];
    for thickness in [2.0, 3.0, 6.0] {
        for length in [5.0, 10.0, 30.0] {
            for tol in [0.005, 0.01, 0.05] {
                let fins = common(
                    FinCrossSection::Wedge,
                    thickness,
                    0.0,
                    Some([4.0, length, 30.0]),
                );
                let model = kit_with((narrow.shape)(fins));
                let case = format!("t {thickness} tab 30+{length} tol {tol}");
                let solid = checked_fin(&model, tol).unwrap_or_else(|e| panic!("{case}: {e}"));
                assert_eq!(solid.bbox.min[1], -4.0, "{case}");
            }
        }
    }
    // Every format starts from the planned, placed solid: STL, 3MF and the
    // STEP program all take it.
    let fins = common(FinCrossSection::Wedge, 3.0, 0.0, Some([4.0, 10.0, 30.0]));
    let model = kit_with((narrow.shape)(fins));
    for placement in [Placement::Print, Placement::Design] {
        let request = PartRequest {
            components: vec![FIN.to_string()],
            placement: Some(placement),
            instances: Instances::All,
            ..PartRequest::default()
        };
        let p = plan(&model, &request, BuildCaps::default()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(p.solids.len(), 3);
        for s in &p.solids {
            let opts = MeshOptions {
                tolerance_mm: p.options.tolerance_mm,
                segments: s.segments,
            };
            let placed = s.placed();
            let mesh = evaluate(&placed, &opts).unwrap_or_else(|e| panic!("{}: {e}", s.name));
            stl(&mesh, &s.name).unwrap_or_else(|e| panic!("{}: {e}", s.name));
            let object = ThreeMfObject {
                name: &s.name,
                solid: &mesh,
                offset_mm: [0.0; 3],
            };
            let meta = ThreeMfMeta {
                title: "kit",
                application: "RocketWright",
            };
            threemf_model(&[object], &meta).unwrap_or_else(|e| panic!("{}: {e}", s.name));
            lower(&placed, p.options.tolerance_mm).unwrap_or_else(|e| panic!("{}: {e}", s.name));
        }
    }
}

#[test]
fn fin_tab_ends_on_and_beside_section_break_lines_give_checked_solids() {
    // A tab end at, and 1e-9 to 1e-2 mm either side of, every line where a
    // section changes: the root's ends, the end of a rounded fin's flat,
    // where an airfoil is exactly the fin's thickness, under the tip's
    // leading edge. The tab runs 10 mm from that end, either way, so it
    // also overhangs the root's ends.
    const OFFSETS: [f64; 7] = [0.0, 1.0e-9, -1.0e-9, 1.0e-6, -1.0e-6, 1.0e-4, 1.0e-2];
    let [c1, c2] = airfoil_full_thickness();
    let mut cases = 0;
    let mut failures = Vec::new();
    for section in [
        FinCrossSection::Rounded,
        FinCrossSection::Airfoil,
        FinCrossSection::Wedge,
    ] {
        for thickness in [2.0, 6.0] {
            let half = 0.5 * thickness;
            for planform in &PLANFORMS {
                let root = planform.root;
                let mut lines = vec![0.0, root, planform.tip_le];
                match section {
                    FinCrossSection::Rounded => lines.extend([half, root - half]),
                    FinCrossSection::Airfoil => lines.extend([c1 * root, c2 * root]),
                    _ => {}
                }
                for line in lines {
                    for d in OFFSETS {
                        for (fore, aft) in
                            [(line + d, line + d + 10.0), (line + d - 10.0, line + d)]
                        {
                            let tab = [4.0, aft - fore, fore];
                            let fins = common(section, thickness, 0.0, Some(tab));
                            let model = kit_with((planform.shape)(fins));
                            if let Err(e) = checked_fin(&model, 0.01) {
                                // A tab that does not hang from the root is
                                // not a fin the model accepts.
                                if !e.contains("must hang from the root chord") {
                                    failures.push(format!(
                                        "{section:?} {} t {thickness} tab {fore}..{aft}: {e}",
                                        planform.name
                                    ));
                                }
                            }
                            cases += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {cases}:\n{}",
        failures.len(),
        failures.join("\n")
    );
    println!("{cases} tab placements");
}

#[test]
fn fin_with_a_corner_rounding_puts_on_an_edge_still_writes() {
    // A rounded delta fin sampled at 0.005 mm: rounding its positions to
    // f32 puts a corner on an edge it was just off. The STL writer flips the
    // flat triangle away instead of refusing the file.
    let delta = &PLANFORMS[2];
    for tab in [None, Some([4.0, 10.0, 0.0]), Some([4.0, 10.0, 50.0])] {
        let model = kit_with((delta.shape)(common(
            FinCrossSection::Rounded,
            2.0,
            0.0,
            tab,
        )));
        checked_fin(&model, 0.005).unwrap_or_else(|e| panic!("tab {tab:?}: {e}"));
    }
}

#[test]
fn fin_can_merged_with_canted_fins_is_one_solid() {
    // The fin can (body and fins merged) with every section, canted and
    // not, with and without a tab, and with a tab past the root's trailing
    // edge. Each fin reaches into the tube from its own frame, so the
    // shared faces stay exact once the fin is canted; these were taken for
    // parts that share no volume.
    for section in [
        FinCrossSection::Square,
        FinCrossSection::Rounded,
        FinCrossSection::Airfoil,
        FinCrossSection::Wedge,
    ] {
        for cant in [0.0, 0.01, 0.0349] {
            for tab in [None, Some([4.0, 60.0, 20.0]), Some([4.0, 10.0, 98.5])] {
                let fins = common(section, 3.0, cant, tab);
                let model = kit_with((PLANFORMS[0].shape)(fins));
                let request = PartRequest {
                    components: vec!["body".to_string(), FIN.to_string()],
                    merge: true,
                    instances: Instances::All,
                    ..PartRequest::default()
                };
                let case = format!("{section:?} cant {cant} tab {tab:?}");
                let p = plan(&model, &request, BuildCaps::default())
                    .unwrap_or_else(|e| panic!("{case}: {e}"));
                let s = &p.solids[0];
                let opts = MeshOptions {
                    tolerance_mm: p.options.tolerance_mm,
                    segments: s.segments,
                };
                let placed = s.placed();
                let mesh = evaluate(&placed, &opts).unwrap_or_else(|e| panic!("{case}: {e}"));
                check_merged(&placed, &mesh, &opts).unwrap_or_else(|e| panic!("{case}: {e}"));
                assert_eq!(mesh.parts, 1, "{case}");
                stl(&mesh, &s.name).unwrap_or_else(|e| panic!("{case}: {e}"));
            }
        }
    }
}
