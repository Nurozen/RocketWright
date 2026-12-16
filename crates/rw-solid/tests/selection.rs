//! Selection (R2.2, R2.4, R2.5, R3.2, R7.2): children by containment in
//! station order, skipped parts with reasons, every instance as its own
//! solid, a component's separate bodies as `<id>-part<n>`, the print
//! orientation of every exportable kind, one segment count per file, and
//! 3MF build items 10 mm apart along +X. Models are evaluated from fixture
//! sources embedded at compile time.

use rw_geom::segments::circle_segments;
use rw_model::{
    EvalComponent, EvalInstance, EvalOptions, EvalShape, EvaluatedModel, SourceSet, eval,
    parse_source_with_warnings,
};
use rw_solid::diag::{SolidFacts, export_warnings};
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::place::{Rest, rest_for};
use rw_solid::plan::{BED_GAP_MM, children_of};
use rw_solid::produce::{EXPORTABLE, ProduceCtx, produce};
use rw_solid::tree::{IDENTITY, Node, Op, apply, bounds, translation};
use rw_solid::{
    Bbox, BuildCaps, ExportPlan, Instances, PartFormat, PartRequest, Placement, PlannedSolid,
    SolidErrorKind, plan,
};

const TOL: f64 = 0.01;

const KIT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/printable-kit/rocket.rw.toml"
));

const CASE1: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/case1/rocket.rw.toml"
));

const CASE3: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/case3/rocket.rw.toml"
));

/// The kinds the kit lacks, mounted on the kit's tube and motor mount, so
/// that one model holds every exportable kind.
const EVERY_KIND_EXTRA: &str = r#"
[c.elliptic]
type = "elliptical_fin_set"
name = "Elliptical fins"
attach = { to = "body.fore", at = "root_le", offset = "20 mm" }
count = 3
root_chord = "60 mm"
span = "40 mm"
thickness = "3 mm"
cross_section = "square"

[c.freeform]
type = "freeform_fin_set"
name = "Freeform fins"
attach = { to = "body.fore", at = "root_le", offset = "20 mm", spin = "60 deg" }
count = 3
points = [["0 mm", "0 mm"], ["25 mm", "30 mm"], ["60 mm", "30 mm"], ["60 mm", "0 mm"]]
thickness = "2 mm"
cross_section = "square"

[c.tubes]
type = "tube_fin_set"
name = "Tube fins"
attach = { to = "body.fore", at = "fore", offset = "150 mm" }
count = 6
length = "60 mm"
od = "20 mm"
id = "18 mm"

[c.block]
type = "engine_block"
name = "Engine block"
attach = { to = "mount.inner", at = "fore", offset = "2 mm" }
length = "5 mm"
od = "36 mm"
id = "30 mm"

[c.tank]
type = "tank"
name = "Tank"
attach = { to = "body.inner", at = "fore", offset = "10 mm" }
length = "60 mm"
od = "90 mm"
wall = "2 mm"
end_cap = "flat"
"#;

fn model_of(text: &str) -> EvaluatedModel {
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    eval(&set, &EvalOptions::default())
}

fn kit() -> EvaluatedModel {
    let model = model_of(KIT);
    assert_eq!(model.components.len(), 14, "{:#?}", model.diagnostics);
    model
}

fn component<'a>(model: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    model.components.iter().find(|c| c.id == id).expect(id)
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

fn planned(model: &EvaluatedModel, request: &PartRequest) -> ExportPlan {
    plan(model, request, BuildCaps::default()).unwrap_or_else(|e| panic!("{e}"))
}

fn names(p: &ExportPlan) -> Vec<&str> {
    p.solids.iter().map(|s| s.name.as_str()).collect()
}

fn file_names(p: &ExportPlan) -> Vec<&str> {
    p.files.iter().map(|f| f.name.as_str()).collect()
}

