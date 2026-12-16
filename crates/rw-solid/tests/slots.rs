//! Tab slots (R1.8) on the printable kit (`fixtures/printable-kit`): the
//! body tube's tree goes through `produce::slot::tab_slots` and the mesh
//! backend, and the result is held against closed form with true circles.
//! The kit's `fins` are three, 3 mm thick, with a tab 60 mm long and 4 mm
//! high through a wall between radius 47 and 49.

use rw_geom::segments::circle_segments;
use rw_model::{
    EvalComponent, EvalFinCommon, EvalOptions, EvalShape, EvaluatedModel, SourceSet, eval,
    parse_source_with_warnings,
};
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::produce::revolved::section;
use rw_solid::produce::slot::{SLOT_OVERSHOOT_MM, tab_slots};
use rw_solid::produce::{ProduceCtx, produce};
use rw_solid::tree::{
    Contour2, IDENTITY, Mat34, Node, Op, Point2, Seg2, bounds, compose, contour_mm, contour_moved,
    translation,
};
use rw_solid::{Region2, SolidErrorKind};

const TOL: f64 = 0.01;
/// The body tube's outer and inner radius, millimetres.
const OUTER: f64 = 49.0;
const INNER: f64 = 47.0;
/// The body tube as true circles: `pi (49^2 - 47^2) 240`.
const TUBE: f64 = 144_764.589_477_3;

fn model_of(text: &str) -> EvaluatedModel {
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    eval(&set, &EvalOptions::default())
}

fn kit() -> EvaluatedModel {
    let model = model_of(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/printable-kit/rocket.rw.toml"
    )));
    assert_eq!(model.components.len(), 14, "{:#?}", model.diagnostics);
    model
}

fn component<'a>(model: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    model.components.iter().find(|c| c.id == id).expect(id)
}

fn component_mut<'a>(model: &'a mut EvaluatedModel, id: &str) -> &'a mut EvalComponent {
    model.components.iter_mut().find(|c| c.id == id).expect(id)
}

/// The fin data of the kit's `fins`, to change.
fn fins_mut(model: &mut EvaluatedModel) -> &mut EvalFinCommon {
    match &mut component_mut(model, "fins").shape {
        EvalShape::TrapezoidalFinSet { fins, .. } => fins,
        other => panic!("{other:?}"),
    }
}

fn ctx(model: &EvaluatedModel) -> ProduceCtx<'_> {
    ProduceCtx {
        model,
        tolerance_mm: TOL,
    }
}

