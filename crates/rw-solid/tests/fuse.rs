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
    assert_eq!(ids, ["body/slotted", "lug/instance-1", "lug/fuse-1"]);
    assert_eq!(operands[2].source.as_deref(), Some("lug"));
    // The rib in its own frame: the lug's 40 mm, 5 mm wide (half the lug's
    // 10 mm), from 1 mm inside the body's 49 mm surface up to the middle of
    // the lug's wall under its axis, 54 - 4.5 mm out.
    let Op::Transform { m: frame, child } = &operands[2].op else {
        panic!("the rib is placed by one transform");
    };
    let b = bounds(child, &IDENTITY).unwrap();
    assert_eq!(b.min, [240.0, 48.0, -2.5]);
    assert_eq!(b.max, [280.0, 49.5, 2.5]);
    // It points from the body axis through the lug's axis (to the grid the
    // lug's shift is rounded to).
    let Op::Transform { m: lug, .. } = &operands[1].op else {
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
    assert_eq!(shared_volume(&first_operands(&m, 2), corner, &opts), 0.0);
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