fn with_children(list: &[&str], format: PartFormat) -> PartRequest {
    PartRequest {
        components: ids(list),
        format,
        include_children: true,
        ..PartRequest::default()
    }
}

fn meshed(s: &PlannedSolid) -> MeshSolid {
    let opts = MeshOptions {
        tolerance_mm: TOL,
        segments: s.segments,
    };
    evaluate(&s.placed(), &opts).unwrap_or_else(|e| panic!("{}: {e}", s.name))
}

/// Deviation 6's list for the kit's `body`.
const BODY_CHILDREN: [&str; 10] = [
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
];

/// F5: a ring whose vent holes only touch its rim is a part the user expects,
/// so a set that holds it fails by name; it is not left out with a reason.
#[test]
fn a_ring_with_a_tangent_cut_fails_the_set_it_is_in() {
    let model = model_of(&KIT.replacen("radial = \"33 mm\"", "radial = \"38 mm\"", 1));
    let e = plan(
        &model,
        &with_children(&["body"], PartFormat::Stl),
        BuildCaps { step: false },
    )
    .unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::ZeroThickness, "{e}");
    assert_eq!(e.component.as_deref(), Some("ring_fwd"));
}

#[test]
fn plan_body_with_children_is_ten_solids_in_station_order() {
    let model = kit();
    let p = planned(&model, &with_children(&["body"], PartFormat::Stl));
    assert!(p.options.include_children);
    assert_eq!(names(&p), BODY_CHILDREN);
    for s in &p.solids {
        assert_eq!(s.component_ids, std::slice::from_ref(&s.name));
        assert_eq!(s.instance, None);
    }
    let files: Vec<String> = BODY_CHILDREN.iter().map(|id| format!("{id}.stl")).collect();
    assert_eq!(file_names(&p), files);
    // The parachute is left out with a reason; the cut is in its ring.
    assert_eq!(p.skipped.len(), 1, "{:?}", p.skipped);
    assert_eq!(p.skipped[0].id, "chute");
    assert_eq!(p.skipped[0].reason, "A parachute has no solid to export.");
    assert!(p.solids.iter().all(|s| s.name != "vents"));
    let ring = p.solids.iter().find(|s| s.name == "ring_fwd").unwrap();
    assert_eq!(ring.cuts, 3);
    // Each solid is what its own export gives.
    for s in &p.solids {
        let alone = planned(
            &model,
            &PartRequest {
                components: ids(&[&s.name]),
                ..PartRequest::default()
            },
        );
        assert_eq!(alone.solids, std::slice::from_ref(s), "{}", s.name);
    }
    // Mixed kinds: no outline format, and asking for one names a child.
    let writable: Vec<bool> = p.formats.iter().map(|f| f.writable).collect();
    assert_eq!(writable, [true, true, false, false, false]);
    let e = plan(
        &model,
        &with_children(&["ring_aft", "mount"], PartFormat::Dxf),
        BuildCaps::default(),
    )
    .unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::WrongFormat);
    assert_eq!(e.component.as_deref(), Some("mount"));
    // The walk itself, kinds with no solid included, fore to aft.
    let walked: Vec<&str> = children_of(&model, component(&model, "body"))
        .iter()
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(
        walked,
        [
            "chute",
            "lug",
            "bulkhead",
            "coupler",
            "fins",
            "fins_airfoil",
            "mount",
            "ring_fwd",
            "button",
            "ring_aft"
        ]
    );
}