/// The one body of a component in the body frame, as `plan` hands it on.
fn tree_of(model: &EvaluatedModel, id: &str) -> Node {
    let part = produce(&ctx(model), component(model, id)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(part.bodies.len(), 1);
    part.body_at(0, 0).unwrap()
}

/// The kit-like model's `body` with its tab slots at `clearance` mm.
fn slotted(model: &EvaluatedModel, clearance: f64) -> (Node, u32) {
    tab_slots(
        &ctx(model),
        component(model, "body"),
        tree_of(model, "body"),
        clearance,
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

fn meshed(tree: &Node) -> MeshSolid {
    let opts = MeshOptions {
        tolerance_mm: TOL,
        segments: circle_segments(OUTER, TOL),
    };
    evaluate(tree, &opts).unwrap_or_else(|e| panic!("{e}"))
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

/// The area of the strip `|z| <= half` of a disc of radius `r`.
fn disc_strip(r: f64, half: f64) -> f64 {
    half * (r * r - half * half).sqrt() + r * r * (half / r).asin()
}

/// What one slot removes from the kit's body: its length times the area of
/// a strip of its width between the circles of radius 47 and 49.
fn slot_volume(length: f64, width: f64) -> f64 {
    length * (disc_strip(OUTER, 0.5 * width) - disc_strip(INNER, 0.5 * width))
}

/// The base and cutters of a slotted tree.
fn parts(tree: &Node) -> (&Node, &[Node]) {
    match &tree.op {
        Op::Difference { base, cutters } => (base, cutters),
        other => panic!("not a difference: {other:?}"),
    }
}

/// A cutter's transform and its box: `[x0, y0]`, `[x1, y1]` in the fin's
/// part frame, and the box's width.
fn cutter_box(cutter: &Node) -> (Mat34, Point2, Point2, f64) {
    let Op::Transform { m, child } = &cutter.op else {
        panic!("a cutter is a moved box: {:?}", cutter.op);
    };
    let Op::Extrude { region, height } = &child.op else {
        panic!("a cutter is a moved box: {:?}", child.op);
    };
    assert!(region.holes.is_empty());
    assert_eq!(region.validate(0.0), Ok(()));
    let Contour2::Path { start, segs } = &region.outer else {
        panic!("a box outline is a path");
    };
    let mut lo = *start;
    let mut hi = *start;
    assert_eq!(segs.len(), 4);
    for s in segs {
        let Seg2::Line { to } = s else {
            panic!("a box outline is four lines");
        };
        for k in 0..2 {
            lo[k] = lo[k].min(to[k]);
            hi[k] = hi[k].max(to[k]);
        }
    }
    assert_eq!(child.id, format!("{}/box", cutter.id));
    assert_eq!(child.source, cutter.source);
    (*m, lo, hi, *height)
}

/// The point `p` of the body frame in the frame `m` maps from.
fn into_frame(m: &Mat34, p: [f64; 3]) -> [f64; 3] {
    let d = [p[0] - m[0][3], p[1] - m[1][3], p[2] - m[2][3]];
    [0, 1, 2].map(|c| m[0][c] * d[0] + m[1][c] * d[1] + m[2][c] * d[2])
}

/// The vertices of each slot of a slotted kit body, in the part frame of the
/// fin the slot is for. The body's own vertices are all on its two ends, so
/// every vertex between the ends is on a slot.
fn slot_vertices(model: &EvaluatedModel, solid: &MeshSolid) -> Vec<Vec<[f64; 3]>> {
    let body = component(model, "body");
    let (fore, aft) = (body.x_fore * 1000.0, body.x_aft * 1000.0);
    let between: Vec<[f64; 3]> = solid
        .positions
        .iter()
        .copied()
        .filter(|p| p[0] > fore + 1e-6 && p[0] < aft - 1e-6)
        .collect();
    let fins = produce(&ctx(model), component(model, "fins")).unwrap();
    let groups: Vec<Vec<[f64; 3]>> = fins
        .instances
        .iter()
        .map(|m| {
            between
                .iter()
                .map(|p| into_frame(m, *p))
                // Near the fin's plane and on its side of the body.
                .filter(|q| q[2].abs() < 10.0 && q[1] > -10.0)
                .collect()
        })
        .collect();
    assert_eq!(
        groups.iter().map(Vec::len).sum::<usize>(),
        between.len(),
        "a vertex between the ends is on no slot"
    );
    groups
}

/// The least and greatest of one coordinate.
fn span(points: &[[f64; 3]], axis: usize) -> (f64, f64) {
    points
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p[axis]), hi.max(p[axis]))
        })
}

#[test]
fn slot_body_volume_is_143684_at_no_clearance() {
    let model = kit();
    let plain = meshed(&tree_of(&model, "body"));
    let (tree, count) = slotted(&model, 0.0);
    assert_eq!(count, 3);
    let solid = meshed(&tree);
    assert_eq!(solid.parts, 1);

    // R8: the tube less three slots, each 60 mm of a 3 mm strip between
    // the circles of radius 47 and 49 (6.00098 mm^2).
    let strip = disc_strip(OUTER, 1.5) - disc_strip(INNER, 1.5);
    assert!((strip - 6.000_98).abs() < 5e-6, "{strip}");
    let analytic = TUBE - 3.0 * slot_volume(60.0, 3.0);
    assert!((analytic - 143_684.4).abs() < 0.05, "{analytic}");
    within_bound(&solid, analytic);
    // The bound is wider than the slots, so it alone does not show them:
    // what the slots removed from this mesh is their closed form too.
    let removed = plain.volume - solid.volume;
    assert!(
        (removed - 3.0 * slot_volume(60.0, 3.0)).abs() < 0.5,
        "{removed}"
    );

    // Still the 98 x 98 x 240 tube: a slot changes no outer size.
    assert_eq!(solid.bbox, plain.bbox);
    let size = solid.bbox.size();
    for (got, want) in size.iter().zip([240.0, 98.0, 98.0]) {
        assert!((got - want).abs() <= 0.05, "{size:?}");
    }
}

