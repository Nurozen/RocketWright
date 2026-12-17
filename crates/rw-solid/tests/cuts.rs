//! Cuts (R1.6) on the printable kit (`fixtures/printable-kit`): the forward
//! ring and its three vent holes, and variants of them that put a cutter
//! flush with, through, tangent to and clear of the ring. Parent trees come
//! from the producers, cutters from `produce::cut::cut_children`, and every
//! result goes through the mesh backend and the STL writer's f32 check.
//!
//! The tests sit in a module named `cut` so that `cargo test -p rw-solid
//! cut` runs them all.

use std::f64::consts::PI;

use rw_geom::segments::circle_segments;
use rw_model::{
    EvalComponent, EvalOptions, EvalShape, EvaluatedModel, SourceSet, eval,
    parse_source_with_warnings,
};
use rw_solid::SolidErrorKind;
use rw_solid::mesh::check::shell_count;
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::produce::cut::{CUT_OVERSHOOT_MM, CUT_REACH_MM, cut_children};
use rw_solid::produce::{ProduceCtx, produce};
use rw_solid::tree::{IDENTITY, Node, Op, bounds, contour_box};
use rw_solid::write::stl::stl;

const TOL: f64 = 0.01;

/// The kit's ring: od 94, id 38, length 6, from station 314 to 320.
const RING_OUTER: f64 = 47.0;
const RING_BORE: f64 = 19.0;
const RING_LENGTH: f64 = 6.0;
const RING_FORE: f64 = 314.0;
/// The kit's vents: three holes of diameter 18.
const VENT_R: f64 = 9.0;

const KIT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/printable-kit/rocket.rw.toml"
));

/// The line of the kit that places the vents.
const VENTS_AT: &str = r#"attach = { to = "ring_fwd.fore", at = "fore", radial = "33 mm" }"#;

fn model_of(text: &str) -> EvaluatedModel {
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("kit source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    eval(&set, &EvalOptions::default())
}

fn kit() -> EvaluatedModel {
    let model = model_of(KIT);
    assert_eq!(model.components.len(), 14, "{:#?}", model.diagnostics);
    model
}

/// The kit with one piece of its text replaced.
fn kit_with(from: &str, to: &str) -> EvaluatedModel {
    assert!(KIT.contains(from), "the kit no longer holds {from:?}");
    model_of(&KIT.replacen(from, to, 1))
}

/// The kit with the vents `radial` millimetres from the axis.
fn kit_vents_at(radial: f64) -> EvaluatedModel {
    let to = VENTS_AT.replace("33 mm", &format!("{radial} mm"));
    kit_with(VENTS_AT, &to)
}

/// The kit with the vents replaced by one cut ring on the forward ring's
/// axis, from its fore face: outer and inner diameter and length in
/// millimetres.
fn kit_coaxial_cut(od: f64, id: f64, length: f64) -> EvaluatedModel {
    let vents = &KIT[KIT.find("[c.vents]").unwrap()..KIT.find("[c.boattail]").unwrap()];
    let cut = format!(
        "[c.vents]\ntype = \"centering_ring\"\nname = \"Groove\"\n\
         attach = {{ to = \"ring_fwd.fore\", at = \"fore\" }}\ncut = true\n\
         length = \"{length} mm\"\nod = \"{od} mm\"\nid = \"{id} mm\"\n\n"
    );
    model_of(&KIT.replacen(vents, &cut, 1))
}

fn component<'a>(model: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    model.components.iter().find(|c| c.id == id).expect(id)
}

fn ctx(model: &EvaluatedModel) -> ProduceCtx<'_> {
    ProduceCtx {
        model,
        tolerance_mm: TOL,
    }
}

