//! Merged export on the printable kit (`fixtures/printable-kit`): a
//! selection goes through `fuse::merge`, the union through the mesh backend,
//! and the result is held against the kit's closed-form volumes and
//! connected-part counts (R2.3, R2.4, R2.5). The model is evaluated from the
//! fixture's source, embedded at compile time.

use std::f64::consts::PI;

use rw_geom::segments::circle_segments;
use rw_model::{
    EvalOptions, EvalShape, EvaluatedModel, SourceSet, eval, parse_source_with_warnings,
};
use rw_solid::fuse::{Merged, check_merged, merge};
use rw_solid::mesh::check::shell_count;
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::place::Rest;
use rw_solid::produce::ProduceCtx;
use rw_solid::tree::{
    Contour2, IDENTITY, Mat34, Node, Op, Region2, Seg2, apply, bounds, compose, rot_x, snap_angle,
    translation,
};
use rw_solid::write::stl::stl;
use rw_solid::{Placement, SolidErrorKind, Topology};

const TOL: f64 = 0.01;

const KIT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/printable-kit/rocket.rw.toml"
));

/// The kit's body tube starts where its 180 mm nose cone ends.
const BODY_FORE: f64 = 180.0;
/// The kit's fin root leading edge, 130 mm down the body.
const FIN_STATION: f64 = BODY_FORE + 130.0;

fn model_of(text: &str, components: usize) -> EvaluatedModel {
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    let model = eval(&set, &EvalOptions::default());
    assert_eq!(
        model.components.len(),
        components,
        "{:#?}",
        model.diagnostics
    );
    model
}

fn kit() -> EvaluatedModel {
    model_of(KIT, 14)
}

fn merged(model: &EvaluatedModel, ids: &[&str]) -> Merged {
    let ctx = ProduceCtx {
        model,
        tolerance_mm: TOL,
    };
    let ids: Vec<String> = ids.iter().map(|s| (*s).to_string()).collect();
    merge(&ctx, &ids, true, 0.0).unwrap_or_else(|e| panic!("{e}"))
}

/// The options a plan gives a merged solid: the segment count of its
/// largest coaxial radius.
fn options(m: &Merged) -> MeshOptions {
    let radius = m.coaxial_radius_mm.expect("a coaxial member");
    MeshOptions {
        tolerance_mm: TOL,
        segments: circle_segments(radius, TOL),
    }
}

fn meshed(tree: &Node, opts: &MeshOptions) -> MeshSolid {
    evaluate(tree, opts).unwrap_or_else(|e| panic!("{e}"))
}