#[test]
fn plan_children_never_follow_the_axial_chain() {
    let model = kit();
    // The nose's shoulder sits in the body, but the body is the next
    // section of the chain, not a child; the boattail is not the body's.
    let p = planned(&model, &with_children(&["nose"], PartFormat::Stl));
    assert_eq!(names(&p), ["nose"]);
    assert!(p.skipped.is_empty());
    let p = planned(&model, &with_children(&["boattail"], PartFormat::Stl));
    assert_eq!(names(&p), ["boattail"]);
    // The kit's rings sit in the body, whatever they are attached to, so the
    // mount has no children; a ring whose only child is its cut has none.
    let p = planned(&model, &with_children(&["mount"], PartFormat::Stl));
    assert_eq!(names(&p), ["mount"]);
    let p = planned(&model, &with_children(&["ring_fwd"], PartFormat::Dxf));
    assert_eq!(names(&p), ["ring_fwd"]);
    assert_eq!(p.solids[0].cuts, 3);
    // An id that is also a child keeps its first place and is taken once.
    let p = planned(
        &model,
        &with_children(&["ring_aft", "lug", "body"], PartFormat::Stl),
    );
    let mut want = vec!["ring_aft", "lug", "body"];
    want.extend(
        BODY_CHILDREN[1..]
            .iter()
            .filter(|id| !["ring_aft", "lug"].contains(id)),
    );
    assert_eq!(names(&p), want);
    // Without the option, only the ids.
    let p = planned(
        &model,
        &PartRequest {
            components: ids(&["mount"]),
            ..PartRequest::default()
        },
    );
    assert_eq!(names(&p), ["mount"]);
    assert!(p.skipped.is_empty());
}

#[test]
fn plan_a_child_with_no_volume_is_skipped_not_fatal() {
    let mut model = kit();
    let c = model
        .components
        .iter_mut()
        .find(|c| c.id == "coupler")
        .unwrap();
    if let EvalShape::Coupler { od, id, .. } = &mut c.shape {
        *id = *od;
    }
    let p = planned(&model, &with_children(&["body"], PartFormat::Stl));
    assert_eq!(p.solids.len(), 9);
    assert!(p.solids.iter().all(|s| s.name != "coupler"));
    let skipped: Vec<&str> = p.skipped.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(skipped, ["chute", "coupler"]);
    let reason = &p.skipped[1].reason;
    assert!(reason.starts_with("The part has no volume"), "{reason}");
    assert!(reason.ends_with('.'), "{reason}");
    // Asked for by id it is still an error.
    let e = plan(
        &model,
        &PartRequest {
            components: ids(&["coupler"]),
            ..PartRequest::default()
        },
        BuildCaps::default(),
    )
    .unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
}

#[test]
fn plan_body_with_children_in_one_3mf_sits_ten_millimetres_apart() {
    let model = kit();
    let p = planned(&model, &with_children(&["body"], PartFormat::ThreeMf));
    assert_eq!(file_names(&p), ["body.3mf"]);
    assert_eq!(names(&p), BODY_CHILDREN);
    let file = &p.files[0];
    assert_eq!(file.solids, (0..10).collect::<Vec<_>>());
    assert_eq!(file.offsets_mm.len(), 10);
    assert_eq!(file.offsets_mm[0], [0.0; 3]);

    // R3.2: the coaxial solids share the count of the tube's 49 mm; the lug,
    // the button and the fins keep their own.
    let shared = circle_segments(49.0, TOL);
    assert_eq!(shared, 156);
    for s in &p.solids {
        let coaxial = !matches!(s.name.as_str(), "lug" | "button" | "fins" | "fins_airfoil");
        if coaxial {
            assert_eq!(s.segments, shared, "{}", s.name);
        }
    }
    let lug = p.solids.iter().find(|s| s.name == "lug").unwrap();
    assert_eq!(lug.segments, circle_segments(5.0, TOL));

    // Boxes after the offset: on the bed, 10 mm apart along +X in order, no
    // two overlapping.
    let boxes: Vec<Bbox> = p.placed_bounds().into_iter().map(Option::unwrap).collect();
    for (k, b) in boxes.iter().enumerate() {
        assert!(b.min[2].abs() < 1e-9, "{}: {b:?}", p.solids[k].name);
        if k > 0 {
            let gap = b.min[0] - boxes[k - 1].max[0];
            assert!((gap - BED_GAP_MM).abs() < 1e-9, "gap before {k}: {gap}");
        }
        for (j, a) in boxes.iter().enumerate().take(k) {
            let overlap = (0..3).all(|i| a.min[i] < b.max[i] && b.min[i] < a.max[i]);
            assert!(!overlap, "{j} and {k} overlap");
        }
    }
    // The planned boxes are the meshes' boxes moved by the offsets (R6.1).
    for ((s, b), offset) in p.solids.iter().zip(&boxes).zip(&file.offsets_mm) {
        let m = meshed(s);
        for (k, d) in offset.iter().enumerate() {
            assert!((m.bbox.min[k] + d - b.min[k]).abs() < 1e-6, "{}", s.name);
            assert!((m.bbox.max[k] + d - b.max[k]).abs() < 1e-6, "{}", s.name);
        }
        assert_eq!(m.parts, 1, "{}", s.name);
    }

    // In the body frame nothing moves, and the boxes are the body frame's.
    let design = PartRequest {
        placement: Some(Placement::Design),
        ..with_children(&["body"], PartFormat::ThreeMf)
    };
    let p = planned(&model, &design);
    assert_eq!(p.files[0].offsets_mm, vec![[0.0; 3]; 10]);
    let body = p.placed_bounds()[0].unwrap();
    assert_eq!(body.min[0], 180.0);
    assert_eq!(body.max[0], 420.0);
}