/// The forward ring as the producer builds it, in the body frame.
fn ring_tree(model: &EvaluatedModel) -> Node {
    let part = produce(&ctx(model), component(model, "ring_fwd")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(part.bodies.len(), 1);
    part.body_at(0, 0).unwrap()
}

/// The forward ring with its cut children subtracted, and the cut count.
fn cut_ring(model: &EvaluatedModel) -> (Node, u32) {
    assert_eq!(
        component(model, "vents").parent.as_deref(),
        Some("ring_fwd"),
        "R1.7: the cut is the ring's child"
    );
    cut_children(&ctx(model), component(model, "ring_fwd"), ring_tree(model))
        .unwrap_or_else(|e| panic!("{e}"))
}

fn options() -> MeshOptions {
    MeshOptions {
        tolerance_mm: TOL,
        segments: circle_segments(RING_OUTER, TOL),
    }
}

fn meshed(tree: &Node) -> MeshSolid {
    let solid = evaluate(tree, &options()).unwrap_or_else(|e| panic!("{e}"));
    // R4.8: the solid is still closed once rounded to f32.
    stl(&solid, "ring_fwd").unwrap_or_else(|e| panic!("{e}"));
    solid
}

/// R3.4: the mesh volume is within `2 x tolerance x area` of the analytic one.
fn within_bound(solid: &MeshSolid, analytic: f64) {
    let bound = 2.0 * TOL * solid.area;
    let off = (solid.volume - analytic).abs();
    assert!(
        off <= bound,
        "volume {} is {off} from {analytic}, bound {bound}",
        solid.volume
    );
}

fn annulus(outer: f64, inner: f64) -> f64 {
    PI * (outer * outer - inner * inner)
}

fn ring_volume() -> f64 {
    annulus(RING_OUTER, RING_BORE) * RING_LENGTH
}

/// The area two circles of radius `r` and `big` share, centres `d` apart,
/// when their edges cross.
fn lens(r: f64, big: f64, d: f64) -> f64 {
    let a = ((d * d + r * r - big * big) / (2.0 * d * r)).acos();
    let b = ((d * d + big * big - r * r) / (2.0 * d * big)).acos();
    let k = ((-d + r + big) * (d + r - big) * (d - r + big) * (d + r + big)).sqrt();
    r * r * a + big * big * b - 0.5 * k
}

/// The cutters of a cut tree, after checking its shape: a difference named
/// `<id>/cut` whose base is the uncut tree.
fn cutters<'a>(cut: &'a Node, base: &Node) -> &'a [Node] {
    assert_eq!(cut.id, format!("{}/cut", base.id));
    assert_eq!(cut.source, base.source);
    let Op::Difference {
        base: kept,
        cutters,
    } = &cut.op
    else {
        panic!("a cut part is a difference: {:?}", cut.op);
    };
    assert_eq!(**kept, *base, "the base is the uncut part, untouched");
    cutters
}

/// The x and radius box of a cutter's meridian, and its shift into the body
/// frame.
fn cutter_box(node: &Node) -> ([f64; 2], [f64; 2], [f64; 3]) {
    let (m, solid) = match &node.op {
        Op::Transform { m, child } => (*m, child.as_ref()),
        _ => (IDENTITY, node),
    };
    let Op::Revolve { profile } = &solid.op else {
        panic!("a disc cutter is a revolve: {:?}", solid.op);
    };
    let (lo, hi) = contour_box(profile);
    ([lo[0], hi[0]], [lo[1], hi[1]], [m[0][3], m[1][3], m[2][3]])
}

/// The cut ring keeps the ring's own size: nothing was added to the base.
fn keeps_the_ring_box(solid: &MeshSolid) {
    assert_eq!(solid.bbox.min[0], RING_FORE);
    assert_eq!(solid.bbox.max[0], RING_FORE + RING_LENGTH);
    for k in 1..3 {
        assert!((solid.bbox.min[k] + RING_OUTER).abs() < 0.05);
        assert!((solid.bbox.max[k] - RING_OUTER).abs() < 0.05);
    }
}

mod cut {
    use super::*;