/// The merged solid in `print` placement, evaluated and checked as a merge.
fn printed(m: &Merged) -> (Node, Mat34, MeshSolid) {
    let place = m.place(Placement::Print).unwrap();
    let placed = m.tree.clone().moved(place);
    let opts = options(m);
    let solid = meshed(&placed, &opts);
    check_merged(&placed, &solid, &opts).unwrap_or_else(|e| panic!("{e}"));
    (placed, place, solid)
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

fn tube_volume(od: f64, bore: f64, length: f64) -> f64 {
    PI * 0.25 * (od * od - bore * bore) * length
}

/// The area between a circle of radius `r` and its tangent line, over a
/// width `2 h` centred on the point of contact: the sliver a flat fin root
/// `2 h` thick leaves over a round tube.
fn tangent_gap(r: f64, h: f64) -> f64 {
    2.0 * h * r - h * (r * r - h * h).sqrt() - r * r * (h / r).asin()
}

/// A box in the body frame under fin `k` of three (0 on +Y): `x` along the
/// chord from the root leading edge, `y` up from the root, `z` across the
/// thickness.
fn probe(k: u32, x: [f64; 2], y: [f64; 2], z: [f64; 2]) -> Node {
    let outer = Contour2::Path {
        start: [x[0], y[0]],
        segs: vec![
            Seg2::Line { to: [x[1], y[0]] },
            Seg2::Line { to: [x[1], y[1]] },
            Seg2::Line { to: [x[0], y[1]] },
            Seg2::Line { to: [x[0], y[0]] },
        ],
    };
    let plate = Node::new(
        "probe/plate",
        None,
        Op::Extrude {
            region: Region2 {
                outer,
                holes: Vec::new(),
            },
            height: z[1] - z[0],
        },
    );
    let roll = rot_x(snap_angle(2.0 * PI * f64::from(k) / 3.0));
    let m = compose(
        &translation([FIN_STATION, 0.0, 0.0]),
        &compose(&roll, &translation([0.0, 49.0, z[0]])),
    );
    Node::new(
        "probe",
        None,
        Op::Transform {
            m,
            child: Box::new(plate),
        },
    )
}

/// The volume `tree` and `probe` share, 0 when they share none.
fn shared_volume(tree: &Node, probe: Node, opts: &MeshOptions) -> f64 {
    let both = Node::new("shared", None, Op::Intersection(vec![tree.clone(), probe]));
    match evaluate(&both, opts) {
        Ok(solid) => solid.volume,
        Err(e) if e.kind == SolidErrorKind::NotExportable => 0.0,
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn fuse_kit_body_and_fins_are_one_part_of_196247_mm3() {
    let model = kit();
    let m = merged(&model, &["body", "fins"]);
    assert_eq!(m.name, "body-merged");
    assert_eq!(m.tree.id, "body-merged");
    assert_eq!(m.tree.source.as_deref(), Some("body"));
    assert_eq!(m.component_ids, ["body", "fins"]);
    assert_eq!(m.expect, Topology::SIMPLE);
    assert_eq!(m.rest, Rest::AftDown);
    assert_eq!(m.coaxial_radius_mm, Some(49.0));
    // The fins are in the same solid: they keep their tabs and the body
    // gets no slot.
    assert_eq!((m.cuts, m.tab_slots), (0, 0));

    // The body, then every fin (R2.4) with its root block after it.
    let Op::Union(operands) = &m.tree.op else {
        panic!("a merge is a union");
    };
    let ids: Vec<&str> = operands.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "body",
            "fins/instance-1",
            "fins/fuse-1",
            "fins/instance-2",
            "fins/fuse-2",
            "fins/instance-3",
            "fins/fuse-3",
        ]
    );
    assert_eq!(operands[0].source.as_deref(), Some("body"));
    assert!(
        operands[1..]
            .iter()
            .all(|n| n.source.as_deref() == Some("fins"))
    );
    // Each block sits under its fin's whole 100 mm root, 3 mm wide, and goes
    // 1 mm down: half the body's 2 mm wall.
    for pair in operands[1..].chunks(2) {
        let (Op::Transform { m: fin, .. }, Op::Transform { m: block, child }) =
            (&pair[0].op, &pair[1].op)
        else {
            panic!("a fin and its block are placed by one transform each");
        };
        assert_eq!(fin, block);
        let b = bounds(child, &IDENTITY).unwrap();
        assert_eq!(b.min, [0.0, -1.0, -1.5]);
        assert_eq!(b.max, [100.0, 0.0, 1.5]);
    }

    // Design placement is the body frame.
    assert_eq!(m.place(Placement::Design).unwrap(), IDENTITY);
    let opts = options(&m);
    let design = meshed(&m.tree, &opts);
    check_merged(&m.tree, &design, &opts).unwrap();
    assert_eq!(design.parts, 1);
    assert_eq!(design.bbox.min[0], BODY_FORE);
    assert_eq!(design.bbox.max[0], BODY_FORE + 240.0);

    // The closed form: the tube, three planforms, the part of each tab
    // inside the bore (the wall swallows the rest), and the sliver between
    // each flat root and the round tube along the whole chord.
    let half = 1.5;
    let tab_in_bore = 60.0 * (3.0 * 2.0 - tangent_gap(47.0, half));
    let sliver = 100.0 * tangent_gap(49.0, half);
    let analytic = tube_volume(98.0, 94.0, 240.0)
        + 3.0 * (0.5 * (100.0 + 40.0) * 80.0 * 3.0)
        + 3.0 * (tab_in_bore + sliver);
    assert!((analytic - 196_247.2).abs() < 0.05, "{analytic}");
    within_bound(&design, analytic);
    // The inscribed tube is some 39 mm^3 short of the round one.
    assert!(
        (design.volume - 196_247.2).abs() < 60.0 && design.volume < analytic,
        "{}",
        design.volume
    );

    // The root block is there along the whole chord, not just at the tab:
    // 5 mm from each end of the root, at the fin's face, the corner between
    // the flat root and the round tube is filled on every fin.
    for k in 0..3 {
        for x in [[2.0, 8.0], [92.0, 98.0]] {
            let p = probe(k, x, [-0.012, -0.002], [1.2, 1.45]);
            let filled = shared_volume(&m.tree, p.clone(), &opts);
            assert!(
                (filled - 6.0 * 0.01 * 0.25).abs() < 1e-6,
                "fin {k}: {filled}"
            );
            // And the tube alone does not reach there.
            let tube = Node::new("tube", None, Op::Union(vec![operands[0].clone()]));
            assert_eq!(shared_volume(&tube, p, &opts), 0.0);
        }
    }
    // The tab goes through the wall into the bore: 3.5 mm under the root,
    // mid chord, is solid; beside the tab it is not.
    for k in 0..3 {
        let in_bore = [-3.9, -2.1];
        let under_tab = probe(k, [40.0, 60.0], in_bore, [-1.0, 1.0]);
        let filled = shared_volume(&m.tree, under_tab, &opts);
        assert!(
            (filled - 20.0 * 1.8 * 2.0).abs() < 1e-6,
            "fin {k}: {filled}"
        );
        let beside = probe(k, [5.0, 15.0], in_bore, [-1.0, 1.0]);
        assert_eq!(shared_volume(&m.tree, beside, &opts), 0.0);
    }
    // The planform above the root is unchanged: nothing ahead of the swept
    // leading edge.
    let ahead = probe(0, [-0.5, 2.0], [5.0, 6.0], [-1.0, 1.0]);
    assert_eq!(shared_volume(&m.tree, ahead, &opts), 0.0);
}

#[test]
fn fuse_kit_fin_can_stands_on_its_aft_end() {
    let model = kit();
    let m = merged(&model, &["body", "fins"]);
    let (placed, place, solid) = printed(&m);
    assert_eq!(solid.parts, 1);
    assert_eq!(counted(&solid), Topology::SIMPLE);

    // On the bed, centred, 240 mm tall.
    assert_eq!(solid.bbox.min[2], 0.0);
    assert_eq!(solid.bbox.max[2], 240.0);
    for axis in 0..2 {
        assert!((solid.bbox.min[axis] + solid.bbox.max[axis]).abs() < 1e-9);
    }
    // The aft end is the one that is down, by a quarter turn about Y and
    // nothing else: the body's Y axis is still Y.
    let aft = apply(&place, [BODY_FORE + 240.0, 0.0, 0.0]);
    let fore = apply(&place, [BODY_FORE, 0.0, 0.0]);
    assert!(aft[2].abs() < 1e-9 && (fore[2] - 240.0).abs() < 1e-9);
    assert_eq!((aft[0], aft[1]), (fore[0], fore[1]));
    let y = apply(&place, [BODY_FORE, 1.0, 0.0]);
    assert!((y[1] - fore[1] - 1.0).abs() < 1e-12 && (y[0] - fore[0]).abs() < 1e-12);
    // The first fin reaches 129 mm from the axis along +Y, the other two
    // half that the other way: 193.5 mm in all, plus the half thickness the
    // turned fins add.
    let size = solid.bbox.size();
    let lean = 1.5 * (PI / 6.0).cos();
    assert!((size[1] - (129.0 + 64.5 + lean)).abs() < 1e-6, "{size:?}");
    // The plan's own box is the mesh's box.
    let boxed = bounds(&m.tree, &place).unwrap();
    for k in 0..3 {
        assert!((boxed.min[k] - solid.bbox.min[k]).abs() < 1e-9);
        assert!((boxed.max[k] - solid.bbox.max[k]).abs() < 1e-9);
    }

    // The same triangles as in the body frame, and a file a slicer takes.
    let design = meshed(&m.tree, &options(&m));
    assert_eq!(design.triangles.len(), solid.triangles.len());
    assert!((design.volume - solid.volume).abs() < 1e-6);
    let file = stl(&solid, &m.name).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(file.triangles as usize, solid.triangles.len());
    let _ = placed;
}

/// The kit with its square fins changed: `from` in the fin table replaced
/// by `to`.
fn kit_with_fins(from: &str, to: &str) -> EvaluatedModel {
    assert!(KIT.contains(from), "{from}");
    model_of(&KIT.replacen(from, to, 1), 14)
}

const TAB: &str = r#"tab = { height = "4 mm", length = "60 mm", offset = "20 mm" }"#;

#[test]
fn fuse_fins_without_a_tab_are_joined_by_the_root_alone() {
    // No tab reaches into the wall: the fin meets its root block face to
    // face, and the block is what shares volume with the tube.
    let model = kit_with_fins(TAB, "");
    let m = merged(&model, &["body", "fins"]);
    let (_, _, solid) = printed(&m);
    assert_eq!(solid.parts, 1);
    let analytic = tube_volume(98.0, 94.0, 240.0)
        + 3.0 * (0.5 * (100.0 + 40.0) * 80.0 * 3.0)
        + 3.0 * 100.0 * tangent_gap(49.0, 1.5);
    within_bound(&solid, analytic);
    assert!((solid.volume - analytic).abs() < 60.0, "{}", solid.volume);
    stl(&solid, &m.name).unwrap_or_else(|e| panic!("{e}"));
    // The bore is clear: the block stops half way through the wall.
    let opts = options(&m);
    for k in 0..3 {
        let in_wall = probe(k, [40.0, 60.0], [-0.9, -0.1], [-1.0, 1.0]);
        let filled = shared_volume(&m.tree, in_wall, &opts);
        assert!(
            (filled - 20.0 * 0.8 * 2.0).abs() < 1e-6,
            "fin {k}: {filled}"
        );
        let in_bore = probe(k, [40.0, 60.0], [-3.9, -2.1], [-1.0, 1.0]);
        assert_eq!(shared_volume(&m.tree, in_bore, &opts), 0.0);
    }
}

#[test]
fn fuse_canted_fins_are_one_part_with_their_body() {
    // Cant turns each fin about its span axis; the root block turns with it
    // and still reaches into the wall along the whole chord.
    for tab in [TAB, ""] {
        let model = kit_with_fins(TAB, &format!("cant = \"5 deg\"\n{tab}"));
        let fins = model.components.iter().find(|c| c.id == "fins").unwrap();
        let EvalShape::TrapezoidalFinSet { fins, .. } = &fins.shape else {
            panic!("the kit's fins are trapezoidal");
        };
        assert!((fins.cant - 5.0_f64.to_radians()).abs() < 1e-12);
        let m = merged(&model, &["body", "fins"]);
        let (_, _, solid) = printed(&m);
        assert_eq!(solid.parts, 1, "tab `{tab}`");
        stl(&solid, &m.name).unwrap_or_else(|e| panic!("{e}"));
    }
}

#[test]
fn fuse_kit_fins_without_their_parent_stay_three_parts() {
    // Nothing to fuse into: no root block, three loose fins.
    let model = kit();
    let m = merged(&model, &["fins"]);
    assert_eq!(m.name, "fins-merged");
    assert_eq!(m.coaxial_radius_mm, None);
    let Op::Union(operands) = &m.tree.op else {
        panic!("a merge is a union");
    };
    assert_eq!(operands.len(), 3);
    let opts = MeshOptions {
        tolerance_mm: TOL,
        segments: 64,
    };
    let solid = meshed(&m.tree, &opts);
    check_merged(&m.tree, &solid, &opts).unwrap();
    assert_eq!(solid.parts, 3);
    assert!((solid.volume - 3.0 * 17_520.0).abs() < 1e-6);
}

#[test]
fn fuse_kit_two_rings_merged_are_two_parts() {
    let model = kit();
    let m = merged(&model, &["ring_fwd", "ring_aft"]);
    assert_eq!(m.name, "ring_fwd-merged");
    assert_eq!(m.component_ids, ["ring_fwd", "ring_aft"]);
    assert_eq!(m.coaxial_radius_mm, Some(47.0));
    let (_, place, solid) = printed(&m);
    assert_eq!(solid.parts, 2);
    assert_eq!(
        counted(&solid),
        Topology {
            solids: 2,
            shells: 2
        }
    );
    // The aft ring is on the bed and the forward one 88 mm above it.
    assert_eq!(solid.bbox.min[2], 0.0);
    assert_eq!(solid.bbox.size()[2], 94.0);
    let fwd = model
        .components
        .iter()
        .find(|c| c.id == "ring_fwd")
        .unwrap();
    assert!((apply(&place, [fwd.x_fore * 1000.0, 0.0, 0.0])[2] - 94.0).abs() < 1e-9);
    // Two uncut rings; the forward ring's vents come off once the cut hook
    // is connected.
    let ring = tube_volume(94.0, 38.0, 6.0);
    let vents = 3.0 * tube_volume(18.0, 0.0, 6.0);
    let analytic = 2.0 * ring - f64::from(m.cuts) / 3.0 * vents;
    assert!(m.cuts == 0 || m.cuts == 3, "{}", m.cuts);
    within_bound(&solid, analytic);
}

#[test]
fn fuse_kit_bulkhead_and_both_rings_are_three_parts() {
    let model = kit();
    let m = merged(&model, &["bulkhead", "ring_fwd", "ring_aft"]);
    assert_eq!(m.name, "bulkhead-merged");
    let (_, _, solid) = printed(&m);
    assert_eq!(solid.parts, 3);
    assert_eq!(
        counted(&solid),
        Topology {
            solids: 3,
            shells: 3
        }
    );
    // An id given twice is taken once.
    let again = merged(&model, &["bulkhead", "ring_fwd", "bulkhead", "ring_aft"]);
    assert_eq!(again.component_ids, ["bulkhead", "ring_fwd", "ring_aft"]);
    assert_eq!(again.tree, m.tree);
}

#[test]
fn fuse_merge_refuses_what_it_cannot_merge() {
    let model = kit();
    let ctx = ProduceCtx {
        model: &model,
        tolerance_mm: TOL,
    };
    let ids = |list: &[&str]| -> Vec<String> { list.iter().map(|s| (*s).to_string()).collect() };
    let e = merge(&ctx, &[], true, 0.0).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::InvalidRequest);
    let e = merge(&ctx, &ids(&["body", "nope"]), true, 0.0).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::UnknownComponent);
    assert_eq!(e.component.as_deref(), Some("nope"));
    let e = merge(&ctx, &ids(&["ring_fwd", "vents"]), true, 0.0).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert_eq!(e.component.as_deref(), Some("vents"));
    let e = merge(&ctx, &ids(&["body", "chute"]), true, 0.0).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert_eq!(e.component.as_deref(), Some("chute"));
}

/// The kit with two 20 mm stuffer tubes side by side in the body, 10 mm
/// either side of the axis: they touch along one line and share no volume.
fn kit_with_touching_tubes() -> EvaluatedModel {
    let extra = r#"
[c.stuffer_a]
type = "inner_tube"
name = "Stuffer A"
attach = { to = "body.fore", at = "fore", offset = "10 mm", radial = "10 mm" }
length = "20 mm"
od = "20 mm"
id = "18 mm"

[c.stuffer_b]
type = "inner_tube"
name = "Stuffer B"
attach = { to = "body.fore", at = "fore", offset = "10 mm", radial = "10 mm", spin = "180 deg" }
length = "20 mm"
od = "20 mm"
id = "18 mm"
"#;
    model_of(&format!("{KIT}{extra}"), 16)
}