#[test]
fn plan_children_are_found_recursively() {
    // `fixtures/case1`: the engine block is in the motor tube, which is in
    // the body; the recovery parts and the wadding have no solid.
    let model = model_of(CASE1);
    let p = planned(&model, &with_children(&["mmt"], PartFormat::Stl));
    assert_eq!(names(&p), ["mmt", "block"]);
    let p = planned(&model, &with_children(&["body"], PartFormat::Stl));
    assert_eq!(names(&p).first(), Some(&"body"));
    assert!(names(&p).contains(&"block"));
    let mmt = names(&p).iter().position(|n| *n == "mmt").unwrap();
    let block = names(&p).iter().position(|n| *n == "block").unwrap();
    // Station order, not tree order: the block sits 2 mm into the tube.
    assert!(mmt < block);
    let mut skipped: Vec<(&str, &str)> = p
        .skipped
        .iter()
        .map(|s| (s.id.as_str(), s.reason.as_str()))
        .collect();
    skipped.sort_unstable();
    assert_eq!(
        skipped,
        [
            ("chute", "A parachute has no solid to export."),
            ("cord", "A shock cord has no solid to export."),
            ("wadding", "A mass component has no solid to export."),
        ]
    );
    let r = PartRequest {
        merge: true,
        ..with_children(&["mmt"], PartFormat::Stl)
    };
    let p = planned(&model, &r);
    assert_eq!(names(&p), ["mmt-merged"]);
    assert_eq!(p.solids[0].component_ids, ["mmt", "block"]);
}

#[test]
fn plan_children_merge_into_one_solid() {
    let model = kit();
    let r = PartRequest {
        merge: true,
        ..with_children(&["body"], PartFormat::ThreeMf)
    };
    let p = planned(&model, &r);
    assert_eq!(file_names(&p), ["body-merged.3mf"]);
    assert_eq!(p.solids[0].component_ids, BODY_CHILDREN);
    assert_eq!(p.skipped.len(), 1);
    assert_eq!(p.skipped[0].id, "chute");
    // The fins are in the merge, so the tube is not slotted for them.
    assert_eq!(p.solids[0].tab_slots, 0);
}