    #[test]
    fn ring_with_vents_volume() {
        let model = kit();
        let base = ring_tree(&model);
        let (tree, count) = cut_ring(&model);
        assert_eq!(count, 3);

        // Three cutters, one per instance, each 1 mm past both faces of the
        // ring (its length is the ring's, so both ends are flush in the
        // model) and with the model's own diameter.
        let cutters = cutters(&tree, &base);
        assert_eq!(cutters.len(), 3);
        let centres = [[0.0, 33.0], [-28.578_838, -16.5], [28.578_838, -16.5]];
        for (n, (node, centre)) in cutters.iter().zip(centres).enumerate() {
            assert_eq!(node.id, format!("ring_fwd/cut/vents-{}", n + 1));
            assert_eq!(node.source.as_deref(), Some("vents"));
            let (x, r, shift) = cutter_box(node);
            assert_eq!(x, [RING_FORE - CUT_OVERSHOOT_MM, 321.0]);
            assert_eq!(r, [0.0, VENT_R]);
            assert_eq!(shift, [0.0, centre[0], centre[1]]);
        }
        // The plan's box of the part is still the ring's.
        assert_eq!(bounds(&tree, &IDENTITY), bounds(&base, &IDENTITY));

        let solid = meshed(&tree);
        assert_eq!(solid.parts, 1);
        assert_eq!(shell_count(&solid.positions, &solid.triangles), Ok(1));
        keeps_the_ring_box(&solid);
        // Every vertex is on one of the ring's two faces: the overshoot left
        // nothing behind.
        assert!(
            solid
                .positions
                .iter()
                .all(|p| p[0] == RING_FORE || p[0] == RING_FORE + RING_LENGTH)
        );

        let analytic = ring_volume() - 3.0 * PI * VENT_R * VENT_R * RING_LENGTH;
        assert!((analytic - 30_253.5).abs() < 0.05, "{analytic}");
        within_bound(&solid, analytic);
        println!(
            "ring_fwd with vents: {:.3} mm^3 against {analytic:.3}, bound {:.3}, {} triangles",
            solid.volume,
            2.0 * TOL * solid.area,
            solid.triangles.len()
        );
        let uncut = meshed(&base);
        let removed = uncut.volume - solid.volume;
        assert!((removed - 3.0 * PI * VENT_R * VENT_R * RING_LENGTH).abs() < 0.002 * removed);

        // The holes are where the model puts them, at the stated diameter:
        // the nearest material is on the hole's circle, never inside it.
        for centre in centres {
            let from = |p: &[f64; 3]| (p[1] - centre[0]).hypot(p[2] - centre[1]);
            let nearest = solid.positions.iter().map(from).fold(f64::MAX, f64::min);
            assert!((nearest - VENT_R).abs() < 1.0e-6, "{centre:?}: {nearest}");
        }
    }

    #[test]
    fn part_without_cut_children_is_unchanged() {
        let model = kit();
        let parent = component(&model, "ring_aft");
        let part = produce(&ctx(&model), parent).unwrap();
        let tree = part.body_at(0, 0).unwrap();
        let (same, count) = cut_children(&ctx(&model), parent, tree.clone()).unwrap();
        assert_eq!(count, 0);
        assert_eq!(same, tree);
        // The motor mount carries the rings, but they are not cuts.
        let parent = component(&model, "mount");
        let tree = produce(&ctx(&model), parent)
            .unwrap()
            .body_at(0, 0)
            .unwrap();
        let (same, count) = cut_children(&ctx(&model), parent, tree.clone()).unwrap();
        assert_eq!((count, &same), (0, &tree));
    }

    #[test]
    fn flush_cut_pocket_keeps_its_floor() {
        // Half as deep as the ring: flush with the fore face only. The fore
        // end goes 1 mm past it; the floor of the pocket stays at 317.
        let model = kit_with(
            "length = \"6 mm\"\nod = \"18 mm\"",
            "length = \"3 mm\"\nod = \"18 mm\"",
        );
        let base = ring_tree(&model);
        let (tree, count) = cut_ring(&model);
        assert_eq!(count, 3);
        for node in cutters(&tree, &base) {
            let (x, r, _) = cutter_box(node);
            assert_eq!(x, [313.0, 317.0]);
            assert_eq!(r, [0.0, VENT_R]);
        }
        let solid = meshed(&tree);
        assert_eq!(solid.parts, 1);
        keeps_the_ring_box(&solid);
        within_bound(&solid, ring_volume() - 3.0 * PI * VENT_R * VENT_R * 3.0);
        // Floors at 317 exactly, and nothing else between the faces.
        assert!(solid.positions.iter().any(|p| p[0] == 317.0));
        assert!(
            solid
                .positions
                .iter()
                .all(|p| [RING_FORE, 317.0, 320.0].contains(&p[0]))
        );
    }

    #[test]
    fn flush_cut_on_the_axis_passes_the_outer_surface_and_the_bore() {
        // A rebate: flush with the fore face and the outer surface.
        let model = kit_coaxial_cut(94.0, 80.0, 3.0);
        let base = ring_tree(&model);
        let (tree, count) = cut_ring(&model);
        assert_eq!(count, 1);
        let [node] = cutters(&tree, &base) else {
            panic!("one cutter");
        };
        assert_eq!(node.id, "ring_fwd/cut/vents-1");
        assert!(
            matches!(node.op, Op::Revolve { .. }),
            "on the axis: no transform"
        );
        let (x, r, _) = cutter_box(node);
        assert_eq!((x, r), ([313.0, 317.0], [40.0, 48.0]));
        let solid = meshed(&tree);
        assert_eq!(solid.parts, 1);
        keeps_the_ring_box(&solid);
        within_bound(&solid, ring_volume() - annulus(47.0, 40.0) * 3.0);

        // A counterbore right through: flush with both faces and the bore.
        let model = kit_coaxial_cut(50.0, 38.0, 6.0);
        let base = ring_tree(&model);
        let (tree, count) = cut_ring(&model);
        assert_eq!(count, 1);
        let [node] = cutters(&tree, &base) else {
            panic!("one cutter");
        };
        let (x, r, _) = cutter_box(node);
        assert_eq!((x, r), ([313.0, 321.0], [18.0, 25.0]));
        let solid = meshed(&tree);
        assert_eq!(solid.parts, 1);
        keeps_the_ring_box(&solid);
        within_bound(&solid, annulus(47.0, 25.0) * RING_LENGTH);
        // The bore is now 50 across, on the ring's own polygon.
        let nearest = solid
            .positions
            .iter()
            .map(|p| p[1].hypot(p[2]))
            .fold(f64::MAX, f64::min);
        assert!((nearest - 25.0).abs() < 1.0e-9, "{nearest}");
    }