#[test]
fn fuse_kit_line_contact_merge_is_typed_error() {
    let model = kit_with_touching_tubes();
    let m = merged(&model, &["stuffer_a", "stuffer_b"]);
    assert_eq!(m.name, "stuffer_a-merged");
    // Off the axis: no coaxial member, each tube takes its own count.
    assert_eq!(m.coaxial_radius_mm, None);
    let opts = MeshOptions {
        tolerance_mm: TOL,
        segments: circle_segments(10.0, TOL),
    };
    for placement in [Placement::Design, Placement::Print] {
        let placed = m.tree.clone().moved(m.place(placement).unwrap());
        let solid = meshed(&placed, &opts);
        let e = check_merged(&placed, &solid, &opts).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::NoSharedVolume, "{e}");
        assert_eq!(e.component, None);
        assert_eq!(
            e.message,
            "`stuffer_a` and `stuffer_b`: these parts share no volume; they cannot be merged into one solid"
        );
        // Without the check the STL writer would refuse the same solid, but
        // could not say which parts are at fault.
        let e = stl(&solid, &m.name).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
    }
    // Either tube with the body it sits in is simply two parts.
    let m = merged(&model, &["body", "stuffer_a"]);
    let (_, _, solid) = printed(&m);
    assert_eq!(solid.parts, 2);
}

/// A box in the body frame, in the half-plane through the body axis at
/// `roll` (0 on +Y, towards +Z): `x` along the body, `y` out from the axis,
/// `z` across.
fn radial_probe(roll: f64, x: [f64; 2], y: [f64; 2], z: [f64; 2]) -> Node {
    let outer = Contour2::Path {
        start: [x[0], y[0]],
        segs: vec![
            Seg2::Line { to: [x[1], y[0]] },
            Seg2::Line { to: [x[1], y[1]] },
            Seg2::Line { to: [x[0], y[1]] },
            Seg2::Line { to: [x[0], y[0]] },
        ],
    };
    let plate = Node::new(
        "probe/plate",
        None,
        Op::Extrude {
            region: Region2 {
                outer,
                holes: Vec::new(),
            },
            height: z[1] - z[0],
        },
    );
    let m = compose(&rot_x(snap_angle(roll)), &translation([0.0, 0.0, z[0]]));
    Node::new(
        "probe",
        None,
        Op::Transform {
            m,
            child: Box::new(plate),
        },
    )
}

/// The roll of the point `p` of the body frame about the body axis.
fn roll_of(p: [f64; 3]) -> f64 {
    p[2].atan2(p[1])
}

/// The merge's first `n` operands alone, as one union.
fn first_operands(m: &Merged, n: usize) -> Node {
    let Op::Union(operands) = &m.tree.op else {
        panic!("a merge is a union");
    };
    Node::new("some", None, Op::Union(operands[..n].to_vec()))
}

#[test]
fn fuse_kit_lug_rib_joins_the_body_and_keeps_the_bore_clear() {
    let model = kit();
    let m = merged(&model, &["body", "lug"]);
    assert_eq!(m.name, "body-merged");
    let Op::Union(operands) = &m.tree.op else {
        panic!("a merge is a union");
    };
    let ids: Vec<&str> = operands.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["body/slotted", "lug/fused-1"]);
    // The lug and its rib are one operand, fused before the tube (the
    // exact kernel cannot fuse the lug's tangent line with the tube).
    let Op::Union(lug_and_rib) = &operands[1].op else {
        panic!("the lug and its rib are a union");
    };
    let ids: Vec<&str> = lug_and_rib.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["lug/instance-1", "lug/fuse-1"]);
    assert_eq!(operands[1].source.as_deref(), Some("lug"));
    assert_eq!(lug_and_rib[1].source.as_deref(), Some("lug"));
    // The rib in its own frame: the lug's 40 mm, 5 mm wide (half the lug's
    // 10 mm), from 1 mm inside the body's 49 mm surface up to the middle of
    // the lug's wall under its axis, 54 - 4.5 mm out.
    let Op::Transform { m: frame, child } = &lug_and_rib[1].op else {
        panic!("the rib is placed by one transform");
    };
    let b = bounds(child, &IDENTITY).unwrap();
    assert_eq!(b.min, [240.0, 48.0, -2.5]);
    assert_eq!(b.max, [280.0, 49.5, 2.5]);
    // It points from the body axis through the lug's axis (to the grid the
    // lug's shift is rounded to).
    let Op::Transform { m: lug, .. } = &lug_and_rib[0].op else {
        panic!("the lug is placed by one transform");
    };
    let axis = apply(frame, [260.0, 54.0, 0.0]);
    let lug_axis = apply(lug, [260.0, 0.0, 0.0]);
    for k in 0..3 {
        assert!(
            (axis[k] - lug_axis[k]).abs() < 1e-6,
            "{axis:?} {lug_axis:?}"
        );
    }
    let roll = roll_of(lug_axis);

    // One part, in both placements.
    let opts = options(&m);
    let design = meshed(&m.tree, &opts);
    check_merged(&m.tree, &design, &opts).unwrap();
    assert_eq!(design.parts, 1);
    let (_, _, solid) = printed(&m);
    assert_eq!(solid.parts, 1);
    assert_eq!(counted(&solid), Topology::SIMPLE);

    // The rib fills the corner beside the line where the lug meets the
    // tube, outside both; without it that corner is empty.
    let corner = radial_probe(roll, [245.0, 275.0], [49.05, 49.2], [1.8, 2.4]);
    let filled = shared_volume(&m.tree, corner.clone(), &opts);
    assert!((filled - 30.0 * 0.15 * 0.6).abs() < 1e-6, "{filled}");
    let without_rib = Node::new(
        "some",
        None,
        Op::Union(vec![operands[0].clone(), lug_and_rib[0].clone()]),
    );
    assert_eq!(shared_volume(&without_rib, corner, &opts), 0.0);
    // The lug's bore stays clear along its whole length.
    let bore = radial_probe(roll, [240.5, 279.5], [51.0, 57.0], [-2.0, 2.0]);
    assert_eq!(shared_volume(&m.tree, bore, &opts), 0.0);
    // And the rib stops short of the body's bore.
    let body_bore = radial_probe(roll, [245.0, 275.0], [46.5, 46.95], [-1.0, 1.0]);
    assert_eq!(shared_volume(&m.tree, body_bore, &opts), 0.0);
}

#[test]
fn fuse_kit_button_base_reaches_into_the_body() {
    let model = kit();
    let m = merged(&model, &["body", "button"]);
    let Op::Union(operands) = &m.tree.op else {
        panic!("a merge is a union");
    };
    let ids: Vec<&str> = operands.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["body/slotted", "button/instance-1", "button/fuse-1"]);
    // Under the foot: a disc of the foot's 11 mm, 1 mm deep (half the
    // body's 2 mm wall), placed as the button is.
    let (Op::Transform { m: button, .. }, Op::Transform { m: frame, child }) =
        (&operands[1].op, &operands[2].op)
    else {
        panic!("the button and its disc are placed by one transform each");
    };
    assert_eq!(button, frame);
    let b = bounds(child, &IDENTITY).unwrap();
    assert_eq!(b.min, [-5.5, -5.5, -1.0]);
    assert_eq!(b.max, [5.5, 5.5, 0.0]);
    let foot = apply(frame, [0.0, 0.0, 0.0]);
    let roll = roll_of(foot);
    assert!(((foot[1] * foot[1] + foot[2] * foot[2]).sqrt() - 49.0).abs() < 1e-6);

    let opts = options(&m);
    let design = meshed(&m.tree, &opts);
    check_merged(&m.tree, &design, &opts).unwrap();
    assert_eq!(design.parts, 1);
    let (_, _, solid) = printed(&m);
    assert_eq!(solid.parts, 1);

    // The flat foot leaves a gap over the round tube towards its edge; the
    // disc fills it, and without the disc it is empty.
    let x = foot[0];
    let gap = radial_probe(roll, [x - 1.0, x + 1.0], [48.96, 48.99], [3.0, 4.0]);
    let filled = shared_volume(&m.tree, gap.clone(), &opts);
    assert!((filled - 2.0 * 0.03 * 1.0).abs() < 1e-6, "{filled}");
    assert_eq!(shared_volume(&first_operands(&m, 2), gap, &opts), 0.0);
    // The disc stops short of the body's bore.
    let bore = radial_probe(roll, [x - 4.0, x + 4.0], [46.5, 46.95], [-1.0, 1.0]);
    assert_eq!(shared_volume(&m.tree, bore, &opts), 0.0);
}

/// The topology of an evaluated solid, as `ExportPlan::settle` counts it:
/// its connected parts and its closed shells.
fn counted(solid: &MeshSolid) -> Topology {
    Topology {
        solids: solid.parts,
        shells: shell_count(&solid.positions, &solid.triangles).expect("shells"),
    }
}

// ------------------------------------------------- tapered and curved parents

/// The kit with `extra` appended, `n` components in all.
fn kit_plus(extra: &str, n: usize) -> EvaluatedModel {
    model_of(&format!("{KIT}{extra}"), n)
}

fn component<'a>(model: &'a EvaluatedModel, id: &str) -> &'a rw_model::EvalComponent {
    model.components.iter().find(|c| c.id == id).unwrap()
}

/// The outer radius the model draws `id` with at the body-frame station
/// `x`, millimetres (`rw_geom::meridian::model_outer`).
fn surface_mm(model: &EvaluatedModel, id: &str, x: f64) -> f64 {
    let c = component(model, id);
    let outer = rw_geom::meridian::model_outer(&c.shape);
    1000.0 * rw_geom::meridian::model_radius_at(&outer, x / 1000.0 - c.x_fore).expect("on the part")
}

/// The node `id` anywhere in `tree`.
fn find<'a>(tree: &'a Node, id: &str) -> Option<&'a Node> {
    if tree.id == id {
        return Some(tree);
    }
    match &tree.op {
        Op::Transform { child, .. } => find(child, id),
        Op::Union(nodes) | Op::Intersection(nodes) => nodes.iter().find_map(|n| find(n, id)),
        Op::Difference { base, cutters } => {
            find(base, id).or_else(|| cutters.iter().find_map(|n| find(n, id)))
        }
        _ => None,
    }
}

/// `node` alone as a tree a probe can be intersected with.
fn alone(node: &Node) -> Node {
    Node::new("alone", None, Op::Union(vec![node.clone()]))
}

/// The roll of the first point an instance transform moves, about the
/// body axis.
fn roll_of_instance(m: &Merged, id: &str) -> f64 {
    let node = find(&m.tree, id).unwrap_or_else(|| panic!("no node {id}"));
    let Op::Transform { m: frame, .. } = &node.op else {
        panic!("{id} is placed by one transform");
    };
    roll_of(apply(frame, [0.0, 0.0, 0.0]))
}