#[test]
fn plan_every_instance_is_its_own_solid() {
    let model = kit();
    let all = |id: &str, format: PartFormat, placement: Placement| PartRequest {
        components: ids(&[id]),
        format,
        instances: Instances::All,
        placement: Some(placement),
        ..PartRequest::default()
    };
    let p = planned(&model, &all("fins", PartFormat::Stl, Placement::Print));
    assert_eq!(names(&p), ["fins-1", "fins-2", "fins-3"]);
    assert_eq!(file_names(&p), ["fins-1.stl", "fins-2.stl", "fins-3.stl"]);
    let numbers: Vec<Option<u32>> = p.solids.iter().map(|s| s.instance).collect();
    assert_eq!(numbers, [Some(1), Some(2), Some(3)]);
    // Printed, each fin lies flat as built: the same tree, the same place.
    let one = planned(
        &model,
        &PartRequest {
            components: ids(&["fins"]),
            ..PartRequest::default()
        },
    );
    for s in &p.solids {
        assert_eq!(s.tree, one.solids[0].tree);
        assert_eq!(s.place, one.solids[0].place);
        assert_eq!(s.component_ids, ["fins"]);
    }
    // In the body frame each sits at its own roll.
    let p = planned(&model, &all("fins", PartFormat::Stl, Placement::Design));
    assert_eq!(p.solids.len(), 3);
    let centres: Vec<[f64; 3]> = p
        .solids
        .iter()
        .map(|s| {
            let b = bounds(&s.tree, &IDENTITY).unwrap();
            [0, 1, 2].map(|k| 0.5 * (b.min[k] + b.max[k]))
        })
        .collect();
    assert!(centres[0] != centres[1] && centres[1] != centres[2]);
    // One 3MF, 10 mm apart.
    let p = planned(&model, &all("fins", PartFormat::ThreeMf, Placement::Print));
    assert_eq!(file_names(&p), ["fins.3mf"]);
    let boxes: Vec<Bbox> = p.placed_bounds().into_iter().map(Option::unwrap).collect();
    for k in 1..3 {
        assert!((boxes[k].min[0] - boxes[k - 1].max[0] - BED_GAP_MM).abs() < 1e-9);
    }
    // A component with one instance keeps its bare name.
    let p = planned(&model, &all("lug", PartFormat::Stl, Placement::Print));
    assert_eq!(names(&p), ["lug"]);
    assert_eq!(p.solids[0].instance, None);
}

#[test]
fn plan_every_instance_of_a_cluster_and_children_together() {
    let model = model_of(CASE3);
    let tubes = component(&model, "clustered_inner_tube");
    assert_eq!(tubes.instances.len(), 4);
    let r = PartRequest {
        components: ids(&["clustered_inner_tube"]),
        instances: Instances::All,
        format: PartFormat::ThreeMf,
        ..PartRequest::default()
    };
    let p = planned(&model, &r);
    assert_eq!(
        names(&p),
        [
            "clustered_inner_tube-1",
            "clustered_inner_tube-2",
            "clustered_inner_tube-3",
            "clustered_inner_tube-4"
        ]
    );
    // Off the body axis, each takes the count of its own 9.5 mm.
    for s in &p.solids {
        assert_eq!(s.segments, circle_segments(9.5, TOL), "{}", s.name);
        let m = meshed(s);
        assert_eq!(m.parts, 1);
        assert_eq!(m.bbox.min[2], 0.0);
        assert!((m.bbox.size()[2] - 75.0).abs() < 1e-9);
    }
    // Design placement: four tubes at four places.
    let design = PartRequest {
        placement: Some(Placement::Design),
        ..r
    };
    let p = planned(&model, &design);
    let mut centres: Vec<[i64; 2]> = p
        .solids
        .iter()
        .map(|s| {
            let b = bounds(&s.tree, &IDENTITY).unwrap();
            [1, 2].map(|k| (0.5 * (b.min[k] + b.max[k]) * 1000.0).round() as i64)
        })
        .collect();
    centres.sort_unstable();
    centres.dedup();
    assert_eq!(centres.len(), 4);
}