    #[test]
    fn cutter_bore_keeps_what_is_inside_it() {
        // Deviation 5: a ring-shaped cutter removes its wall. Through the
        // whole length that leaves two rings, one inside the other.
        let model = kit_coaxial_cut(70.0, 60.0, 6.0);
        let base = ring_tree(&model);
        let (tree, count) = cut_ring(&model);
        assert_eq!(count, 1);
        let [node] = cutters(&tree, &base) else {
            panic!("one cutter");
        };
        let (x, r, _) = cutter_box(node);
        assert_eq!((x, r), ([313.0, 321.0], [30.0, 35.0]));
        let solid = meshed(&tree);
        assert_eq!(solid.parts, 2);
        within_bound(&solid, ring_volume() - annulus(35.0, 30.0) * RING_LENGTH);
    }

    #[test]
    fn hole_through_the_outer_surface_is_a_notch() {
        // Centres 42 out: each hole crosses the outer surface, which it has
        // no face in. The ends still overshoot.
        let model = kit_vents_at(42.0);
        let base = ring_tree(&model);
        let (tree, count) = cut_ring(&model);
        assert_eq!(count, 3);
        for node in cutters(&tree, &base) {
            let (x, r, _) = cutter_box(node);
            assert_eq!((x, r), ([313.0, 321.0], [0.0, VENT_R]));
        }
        let solid = meshed(&tree);
        assert_eq!(solid.parts, 1);
        // The first notch takes the ring's top (+Z) with it; its length and
        // its width across the other two notches stay.
        assert_eq!(solid.bbox.min[0], RING_FORE);
        assert_eq!(solid.bbox.max[0], RING_FORE + RING_LENGTH);
        assert!((solid.bbox.min[2] + RING_OUTER).abs() < 0.05);
        // The two circles cross at this height.
        let shoulder = (42.0 * 42.0 + RING_OUTER * RING_OUTER - VENT_R * VENT_R) / (2.0 * 42.0);
        assert!(
            (solid.bbox.max[2] - shoulder).abs() < 0.05,
            "{:?}",
            solid.bbox
        );
        let removed = 3.0 * lens(VENT_R, RING_OUTER, 42.0) * RING_LENGTH;
        within_bound(&solid, ring_volume() - removed);
    }

    #[test]
    fn tangent_hole_is_a_typed_error_naming_the_part() {
        // F5. 28 out: each hole touches the bore along a line. 38 out: each
        // touches the outer surface from inside. The wall left along that
        // line has no thickness, so the ring is no solid: within
        // CUT_REACH_MM of touching, the cut is refused in plain words that
        // name the part and the cut, never a mesh check or a kernel message.
        for (radial, face) in [
            (RING_BORE + VENT_R, "bore"),
            (RING_OUTER - VENT_R, "outer surface"),
        ] {
            for d in [0.0, 1.0e-9, -1.0e-9, 1.0e-6, -1.0e-6, 1.0e-4, -1.0e-4] {
                let model = kit_vents_at(radial + d);
                let err = cut_children(
                    &ctx(&model),
                    component(&model, "ring_fwd"),
                    ring_tree(&model),
                )
                .unwrap_err();
                let case = format!("holes {radial}{d:+e} mm out: {err}");
                assert_eq!(err.kind, SolidErrorKind::ZeroThickness, "{case}");
                assert_eq!(err.component.as_deref(), Some("ring_fwd"), "{case}");
                assert_eq!(err.node.as_deref(), Some("ring_fwd/cut/vents-1"), "{case}");
                assert!(
                    err.message.starts_with(&format!(
                        "the cut `vents` only touches the {face} of `ring_fwd` along a line"
                    )),
                    "{case}"
                );
                assert!(!err.message.contains("triangle"), "{case}");
            }
        }
        // A hundredth of a millimetre clear of either surface, or into it,
        // is a wall or an opening the model asked for: a checked solid of
        // the model's volume, three holes out.
        let analytic = ring_volume() - 3.0 * PI * VENT_R * VENT_R * RING_LENGTH;
        for radial in [RING_BORE + VENT_R, RING_OUTER - VENT_R] {
            for d in [1.0e-2, -1.0e-2] {
                let model = kit_vents_at(radial + d);
                let (tree, count) = cut_ring(&model);
                assert_eq!(count, 3);
                let solid = meshed(&tree);
                assert_eq!(solid.parts, 1, "holes {radial}{d:+} mm out");
                keeps_the_ring_box(&solid);
                within_bound(&solid, analytic);
            }
        }
        // A hole that touches the outer surface from outside removes
        // nothing: it is left out, and the ring is the ring.
        let model = kit_vents_at(RING_OUTER + VENT_R);
        let base = ring_tree(&model);
        let (tree, count) = cut_ring(&model);
        assert_eq!((count, &tree), (0, &base));
    }