/// The extension `ext` of a merge never goes deeper into its parent than the
/// fuse depth `depth` below the parent's surface `s(x)`, at each station of
/// `stations` (a window of 1 mm, its top `0.05 mm` under the shallowest
/// `s - depth` in it); and the merged solid fills the 0.1 mm just above the
/// surface at each station of `fill` (where the part stands off it).
#[allow(clippy::too_many_arguments)]
fn follows_the_parent(
    m: &Merged,
    model: &EvaluatedModel,
    parent: &str,
    ext: &str,
    roll: f64,
    depth: f64,
    stations: &[f64],
    fill: &[f64],
) {
    let opts = options(m);
    let s = |x: f64| surface_mm(model, parent, x);
    let window = |x: f64| [x - 0.5, x + 0.5];
    let ext_node = find(&m.tree, ext).unwrap_or_else(|| panic!("no extension {ext}"));
    for &x in stations {
        let low = s(x - 0.5).min(s(x + 0.5));
        let deep = radial_probe(
            roll,
            window(x),
            [low - 2.4, low - depth - 0.05],
            [-0.5, 0.5],
        );
        let v = shared_volume(&alone(ext_node), deep, &opts);
        assert_eq!(v, 0.0, "{ext} reaches deeper than {depth} mm at {x} mm");
    }
    for &x in fill {
        let high = s(x - 0.5).max(s(x + 0.5));
        let gap = radial_probe(roll, window(x), [high + 0.05, high + 0.15], [-0.5, 0.5]);
        let v = shared_volume(&m.tree, gap, &opts);
        assert!(
            (v - 0.1).abs() < 1e-6,
            "{ext}: the gap over the surface at {x} mm is filled {v} of 0.1 mm^3"
        );
    }
}

/// One part, and files a slicer takes, in both placements.
fn one_part(m: &Merged) {
    let opts = options(m);
    let design = meshed(&m.tree, &opts);
    check_merged(&m.tree, &design, &opts).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(design.parts, 1, "{}", m.name);
    stl(&design, &m.name).unwrap_or_else(|e| panic!("{e}"));
    let (_, _, solid) = printed(m);
    assert_eq!(solid.parts, 1, "{}", m.name);
    stl(&solid, &m.name).unwrap_or_else(|e| panic!("{e}"));
}

/// A conical transition 100 mm long, 100 mm to 50 mm across with a
/// 2 mm wall, after the kit's boattail (station 480 mm), and a 40 mm lug
/// 10 mm behind its fore end.
const TAPERED_LUG: &str = r#"
[c.tr]
type = "transition"
name = "Taper"
attach = { to = "boattail.aft" }
shape = "conical"
length = "100 mm"
fore_od = "100 mm"
aft_od = "50 mm"
thickness = "2 mm"

[c.tlug]
type = "launch_lug"
name = "Taper lug"
attach = { to = "tr.fore", at = "fore", offset = "10 mm" }
length = "40 mm"
od = "10 mm"
id = "8 mm"
"#;

#[test]
fn fuse_lug_rib_follows_a_tapered_parent() {
    let model = kit_plus(TAPERED_LUG, 16);
    let m = merged(&model, &["tr", "tlug"]);
    one_part(&m);
    let roll = roll_of_instance(&m, "tlug/instance-1");
    // The model stands the lug's axis 52.5 mm out, so it meets the cone
    // (47.5 mm at station 490) at its fore end; aft of that the cone falls
    // away to 37.5 mm, and the rib must reach down to it all the way. The
    // old rib, at the cone's radius in the lug's middle, went 2.7 mm into
    // the bore at the fore end and stopped short of the cone aft.
    let axis = component(&model, "tlug").radial * 1000.0;
    assert!((axis - 52.5).abs() < 1e-9, "{axis}");
    follows_the_parent(
        &m,
        &model,
        "tr",
        "tlug/fuse-1",
        roll,
        1.0,
        &[491.0, 500.0, 510.0, 520.0, 529.0],
        &[495.0, 505.0, 515.0, 529.0],
    );
    // The lug's bore stays clear.
    let bore = || radial_probe(roll, [490.5, 529.5], [axis - 3.6, axis + 3.6], [-1.5, 1.5]);
    let opts = options(&m);
    let lug_bore = shared_volume(&m.tree, bore(), &opts);
    // Fore of its middle the lug is in the cone's wall, as the model has it.
    let wall_only = shared_volume(
        &alone(find(&m.tree, "tr").expect("the transition")),
        bore(),
        &opts,
    );
    assert!(
        (lug_bore - wall_only).abs() < 1e-6,
        "{lug_bore} {wall_only}"
    );
}

#[test]
fn fuse_lug_rib_follows_a_curved_parent() {
    // An ogive transition narrowing aft, 120 mm long, 100 mm to 60 mm
    // across with a 2 mm wall, and a lug 20 mm behind its fore end.
    let extra = r#"
[c.og]
type = "transition"
name = "Ogive flare"
attach = { to = "boattail.aft" }
shape = "ogive"
shape_param = 1.0
length = "120 mm"
fore_od = "100 mm"
aft_od = "60 mm"
thickness = "2 mm"

[c.olug]
type = "launch_lug"
name = "Flare lug"
attach = { to = "og.fore", at = "fore", offset = "20 mm" }
length = "40 mm"
od = "10 mm"
id = "8 mm"
"#;
    let model = kit_plus(extra, 16);
    let m = merged(&model, &["og", "olug"]);
    one_part(&m);
    let roll = roll_of_instance(&m, "olug/instance-1");
    let s = |x: f64| surface_mm(&model, "og", x);
    let bottom = component(&model, "olug").radial * 1000.0 - 5.0;
    // Where the lug stands off the curve, the rib fills the gap.
    let fill: Vec<f64> = [501.0, 510.0, 520.0, 530.0, 539.0]
        .into_iter()
        .filter(|&x| s(x - 0.5).max(s(x + 0.5)) + 0.2 < bottom)
        .collect();
    assert!(!fill.is_empty(), "the lug stands off the curve somewhere");
    follows_the_parent(
        &m,
        &model,
        "og",
        "olug/fuse-1",
        roll,
        1.0,
        &[501.0, 510.0, 520.0, 530.0, 539.0],
        &fill,
    );
}

/// Three square fins 10 mm behind the boattail's fore end; `tab` is their
/// tab table (or nothing).
fn boattail_fins(tab: &str) -> String {
    boattail_fins_as("square", "0 deg", tab)
}

/// [`boattail_fins`] with the given section and cant.
fn boattail_fins_as(section: &str, cant: &str, tab: &str) -> String {
    format!(
        r#"
[c.bfins]
type = "trapezoidal_fin_set"
name = "Boattail fins"
attach = {{ to = "boattail.fore", at = "root_le", offset = "10 mm" }}
count = 3
root_chord = "40 mm"
tip_chord = "20 mm"
span = "30 mm"
sweep = "10 mm"
thickness = "3 mm"
cross_section = "{section}"
cant = "{cant}"
{tab}
"#
    )
}

#[test]
fn fuse_fin_root_follows_a_boattail() {
    let model = kit_plus(&boattail_fins(""), 15);
    let m = merged(&model, &["boattail", "bfins"]);
    one_part(&m);
    // The root runs from station 430 to 470 mm at the cone's radius at its
    // middle, 39.5 mm: the leading edge is in the wall, the trailing edge
    // stands 3 mm off the cone.
    for k in 1..=3 {
        let roll = roll_of_instance(&m, &format!("bfins/instance-{k}"));
        follows_the_parent(
            &m,
            &model,
            "boattail",
            &format!("bfins/fuse-{k}"),
            roll,
            1.0,
            &[431.0, 440.0, 450.0, 460.0, 469.0],
            &[455.0, 462.0, 469.0],
        );
    }
}

#[test]
fn fuse_button_base_follows_a_boattail() {
    let extra = r#"
[c.bbtn]
type = "rail_button"
name = "Boattail button"
attach = { to = "boattail.fore", at = "fore", offset = "25 mm" }
od = "11 mm"
id = "6 mm"
height = "10 mm"
"#;
    let model = kit_plus(extra, 15);
    let m = merged(&model, &["boattail", "bbtn"]);
    one_part(&m);
    let roll = roll_of_instance(&m, "bbtn/instance-1");
    let c = component(&model, "bbtn");
    let middle = 500.0 * (c.x_fore + c.x_aft);
    // The flat foot meets the cone at its middle; aft of that the cone
    // falls away under the foot's edge.
    follows_the_parent(
        &m,
        &model,
        "boattail",
        "bbtn/fuse-1",
        roll,
        1.0,
        &[middle - 4.5, middle, middle + 4.5],
        &[middle + 4.5],
    );
}