#[test]
fn plan_separate_bodies_are_parts_in_every_path() {
    // `fixtures/case3`'s nose: the shell ends at 25.5 mm inside and the
    // shoulder is 24 mm out, so they share no material (deviation 3).
    let model = model_of(CASE3);
    let id = "nose_cone";
    let one = |format: PartFormat| PartRequest {
        components: ids(&[id]),
        format,
        ..PartRequest::default()
    };
    let p = planned(&model, &one(PartFormat::Stl));
    assert_eq!(names(&p), ["nose_cone-part1", "nose_cone-part2"]);
    assert_eq!(
        file_names(&p),
        ["nose_cone-part1.stl", "nose_cone-part2.stl"]
    );
    // One count for both, from the nose's largest radius.
    assert_eq!(p.solids[0].segments, p.solids[1].segments);
    assert_eq!(p.solids[0].segments, circle_segments(27.5, TOL));
    for s in &p.solids {
        assert_eq!(s.component_ids, [id]);
        assert_eq!(s.instance, None);
        let m = meshed(s);
        assert_eq!(m.parts, 1, "{}", s.name);
        assert_eq!(m.bbox.min[2], 0.0, "{}", s.name);
    }
    // Fore to aft: the shell first, the shoulder second.
    let fore = |s: &PlannedSolid| bounds(&s.tree, &IDENTITY).unwrap().min[0];
    assert!(fore(&p.solids[0]) < fore(&p.solids[1]));

    // 3MF: one file, two objects, 10 mm apart.
    let p = planned(&model, &one(PartFormat::ThreeMf));
    assert_eq!(file_names(&p), ["nose_cone.3mf"]);
    assert_eq!(names(&p), ["nose_cone-part1", "nose_cone-part2"]);
    let boxes: Vec<Bbox> = p.placed_bounds().into_iter().map(Option::unwrap).collect();
    assert!((boxes[1].min[0] - boxes[0].max[0] - BED_GAP_MM).abs() < 1e-9);

    // Design placement, every instance, children: the same two names.
    let r = PartRequest {
        placement: Some(Placement::Design),
        instances: Instances::All,
        include_children: true,
        ..one(PartFormat::Stl)
    };
    let p = planned(&model, &r);
    assert_eq!(names(&p)[..2], ["nose_cone-part1", "nose_cone-part2"]);
    assert_eq!(p.solids[0].place, IDENTITY);

    // A merge is one solid whatever its members' bodies.
    let r = PartRequest {
        merge: true,
        ..one(PartFormat::Stl)
    };
    assert_eq!(names(&planned(&model, &r)), ["nose_cone-merged"]);
}

/// The kit's `vents` turned into a window through the first fin: a disc of
/// 18 mm on an axis 80 mm out, at the first fin's roll, 20 mm behind the
/// root's leading edge.
fn kit_with_fin_window() -> EvaluatedModel {
    let mut model = kit();
    let fins = component(&model, "fins").clone();
    let roll = fins.roll + fins.instances.first().map_or(0.0, |i| i.roll);
    let c = model
        .components
        .iter_mut()
        .find(|c| c.id == "vents")
        .unwrap();
    c.parent = Some("fins".into());
    c.radial = 0.08;
    c.roll = 0.0;
    c.x_fore = fins.x_fore + 0.020;
    c.x_aft = c.x_fore + 0.006;
    c.instances = vec![EvalInstance {
        index: 0,
        pattern: None,
        offset: [0.0; 3],
        roll,
    }];
    model
}