    #[test]
    fn hole_as_deep_as_the_ring_is_thick_goes_through_or_stops_short() {
        // The kit's vents are exactly as long as the ring is thick. A hair
        // either way still runs out through both faces (CUT_REACH_MM); a
        // hundredth short is a blind pocket with a floor that thick.
        let vents = "length = \"6 mm\"\nod = \"18 mm\"";
        for d in [
            0.0, 1.0e-9, -1.0e-9, 1.0e-6, -1.0e-6, 1.0e-4, -1.0e-4, 1.0e-2, -1.0e-2,
        ] {
            let model = kit_with(
                vents,
                &vents.replace("6 mm", &format!("{} mm", RING_LENGTH + d)),
            );
            let (tree, count) = cut_ring(&model);
            assert_eq!(count, 3, "{d:+e}");
            let solid = meshed(&tree);
            assert_eq!(solid.parts, 1, "{d:+e}");
            keeps_the_ring_box(&solid);
            let depth = if d < -CUT_REACH_MM {
                RING_LENGTH + d
            } else {
                RING_LENGTH
            };
            within_bound(&solid, ring_volume() - 3.0 * PI * VENT_R * VENT_R * depth);
        }
    }

    #[test]
    fn cut_that_only_touches_or_misses_is_left_out() {
        // Behind the ring, fore face on the ring's aft face.
        let to = VENTS_AT.replace("at = \"fore\"", "at = \"fore\", offset = \"6 mm\"");
        let model = kit_with(VENTS_AT, &to);
        let vents = component(&model, "vents");
        assert!((vents.x_fore - 0.320).abs() < 1.0e-9, "{}", vents.x_fore);
        let base = ring_tree(&model);
        let (tree, count) = cut_ring(&model);
        assert_eq!((count, &tree), (0, &base));
        // Inside the bore, off the axis.
        let model = kit_vents_at(5.0);
        let base = ring_tree(&model);
        let (tree, count) = cut_ring(&model);
        assert_eq!((count, &tree), (0, &base));
    }

    #[test]
    fn cut_with_no_solid_is_an_error_naming_it() {
        // A cut is never dropped silently: a disc with no diameter fails
        // the ring's export and names the cut.
        let mut model = kit();
        let vents = model
            .components
            .iter_mut()
            .find(|c| c.id == "vents")
            .unwrap();
        vents.shape = EvalShape::Bulkhead {
            length: 0.006,
            od: 0.0,
        };
        let err = cut_children(
            &ctx(&model),
            component(&model, "ring_fwd"),
            ring_tree(&model),
        )
        .unwrap_err();
        // The part asked for is the ring: the error names it, and its cut.
        assert_eq!(err.kind, SolidErrorKind::NotExportable);
        assert_eq!(err.component.as_deref(), Some("ring_fwd"));
        assert_eq!(err.node.as_deref(), Some("ring_fwd/cut/vents"));
        assert!(
            err.message.starts_with("its cut `vents` has no solid: "),
            "{err}"
        );
        assert!(err.in_cut());
        // The whole rocket refuses too: the ring has a solid, so it is not
        // left out as a part that has none.
        let whole = rw_solid::plan::plan_rocket(
            &model,
            &rw_solid::PartRequest {
                format: rw_solid::PartFormat::Stl,
                ..rw_solid::PartRequest::default()
            },
            rw_solid::BuildCaps::default(),
        )
        .unwrap_err();
        assert_eq!(whole.kind, SolidErrorKind::NotExportable);
        assert_eq!(whole.component.as_deref(), Some("ring_fwd"));
        assert!(whole.in_cut(), "{whole}");
    }
}