#[test]
fn slot_body_volume_is_143532_at_0_2_mm_clearance() {
    let model = kit();
    let plain = meshed(&tree_of(&model, "body"));
    let (tree, count) = slotted(&model, 0.2);
    assert_eq!(count, 3);
    let solid = meshed(&tree);
    assert_eq!(solid.parts, 1);
    let analytic = TUBE - 3.0 * slot_volume(60.4, 3.4);
    assert!((analytic - 143_532.2).abs() < 0.05, "{analytic}");
    within_bound(&solid, analytic);
    let removed = plain.volume - solid.volume;
    assert!(
        (removed - 3.0 * slot_volume(60.4, 3.4)).abs() < 0.5,
        "{removed}"
    );
    assert_eq!(solid.bbox, plain.bbox);
}

#[test]
fn slot_measures_60_4_by_3_4() {
    let model = kit();
    let (tree, _) = slotted(&model, 0.2);
    let solid = meshed(&tree);
    let groups = slot_vertices(&model, &solid);
    assert_eq!(groups.len(), 3);
    for (k, slot) in groups.iter().enumerate() {
        assert!(slot.len() >= 8, "slot {}: {} vertices", k + 1, slot.len());
        // Along the chord: the 60 mm tab from 20 mm, 0.2 mm more each end.
        let (x0, x1) = span(slot, 0);
        assert!((x0 - 19.8).abs() < 1e-6 && (x1 - 80.2).abs() < 1e-6);
        assert!(((x1 - x0) - 60.4).abs() < 1e-6, "length {}", x1 - x0);
        // Across: the 3 mm fin, 0.2 mm more each side, about the fin's plane.
        let (z0, z1) = span(slot, 2);
        assert!((z0 + 1.7).abs() < 1e-6 && (z1 - 1.7).abs() < 1e-6);
        assert!(((z1 - z0) - 3.4).abs() < 1e-6, "width {}", z1 - z0);
        // Every vertex is on one of the slot's four walls, so the walls are
        // flat and square to the chord.
        for p in slot {
            let on_side = (p[2].abs() - 1.7).abs() < 1e-6;
            let on_end = (p[0] - 19.8).abs() < 1e-6 || (p[0] - 80.2).abs() < 1e-6;
            assert!(on_side || on_end, "slot {}: {p:?}", k + 1);
        }
    }
    // Through the wall: the slots open on the bore as well as outside.
    let between: Vec<f64> = solid
        .positions
        .iter()
        .filter(|p| p[0] > 320.0 && p[0] < 400.0)
        .map(|p| p[1].hypot(p[2]))
        .collect();
    let on = |r: f64| {
        between
            .iter()
            .filter(|q| **q <= r + 1e-9 && **q >= r - 0.011)
            .count()
    };
    assert!(on(INNER) >= 12 && on(OUTER) >= 12);
    assert_eq!(on(INNER) + on(OUTER), between.len());
}