#[test]
fn plan_print_of_a_part_that_rests_as_built_keeps_its_cuts() {
    let plain = kit();
    let model = kit_with_fin_window();
    let request = |placement: Placement, instances: Instances| PartRequest {
        components: ids(&["fins"]),
        placement: Some(placement),
        instances,
        ..PartRequest::default()
    };
    let uncut = planned(&plain, &request(Placement::Print, Instances::One));
    let p = planned(&model, &request(Placement::Print, Instances::One));
    let s = &p.solids[0];
    assert_eq!(s.cuts, 1);
    // The flat fin is still the base, untouched; only the cutter moved.
    let Op::Difference { base, cutters } = &s.tree.op else {
        panic!("a cut fin is a difference: {:?}", s.tree.op);
    };
    assert_eq!(**base, uncut.solids[0].tree);
    assert_eq!(cutters.len(), 1);
    assert_eq!(s.place, uncut.solids[0].place);

    // The window is really gone: a plate 3 mm thick through a disc of 18 mm
    // over 6 mm takes 6 x (the strip |z| < 1.5 of the circle) = 322.6 mm^3.
    let strip = {
        let (r, h) = (9.0_f64, 1.5_f64);
        // Area of a circle of radius r between z = -h and z = h.
        2.0 * (h * (r * r - h * h).sqrt() + r * r * (h / r).asin())
    };
    let window = 6.0 * strip;
    let whole = meshed(&uncut.solids[0]);
    let cut = meshed(s);
    assert_eq!(cut.parts, 1);
    let removed = whole.volume - cut.volume;
    let bound = 2.0 * TOL * cut.area;
    assert!(
        (removed - window).abs() <= bound,
        "removed {removed} mm^3, window {window}, bound {bound}"
    );
    // Still flat on the bed, in the same box.
    assert_eq!(cut.bbox.min[2], 0.0);
    for k in 0..3 {
        assert!((cut.bbox.min[k] - whole.bbox.min[k]).abs() < 1e-9);
        assert!((cut.bbox.max[k] - whole.bbox.max[k]).abs() < 1e-9);
    }
    // In the body frame the same material goes.
    let d = planned(&model, &request(Placement::Design, Instances::One));
    assert_eq!(d.solids[0].cuts, 1);
    let design = meshed(&d.solids[0]);
    assert!((design.volume - cut.volume).abs() < 1.0, "{design:?}");

    // Every instance: only the first fin has the window.
    let p = planned(&model, &request(Placement::Print, Instances::All));
    let cuts: Vec<u32> = p.solids.iter().map(|s| s.cuts).collect();
    assert_eq!(cuts, [1, 0, 0]);
    assert_eq!(p.solids[1].tree, uncut.solids[0].tree);
}

/// R2.5 for every exportable kind, planned, meshed and measured: on the bed,
/// centred, the stated end down.
#[test]
fn place_print_orientation_of_every_exportable_kind() {
    let model = model_of(&format!("{KIT}{EVERY_KIND_EXTRA}"));
    let ctx = ProduceCtx {
        model: &model,
        tolerance_mm: TOL,
    };
    let mut seen = Vec::new();
    for c in &model.components {
        let kind = c.shape.component_type();
        if c.cut || !EXPORTABLE.contains(&kind) {
            continue;
        }
        seen.push(kind);
        let p = planned(
            &model,
            &PartRequest {
                components: ids(&[&c.id]),
                ..PartRequest::default()
            },
        );
        let rest = rest_for(&c.shape).unwrap();
        assert_eq!(produce(&ctx, c).unwrap().rest, rest, "{}", c.id);
        for s in &p.solids {
            let m = meshed(s);
            let what = format!("{} ({})", s.name, kind.name());
            assert_eq!(m.bbox.min[2], 0.0, "{what} is not on the bed");
            for k in 0..2 {
                let centre = 0.5 * (m.bbox.min[k] + m.bbox.max[k]);
                assert!(centre.abs() < 1e-6, "{what}: centre {centre} on axis {k}");
            }
            let size = m.bbox.size();
            match rest {
                Rest::AftDown | Rest::ForeDown => {
                    // Stood on its axis: the body-frame length is the height,
                    // and the stated end is the one on the bed.
                    let b = bounds(&s.tree, &IDENTITY).unwrap();
                    assert!((size[2] - (b.max[0] - b.min[0])).abs() < 1e-9, "{what}");
                    let down = if rest == Rest::AftDown {
                        b.max[0]
                    } else {
                        b.min[0]
                    };
                    let z = apply(&s.place, [down, 0.0, 0.0])[2];
                    assert!(z.abs() < 1e-9, "{what}: the stated end is at z = {z}");
                }
                Rest::AsBuilt => {
                    let dims = match &c.shape {
                        EvalShape::RailButton { height, .. } => vec![(2, height * 1e3)],
                        EvalShape::TrapezoidalFinSet { fins, .. }
                        | EvalShape::EllipticalFinSet { fins, .. }
                        | EvalShape::FreeformFinSet { fins, .. } => {
                            // Lying flat: the thickness is the height, and
                            // the span runs along Y, longer than the
                            // thickness.
                            assert!(size[1] > size[2], "{what}: {size:?}");
                            vec![(2, fins.thickness * 1e3)]
                        }
                        other => panic!("{} does not rest as built", other.component_type().name()),
                    };
                    for (axis, want) in dims {
                        assert!(
                            (size[axis] - want).abs() < 0.01,
                            "{what}: size {size:?}, want {want} on axis {axis}"
                        );
                    }
                }
            }
        }
    }
    for kind in EXPORTABLE {
        assert!(seen.contains(kind), "no {} in the model", kind.name());
    }
}