#[test]
fn fuse_tabbed_fins_on_a_boattail_merge_in_every_tab_position() {
    // Every tab height, offset and length on a boattail passes the mesh
    // check.
    let mut failed = Vec::new();
    for length in [10.0, 20.0, 30.0] {
        for offset in [0.0, 5.0, 10.0, 15.0, 20.0] {
            if offset + length > 40.0 {
                continue;
            }
            for height in [1.0, 2.0, 3.0, 4.0, 5.0] {
                let tab = format!(
                    r#"tab = {{ height = "{height} mm", length = "{length} mm", offset = "{offset} mm" }}"#
                );
                let model = kit_plus(&boattail_fins(&tab), 15);
                let m = merged(&model, &["boattail", "bfins"]);
                let opts = options(&m);
                for placement in [Placement::Design, Placement::Print] {
                    let placed = m.tree.clone().moved(m.place(placement).unwrap());
                    let result = evaluate(&placed, &opts).and_then(|solid| {
                        check_merged(&placed, &solid, &opts)?;
                        stl(&solid, &m.name)?;
                        Ok(solid.parts)
                    });
                    match result {
                        Ok(1) => {}
                        Ok(n) => failed.push(format!(
                            "h {height} off {offset} len {length} {placement:?}: {n} parts"
                        )),
                        Err(e) => failed.push(format!(
                            "h {height} off {offset} len {length} {placement:?}: {e}"
                        )),
                    }
                }
            }
        }
    }
    assert!(
        failed.is_empty(),
        "{} failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

// ------------------------------------------------------------ inner children

#[test]
fn fuse_inner_children_that_fit_the_bore_are_one_part_with_it() {
    // R2.3: a coupler, a ring or a bulkhead whose outer diameter is the
    // body's bore only touches it; the merge reaches it into the wall. A
    // motor mount whose outer diameter is the rings' bore joins them the
    // same way.
    let model = kit();
    for ids in [
        &["body", "coupler"][..],
        &["body", "ring_fwd"],
        &["body", "bulkhead"],
        &["mount", "ring_fwd"],
        &["ring_aft", "mount"],
        &["body", "mount", "ring_fwd", "ring_aft"],
        &[
            "body",
            "lug",
            "bulkhead",
            "coupler",
            "fins",
            "fins_airfoil",
            "mount",
            "ring_fwd",
            "button",
            "ring_aft",
            "boattail",
        ],
    ] {
        let m = merged(&model, ids);
        let opts = options(&m);
        let solid = evaluate(&m.tree, &opts).unwrap_or_else(|e| panic!("{ids:?}: {e}"));
        check_merged(&m.tree, &solid, &opts).unwrap_or_else(|e| panic!("{ids:?}: {e}"));
        assert_eq!(solid.parts, 1, "{ids:?}");
        stl(&solid, &m.name).unwrap_or_else(|e| panic!("{ids:?}: {e}"));
    }
    // The coupler reaches 1 mm into the body's 2 mm wall, along its 30 mm,
    // and no further: the body's outer surface is untouched.
    let m = merged(&model, &["body", "coupler"]);
    let band = find(&m.tree, "coupler/fuse").expect("the coupler's band");
    let b = bounds(band, &IDENTITY).unwrap();
    assert_eq!([b.min[0], b.max[0]], [280.0, 310.0]);
    assert_eq!(b.max[1], 48.0);
    // Rings that do not touch each other stay two parts.
    let m = merged(&model, &["ring_fwd", "ring_aft"]);
    assert!(find(&m.tree, "ring_fwd/fuse").is_none());
}

#[test]
fn fuse_a_shoulder_that_only_touches_the_next_tube_is_still_refused() {
    // The nose's shoulder sits in the body's bore, but the body is the
    // nose's axial child, not an inner part: no rule joins them.
    let model = kit();
    let m = merged(&model, &["nose", "body"]);
    let opts = options(&m);
    let solid = meshed(&m.tree, &opts);
    let e = check_merged(&m.tree, &solid, &opts).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NoSharedVolume, "{e}");
    assert!(e.message.starts_with("`nose` and `body`: "), "{e}");
}

#[test]
fn fuse_shaped_and_canted_fin_roots_follow_a_boattail() {
    // A fin that reaches into its parent through its own loft (a shaped
    // section, or cant) is cut back on a tapered parent: down to the cone
    // aft, where the root stands off it, and never deeper than the fuse
    // depth below it; the tab stays as the model has it.
    let tab = r#"tab = { height = "4 mm", length = "20 mm", offset = "10 mm" }"#;
    for (section, cant) in [
        ("rounded", "0 deg"),
        ("airfoil", "0 deg"),
        ("wedge", "0 deg"),
        ("square", "2 deg"),
        ("rounded", "2 deg"),
    ] {
        for tab in ["", tab] {
            let model = kit_plus(&boattail_fins_as(section, cant, tab), 15);
            let m = merged(&model, &["boattail", "bfins"]);
            one_part(&m);
            let opts = options(&m);
            let boattail = alone(find(&m.tree, "boattail").expect("the boattail"));
            let s = |x: f64| surface_mm(&model, "boattail", x);
            let fill: &[f64] = if section == "square" || section == "rounded" {
                &[455.0, 462.0, 469.0]
            } else {
                &[455.0, 460.0]
            };
            for k in 1..=3 {
                // The fin's frame: its root's middle (the cant's pivot) is in
                // the plane through the axis at `roll`, and a canted root
                // leaves that plane by `side(x)` at the station `x`.
                let name = format!("bfins/instance-{k}");
                let Some(Node {
                    op: Op::Transform { m: frame, .. },
                    ..
                }) = find(&m.tree, &name)
                else {
                    panic!("{name} is placed by one transform");
                };
                let roll = roll_of(apply(frame, [20.0, 0.0, 0.0]));
                let side = |x: f64| {
                    let p = apply(frame, [x - 430.0, 0.0, 0.0]);
                    -p[1] * roll.sin() + p[2] * roll.cos()
                };
                for &x in fill {
                    let high = s(x - 0.5);
                    let z = side(x);
                    let gap = radial_probe(
                        roll,
                        [x - 0.5, x + 0.5],
                        [high + 0.05, high + 0.15],
                        [z - 0.5, z + 0.5],
                    );
                    let v = shared_volume(&m.tree, gap, &opts);
                    assert!(
                        (v - 0.1).abs() < 1e-6,
                        "{section} {cant} `{tab}` fin {k} at {x}: {v}"
                    );
                }
                // Where the root stands off the cone, under the fuse depth
                // there is only the boattail's own wall (and the tab, from
                // station 440 to 460 mm, where the model has it).
                let deep_at: &[f64] = if tab.is_empty() {
                    &[452.0, 460.0, 469.0]
                } else {
                    &[462.0, 469.0]
                };
                for &x in deep_at {
                    let low = s(x + 0.5);
                    let z = side(x);
                    let deep = || {
                        radial_probe(
                            roll,
                            [x - 0.5, x + 0.5],
                            [low - 2.4, low - 1.05],
                            [z - 1.0, z + 1.0],
                        )
                    };
                    let all = shared_volume(&m.tree, deep(), &opts);
                    let wall = shared_volume(&boattail, deep(), &opts);
                    assert!(
                        (all - wall).abs() < 1e-6,
                        "{section} {cant} `{tab}` fin {k} at {x}: {all} {wall}"
                    );
                }
            }
        }
    }
}

#[test]
fn fuse_rounded_fins_flush_with_an_end_of_the_tube_are_one_part() {
    // The most common fin can, rounded fins with their
    // trailing edge on the tube's aft end. The rounded end of a loft carried
    // down into the wall would touch the end plane along a line, tangent to
    // it; below the root the loft's end is squared off by a block.
    const KIT_ATTACH: &str = r#"attach = { to = "body.fore", at = "root_le", offset = "130 mm" }"#;
    for (section, at, notch) in [
        (
            "rounded",
            r#"attach = { to = "body.aft", at = "root_te" }"#,
            Some("end-te"),
        ),
        (
            "rounded",
            r#"attach = { to = "body.fore", at = "root_le" }"#,
            Some("end-le"),
        ),
        (
            "rounded",
            r#"attach = { to = "body.aft", at = "root_te", offset = "-1 mm" }"#,
            None,
        ),
        (
            "airfoil",
            r#"attach = { to = "body.aft", at = "root_te" }"#,
            Some("end-te"),
        ),
        (
            "wedge",
            r#"attach = { to = "body.aft", at = "root_te" }"#,
            Some("end-te"),
        ),
    ] {
        let text = KIT.replacen(KIT_ATTACH, at, 1).replacen(
            r#"cross_section = "square""#,
            &format!(r#"cross_section = "{section}""#),
            1,
        );
        for tab in [TAB, ""] {
            let model = model_of(&text.replacen(TAB, tab, 1), 14);
            let m = merged(&model, &["body", "fins"]);
            let notched = notch.and_then(|n| find(&m.tree, &format!("fins/{n}")));
            assert_eq!(notched.is_some(), notch.is_some(), "{section} {at}");
            one_part(&m);
        }
    }
}

// ------------------------------------------- the bore, sections, constructions

/// The parent's outer solid as the model draws it (`model_outer`), closed
/// to the axis, in the body frame: its shell and its bore. It is kept a
/// hundredth of a millimetre inside the parent's outer surface and ends,
/// so the faces it shares with the parent leave no slivers; anything an
/// extension puts in the bore is far deeper than that.
fn envelope(model: &EvaluatedModel, id: &str) -> Node {
    const IN: f64 = 0.01;
    let c = component(model, id);
    let outer = rw_geom::meridian::model_outer(&c.shape);
    let at = |p: &[f64; 2]| [1000.0 * (c.x_fore + p[0]), 1000.0 * p[1]];
    let points: Vec<[f64; 2]> = outer.iter().map(at).collect();
    let (x0, x1) = (points[0][0] + IN, points[points.len() - 1][0] - IN);
    let r_at = |x: f64| {
        let k = points
            .iter()
            .position(|p| p[0] >= x)
            .unwrap_or(points.len() - 1)
            .max(1);
        let (a, b) = (points[k - 1], points[k]);
        let t = if b[0] > a[0] {
            (x - a[0]) / (b[0] - a[0])
        } else {
            1.0
        };
        (a[1] + t * (b[1] - a[1]) - IN).max(0.0)
    };
    let mut segs = vec![Seg2::Line { to: [x0, r_at(x0)] }];
    segs.extend(
        points
            .iter()
            .filter(|p| p[0] > x0 && p[0] < x1)
            .map(|p| Seg2::Line {
                to: [p[0], (p[1] - IN).max(0.0)],
            }),
    );
    segs.push(Seg2::Line { to: [x1, r_at(x1)] });
    segs.push(Seg2::Line { to: [x1, 0.0] });
    segs.push(Seg2::Line { to: [x0, 0.0] });
    segs.dedup();
    // A pointed end starts on the axis.
    if segs.first() == Some(&Seg2::Line { to: [x0, 0.0] }) {
        segs.remove(0);
    }
    Node::new(
        "envelope",
        None,
        Op::Revolve {
            profile: Contour2::Path {
                start: [x0, 0.0],
                segs,
            },
        },
    )
}

/// Every body of every instance of `id` as produced, without a merge.
fn produced(model: &EvaluatedModel, id: &str) -> Vec<Node> {
    let ctx = ProduceCtx {
        model,
        tolerance_mm: TOL,
    };
    let part = rw_solid::produce::produce(&ctx, component(model, id)).expect("a part");
    (0..part.instances.len())
        .flat_map(|i| (0..part.bodies.len()).map(move |k| (k, i)))
        .map(|(k, i)| part.body_at(k, i).expect("a body"))
        .collect()
}

/// Material the merge `tree` (body frame) has inside `parent`'s outer
/// solid that neither `parent` nor any of `children` has as produced: what
/// the merge put in the parent's bore, mm^3. The parent's wall is its own,
/// so an extension that stays in the wall adds nothing here.
fn added_in_bore(
    model: &EvaluatedModel,
    tree: &Node,
    parent: &str,
    children: &[&str],
    opts: &MeshOptions,
) -> f64 {
    let mut cutters = produced(model, parent);
    for c in children {
        cutters.extend(produced(model, c));
    }
    let inside = Node::new(
        "inside",
        None,
        Op::Intersection(vec![tree.clone(), envelope(model, parent)]),
    );
    let added = Node::new(
        "added",
        None,
        Op::Difference {
            base: Box::new(inside),
            cutters,
        },
    );
    // Built without the output checks: what is left is slivers or nothing.
    let solid = rw_solid::mesh::eval::build(&added, opts).unwrap_or_else(|e| panic!("{e}"));
    if solid.is_empty() {
        return 0.0;
    }
    let (positions, triangles) = solid.to_mesh().unwrap_or_else(|e| panic!("{e}"));
    rw_solid::mesh::check::signed_volume(&positions, &triangles).abs()
}

/// Below this, material in a bore is the kernels' rounding, mm^3.
const BORE_NOISE_MM3: f64 = 1.0e-3;

/// A part alone (`name` and `n` components), the parent `p` and child `c`.
fn pair(parent: &str, child: &str) -> EvaluatedModel {
    model_of(
        &format!("name = \"m\"\n[c.p]\n{parent}\n\n[c.c]\n{child}\n"),
        2,
    )
}

/// The merge of `p` and `c` by the construction the mesh formats choose,
/// placed for print, evaluated and checked as a file is: its tree in the
/// body frame and its solid.
fn chosen(model: &EvaluatedModel, ids: &[&str]) -> (Node, MeshSolid) {
    let m = merged(model, ids);
    let opts = options_any(&m);
    let place = m.place(Placement::Print).unwrap();
    let k = rw_solid::fuse::mesh_choice(&m.constructions, &place, &opts);
    let tree = m.constructions[k].clone();
    let placed = tree.clone().moved(place);
    let solid = evaluate(&placed, &opts).unwrap_or_else(|e| panic!("{ids:?}: {e}"));
    check_merged(&placed, &solid, &opts).unwrap_or_else(|e| panic!("{ids:?}: {e}"));
    stl(&solid, &m.name).unwrap_or_else(|e| panic!("{ids:?}: {e}"));
    (tree, solid)
}

/// [`options`], or the finest the plan gives when no member is coaxial.
fn options_any(m: &Merged) -> MeshOptions {
    MeshOptions {
        tolerance_mm: TOL,
        segments: m
            .coaxial_radius_mm
            .map_or(256, |radius| circle_segments(radius, TOL)),
    }
}

#[test]
fn fuse_band_keeps_the_holes_of_both_parts() {
    // Vents moved out to 37.75 mm on the forward ring reach 46.75 mm, a
    // quarter of a millimetre short of the tube's bore: the band that joins
    // the ring to the body (46 to 48 mm) must keep them open.
    let text = KIT.replacen(r#"radial = "33 mm""#, r#"radial = "37.75 mm""#, 1);
    let model = model_of(&text, 14);
    let m = merged(&model, &["body", "ring_fwd"]);
    let opts = options(&m);
    let solid = meshed(&m.tree, &opts);
    check_merged(&m.tree, &solid, &opts).unwrap();
    assert_eq!(solid.parts, 1);
    let ring = component(&model, "ring_fwd");
    let x = [1000.0 * ring.x_fore + 0.5, 1000.0 * ring.x_aft - 0.5];
    for k in 0..3 {
        let roll = PI / 2.0 + 2.0 * PI * f64::from(k) / 3.0;
        // The outer end of the vent, inside the band's reach.
        let hole = radial_probe(roll, x, [46.1, 46.6], [-0.5, 0.5]);
        let v = shared_volume(&m.tree, hole, &opts);
        assert!(v < 1e-6, "vent {k} refilled: {v} mm^3");
    }
    // The band is still there between the vents.
    let between = radial_probe(PI / 2.0 + PI / 3.0, x, [46.2, 47.8], [-0.5, 0.5]);
    assert!(shared_volume(&m.tree, between, &opts) > 0.0);

    // Tab slots in the body stay open where a coupler's band reaches them.
    let text = KIT.replacen(
        r#"attach = { to = "body.fore", at = "fore", offset = "100 mm" }"#,
        r#"attach = { to = "body.fore", at = "fore", offset = "145 mm" }"#,
        1,
    );
    let model = model_of(&text, 14);
    let m = merged(&model, &["body", "coupler"]);
    let opts = options(&m);
    let fins = component(&model, "fins");
    let roll = roll_of_instance(&merged(&model, &["body", "fins"]), "fins/instance-1");
    let slot = radial_probe(
        roll,
        [1000.0 * fins.x_fore + 25.0, 1000.0 * fins.x_fore + 75.0],
        [47.05, 47.95],
        [-1.0, 1.0],
    );
    let v = shared_volume(&m.tree, slot, &opts);
    assert!(v < 1e-6, "the tab slot is refilled: {v} mm^3");
}

#[test]
fn fuse_each_lug_instance_follows_the_parent_at_its_own_place() {
    // Two lugs 44 mm apart on the taper: the second, from station 534 to
    // 574 mm, stands up to 8 mm off the cone at its aft end, and its rib
    // must reach down to the cone there too.
    let text = TAPERED_LUG.replacen(
        "id = \"8 mm\"\n",
        "id = \"8 mm\"\ninstances = { count = 2, pattern = \"linear\", spacing = \"44 mm\" }\n",
        1,
    );
    let model = kit_plus(&text, 16);
    let m = merged(&model, &["tr", "tlug"]);
    one_part(&m);
    let roll = roll_of_instance(&m, "tlug/instance-1");
    follows_the_parent(
        &m,
        &model,
        "tr",
        "tlug/fuse-2",
        roll,
        1.0,
        &[535.0, 545.0, 555.0, 565.0, 573.0],
        &[560.0, 573.0],
    );
    let opts = options(&m);
    assert!(added_in_bore(&model, &m.tree, "tr", &["tlug"], &opts) < BORE_NOISE_MM3);
}

#[test]
fn fuse_depth_is_that_of_the_shoulder_the_child_sits_on() {
    // A lug on a transition's thin aft shoulder (0.5 mm wall): it reaches
    // a quarter of a millimetre in, never the main wall's 1 mm.
    let model = pair(
        r#"type = "transition"
shape = "conical"
length = "100 mm"
fore_od = "100 mm"
aft_od = "80 mm"
thickness = "2 mm"
aft_shoulder = { length = "40 mm", od = "78 mm", thickness = "0.5 mm" }"#,
        r#"type = "launch_lug"
attach = { to = "p.aft", at = "fore", offset = "5 mm" }
length = "30 mm"
od = "10 mm"
id = "8 mm""#,
    );
    let m = merged(&model, &["p", "c"]);
    one_part(&m);
    let rib = find(&m.tree, "c/fuse-1").expect("a rib");
    let lug = component(&model, "c");
    let roll = roll_of_instance(&m, "c/instance-1");
    let opts = options(&m);
    let x = [1000.0 * lug.x_fore + 0.5, 1000.0 * lug.x_aft - 0.5];
    // Nothing of the rib below 39 - 0.25 mm; all of it from there up.
    let deep = radial_probe(roll, x, [38.5, 38.74], [-1.0, 1.0]);
    assert_eq!(shared_volume(&alone(rib), deep, &opts), 0.0);
    let shallow = radial_probe(roll, x, [38.76, 38.99], [-1.0, 1.0]);
    assert!(shared_volume(&alone(rib), shallow, &opts) > 0.0);
    assert!(added_in_bore(&model, &m.tree, "p", &["c"], &opts) < BORE_NOISE_MM3);
}

#[test]
fn fuse_a_steep_cone_is_never_pierced() {
    // A cone 20 mm long from 100 mm to 10 mm across with a 2 mm wall:
    // measured along a radius, which is the way every extension reaches
    // in, its wall is 2 x hypot(20, 45) / 20 = 4.9 mm. A lug, a button and
    // fins merged on it put nothing in its bore.
    let cone = r#"type = "transition"
shape = "conical"
length = "20 mm"
fore_od = "100 mm"
aft_od = "10 mm"
thickness = "2 mm""#;
    for child in [
        r#"type = "launch_lug"
attach = { to = "p.fore", at = "fore" }
length = "40 mm"
od = "10 mm"
id = "8 mm""#,
        r#"type = "rail_button"
attach = { to = "p.fore", at = "mid", offset = "10 mm" }
od = "8 mm"
id = "5 mm"
height = "6 mm""#,
        r#"type = "trapezoidal_fin_set"
attach = { to = "p.fore", at = "root_le" }
count = 3
root_chord = "20 mm"
tip_chord = "10 mm"
span = "20 mm"
sweep = "5 mm"
thickness = "2 mm"
cross_section = "rounded""#,
    ] {
        let model = pair(cone, child);
        let (tree, _) = chosen(&model, &["p", "c"]);
        let opts = options_any(&merged(&model, &["p", "c"]));
        let v = added_in_bore(&model, &tree, "p", &["c"], &opts);
        assert!(v < BORE_NOISE_MM3, "{child}: {v} mm^3 in the bore");
    }
}

#[test]
fn fuse_a_nose_of_two_pieces_names_the_nose() {
    // The shoulder's 56 mm meets the 2 mm shell's 56 mm bore at the base:
    // the two pieces only touch. A merge of the nose names it, not its
    // pieces' file names, and says what to do.
    let model = model_of(
        r#"name = "m"
[c.nose]
type = "nose_cone"
shape = "ogive"
length = "200 mm"
od = "60 mm"
thickness = "2 mm"
shoulder = { length = "30 mm", od = "56 mm", thickness = "1 mm" }
"#,
        1,
    );
    let m = merged(&model, &["nose"]);
    let opts = options(&m);
    let solid = meshed(&m.tree, &opts);
    let e = check_merged(&m.tree, &solid, &opts).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::Unsupported, "{e}");
    assert_eq!(e.component.as_deref(), Some("nose"));
    assert!(e.message.contains("share no volume"), "{e}");
    assert!(e.message.contains("export it without merge"), "{e}");
}

#[test]
fn fuse_constructions_are_few_distinct_and_the_first_is_the_usual_one() {
    let model = kit();
    // On a tube a fin that is not flush has two: the whole fuse depth and
    // half of it.
    let m = merged(&model, &["body", "fins"]);
    assert_eq!(m.constructions.len(), 2);
    assert_eq!(m.constructions[0], m.tree);
    // The choice of a merge that passes is its first, every time.
    let opts = options(&m);
    let place = m.place(Placement::Print).unwrap();
    assert_eq!(
        rw_solid::fuse::mesh_choice(&m.constructions, &place, &opts),
        0
    );
    for (k, tree) in m.constructions.iter().enumerate() {
        assert_eq!(tree.id, m.name, "construction {k}");
    }
    let first = rw_solid::fuse::CONSTRUCTIONS[0];
    assert!(first.follow && first.square_ends && !first.half_depth && first.loft);
}

/// A matrix case: `parent`, `child`, the merge's ids.
struct Case {
    name: String,
    parent: &'static str,
    child: String,
}

const MATRIX_PARENTS: [(&str, &str); 6] = [
    (
        "tube",
        "type = \"body_tube\"\nlength = \"200 mm\"\nod = \"60 mm\"\nid = \"56 mm\"",
    ),
    (
        "ogive_nose",
        "type = \"nose_cone\"\nshape = \"ogive\"\nlength = \"200 mm\"\nod = \"60 mm\"\nthickness = \"2 mm\"",
    ),
    (
        "power_nose",
        "type = \"nose_cone\"\nshape = \"power\"\nshape_param = 0.5\nlength = \"200 mm\"\nod = \"60 mm\"\nthickness = \"2 mm\"",
    ),
    (
        "boattail",
        "type = \"transition\"\nshape = \"conical\"\nlength = \"200 mm\"\nfore_od = \"60 mm\"\naft_od = \"36 mm\"\nthickness = \"2 mm\"",
    ),
    (
        "widening",
        "type = \"transition\"\nshape = \"conical\"\nlength = \"200 mm\"\nfore_od = \"36 mm\"\naft_od = \"60 mm\"\nthickness = \"2 mm\"",
    ),
    (
        "ogive_tr",
        "type = \"transition\"\nshape = \"ogive\"\nshape_param = 1.0\nlength = \"200 mm\"\nfore_od = \"60 mm\"\naft_od = \"36 mm\"\nthickness = \"2 mm\"",
    ),
];

fn fin_child(kind: &str, section: &str, cant: &str, tab: bool, at: &str) -> String {
    let planform = match kind {
        "trap" => {
            "type = \"trapezoidal_fin_set\"\ncount = 4\nroot_chord = \"60 mm\"\ntip_chord = \"30 mm\"\nspan = \"40 mm\"\nsweep = \"20 mm\""
        }
        "ellip" => {
            "type = \"elliptical_fin_set\"\ncount = 3\nroot_chord = \"60 mm\"\nspan = \"40 mm\""
        }
        _ => {
            "type = \"freeform_fin_set\"\ncount = 4\npoints = [[\"0 mm\", \"0 mm\"], [\"20 mm\", \"40 mm\"], [\"50 mm\", \"40 mm\"], [\"60 mm\", \"0 mm\"]]"
        }
    };
    let tab = if tab {
        "tab = { height = \"4 mm\", length = \"20 mm\", offset = \"20 mm\" }"
    } else {
        ""
    };
    format!(
        "{planform}\n{at}\nthickness = \"3 mm\"\ncross_section = \"{section}\"\ncant = \"{cant} deg\"\n{tab}"
    )
}

fn attach_at(parent: &str, position: &str) -> String {
    let nose = parent.ends_with("_nose");
    let (fore, aft) = if nose {
        ("tip", "base")
    } else {
        ("fore", "aft")
    };
    match position {
        "mid" => format!(
            "attach = {{ to = \"p.{fore}\", at = \"root_le\", offset = \"{} mm\" }}",
            if nose { 120 } else { 70 }
        ),
        "aft" => format!("attach = {{ to = \"p.{aft}\", at = \"root_te\" }}"),
        _ => format!("attach = {{ to = \"p.{fore}\", at = \"root_le\" }}"),
    }
}

/// The everyday slice of the merge matrix: each parent with the fins and
/// layouts that are hardest to join, and a spread of the rest. The whole
/// matrix runs in the STEP sweep (`rw-occt-sys`, `tests/sweep.rs`).
fn everyday_cases() -> Vec<Case> {
    let picks: [(&str, &str, &str, bool, &str); 8] = [
        ("ellip", "square", "0", false, "aft"),
        ("trap", "airfoil", "0", false, "aft"),
        ("trap", "rounded", "3", false, "mid"),
        ("trap", "rounded", "1.5", true, "mid"),
        ("trap", "wedge", "1", true, "fore"),
        ("free", "airfoil", "-3", true, "aft"),
        ("trap", "square", "0", false, "aft"),
        ("ellip", "wedge", "3", false, "mid"),
    ];
    let mut cases = Vec::new();
    for (pname, parent) in MATRIX_PARENTS {
        for (kind, section, cant, tab, at) in picks {
            if at == "fore" && pname.ends_with("_nose") {
                continue;
            }
            cases.push(Case {
                name: format!("{pname}/{kind}/{section}/{cant}/{tab}/{at}"),
                parent,
                child: fin_child(kind, section, cant, tab, &attach_at(pname, at)),
            });
        }
        let fore = if pname.ends_with("_nose") {
            "tip"
        } else {
            "fore"
        };
        cases.push(Case {
            name: format!("{pname}/lug"),
            parent,
            child: format!(
                "type = \"launch_lug\"\nattach = {{ to = \"p.{fore}\", at = \"fore\", offset = \"100 mm\" }}\nlength = \"30 mm\"\nod = \"10 mm\"\nid = \"8 mm\""
            ),
        });
        cases.push(Case {
            name: format!("{pname}/tubes"),
            parent,
            child: format!(
                "type = \"tube_fin_set\"\nattach = {{ to = \"p.{fore}\", at = \"fore\", offset = \"50 mm\" }}\ncount = 3\nlength = \"40 mm\"\nod = \"16 mm\"\nid = \"14 mm\""
            ),
        });
        cases.push(Case {
            name: format!("{pname}/button"),
            parent,
            child: format!(
                "type = \"rail_button\"\nattach = {{ to = \"p.{fore}\", at = \"mid\", offset = \"120 mm\" }}\nod = \"11 mm\"\nid = \"8 mm\"\nheight = \"10 mm\""
            ),
        });
    }
    cases
}

#[test]
fn fuse_merge_matrix_everyday_slice_writes_one_part_with_a_clear_bore() {
    let mut failed = Vec::new();
    for case in everyday_cases() {
        let model = pair(case.parent, &case.child);
        let (tree, solid) = chosen(&model, &["p", "c"]);
        let m = merged(&model, &["p", "c"]);
        if solid.parts != 1 {
            failed.push(format!("{}: {} parts", case.name, solid.parts));
        }
        // The child's own material counts, all but a tab through the wall.
        let allowed = if case.child.contains("tab = ") {
            tab_boxes(&model, "c", [20.0, 20.0, 4.0], 3.0)
        } else {
            Vec::new()
        };
        let v = held_in_bore(&model, &tree, "p", allowed, &options_any(&m));
        if v >= BORE_NOISE_MM3 {
            failed.push(format!("{}: {v} mm^3 in the bore", case.name));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

// --------------------------------- joining pieces, instances and the bore

/// What the merge `tree` (body frame) holds inside `parent`'s cavity (its
/// outer solid less its own material), less `allowed` (a tab the model
/// puts through the wall), mm^3: unlike [`added_in_bore`], a child's own
/// material there counts.
fn held_in_bore(
    model: &EvaluatedModel,
    tree: &Node,
    parent: &str,
    allowed: Vec<Node>,
    opts: &MeshOptions,
) -> f64 {
    let mut cutters = produced(model, parent);
    cutters.extend(allowed);
    let inside = Node::new(
        "inside",
        None,
        Op::Intersection(vec![tree.clone(), envelope(model, parent)]),
    );
    let held = Node::new(
        "held",
        None,
        Op::Difference {
            base: Box::new(inside),
            cutters,
        },
    );
    let solid = rw_solid::mesh::eval::build(&held, opts).unwrap_or_else(|e| panic!("{e}"));
    if solid.is_empty() {
        return 0.0;
    }
    let (positions, triangles) = solid.to_mesh().unwrap_or_else(|e| panic!("{e}"));
    rw_solid::mesh::check::signed_volume(&positions, &triangles).abs()
}

/// The tab boxes of every instance of fin set `id` (tab `[offset, length,
/// height]` in mm), in the body frame, grown by a millimetre round the
/// tab's sides and foot.
fn tab_boxes(model: &EvaluatedModel, id: &str, tab: [f64; 3], thickness: f64) -> Vec<Node> {
    let ctx = ProduceCtx {
        model,
        tolerance_mm: TOL,
    };
    let part = rw_solid::produce::produce(&ctx, component(model, id)).expect("fins");
    let [offset, length, height] = tab;
    part.instances
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let outer = Contour2::Path {
                start: [offset, -height - 1.0],
                segs: vec![
                    Seg2::Line {
                        to: [offset + length, -height - 1.0],
                    },
                    Seg2::Line {
                        to: [offset + length, 0.0],
                    },
                    Seg2::Line { to: [offset, 0.0] },
                    Seg2::Line {
                        to: [offset, -height - 1.0],
                    },
                ],
            };
            let plate = Node::new(
                format!("tab-{i}/plate"),
                None,
                Op::Extrude {
                    region: Region2 {
                        outer,
                        holes: Vec::new(),
                    },
                    height: thickness + 2.0,
                },
            );
            Node::new(
                format!("tab-{i}"),
                None,
                Op::Transform {
                    m: compose(m, &translation([0.0, 0.0, -0.5 * thickness - 1.0])),
                    child: Box::new(plate),
                },
            )
        })
        .collect()
}

#[test]
fn fuse_joining_pieces_keep_the_holes_of_the_parts_they_join() {
    // A tab 12 mm high from 10 mm along the root starts on the forward
    // ring's aft face (140 mm down the body), and a vent turned to the
    // first fin sits under it: the block that joins the tab to the ring
    // must leave the vent open, in every construction.
    let text = KIT
        .replacen(
            r#"tab = { height = "4 mm", length = "60 mm", offset = "20 mm" }"#,
            r#"tab = { height = "12 mm", length = "60 mm", offset = "10 mm" }"#,
            1,
        )
        .replacen(r#"start = "90 deg""#, r#"start = "0 deg""#, 1);
    let model = model_of(&text, 14);
    let m = merged(&model, &["body", "fins", "ring_fwd"]);
    let opts = options(&m);
    let vent = || {
        radial_probe(
            0.0,
            [BODY_FORE + 139.6, BODY_FORE + 139.9],
            [38.6, 39.4],
            [-0.3, 0.3],
        )
    };
    for (k, tree) in m.constructions.iter().enumerate() {
        let v = shared_volume(tree, vent(), &opts);
        assert!(v < 1e-6, "construction {k}: the vent is refilled, {v} mm^3");
    }
    let (_, _, solid) = printed(&m);
    assert_eq!(solid.parts, 1);

    // A channel cut along the body under the first fin's root (a 4 mm
    // disc 49.5 mm out, 80 mm long): the block under the root, fore of the
    // tab (which goes through the wall as the model has it), must not fill
    // it.
    let channel = r#"
[c.channel]
type = "bulkhead"
attach = { to = "body.fore", at = "fore", offset = "140 mm", radial = "49.5 mm" }
cut = true
length = "80 mm"
od = "4 mm"
"#;
    let model = kit_plus(channel, 15);
    let m = merged(&model, &["body", "fins"]);
    let opts = options(&m);
    for (k, tree) in m.constructions.iter().enumerate() {
        let groove = radial_probe(
            0.0,
            [BODY_FORE + 141.0, BODY_FORE + 149.0],
            [47.8, 48.9],
            [-0.3, 0.3],
        );
        let v = shared_volume(tree, groove, &opts);
        assert!(
            v < 1e-6,
            "construction {k}: the channel is refilled, {v} mm^3"
        );
    }
}

#[test]
fn fuse_a_notch_at_the_band_is_kept_and_not_refused() {
    // Vents moved out to 39 mm reach 48 mm, past the ring's 47 mm edge: an
    // open notch in the ring. The band that joins the ring to the body
    // ends at 48 mm too, a face of the merge's own, so the vents touch it;
    // that is no refusal, and the notch stays open through the band.
    let text = KIT.replacen(r#"radial = "33 mm""#, r#"radial = "39 mm""#, 1);
    let model = model_of(&text, 14);
    let m = merged(&model, &["body", "ring_fwd"]);
    let (tree, solid) = chosen(&model, &["body", "ring_fwd"]);
    assert_eq!(solid.parts, 1);
    let opts = options(&m);
    let ring = component(&model, "ring_fwd");
    let x = [1000.0 * ring.x_fore + 0.5, 1000.0 * ring.x_aft - 0.5];
    for k in 0..3 {
        let roll = PI / 2.0 + 2.0 * PI * f64::from(k) / 3.0;
        let notch = radial_probe(roll, x, [46.1, 46.8], [-0.5, 0.5]);
        let v = shared_volume(&tree, notch, &opts);
        assert!(v < 1e-6, "notch {k} refilled: {v} mm^3");
    }
}

#[test]
fn fuse_every_instance_takes_the_surface_of_its_own_section() {
    // Two lugs 140 mm apart on a transition with a shoulder at each end:
    // the first on the fore shoulder, the second on the aft one, whose bore
    // is 47.3 mm. Each rib starts the fuse depth under its own shoulder,
    // so neither reaches a bore.
    let shouldered = r#"type = "transition"
shape = "conical"
length = "100 mm"
fore_od = "96 mm"
aft_od = "100 mm"
thickness = "0.6 mm"
fore_shoulder = { length = "40 mm", od = "95.4 mm", thickness = "2.4 mm" }
aft_shoulder = { length = "40 mm", od = "99.4 mm", thickness = "2.4 mm" }"#;
    let lugs = r#"type = "launch_lug"
attach = { to = "p.fore", at = "fore", offset = "-30 mm", radial = "55 mm" }
length = "20 mm"
od = "10 mm"
id = "8 mm"
instances = { count = 2, pattern = "linear", spacing = "140 mm" }"#;
    // Two lugs 70 mm apart on a narrowing cone, the second on its 56 mm
    // aft shoulder, 12 mm below the first lug's place: its rib reaches
    // down to that shoulder, and the merge is one part.
    let narrowing = r#"type = "transition"
shape = "conical"
length = "100 mm"
fore_od = "100 mm"
aft_od = "60 mm"
thickness = "2 mm"
aft_shoulder = { length = "50 mm", od = "56 mm", thickness = "2 mm" }"#;
    let spaced = r#"type = "launch_lug"
attach = { to = "p.fore", at = "fore", offset = "40 mm" }
length = "20 mm"
od = "10 mm"
id = "8 mm"
instances = { count = 2, pattern = "linear", spacing = "70 mm" }"#;
    // The same two lugs as rail buttons, and the second lug alone past
    // the parent's end, which reaches no surface and stays a piece of its
    // own.
    let buttons = r#"type = "rail_button"
attach = { to = "p.fore", at = "mid", offset = "50 mm" }
od = "8 mm"
id = "5 mm"
height = "6 mm"
instances = { count = 2, pattern = "linear", spacing = "70 mm" }"#;
    // The narrowing cone's shoulder only touches its wall, so the cone is
    // two pieces itself; the lugs and buttons join those and add none.
    for (parent, child, pieces) in [
        (shouldered, lugs, 1),
        (narrowing, spaced, 2),
        (narrowing, buttons, 2),
        (&narrowing.replace("56 mm", "58 mm")[..], spaced, 1),
    ] {
        let model = pair(parent, child);
        let (tree, solid) = chosen(&model, &["p", "c"]);
        assert_eq!(solid.parts, pieces, "{child}");
        let opts = options_any(&merged(&model, &["p", "c"]));
        let v = added_in_bore(&model, &tree, "p", &["c"], &opts);
        assert!(v < BORE_NOISE_MM3, "{child}: {v} mm^3 in the bore");
    }
    let past = spaced.replace("spacing = \"70 mm\"", "spacing = \"200 mm\"");
    let model = pair(&narrowing.replace("56 mm", "58 mm"), &past);
    let (_, solid) = chosen(&model, &["p", "c"]);
    assert_eq!(solid.parts, 2, "the lug past the end is loose");
}

/// A short boattail: 54 mm to 38 mm over 40 mm, 2 mm wall.
const BOATTAIL_40: &str = r#"type = "transition"
shape = "conical"
length = "40 mm"
fore_od = "54 mm"
aft_od = "38 mm"
thickness = "2 mm""#;

#[test]
fn fuse_fins_on_a_boattail_leave_nothing_in_its_bore() {
    // Fins whose straight root stands at the boattail's radius at mid-root
    // run inside its wall at the fore end, 1.5 mm into the bore: the merge
    // trims them there too, with and without a tab, shaped and canted.
    for (section, cant, tab) in [
        ("square", "0", false),
        ("square", "0", true),
        ("rounded", "0", false),
        ("square", "2", false),
        ("airfoil", "0", true),
    ] {
        let tab_line = if tab {
            "tab = { height = \"4 mm\", length = \"20 mm\", offset = \"10 mm\" }"
        } else {
            ""
        };
        let fins = format!(
            "type = \"trapezoidal_fin_set\"\nattach = {{ to = \"p.fore\", at = \"root_le\" }}\ncount = 3\nroot_chord = \"40 mm\"\ntip_chord = \"20 mm\"\nspan = \"40 mm\"\nsweep = \"25 mm\"\nthickness = \"3 mm\"\ncross_section = \"{section}\"\ncant = \"{cant} deg\"\n{tab_line}"
        );
        let model = pair(BOATTAIL_40, &fins);
        let (tree, solid) = chosen(&model, &["p", "c"]);
        let what = format!("{section} cant {cant} tab {tab}");
        assert_eq!(solid.parts, 1, "{what}");
        let opts = options_any(&merged(&model, &["p", "c"]));
        let allowed = if tab {
            tab_boxes(&model, "c", [10.0, 20.0, 4.0], 3.0)
        } else {
            Vec::new()
        };
        let v = held_in_bore(&model, &tree, "p", allowed, &opts);
        assert!(v < BORE_NOISE_MM3, "{what}: {v} mm^3 in the bore");
    }
}

#[test]
fn fuse_tube_fins_join_their_body_by_a_rib_each() {
    // Four tube fins tangent to a 54 mm body, apart from each other: each
    // gets a rib as a lug does, so the set and the body are one part with
    // a clear bore.
    let body = r#"type = "body_tube"
length = "250 mm"
od = "54 mm"
id = "50 mm""#;
    let tubes = r#"type = "tube_fin_set"
attach = { to = "p.fore", at = "fore", offset = "170 mm" }
count = 4
length = "70 mm"
od = "30 mm"
id = "27 mm""#;
    let model = pair(body, tubes);
    let (tree, solid) = chosen(&model, &["p", "c"]);
    assert_eq!(solid.parts, 1);
    let opts = options_any(&merged(&model, &["p", "c"]));
    assert!(added_in_bore(&model, &tree, "p", &["c"], &opts) < BORE_NOISE_MM3);
    // On the boattail too.
    let tubes = r#"type = "tube_fin_set"
attach = { to = "p.fore", at = "fore", offset = "5 mm" }
count = 3
length = "30 mm"
od = "12 mm"
id = "10 mm""#;
    let model = pair(BOATTAIL_40, tubes);
    let (tree, solid) = chosen(&model, &["p", "c"]);
    assert_eq!(solid.parts, 1);
    let opts = options_any(&merged(&model, &["p", "c"]));
    assert!(held_in_bore(&model, &tree, "p", Vec::new(), &opts) < BORE_NOISE_MM3);
}
