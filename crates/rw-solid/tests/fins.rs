//! Shaped fins (R1.9): every section on every planform, with and without a
//! tab, produced as a tree, evaluated by the mesh backend and held against
//! the model's own volume (`rw_geom::section::section_plate_volume` plus the
//! tab's slab) within R3.4's bound of `2 x tolerance x surface area`.
//!
//! The model is the printable kit with the shape of `fins_airfoil` replaced,
//! so each fin has a real parent and real instances.
//!
//! Five lofted fins built here are also committed trees
//! (`support/trees.rs`): their golden hashes and B-rep snapshots pin them.

#[path = "support/fin.rs"]
mod fin;
#[path = "support/fixtures.rs"]
mod fixtures;

use std::f64::consts::FRAC_PI_4;

use fin::{
    FIN, KIT_TAB, Planform, SECTIONS, common, elliptical, freeform, kit_with_fin_shape,
    model_volume, notched, produced, stepped, trapezoid,
};
use fixtures::{TOL, component, ctx, geometry, kit, within_bound_by};
use rw_geom::fins::{elliptical_planform, polygon_area_signed};
use rw_geom::section::{rounded_plate_factor, section_plate_volume};
use rw_geom::section_typed::{PLANFORM_SHARE, quarter_steps};
use rw_model::{EvalFinCommon, EvalShape, EvaluatedModel, FinCrossSection};
use rw_solid::brep::{Surface, lower};
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::produce::{Part, produce};
use rw_solid::tree::{Contour2, IDENTITY, LoftSection, Node, Op, Seg2, apply};
use rw_solid::write::stl::stl;
use rw_solid::{BuildCaps, PartRequest, SolidErrorKind, plan};

const OPTS: MeshOptions = MeshOptions {
    tolerance_mm: TOL,
    segments: 32,
};

fn meshed(node: &Node) -> MeshSolid {
    let solid = evaluate(node, &OPTS).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(solid.parts, 1, "one connected part");
    solid
}

/// The fin of this shape, produced and evaluated flat.
fn fin(shape: EvalShape) -> (Node, MeshSolid) {
    let part = produced(&kit_with_fin_shape(shape));
    let solid = meshed(&part.bodies[0]);
    (part.bodies[0].clone(), solid)
}

fn section_of(node: &Node) -> Vec<&LoftSection> {
    fn find(node: &Node) -> Option<&Vec<LoftSection>> {
        match &node.op {
            Op::Loft { sections } => Some(sections),
            Op::Transform { child, .. } => find(child),
            Op::Union(nodes) | Op::Intersection(nodes) => nodes.iter().find_map(find),
            Op::Difference { base, .. } => find(base),
            _ => None,
        }
    }
    find(node).expect("a loft").iter().collect()
}

fn kinds(contour: &Contour2) -> Vec<&'static str> {
    let Contour2::Path { segs, .. } = contour else {
        panic!("not a path");
    };
    segs.iter()
        .map(|s| match s {
            Seg2::Line { .. } => "line",
            Seg2::Arc { .. } => "arc",
            Seg2::Sampled { .. } => "sampled",
        })
        .collect()
}