#[test]
fn place_rest_is_the_part_frame_of_every_producer() {
    // Revolved kinds are built along +X at their station; the as-built kinds
    // flat or standing, so a plain print placement needs no instance.
    let model = model_of(&format!("{KIT}{EVERY_KIND_EXTRA}"));
    let p = planned(
        &model,
        &PartRequest {
            components: ids(&["button", "elliptic", "freeform"]),
            ..PartRequest::default()
        },
    );
    for s in &p.solids {
        let b = bounds(&s.tree, &IDENTITY).unwrap();
        // As built and lifted only: the part frame's z = 0 plane is the
        // bed, or the fin's mid-plane half a thickness up.
        assert_eq!(s.place[0][0], 1.0, "{}", s.name);
        assert_eq!(s.place[2][2], 1.0, "{}", s.name);
        assert!(b.min[2] <= 0.0, "{}", s.name);
    }
}

#[test]
fn split_joints_are_read_from_the_section_not_the_placed_tree() {
    // case3's nose: its shell and its shoulder share no material. The
    // loose-parts warning names the joint where the model puts it, from
    // the section the producer revolved, so a tree a placement or a cut
    // has moved (here: every tree shifted 500 mm along X) says the same.
    let model = model_of(CASE3);
    let p = planned(
        &model,
        &PartRequest {
            components: ids(&["nose_cone"]),
            ..PartRequest::default()
        },
    );
    assert_eq!(names(&p), ["nose_cone-part1", "nose_cone-part2"]);
    let facts = vec![
        SolidFacts {
            size_mm: [10.0, 10.0, 10.0],
            parts: 1,
            shells: 1,
        };
        2
    ];
    let loose = |p: &ExportPlan| -> String {
        let w = export_warnings(&model, p, &facts, PartFormat::Stl);
        let d: Vec<_> = w
            .diagnostics
            .iter()
            .filter(|d| d.code == "RW-W302")
            .collect();
        assert_eq!(d.len(), 1, "{:#?}", w.diagnostics);
        d[0].message.clone()
    };
    let before = loose(&p);
    let nose = component(&model, "nose_cone");
    let base = nose.x_aft * 1000.0;
    let at: f64 = before
        .split("meet at x = ")
        .nth(1)
        .and_then(|r| r.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{before}"));
    assert!((at - base).abs() < 1.0e-6, "{before} (base at {base} mm)");
    let mut moved = p.clone();
    for s in &mut moved.solids {
        s.tree = Node::new(
            format!("{}/moved", s.name),
            Some(&s.name),
            Op::Transform {
                m: translation([500.0, 0.0, 0.0]),
                child: Box::new(s.tree.clone()),
            },
        );
    }
    assert_eq!(loose(&moved), before);
}