#[test]
fn slot_clearance_grows_slots_only() {
    let model = kit();
    // A body that already has a cut in it: the cut is not a tab slot.
    let body = tree_of(&model, "body");
    let vent = Node::new(
        "body/cut/vent-1",
        Some("vent"),
        Op::Extrude {
            region: Region2 {
                outer: Contour2::Circle {
                    center: [250.0, 0.0],
                    r: 3.0,
                },
                holes: Vec::new(),
            },
            height: 60.0,
        },
    );
    let cut = Node::new(
        "body/cut",
        Some("body"),
        Op::Difference {
            base: Box::new(body),
            cutters: vec![vent],
        },
    );
    let at = |clearance: f64| {
        tab_slots(
            &ctx(&model),
            component(&model, "body"),
            cut.clone(),
            clearance,
            &[],
        )
        .unwrap()
    };
    let (tight, n0) = at(0.0);
    let (loose, n1) = at(0.2);
    assert_eq!((n0, n1), (3, 3));
    for tree in [&tight, &loose] {
        assert_eq!(tree.id, "body/cut/slotted");
        assert_eq!(tree.source.as_deref(), Some("body"));
        // The part and its cut are what they were.
        assert_eq!(parts(tree).0, &cut);
        assert_eq!(bounds(tree, &IDENTITY), bounds(&cut, &IDENTITY));
    }

    let fins = produce(&ctx(&model), component(&model, "fins")).unwrap();
    for (k, (a, b)) in parts(&tight).1.iter().zip(parts(&loose).1).enumerate() {
        let name = format!("body/slot/fins-{}", k + 1);
        assert_eq!((a.id.as_str(), b.id.as_str()), (&*name, &*name));
        assert_eq!(a.source.as_deref(), Some("fins"));
        let (ma, lo_a, hi_a, width_a) = cutter_box(a);
        let (mb, lo_b, hi_b, width_b) = cutter_box(b);
        // The tab's footprint: 60 mm from 20 mm, 4 mm deep, 3 mm wide,
        // about the plane of fin k, and 1 mm out past the tube.
        assert_eq!((lo_a, hi_a, width_a), ([20.0, -4.0], [80.0, 1.0], 3.0));
        assert_eq!(
            ma,
            compose(&fins.instances[k], &translation([0.0, 0.0, -1.5]))
        );
        // 0.2 mm more on each side and at the bottom, and nowhere else.
        assert_eq!((lo_b, hi_b, width_b), ([19.8, -4.2], [80.2, 1.0], 3.4));
        assert_eq!(
            mb,
            compose(&fins.instances[k], &translation([0.0, 0.0, -1.7]))
        );
        assert_eq!(hi_a[1], SLOT_OVERSHOOT_MM);
    }

    // On the mesh: the same outer size, and only the slots' volume apart.
    let (tight, _) = slotted(&model, 0.0);
    let (loose, _) = slotted(&model, 0.2);
    let (tight, loose) = (meshed(&tight), meshed(&loose));
    assert_eq!(tight.bbox, loose.bbox);
    let grown = tight.volume - loose.volume;
    let want = 3.0 * (slot_volume(60.4, 3.4) - slot_volume(60.0, 3.0));
    assert!((grown - want).abs() < 0.5, "{grown} against {want}");
}

#[test]
fn slot_none_for_a_zero_height_tab() {
    let kit = kit();
    let body = tree_of(&kit, "body");
    let none = |model: &EvaluatedModel, merged: &[String]| {
        let got = tab_slots(
            &ctx(model),
            component(model, "body"),
            body.clone(),
            0.2,
            merged,
        )
        .unwrap();
        // No slot: the very tree that was given, and a count of 0.
        assert_eq!(got, (body.clone(), 0));
    };

    // A tab of no height is no tab, so there is nothing to seat.
    let mut model = kit.clone();
    fins_mut(&mut model).tab.as_mut().unwrap().height = 0.0;
    none(&model, &[]);
    // Nor is one of no length, or a fin set with no tab at all.
    let mut model = kit.clone();
    fins_mut(&mut model).tab.as_mut().unwrap().length = 0.0;
    none(&model, &[]);
    let mut model = kit.clone();
    fins_mut(&mut model).tab = None;
    none(&model, &[]);
    // A tab that hangs from no part of the root chord belongs to no fin.
    let mut model = kit.clone();
    fins_mut(&mut model).tab.as_mut().unwrap().offset = 0.1;
    none(&model, &[]);
    // A fin set merged into the same solid fills its own slots.
    none(&kit, &["fins".to_string()]);
    // A fin set that is itself a cut is not a part with a tab.
    let mut model = kit.clone();
    component_mut(&mut model, "fins").cut = true;
    none(&model, &[]);
    // A tab that is wholly past the end of the tube does not enter it.
    let mut model = kit.clone();
    component_mut(&mut model, "fins").x_fore = 0.45;
    none(&model, &[]);

    // The kit's other fin set has no tab, and other parts have no fins.
    let (_, count) = slotted(&kit, 0.0);
    assert_eq!(count, 3);
    let mount = tree_of(&kit, "mount");
    let got = tab_slots(
        &ctx(&kit),
        component(&kit, "mount"),
        mount.clone(),
        0.0,
        &[],
    )
    .unwrap();
    assert_eq!(got, (mount, 0));

    // A clearance below zero is no clearance.
    for bad in [-0.1, f64::NAN, f64::INFINITY] {
        let e = tab_slots(&ctx(&kit), component(&kit, "body"), body.clone(), bad, &[]).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest);
        assert_eq!(e.component.as_deref(), Some("body"));
    }
}