/// The kit with the vents replaced by a recess and a cut of that recess:
/// `tool` is a cut inner tube (od 70, id 50, 3 deep) into the forward ring's
/// fore face, and `pin` is a cut disc of diameter 8, 3 long, attached to the
/// tool's inner anchor 30 mm off the axis, so inside the tool's wall.
fn kit_nested_cut() -> EvaluatedModel {
    let vents = &KIT[KIT.find("[c.vents]").unwrap()..KIT.find("[c.boattail]").unwrap()];
    let tables = "[c.tool]\ntype = \"inner_tube\"\nname = \"Recess\"\n\
         attach = { to = \"ring_fwd.fore\", at = \"fore\" }\ncut = true\n\
         length = \"3 mm\"\nod = \"70 mm\"\nid = \"50 mm\"\n\n\
         [c.pin]\ntype = \"bulkhead\"\nname = \"Pin\"\n\
         attach = { to = \"tool.inner\", at = \"fore\", radial = \"30 mm\" }\ncut = true\n\
         length = \"3 mm\"\nod = \"8 mm\"\n\n";
    model_of(&KIT.replacen(vents, tables, 1))
}

mod nested_cut {
    use super::*;

    /// C5: a cut of a cut. The model gives it no single meaning: mass
    /// subtracts both (`rw-mass` scales every cut by -1 whatever its
    /// parent), and the viewport's cut preview leaves `pin` out (its parent
    /// is a cutter, which is not drawn). Neither the forward ring less the
    /// recess (what the export made, silently dropping `pin`) nor the ring
    /// less the recess with a post left standing is the model's solid, so
    /// the export refuses it with a typed error naming `pin`.
    #[test]
    fn cut_of_a_cut_is_a_typed_error_naming_it() {
        let model = kit_nested_cut();
        assert!(
            model
                .diagnostics
                .iter()
                .all(|d| !d.code.starts_with("RW-E")),
            "{:#?}",
            model.diagnostics
        );
        assert_eq!(
            component(&model, "tool").parent.as_deref(),
            Some("ring_fwd")
        );
        assert_eq!(component(&model, "pin").parent.as_deref(), Some("tool"));
        let err = cut_children(
            &ctx(&model),
            component(&model, "ring_fwd"),
            ring_tree(&model),
        )
        .unwrap_err();
        assert_eq!(err.kind, SolidErrorKind::Unsupported, "{err}");
        assert_eq!(err.component.as_deref(), Some("pin"), "{err}");
        assert!(err.message.contains("`tool`"), "{err}");
    }
}

/// The kit with a small disc (diameter 10, 6 long) 40 mm off the axis in
/// the body tube, and the vents replaced by a disc of diameter 80 on the
/// rocket's axis, cut from the small one, fore faces flush.
fn kit_large_cutter() -> EvaluatedModel {
    let vents = &KIT[KIT.find("[c.vents]").unwrap()..KIT.find("[c.boattail]").unwrap()];
    let tables = "[c.post]\ntype = \"bulkhead\"\nname = \"Post\"\n\
         attach = { to = \"body.fore\", at = \"fore\", offset = \"20 mm\", radial = \"40 mm\" }\n\
         length = \"6 mm\"\nod = \"10 mm\"\n\n\
         [c.vents]\ntype = \"bulkhead\"\nname = \"Big cut\"\n\
         attach = { to = \"post.fore\", at = \"fore\" }\ncut = true\n\
         length = \"6 mm\"\nod = \"80 mm\"\n\n";
    model_of(&KIT.replacen(vents, tables, 1))
}

mod segments {
    use super::*;
    use rw_solid::place::Placement;
    use rw_solid::plan::{PartFormat, PartRequest};
    use rw_solid::{BuildCaps, plan};