#[test]
fn fin_kit_airfoil_is_a_two_station_loft_of_23018_8_mm3() {
    let model = kit();
    let part = produced(&model);
    let body = &part.bodies[0];
    // No tab: the loft is the whole tree.
    let Op::Loft { sections } = &body.op else {
        panic!("{:?}", body.op);
    };
    assert_eq!(sections.len(), 2);
    for s in sections {
        assert_eq!(kinds(&s.contour), ["line", "sampled", "sampled"]);
    }
    let solid = meshed(body);
    let off = within_bound_by(&solid, 23_018.8, "kit airfoil fin");
    assert!((model_volume(&model) - 23_018.8).abs() < 0.05);
    // Inscribed sections: never more material than the true surfaces hold.
    assert!(off < 0.0, "{off}");
    println!(
        "kit airfoil fin: {} triangles, volume {:.3} mm^3, {off:+.3} from 23,018.8 (bound {:.1})",
        solid.triangles.len(),
        solid.volume,
        2.0 * TOL * solid.area
    );
    // Flat: 100 mm of chord, 80 mm of span, and 1.0003 of the 6 mm at its
    // thickest (R3.3's stated exception), the same above and below.
    let size = solid.bbox.size();
    assert_eq!((size[0], size[1]), (100.0, 80.0));
    assert!((size[2] - 6.0017).abs() < 2e-4, "{}", size[2]);
    assert_eq!(solid.bbox.min, [0.0, 0.0, -solid.bbox.max[2]]);

    // Through `plan`: it lies on the bed, centred, as its box says.
    let request = PartRequest {
        components: vec![FIN.to_string()],
        ..PartRequest::default()
    };
    let p = plan(&model, &request, BuildCaps::default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(p.solids.len(), 1);
    let s = &p.solids[0];
    let placed = meshed(&s.placed());
    assert_eq!(placed.bbox.min[2], 0.0);
    assert_eq!(placed.bbox.min[0], -50.0);
    assert_eq!(placed.bbox.max[1], 40.0);
    assert_eq!(placed.triangles.len(), solid.triangles.len());
    // And through the STL writer, whose f32 positions must still close.
    let file = stl(&placed, &s.name).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(file.triangles as usize, placed.triangles.len());
}

#[test]
fn fin_kit_airfoil_lowers_to_three_planes_and_two_ruled_faces() {
    // The reference STEP solid is three planes and two spline faces: one
    // loft of two stations, each a line and two curves.
    let part = produced(&kit());
    let program = lower(&part.bodies[0], TOL).unwrap_or_else(|e| panic!("{e}"));
    let primitives = program.primitives().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(primitives.len(), 1);
    use Surface::{Plane, Ruled};
    assert_eq!(primitives[0].surfaces, [Plane, Ruled, Ruled, Plane, Plane]);
}

/// Four sections on three planforms, without a tab, with the kit's tab, and
/// with a tab that overhangs the root chord fore, aft or both (the model
/// accepts one; each section joins it as one solid). The reference is the
/// model's volume: `section_plate_volume` over the model's planform, plus
/// the tab's slab. (`rw-occt-sys`'s sweep holds the exact solid of the same
/// trees to the mesh.)
#[test]
fn fin_volume_matches_reference() {
    let planforms: [(&str, Planform); 3] = [
        ("trapezoidal", trapezoid),
        ("elliptical", elliptical),
        ("freeform", freeform),
    ];
    // The tab (metres), and for one that overhangs, the chord positions
    // (mm) the solid must reach fore and aft: fore of the leading edge, aft
    // of the trailing edge, both.
    type Tab = Option<[f64; 3]>;
    let tabs: [(Tab, Option<[f64; 2]>); 5] = [
        (None, None),
        (Some(KIT_TAB), None),
        (Some([0.004, 0.03, -0.005]), Some([-5.0, 25.0])),
        (Some([0.004, 0.06, 0.07]), Some([70.0, 130.0])),
        (Some([0.004, 0.12, -0.01]), Some([-10.0, 110.0])),
    ];
    let mut cases = 0;
    for (name, planform) in planforms {
        for section in SECTIONS {
            for (tab, overhang) in tabs {
                let what = match overhang {
                    Some([fore, aft]) => format!("{name} {section:?} tab {fore}..{aft} mm"),
                    None => format!("{name} {section:?} tab={}", tab.is_some()),
                };
                let model = kit_with_fin_shape(planform(common(section, 0.003, tab)));
                let reference = model_volume(&model);
                let part = produced(&model);
                let solid = meshed(&part.bodies[0]);
                let off = within_bound_by(&solid, reference, &what);
                println!(
                    "{what}: {:.3} mm^3, {off:+.3} from the model's {reference:.3} (bound {:.1}), {} triangles",
                    solid.volume,
                    2.0 * TOL * solid.area,
                    solid.triangles.len()
                );
                // The tab is 4 mm under the root, flat and the fin's
                // thickness; without one nothing is below the root line.
                let want_low = if tab.is_some() { -4.0 } else { 0.0 };
                assert_eq!(solid.bbox.min[1], want_low, "{what}");
                if tab == Some(KIT_TAB) {
                    let under: Vec<&[f64; 3]> =
                        solid.positions.iter().filter(|p| p[1] < -1e-9).collect();
                    assert!(!under.is_empty());
                    for p in under {
                        assert!(p[0] >= 20.0 && p[0] <= 80.0, "{what}: {p:?}");
                        assert!(p[2].abs() <= 1.5, "{what}: {p:?}");
                    }
                }
                if let Some([fore, aft]) = overhang {
                    // The root leading edge is at x = 0.
                    assert_eq!(solid.bbox.min[0], fore.min(0.0), "{what}");
                    assert!(solid.bbox.max[0] >= aft, "{what}");
                }
                // A file can be written of it.
                stl(&solid, FIN).unwrap_or_else(|e| panic!("{what}: {e}"));
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 60);
}

#[test]
fn fin_elliptical_volume_against_the_planform_at_the_exports_count() {
    // The model's planform is a 64-gon. The export samples the ellipse at
    // its own count, so its closer reference is `section_plate_volume` over
    // the ellipse sampled at that count; both are reported.
    for section in [FinCrossSection::Airfoil, FinCrossSection::Wedge] {
        let model = kit_with_fin_shape(elliptical(common(section, 0.003, None)));
        let (_, solid) = fin(elliptical(common(section, 0.003, None)));
        let n = 2 * quarter_steps(0.08, TOL / 1000.0);
        let fine = elliptical_planform(0.0, 0.1, 0.08, n);
        let area = polygon_area_signed(&fine);
        let at_count = section_plate_volume(section, &fine, area, 0.08, 0.003) * 1.0e9;
        let coarse = model_volume(&model);
        let off = within_bound_by(&solid, at_count, "elliptical at the export's count");
        within_bound_by(&solid, coarse, "elliptical against the model's 64-gon");
        println!(
            "elliptical {section:?}: {:.3} mm^3; {off:+.3} from the {n}-gon's {at_count:.3}, {:+.3} from the model's 64-gon {coarse:.3}",
            solid.volume,
            solid.volume - coarse
        );
    }
}

#[test]
fn rounded_fin_crossing_thickness() {
    // 20 mm of chord at the root, 2 mm at the tip, 6 mm thick, 60 mm of
    // span: the chord falls below the thickness two thirds of the way up
    // (c = 6 mm at y = 46.667 mm).
    let (t, cr, ct, s) = (6.0_f64, 20.0_f64, 2.0_f64, 60.0_f64);
    let shape = |section| EvalShape::TrapezoidalFinSet {
        fins: common(section, t / 1000.0, None),
        root_chord: cr / 1000.0,
        tip_chord: ct / 1000.0,
        span: s / 1000.0,
        sweep: 0.0,
    };
    let (tree, solid) = fin(shape(FinCrossSection::Rounded));
    // Every station is six sampled pieces (lead, middle and trail on each
    // side), so the segment lists match. A station where the chord is the
    // thickness, so the surface follows the rule on both sides of it.
    let sections = section_of(&tree);
    assert_eq!(sections.len(), 3);
    assert!((sections[1].frame[1][3] - 60.0 * 14.0 / 18.0).abs() < 1e-6);
    for section in &sections {
        assert_eq!(kinds(&section.contour), ["sampled"; 6]);
    }
    // The local rule, integrated: a stadium t c - (1 - pi/4) t^2 while the
    // chord is above the thickness, and an ellipse pi/4 c t below it. The
    // chord is linear in y, so each part is a trapezoid of section areas.
    let y_cross = s * (cr - t) / (cr - ct);
    let stadium = |c: f64| t * c - (1.0 - FRAC_PI_4) * t * t;
    let ellipse = |c: f64| FRAC_PI_4 * c * t;
    let local = 0.5 * (stadium(cr) + stadium(t)) * y_cross
        + 0.5 * (ellipse(t) + ellipse(ct)) * (s - y_cross);
    let off = within_bound_by(&solid, local, "rounded fin crossing its thickness");
    // The model applies its pi/4 floor once for the whole planform; its
    // value is reported beside the local rule's.
    let model = model_volume(&kit_with_fin_shape(shape(FinCrossSection::Rounded)));
    let area = 0.5 * (cr + ct) * s;
    let whole = rounded_plate_factor(t, s, area) * area * t;
    assert!((model - whole).abs() < 1e-6, "{model} {whole}");
    println!(
        "rounded fin crossing its thickness: {:.3} mm^3, {off:+.3} from the local rule's {local:.3} (bound {:.1}); the model's value is {model:.3}",
        solid.volume,
        2.0 * TOL * solid.area
    );
    assert!(off < 0.0, "inscribed: {off}");
    // It is as thick as stated, to the vertex, and as long.
    assert_eq!(solid.bbox.min, [0.0, 0.0, -3.0]);
    assert_eq!(solid.bbox.max, [20.0, 60.0, 3.0]);

    // A fin that stays above its thickness keeps true arcs.
    let (tree, solid) = fin(trapezoid(common(FinCrossSection::Rounded, 0.003, None)));
    for section in section_of(&tree) {
        assert_eq!(kinds(&section.contour), ["line", "arc", "line", "arc"]);
    }
    assert_eq!(solid.bbox.size(), [100.0, 80.0, 3.0]);
}

/// Under a name with `fin` in it, so `cargo test -p rw-solid fin` runs it.
mod fin_sections {
    use super::*;

    #[test]
    fn stations_share_parameters() {
        let planforms: [Planform; 3] = [trapezoid, elliptical, freeform];
        for planform in planforms {
            for section in [
                FinCrossSection::Rounded,
                FinCrossSection::Airfoil,
                FinCrossSection::Wedge,
            ] {
                let part = produced(&kit_with_fin_shape(planform(common(
                    section,
                    0.003,
                    Some(KIT_TAB),
                ))));
                let sections = section_of(&part.bodies[0]);
                assert!(sections.len() >= 3, "the stations and the copy for the tab");
                let first = &sections[0].contour;
                for s in &sections {
                    assert_eq!(s.contour.validate(1e-5), Ok(()));
                    assert_eq!(kinds(&s.contour), kinds(first), "{section:?}");
                    let (Contour2::Path { segs: a, .. }, Contour2::Path { segs: b, .. }) =
                        (first, &s.contour)
                    else {
                        panic!("not paths");
                    };
                    for (a, b) in a.iter().zip(b) {
                        match (a, b) {
                            (
                                Seg2::Sampled {
                                    params: pa,
                                    points: qa,
                                    ..
                                },
                                Seg2::Sampled {
                                    params: pb,
                                    points: qb,
                                    ..
                                },
                            ) => {
                                assert_eq!(pa, pb, "{section:?}");
                                assert_eq!(qa.len(), qb.len());
                            }
                            (Seg2::Arc { ccw: a, .. }, Seg2::Arc { ccw: b, .. }) => {
                                assert_eq!(a, b)
                            }
                            (Seg2::Line { .. }, Seg2::Line { .. }) => {}
                            other => panic!("{other:?}"),
                        }
                    }
                    // Each section stands in its own plane across the span:
                    // chord along +X, thickness along +Z.
                    assert_eq!(s.frame[0][..3], [1.0, 0.0, 0.0]);
                    assert_eq!(s.frame[2][..3], [0.0, 1.0, 0.0]);
                    assert_eq!(apply(&s.frame, [0.0, 0.0, 0.0])[1], s.frame[1][3]);
                }
                // Root to tip, the copy below the root line first.
                let ys: Vec<f64> = sections.iter().map(|s| s.frame[1][3]).collect();
                assert!(ys.windows(2).all(|w| w[1] > w[0]), "{ys:?}");
                assert_eq!((ys[0], ys[1]), (-0.5, 0.0));
                assert_eq!(sections[0].contour, sections[1].contour);
            }
        }
        // An airfoil fin's sections are exactly a line and two curves at every
        // station of an elliptical fin too.
        let (tree, _) = fin(elliptical(common(FinCrossSection::Airfoil, 0.003, None)));
        let sections = section_of(&tree);
        // Stations a quarter of the tolerance apart along the ellipse (C7).
        assert_eq!(
            sections.len(),
            quarter_steps(0.08, PLANFORM_SHARE * TOL / 1000.0) + 1
        );
        for s in sections {
            assert_eq!(kinds(&s.contour), ["line", "sampled", "sampled"]);
        }
    }
}

#[test]
fn fin_pointed_tip_is_cut_a_tenth_of_the_tolerance_short() {
    // A delta fin: the tip has no chord, so the last station is a tenth of
    // the tolerance below it.
    for section in [
        FinCrossSection::Rounded,
        FinCrossSection::Airfoil,
        FinCrossSection::Wedge,
    ] {
        let shape = EvalShape::TrapezoidalFinSet {
            fins: common(section, 0.003, None),
            root_chord: 0.1,
            tip_chord: 0.0,
            span: 0.08,
            sweep: 0.06,
        };
        let model = kit_with_fin_shape(shape.clone());
        let (_, solid) = fin(shape);
        assert_eq!(solid.bbox.max[1], 80.0 - 0.1 * TOL, "{section:?}");
        within_bound_by(&solid, model_volume(&model), "delta fin");
        stl(&solid, FIN).unwrap_or_else(|e| panic!("{section:?}: {e}"));
    }
    // A square delta fin is an extrude and keeps its point.
    let shape = EvalShape::TrapezoidalFinSet {
        fins: common(FinCrossSection::Square, 0.003, None),
        root_chord: 0.1,
        tip_chord: 0.0,
        span: 0.08,
        sweep: 0.06,
    };
    assert_eq!(fin(shape).1.bbox.max[1], 80.0);
}

/// The node under any tab join: the base of the difference in the union.
fn blade(body: &Node) -> &Node {
    let mut at = body;
    if let Op::Union(nodes) = &at.op
        && nodes.last().is_some_and(|n| n.id.ends_with("/tab"))
    {
        at = &nodes[0];
    }
    if let Op::Difference { base, .. } = &at.op {
        at = base;
    }
    at
}

#[test]
fn fin_notched_or_stepped_freeform_follows_the_models_chord() {
    let outlines: [(&str, Planform); 2] = [("notched", notched), ("stepped", stepped)];
    for (name, outline) in outlines {
        for section in [
            FinCrossSection::Rounded,
            FinCrossSection::Airfoil,
            FinCrossSection::Wedge,
        ] {
            for tab in [None, Some(KIT_TAB)] {
                let what = format!("{name} {section:?} tab={}", tab.is_some());
                let model = kit_with_fin_shape(outline(common(section, 0.003, tab)));
                let part = produced(&model);
                let nodes = match &blade(&part.bodies[0]).op {
                    // Notched: the loft over the envelope, cut down to the
                    // outline's extrude.
                    Op::Intersection(nodes) if name == "notched" => {
                        assert!(nodes[1].id.ends_with("/outline"), "{what}");
                        nodes
                    }
                    // Stepped: a loft on each side of the step.
                    Op::Union(nodes) if name == "stepped" => {
                        assert!(matches!(nodes[1].op, Op::Loft { .. }), "{what}");
                        nodes
                    }
                    other => panic!("{what}: {other:?}"),
                };
                assert_eq!(nodes.len(), 2, "{what}");
                assert!(matches!(nodes[0].op, Op::Loft { .. }), "{what}");
                let solid = meshed(&part.bodies[0]);
                // The model takes the section over the whole extent of each
                // chordwise line and counts only what the outline covers.
                let reference = model_volume(&model);
                let off = within_bound_by(&solid, reference, &what);
                println!(
                    "{what}: {:.3} mm^3, {off:+.3} from the model's {reference:.3} (bound {:.1}), {} triangles",
                    solid.volume,
                    2.0 * TOL * solid.area,
                    solid.triangles.len()
                );
                stl(&solid, FIN).unwrap_or_else(|e| panic!("{what}: {e}"));
            }
        }
    }
}

#[test]
fn fin_is_flat_and_cant_is_only_in_its_instances() {
    let cant = 0.05;
    let mut fins = common(FinCrossSection::Airfoil, 0.006, None);
    fins.cant = cant;
    let part = produced(&kit_with_fin_shape(trapezoid(fins)));
    // The body is the bare loft, flat on its own plane.
    assert!(matches!(part.bodies[0].op, Op::Loft { .. }));
    let flat = meshed(&part.bodies[0]);
    assert_eq!(flat.bbox.min[2], -flat.bbox.max[2]);
    assert_eq!(flat.bbox.size()[0], 100.0);
    // Each instance turns the chord by the cant about the span axis.
    for m in &part.instances {
        assert_ne!(*m, IDENTITY);
        let along = [m[0][0], m[1][0], m[2][0]];
        assert!((along[0] - cant.cos()).abs() < 1e-12, "{along:?}");
    }
    // Without cant the chord stays along the body axis.
    let part = produced(&kit_with_fin_shape(trapezoid(common(
        FinCrossSection::Airfoil,
        0.006,
        None,
    ))));
    for m in &part.instances {
        assert_eq!(m[0][0], 1.0);
    }
    let placed = meshed(&part.body_at(0, 1).expect("the second fin"));
    assert!((placed.volume - flat.volume).abs() < 1e-6 * flat.volume);
}

#[test]
fn fin_without_a_single_solid_is_not_exportable() {
    let ctx_error = |shape: EvalShape| {
        let model = kit_with_fin_shape(shape);
        let e = produce(&ctx(&model), component(&model, FIN)).unwrap_err();
        assert_eq!(e.component.as_deref(), Some(FIN));
        e
    };
    // No thickness.
    let e = ctx_error(trapezoid(common(FinCrossSection::Airfoil, 0.0, None)));
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    // A tab that shares no length of the root.
    let e = ctx_error(elliptical(common(
        FinCrossSection::Wedge,
        0.003,
        Some([0.004, 0.02, 0.2]),
    )));
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert!(e.message.contains("tab"), "{e}");
    // No span.
    let e = ctx_error(EvalShape::EllipticalFinSet {
        fins: common(FinCrossSection::Rounded, 0.003, None),
        root_chord: 0.1,
        span: 0.0,
    });
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
}

/// C11: the rectangle of the review, closed explicitly (its last point is
/// its first) and with a repeated corner.
fn closed_freeform(fins: EvalFinCommon) -> EvalShape {
    EvalShape::FreeformFinSet {
        fins,
        points: vec![
            [0.0, 0.0],
            [0.0, 0.04],
            [0.0, 0.04],
            [0.1, 0.04],
            [0.1, 0.0],
            [0.0, 0.0],
        ],
    }
}

#[test]
fn fin_closed_freeform_outline_keeps_its_root_tab_and_pivot() {
    // The model drops a repeated point and a closing point (its freeform
    // check and planform), so its root runs 0 to 100 mm. The export builds
    // the tab on that root, holds the model's volume, and cants the fin
    // about the root's middle.
    for section in [FinCrossSection::Square, FinCrossSection::Rounded] {
        let model = kit_with_fin_shape(closed_freeform(common(
            section,
            0.006,
            Some([0.005, 0.06, 0.02]),
        )));
        let part = produced(&model);
        let solid = meshed(&part.bodies[0]);
        // The tab hangs 5 mm under the root over 20 to 80 mm.
        assert_eq!(solid.bbox.min[1], -5.0, "{section:?}");
        assert_eq!([solid.bbox.min[0], solid.bbox.max[0]], [0.0, 100.0]);
        within_bound_by(&solid, model_volume(&model), "closed freeform");
    }
    let cant = 5.0_f64.to_radians();
    let placed = |cant: f64| {
        let mut fins = common(FinCrossSection::Square, 0.006, None);
        fins.cant = cant;
        produced(&kit_with_fin_shape(closed_freeform(fins))).instances
    };
    for (canted, straight) in placed(cant).iter().zip(placed(0.0)) {
        // The middle of the root is where it is without cant.
        let mid = [50.0, 0.0, 0.0];
        let (a, b) = (apply(canted, mid), apply(&straight, mid));
        for k in 0..3 {
            assert!((a[k] - b[k]).abs() < 1e-9, "{a:?} vs {b:?}");
        }
    }
}

/// A freeform outline whose root ends sit `lift` metres above the root
/// line, within the nanometre the model accepts as on it (RW-E061), at
/// either end or both.
fn lifted_freeform(fins: EvalFinCommon, lift: [f64; 2]) -> EvalShape {
    EvalShape::FreeformFinSet {
        fins,
        points: vec![[0.0, lift[0]], [0.0, 0.04], [0.1, 0.04], [0.1, lift[1]]],
    }
}

/// A root with a third point on it, the outline coming back along the
/// root from its trailing edge (`[(0,0),(10,40),(40,40),(100,0),(50,0)]`
/// mm), given either way round, and its mirror with the extra point by the
/// leading edge.
fn collinear_root_cases() -> Vec<(&'static str, Vec<[f64; 2]>)> {
    let cw = vec![
        [0.0, 0.0],
        [0.01, 0.04],
        [0.04, 0.04],
        [0.1, 0.0],
        [0.05, 0.0],
    ];
    let ccw: Vec<[f64; 2]> = cw.iter().rev().copied().collect();
    let fore = vec![
        [0.05, 0.0],
        [0.0, 0.0],
        [0.06, 0.04],
        [0.09, 0.04],
        [0.1, 0.0],
    ];
    vec![
        ("clockwise", cw),
        ("counter-clockwise", ccw),
        ("point by the LE", fore),
    ]
}

/// Each placed fin's corners, as the model places them (`rw_geom::frames`)
/// and as the export's instances do, are one point.
fn placed_like_the_model(model: &EvaluatedModel, part: &Part) {
    let g = geometry(model, FIN);
    let f = g.fins.as_ref().expect("a fin set");
    let c = component(model, FIN);
    assert_eq!(g.instances.len(), part.instances.len());
    for (inst, m) in g.instances.iter().zip(&part.instances) {
        for p in &f.planform {
            for z in [-0.001, 0.0, 0.001] {
                let want = rw_geom::frames::fin_point_body(f, inst, p[0], p[1], z).map(|v| v * 1e3);
                let got = apply(m, [(p[0] - c.x_fore) * 1e3, p[1] * 1e3, z * 1e3]);
                for k in 0..3 {
                    assert!(
                        (want[k] - got[k]).abs() < 1e-6,
                        "corner {p:?} z {z}: model {want:?}, export {got:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn fin_root_within_a_nanometre_keeps_its_tab_in_every_section() {
    // 0.0000008 mm above the root at both ends, at one end, at the other.
    for lift in [[8e-10, 8e-10], [8e-10, 0.0], [0.0, 8e-10], [4e-10, 1e-9]] {
        for section in SECTIONS {
            let model = kit_with_fin_shape(lifted_freeform(
                common(section, 0.003, Some([0.005, 0.06, 0.02])),
                lift,
            ));
            let part = produced(&model);
            let solid = meshed(&part.bodies[0]);
            let what = format!("{section:?} lifted {lift:?}");
            assert_eq!(solid.bbox.min[1], -5.0, "{what}: the tab is lost");
            assert_eq!(
                [solid.bbox.min[0], solid.bbox.max[0]],
                [0.0, 100.0],
                "{what}"
            );
            within_bound_by(&solid, model_volume(&model), &what);
        }
    }
}

#[test]
fn fin_cant_pivots_where_the_model_pivots() {
    // Only the trailing end lifted 0.0000004 mm; and a collinear point on
    // the root. The model and the export turn the fin about one point.
    let mut shapes: Vec<(String, Vec<[f64; 2]>)> = vec![
        (
            "trailing end lifted".into(),
            vec![[0.0, 0.0], [0.0, 0.04], [0.1, 0.04], [0.1, 4e-10]],
        ),
        (
            "leading end lifted".into(),
            vec![[0.0, 4e-10], [0.0, 0.04], [0.1, 0.04], [0.1, 0.0]],
        ),
    ];
    shapes.extend(
        collinear_root_cases()
            .into_iter()
            .map(|(n, p)| (n.to_string(), p)),
    );
    for (_, points) in shapes {
        for cant in [5.0_f64.to_radians(), -0.07] {
            let mut fins = common(FinCrossSection::Square, 0.003, None);
            fins.cant = cant;
            let model = kit_with_fin_shape(EvalShape::FreeformFinSet {
                fins,
                points: points.clone(),
            });
            let part = produced(&model);
            placed_like_the_model(&model, &part);
        }
    }
}

#[test]
fn fin_collinear_root_point_keeps_the_whole_root_and_its_tab() {
    // The tab at 70 to 90 mm hangs from the root's aft half, which the
    // first and last points alone (0 to 50 mm) leave out.
    for (name, points) in collinear_root_cases() {
        for section in SECTIONS {
            let model = kit_with_fin_shape(EvalShape::FreeformFinSet {
                fins: common(section, 0.003, Some([0.004, 0.02, 0.07])),
                points: points.clone(),
            });
            let part = produced(&model);
            let solid = meshed(&part.bodies[0]);
            let what = format!("{name} {section:?}");
            assert_eq!(solid.bbox.min[1], -4.0, "{what}");
            assert_eq!(
                [solid.bbox.min[0], solid.bbox.max[0]],
                [0.0, 100.0],
                "{what}"
            );
            within_bound_by(&solid, model_volume(&model), &what);
        }
    }
}