#[test]
fn slot_follows_the_cant_of_its_fin() {
    let mut model = kit();
    fins_mut(&mut model).cant = 3.0_f64.to_radians();
    let plain = meshed(&tree_of(&model, "body"));
    let (tree, count) = slotted(&model, 0.2);
    assert_eq!(count, 3);

    // Each cutter is under the transform the fin producer gives that fin.
    let fins = produce(&ctx(&model), component(&model, "fins")).unwrap();
    assert_eq!(fins.instances.len(), 3);
    for (k, cutter) in parts(&tree).1.iter().enumerate() {
        let (m, lo, hi, width) = cutter_box(cutter);
        assert_eq!(
            m,
            compose(&fins.instances[k], &translation([0.0, 0.0, -1.7]))
        );
        assert_eq!((lo, hi, width), ([19.8, -4.2], [80.2, 1.0], 3.4));
        // Turned off the body axis, about the span.
        assert!((m[0][0] - 3.0_f64.to_radians().cos()).abs() < 1e-12);
    }

    let solid = meshed(&tree);
    assert_eq!(solid.parts, 1);
    assert_eq!(solid.bbox, plain.bbox);
    // In its fin's frame each slot is the same 60.4 x 3.4 mm box.
    for slot in slot_vertices(&model, &solid) {
        assert!(slot.len() >= 8);
        let (x0, x1) = span(&slot, 0);
        let (z0, z1) = span(&slot, 2);
        assert!((x0 - 19.8).abs() < 1e-6 && (x1 - 80.2).abs() < 1e-6);
        assert!((z0 + 1.7).abs() < 1e-6 && (z1 - 1.7).abs() < 1e-6);
    }
    // A slot at 3 degrees takes nearly what a straight one does.
    let removed = plain.volume - solid.volume;
    let straight = 3.0 * slot_volume(60.4, 3.4);
    assert!((removed - straight).abs() < 0.01 * straight, "{removed}");
}

#[test]
fn slot_at_the_end_of_the_tube_runs_out_through_it() {
    // The tab's aft end on the tube's aft face (station 420 mm): the slot is
    // an open notch, cut 1 mm past the end so no cutter face lies on it.
    let mut model = kit();
    component_mut(&mut model, "fins").x_fore = 0.34;
    let plain = meshed(&tree_of(&model, "body"));
    let (tree, count) = slotted(&model, 0.0);
    assert_eq!(count, 3);
    for cutter in parts(&tree).1 {
        let (_, lo, hi, _) = cutter_box(cutter);
        assert_eq!((lo, hi), ([20.0, -4.0], [81.0, 1.0]));
    }
    let solid = meshed(&tree);
    assert_eq!(solid.parts, 1);
    assert_eq!(solid.bbox, plain.bbox);
    // Past the end there is nothing to remove.
    let removed = plain.volume - solid.volume;
    assert!(
        (removed - 3.0 * slot_volume(60.0, 3.0)).abs() < 0.5,
        "{removed}"
    );

    // Half a micrometre short of the end leaves no wall either.
    component_mut(&mut model, "fins").x_fore = 0.34 - 5.0e-7;
    let (tree, _) = slotted(&model, 0.0);
    let (_, lo, hi, _) = cutter_box(&parts(&tree).1[0]);
    assert_eq!((lo[0], hi[0]), (20.0, 81.0005));
    assert_eq!(meshed(&tree).parts, 1);

    // Half a millimetre short is a wall the model asked for: as designed.
    component_mut(&mut model, "fins").x_fore = 0.3395;
    let (tree, _) = slotted(&model, 0.0);
    let (_, lo, hi, _) = cutter_box(&parts(&tree).1[0]);
    assert_eq!((lo[0], hi[0]), (20.0, 80.0));
    // With clearance the slot passes the end, and is run out the same way.
    let (tree, _) = slotted(&model, 0.6);
    let (_, lo, hi, _) = cutter_box(&parts(&tree).1[0]);
    assert_eq!((lo[0], hi[0]), (19.4, 81.5));
    assert_eq!(meshed(&tree).parts, 1);
}