    /// C8: the cutter's radius (40) is eight times the part's (5). Its
    /// polygon must hold the tolerance as the part's own does, so no
    /// material is left inside the cutter's true circle by more than the
    /// tolerance: every vertex and every edge midpoint of the result is at
    /// least `40 - tolerance` from the axis.
    #[test]
    fn cut_by_a_larger_cutter_holds_the_tolerance_on_the_cutter() {
        let model = kit_large_cutter();
        assert!(
            model
                .diagnostics
                .iter()
                .all(|d| !d.code.starts_with("RW-E")),
            "{:#?}",
            model.diagnostics
        );
        assert_eq!(component(&model, "vents").parent.as_deref(), Some("post"));
        for tol in [0.005, 0.01, 0.05] {
            let p = plan(
                &model,
                &PartRequest {
                    components: vec!["post".to_string()],
                    format: PartFormat::Stl,
                    placement: Some(Placement::Design),
                    tolerance: Some(tol / 1000.0),
                    ..PartRequest::default()
                },
                BuildCaps::default(),
            )
            .unwrap_or_else(|e| panic!("{e}"));
            let s = &p.solids[0];
            assert_eq!(s.cuts, 1);
            let solid = evaluate(
                &s.placed(),
                &MeshOptions {
                    tolerance_mm: tol,
                    segments: s.segments,
                },
            )
            .unwrap_or_else(|e| panic!("{e}"));
            let r = |p: [f64; 3]| p[1].hypot(p[2]);
            let mut nearest = f64::MAX;
            for t in &solid.triangles {
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    let (a, b) = (solid.positions[a as usize], solid.positions[b as usize]);
                    let mid = [
                        0.5 * (a[0] + b[0]),
                        0.5 * (a[1] + b[1]),
                        0.5 * (a[2] + b[2]),
                    ];
                    nearest = nearest.min(r(a)).min(r(mid));
                }
            }
            assert!(
                nearest >= 40.0 - tol - 1.0e-9,
                "tolerance {tol}: material {nearest} from the axis, inside the cutter's \
                 radius 40 by {} ({} segments; {} hold the tolerance at radius 40)",
                40.0 - nearest,
                s.segments,
                circle_segments(40.0, tol)
            );
        }
    }

    /// A transition, its fore end at 0, and a cut bulkhead on it: `parent`
    /// and `cut` hold their shape and attach lines.
    fn on_transition(parent: &str, cut: &str) -> EvaluatedModel {
        model_of(&format!(
            "schema = 1\nname = \"Taper\"\n\n[c.t]\ntype = \"transition\"\nshape = \"conical\"\n{parent}\n\n\
             [c.notch]\ntype = \"bulkhead\"\ncut = true\n{cut}\n"
        ))
    }

    /// The transition with its cuts, meshed: the cut count and the solid.
    fn cut_transition(model: &EvaluatedModel) -> Result<(u32, MeshSolid), rw_solid::SolidError> {
        let t = component(model, "t");
        assert_eq!(
            component(model, "notch").parent.as_deref(),
            Some("t"),
            "{:#?}",
            model.diagnostics
        );
        let part = produce(&ctx(model), t).unwrap_or_else(|e| panic!("{e}"));
        let tree = part.body_at(0, 0).unwrap();
        let (cut, count) = cut_children(&ctx(model), t, tree)?;
        let opts = MeshOptions {
            tolerance_mm: TOL,
            segments: circle_segments(45.0, TOL),
        };
        let solid = evaluate(&cut, &opts).unwrap_or_else(|e| panic!("{e}"));
        stl(&solid, "t").unwrap_or_else(|e| panic!("{e}"));
        Ok((count, solid))
    }

    #[test]
    fn tangency_is_judged_where_cutter_and_wall_meet() {
        // A solid cone 40 mm to 80 mm in 100 mm, and a 10 mm cut
        // 35 mm out from 60 mm to 80 mm: its far side (40 mm) only equals
        // the cone's radius at 100 mm, past the cutter; over the cutter the
        // wall runs from 32 mm to 36 mm, so it is an open notch. Narrowing
        // aft, the same notch from 20 mm to 40 mm.
        let solid_cone = |fore: u32, aft: u32| {
            format!(
                "length = \"100 mm\"\nfore_od = \"{fore} mm\"\naft_od = \"{aft} mm\"\nthickness = \"0 mm\""
            )
        };
        let notch = |at: u32, radial: &str, od: &str| {
            format!(
                "attach = {{ to = \"t.fore\", at = \"fore\", offset = \"{at} mm\", radial = \"{radial} mm\" }}\n\
                 length = \"20 mm\"\nod = \"{od} mm\""
            )
        };
        let whole = {
            let model = on_transition(&solid_cone(40, 80), &notch(60, "35", "10"));
            let part = produce(&ctx(&model), component(&model, "t")).unwrap();
            evaluate(
                &part.body_at(0, 0).unwrap(),
                &MeshOptions {
                    tolerance_mm: TOL,
                    segments: circle_segments(45.0, TOL),
                },
            )
            .unwrap()
            .volume
        };
        for (cone, at) in [((40, 80), 60), ((80, 40), 20)] {
            let model = on_transition(&solid_cone(cone.0, cone.1), &notch(at, "35", "10"));
            let (count, solid) = cut_transition(&model)
                .unwrap_or_else(|e| panic!("{cone:?}: an open notch is refused: {e}"));
            assert_eq!(count, 1, "{cone:?}");
            assert_eq!(solid.parts, 1, "{cone:?}");
            assert!(
                solid.volume < whole - 100.0,
                "{cone:?}: {} of {whole}",
                solid.volume
            );
        }
        // The other surface: a 2 mm wall, and a 20 mm cut 28 mm out, whose
        // near side (18 mm) is the bore's least radius, at the fore end;
        // from 60 mm to 80 mm the bore is far wider, and the cut opens the
        // wall through.
        let hollow =
            "length = \"100 mm\"\nfore_od = \"40 mm\"\naft_od = \"80 mm\"\nthickness = \"2 mm\"";
        let model = on_transition(hollow, &notch(60, "28", "20"));
        let t = component(&model, "t");
        let section = rw_solid::produce::revolved::section(t, TOL).unwrap();
        let (lo, _) = contour_box(&section[0]);
        // The section is in metres.
        let radial = lo[1] * 1000.0 + 10.0;
        let model = on_transition(hollow, &notch(60, &format!("{radial}"), "20"));
        let (count, solid) = cut_transition(&model)
            .unwrap_or_else(|e| panic!("a cut through a tapered wall is refused: {e}"));
        assert_eq!((count, solid.parts), (1, 1));
        // Where the wall does run along the cutter, it is still refused: a
        // 10 mm cut 30 mm out along a 70 mm aft shoulder (radius 35 mm),
        // and one 38 mm out whose near side runs along the 33 mm bore of a
        // 2 mm thick shoulder.
        let shouldered = |wall: &str| {
            format!(
                "{}\naft_shoulder = {{ length = \"30 mm\", od = \"70 mm\", thickness = \"{wall} mm\" }}",
                solid_cone(40, 80)
            )
        };
        for (wall, radial, face) in [("0", "30", "outer surface"), ("2", "38", "bore")] {
            let model = on_transition(&shouldered(wall), &notch(105, radial, "10"));
            let err = cut_transition(&model).unwrap_err();
            assert_eq!(err.kind, SolidErrorKind::ZeroThickness, "{err}");
            assert_eq!(err.component.as_deref(), Some("t"), "{err}");
            assert!(err.message.contains(face), "{err}");
        }
    }

    /// A cutter whose side crosses a curved wall cuts an ordinary notch,
    /// however closely the samples of the two curves fall about the
    /// crossing: an ogive transition 60 mm to 80 mm in 100 mm, 3 mm thick,
    /// and a 10 mm cut 40 mm long from 40 mm aft, its far side (38 mm out)
    /// crossing the outer wall near 55.1 mm, its near side in the bore. The
    /// same cut on a straight cone, and the cut moved out and in by steps
    /// of a hundredth of a millimetre, are notches too.
    #[test]
    fn a_cut_that_crosses_a_curved_wall_is_a_notch() {
        let model = |shape: &str, radial: f64| {
            model_of(&format!(
                "schema = 1\nname = \"Taper\"\n\n[c.t]\ntype = \"transition\"\n{shape}\n\
                 length = \"100 mm\"\nfore_od = \"60 mm\"\naft_od = \"80 mm\"\nthickness = \"3 mm\"\n\n\
                 [c.notch]\ntype = \"bulkhead\"\ncut = true\n\
                 attach = {{ to = \"t.fore\", at = \"fore\", offset = \"40 mm\", radial = \"{radial} mm\" }}\n\
                 length = \"40 mm\"\nod = \"10 mm\"\n"
            ))
        };
        for shape in [
            "shape = \"ogive\"\nshape_param = 1.0",
            "shape = \"conical\"",
        ] {
            for k in -3..=3 {
                let radial = 33.0 + 0.01 * f64::from(k);
                let m = model(shape, radial);
                let (count, solid) = cut_transition(&m).unwrap_or_else(|e| {
                    panic!("{shape}, {radial} mm out: an open notch is refused: {e}")
                });
                assert_eq!((count, solid.parts), (1, 1), "{shape}, {radial} mm out");
            }
        }
    }
}