#[test]
fn slot_on_a_tapered_parent_runs_past_its_largest_radius() {
    // Fins on a flare from 60 mm to 98 mm: the root stands at the flare's
    // radius under the root leading edge, and the wall rises aft of it.
    let model = model_of(
        r#"
name = "Flared"

[c.nose]
type = "nose_cone"
shape = "ogive"
length = "100 mm"
od = "60 mm"
thickness = "2 mm"

[c.flare]
type = "transition"
attach = { to = "nose.base" }
shape = "conical"
length = "60 mm"
fore_od = "60 mm"
aft_od = "98 mm"
thickness = "2.5 mm"

[c.fins]
type = "trapezoidal_fin_set"
attach = { to = "flare.fore", at = "root_le", offset = "12 mm" }
count = 4
root_chord = "40 mm"
tip_chord = "20 mm"
span = "30 mm"
sweep = "10 mm"
thickness = "3 mm"
cross_section = "square"
tab = { height = "4 mm", length = "20 mm", offset = "10 mm" }
"#,
    );
    assert_eq!(model.components.len(), 3, "{:#?}", model.diagnostics);
    let flare = component(&model, "flare");
    let fins = component(&model, "fins");
    assert_eq!(fins.parent.as_deref(), Some("flare"));
    // The flare's own solid: its typed meridian at its station.
    let contours = section(flare, TOL).expect("closes");
    assert_eq!(contours.len(), 1);
    let base = Node::new(
        "flare",
        Some("flare"),
        Op::Revolve {
            profile: contour_moved(&contour_mm(&contours[0]), [flare.x_fore * 1000.0, 0.0]),
        },
    );

    // The model stands the fin at the flare's radius at the middle of its
    // root, 12 + 20 mm along a cone that widens 19 mm in 60 mm.
    let root = model_root_radius(&model, "fins");
    assert!((root - (30.0 + 19.0 * 32.0 / 60.0)).abs() < 1e-6, "{root}");
    let (tree, count) = tab_slots(&ctx(&model), flare, base.clone(), 0.2, &[]).unwrap();
    assert_eq!(count, 4);
    assert_eq!(tree.id, "flare/slotted");
    let (kept, cutters) = parts(&tree);
    assert_eq!(kept, &base);
    for (k, cutter) in cutters.iter().enumerate() {
        assert_eq!(cutter.id, format!("flare/slot/fins-{}", k + 1));
        let (_, lo, hi, width) = cutter_box(cutter);
        // Inner face at the root radius less the tab and the clearance;
        // outer face 1 mm past the flare's largest radius, 49 mm.
        assert_eq!((lo, width), ([9.8, -4.2], 3.4));
        assert_eq!(hi[0], 30.2);
        assert!((root + hi[1] - 50.0).abs() < 2e-6, "{}", root + hi[1]);
    }

    // Each slot removes what the flare has inside that slot's box, and no
    // more: the four boxes are apart.
    let whole = meshed(&base);
    let solid = meshed(&tree);
    assert_eq!(solid.parts, 1);
    assert_eq!(solid.bbox, whole.bbox);
    let inside: f64 = cutters
        .iter()
        .map(|c| {
            let both = Node::new(
                "both",
                None,
                Op::Intersection(vec![base.clone(), c.clone()]),
            );
            meshed(&both).volume
        })
        .sum();
    assert!(inside > 100.0, "{inside}");
    assert!(
        (whole.volume - solid.volume - inside).abs() < 1e-6,
        "{} removed, {inside} inside the boxes",
        whole.volume - solid.volume
    );
}

/// The radius the model's own geometry (`rw_geom::build`, what the viewport
/// draws and mass uses) stands a fin set at, millimetres.
fn model_root_radius(model: &EvaluatedModel, id: &str) -> f64 {
    rw_geom::build(model)
        .components
        .into_iter()
        .find(|g| g.id == id)
        .and_then(|g| g.fins)
        .expect("a fin set")
        .root_radius
        * 1000.0
}

#[test]
fn slot_and_fin_on_a_cone_stand_where_the_model_puts_the_fin() {
    // C3: a square fin on a conical nose 200 mm long on a 100 mm base, its
    // root over stations 80 to 120 mm and a tab 5 mm deep over 95 to
    // 105 mm. The model stands the fin at the nose's radius at the middle
    // of its root: 50 x 100 / 200 = 25 mm. The fin, its slot and a merge all
    // take that radius, not the base radius of 50 mm.
    let model = model_of(
        r#"
schema = 1
name = "Cone fins"

[c.nose]
type = "nose_cone"
shape = "conical"
length = "200 mm"
od = "100 mm"
thickness = "2 mm"

[c.fins]
type = "trapezoidal_fin_set"
attach = { to = "nose.tip", at = "root_le", offset = "80 mm" }
count = 3
root_chord = "40 mm"
tip_chord = "20 mm"
span = "30 mm"
sweep = "10 mm"
thickness = "3 mm"
cross_section = "square"
tab = { height = "5 mm", length = "10 mm", offset = "15 mm" }
"#,
    );
    assert_eq!(model.components.len(), 2, "{:#?}", model.diagnostics);
    let want = model_root_radius(&model, "fins");
    assert!((want - 25.0).abs() < 1e-9, "{want}");
    let nose = component(&model, "nose");
    let fins = component(&model, "fins");
    assert_eq!(fins.parent.as_deref(), Some("nose"));
    assert!((fins.x_fore - 0.08).abs() < 1e-12, "{}", fins.x_fore);

    // The fin: each instance moves the root line out to 25 mm.
    let part = produce(&ctx(&model), fins).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(part.instances.len(), 3);
    for m in &part.instances {
        let r = (m[1][3] * m[1][3] + m[2][3] * m[2][3]).sqrt();
        assert!((r - want).abs() < 1e-6, "fin root at {r} mm");
    }

    // The slot: from 25 - 5 - 0.2 mm out to 1 mm past the nose's largest
    // radius, under the same transform as the fin.
    let tree = tree_of(&model, "nose");
    let (slotted, count) = tab_slots(&ctx(&model), nose, tree.clone(), 0.2, &[]).unwrap();
    assert_eq!(count, 3);
    let (_, cutters) = parts(&slotted);
    for (cutter, fin) in cutters.iter().zip(&part.instances) {
        let (m, lo, hi, width) = cutter_box(cutter);
        // The box is the fin's frame moved half its width down the fin's
        // own Z, so it straddles the fin.
        for i in 0..3 {
            for j in 0..3 {
                assert!((m[i][j] - fin[i][j]).abs() < 1e-12, "{m:?} {fin:?}");
            }
            let want = fin[i][3] - 0.5 * width * fin[i][2];
            assert!((m[i][3] - want).abs() < 1e-9, "{m:?} {fin:?}");
        }
        assert_eq!(lo, [14.8, -5.2]);
        assert!((want + hi[1] - 51.0).abs() < 2e-6, "{}", want + hi[1]);
    }
    // It cuts the nose's wall: the wall between radius 23.5 and 26.25 mm
    // over the tab (the cone's radius at 94.8 and 105.2 mm, less 2 mm
    // along the normal) lies inside the box.
    let whole = meshed(&tree);
    let cut = meshed(&slotted);
    assert!(
        whole.volume - cut.volume > 3.0 * 10.0 * 3.0,
        "{}",
        whole.volume - cut.volume
    );
}
