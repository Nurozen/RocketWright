//! The tracer on the printable kit (`fixtures/printable-kit`): a component id
//! goes through `plan`, the planned tree through the mesh backend, and the
//! result is held against the kit's closed-form sizes and volumes. The model
//! is evaluated from the fixture's source, embedded at compile time.

use std::f64::consts::PI;

use rw_geom::segments::circle_segments;
use rw_model::{
    EvalComponent, EvalOptions, EvalShape, EvaluatedModel, SourceSet, eval,
    parse_source_with_warnings,
};
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::place::Rest;
use rw_solid::produce::{ProduceCtx, produce};
use rw_solid::tree::{IDENTITY, Op, apply, bounds, rot_x, snap_angle};
use rw_solid::write::stl::stl;
use rw_solid::{
    BuildCaps, ExportOptions, ExportPlan, Instances, PartFormat, PartRequest, Placement,
    PlannedSolid, SolidErrorKind, Topology, plan,
};
use serde_json::Value;

const TOL: f64 = 0.01;

fn kit() -> EvaluatedModel {
    let text = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/printable-kit/rocket.rw.toml"
    ));
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("kit source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    let model = eval(&set, &EvalOptions::default());
    assert_eq!(model.components.len(), 14, "{:#?}", model.diagnostics);
    model
}

fn component<'a>(model: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    model.components.iter().find(|c| c.id == id).expect(id)
}

fn request(id: &str) -> PartRequest {
    PartRequest {
        components: vec![id.to_string()],
        ..PartRequest::default()
    }
}

fn planned(model: &EvaluatedModel, request: &PartRequest) -> ExportPlan {
    plan(model, request, BuildCaps::default()).unwrap_or_else(|e| panic!("{e}"))
}

/// The one solid of a plan, checked for the shape every tracer plan has.
fn one_solid<'a>(p: &'a ExportPlan, id: &str, ext: &str) -> &'a PlannedSolid {
    assert_eq!(p.solids.len(), 1);
    assert_eq!(p.files.len(), 1);
    assert_eq!(p.files[0].name, format!("{id}.{ext}"));
    assert_eq!(p.files[0].solids, [0]);
    assert_eq!(p.files[0].offsets_mm, [[0.0; 3]]);
    assert!(p.skipped.is_empty() && p.approximated.is_empty() && p.diagnostics.is_empty());
    let s = &p.solids[0];
    assert_eq!(s.name, id);
    assert_eq!(s.component_ids, [id]);
    assert_eq!(s.instance, None);
    assert_eq!(s.expect, Topology::SIMPLE);
    s
}

fn meshed(s: &PlannedSolid) -> MeshSolid {
    let opts = MeshOptions {
        tolerance_mm: TOL,
        segments: s.segments,
    };
    evaluate(&s.placed(), &opts).unwrap_or_else(|e| panic!("{e}"))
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

/// One of the kit's revolved parts in `print` placement: R8's size within
/// 0.05 mm, the aft face on `z = 0`, centred, one connected part, and the
/// closed-form volume within R3.4's bound.
fn revolved_kit_part(id: &str, od: f64, bore: f64, length: f64, table_volume: f64) {
    let model = kit();
    let p = planned(&model, &request(id));
    let s = one_solid(&p, id, "stl");
    assert_eq!(p.options, ExportOptions::default());
    assert_eq!(s.segments, circle_segments(0.5 * od, TOL));
    assert_eq!(s.segments % 4, 0);
    // A part on the body axis is one bare revolve in the body frame.
    assert!(matches!(s.tree.op, Op::Revolve { .. }), "{:?}", s.tree.op);
    assert_eq!(s.tree.id, id);
    assert_eq!(s.tree.source.as_deref(), Some(id));

    let solid = meshed(s);
    assert_eq!(solid.parts, 1);
    assert_eq!(solid.bbox.min[2], 0.0, "{id} does not rest on z = 0");
    let size = solid.bbox.size();
    for (got, want) in size.iter().zip([od, od, length]) {
        assert!((got - want).abs() <= 0.05, "{id}: size {size:?}");
    }
    assert_eq!(size[2], length);
    for axis in 0..2 {
        assert!((solid.bbox.min[axis] + solid.bbox.max[axis]).abs() < 1e-9);
    }
    // The plan's own box is the mesh's box.
    let boxed = bounds(&s.tree, &s.place).unwrap();
    for k in 0..3 {
        assert!((boxed.min[k] - solid.bbox.min[k]).abs() < 1e-9, "{id}");
        assert!((boxed.max[k] - solid.bbox.max[k]).abs() < 1e-9, "{id}");
    }

    let analytic = PI * (0.25 * od * od - 0.25 * bore * bore) * length;
    assert!((analytic - table_volume).abs() < 0.05, "{id}: {analytic}");
    within_bound(&solid, analytic);
    // Inscribed: never more material than the true circles hold.
    assert!(solid.volume < analytic);

    // The aft end is the one on the bed: the stated end, not just any end.
    let c = component(&model, id);
    let aft = apply(&s.place, [c.x_aft * 1000.0, 0.0, 0.0]);
    assert!(aft[2].abs() < 1e-9, "{id}: aft end at z = {}", aft[2]);
    let fore = apply(&s.place, [c.x_fore * 1000.0, 0.0, 0.0]);
    assert!((fore[2] - length).abs() < 1e-9);
}

#[test]
fn plan_kit_fin_is_28_triangles_and_17520_mm3_flat_on_the_bed() {
    let model = kit();
    let p = planned(&model, &request("fins"));
    let s = one_solid(&p, "fins", "stl");
    assert_eq!((s.cuts, s.tab_slots), (0, 0));
    let solid = meshed(s);
    assert_eq!(solid.triangles.len(), 28);
    assert_eq!(solid.positions.len(), 16);
    assert_eq!(solid.parts, 1);
    // Planform 5,600 mm^2 and tab 240 mm^2, 3 mm thick: a prism, so exact.
    assert!((solid.volume - 17_520.0).abs() < 1e-9, "{}", solid.volume);
    within_bound(&solid, 17_520.0);
    // Flat: chord along X, span along Y, resting on z = 0, centred.
    assert_eq!(solid.bbox.min, [-50.0, -42.0, 0.0]);
    assert_eq!(solid.bbox.max, [50.0, 42.0, 3.0]);
    assert_eq!(solid.bbox.size(), [100.0, 84.0, 3.0]);
    // The tab is at the bottom of the outline (lowest y), under the root.
    let tab_y = solid.bbox.min[1];
    let tab: Vec<f64> = solid
        .positions
        .iter()
        .filter(|v| v[1] == tab_y)
        .map(|v| v[0])
        .collect();
    assert_eq!(tab.len(), 4);
    assert!(tab.iter().all(|x| *x == -30.0 || *x == 30.0), "{tab:?}");
}

#[test]
fn plan_kit_fin_goes_through_the_stl_writer_whole() {
    let model = kit();
    let p = planned(&model, &request("fins"));
    let s = one_solid(&p, "fins", "stl");
    let file = stl(&meshed(s), &s.name).unwrap();
    assert_eq!(file.triangles, 28);
    assert_eq!(file.bytes.len(), 84 + 28 * 50);
    // The lowest z written is exactly zero: the fin lies on the bed.
    let min_z = file.bytes[84..]
        .chunks_exact(50)
        .flat_map(|t| (1..4).map(move |v| &t[12 * v + 8..12 * v + 12]))
        .map(|z| f32::from_le_bytes(z.try_into().unwrap()))
        .fold(f32::INFINITY, f32::min);
    assert_eq!(min_z, 0.0);
}

#[test]
fn place_print_rests_exactly_on_the_bed_at_any_station() {
    // A station and a length that are not whole millimetres: the aft face is
    // still exactly on z = 0, because the part is one revolve in the body
    // frame under one exact quarter turn and one shift.
    let mut model = kit();
    let c = model
        .components
        .iter_mut()
        .find(|c| c.id == "coupler")
        .unwrap();
    c.x_fore = 0.280_123_456_7;
    c.x_aft = c.x_fore + 0.030_123_4;
    if let EvalShape::Coupler { length, .. } = &mut c.shape {
        *length = 0.030_123_4;
    }
    for id in ["coupler", "mount", "bulkhead"] {
        let p = planned(&model, &request(id));
        let solid = meshed(one_solid(&p, id, "stl"));
        assert_eq!(solid.bbox.min[2], 0.0, "{id}");
    }
    let p = planned(&model, &request("coupler"));
    let solid = meshed(one_solid(&p, "coupler", "stl"));
    assert!((solid.bbox.max[2] - 30.1234).abs() < 1e-9);
}

#[test]
fn plan_kit_coupler_matches_the_table() {
    revolved_kit_part("coupler", 94.0, 90.0, 30.0, 17_341.6);
}

#[test]
fn plan_kit_bulkhead_matches_the_table() {
    revolved_kit_part("bulkhead", 94.0, 0.0, 6.0, 41_638.7);
}

#[test]
fn plan_kit_mount_matches_the_table() {
    revolved_kit_part("mount", 38.0, 36.0, 106.0, 12_321.3);
}

#[test]
fn plan_kit_ring_aft_matches_the_table() {
    revolved_kit_part("ring_aft", 94.0, 38.0, 6.0, 34_834.0);
}

/// The plain tube of the table, without its slots.
const BODY_TUBE_MM3: f64 = PI * (49.0 * 49.0 - 47.0 * 47.0) * 240.0;

#[test]
fn plan_kit_body_tube_stands_240_mm_tall() {
    // The three fins of `fins` have tabs, so the tube has three slots
    // (R1.8): 143,684.4 mm^3 in closed form. `fins_airfoil` has no tab.
    let model = kit();
    let p = planned(&model, &request("body"));
    let s = one_solid(&p, "body", "stl");
    assert_eq!(s.segments, 156);
    assert_eq!((s.cuts, s.tab_slots), (0, 3));
    assert_eq!(s.tree.id, "body/slotted");
    assert_eq!(s.tree.source.as_deref(), Some("body"));
    let Op::Difference { base, cutters } = &s.tree.op else {
        panic!("a slotted tube is a difference: {:?}", s.tree.op);
    };
    assert!(matches!(base.op, Op::Revolve { .. }));
    let names: Vec<&str> = cutters.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        names,
        ["body/slot/fins-1", "body/slot/fins-2", "body/slot/fins-3"]
    );
    let solid = meshed(s);
    assert_eq!(solid.parts, 1);
    assert_eq!(solid.bbox.min[2], 0.0);
    assert_eq!(solid.bbox.size()[2], 240.0);
    within_bound(&solid, 143_684.4);

    // Without the option the tube is the bare revolve of the table.
    let off = PartRequest {
        tab_slots: Some(false),
        ..request("body")
    };
    let p = planned(&model, &off);
    let plain = one_solid(&p, "body", "stl");
    assert_eq!((plain.cuts, plain.tab_slots), (0, 0));
    assert!(matches!(plain.tree.op, Op::Revolve { .. }));
    let tube = meshed(plain);
    within_bound(&tube, BODY_TUBE_MM3);
    // R3.4's bound is wider than the slots, so the removed volume is held
    // on its own: three slots of 60 x 3 mm through a 2 mm wall.
    let removed = tube.volume - solid.volume;
    assert!((removed - 1_080.0).abs() < 0.5, "{removed}");

    // The clearance grows each slot by 0.2 mm a side: 143,532.2 mm^3.
    let loose = PartRequest {
        slot_clearance: Some(0.2e-3),
        ..request("body")
    };
    let p = planned(&model, &loose);
    let s = one_solid(&p, "body", "stl");
    assert_eq!(s.tab_slots, 3);
    assert_eq!(p.options.slot_clearance_mm, 0.2);
    let wide = meshed(s);
    assert_eq!(wide.parts, 1);
    within_bound(&wide, 143_532.2);
    let removed = tube.volume - wide.volume;
    assert!((removed - 1_232.16).abs() < 0.5, "{removed}");
    // Slots change nothing about where the tube stands or how big it is.
    assert_eq!(wide.bbox, tube.bbox);
}

#[test]
fn plan_kit_ring_fwd_has_its_three_vent_holes() {
    // R1.6: the three instances of `vents` are subtracted from their parent.
    let model = kit();
    let p = planned(&model, &request("ring_fwd"));
    let s = one_solid(&p, "ring_fwd", "stl");
    assert_eq!((s.cuts, s.tab_slots), (3, 0));
    assert_eq!(s.tree.id, "ring_fwd/cut");
    assert_eq!(s.segments, circle_segments(47.0, TOL));
    let solid = meshed(s);
    assert_eq!(solid.parts, 1);
    assert_eq!(solid.bbox.min[2], 0.0);
    let size = solid.bbox.size();
    for (got, want) in size.iter().zip([94.0, 94.0, 6.0]) {
        assert!((got - want).abs() <= 0.05, "{size:?}");
    }
    within_bound(&solid, 30_253.5);
    // The plain ring of the table is 34,834.0: the holes are really gone.
    assert!(solid.volume < 31_000.0);
    // The other ring has no cut child and stays a bare revolve.
    let p = planned(&model, &request("ring_aft"));
    assert_eq!(one_solid(&p, "ring_aft", "stl").cuts, 0);
}

#[test]
fn plan_several_ids_give_a_solid_and_a_file_each() {
    let model = kit();
    let ids = |list: &[&str]| -> Vec<String> { list.iter().map(|s| (*s).to_string()).collect() };
    // An id listed twice is taken once; the order is the caller's.
    let r = PartRequest {
        components: ids(&["body", "fins", "ring_fwd", "fins"]),
        ..PartRequest::default()
    };
    let p = planned(&model, &r);
    let names: Vec<&str> = p.solids.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["body", "fins", "ring_fwd"]);
    let files: Vec<&str> = p.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(files, ["body.stl", "fins.stl", "ring_fwd.stl"]);
    for (k, f) in p.files.iter().enumerate() {
        assert_eq!(f.solids, [k]);
        assert_eq!(f.offsets_mm, [[0.0; 3]]);
    }
    // Each solid is what its own export gives.
    for s in &p.solids {
        let alone = planned(&model, &request(&s.name));
        assert_eq!(alone.solids, std::slice::from_ref(s), "{}", s.name);
    }
    let counts: Vec<(u32, u32)> = p.solids.iter().map(|s| (s.cuts, s.tab_slots)).collect();
    assert_eq!(counts, [(0, 3), (0, 0), (3, 0)]);
    // A fin is flat, the tube is not: no outline format for the selection.
    let writable: Vec<bool> = p.formats.iter().map(|f| f.writable).collect();
    assert_eq!(writable, [true, true, false, false, false]);

    // One 3MF holds them all, named after the first id, 10 mm apart along
    // +X in selection order, and its coaxial solids share one count (R3.2).
    let r = PartRequest {
        components: ids(&["mount", "fins", "body"]),
        format: PartFormat::ThreeMf,
        ..PartRequest::default()
    };
    let p = planned(&model, &r);
    assert_eq!(p.files.len(), 1);
    assert_eq!(p.files[0].name, "mount.3mf");
    assert_eq!(p.files[0].solids, [0, 1, 2]);
    assert_eq!(
        p.files[0].offsets_mm,
        [[0.0; 3], [79.0, 0.0, 0.0], [188.0, 0.0, 0.0]]
    );
    let segments: Vec<u32> = p.solids.iter().map(|s| s.segments).collect();
    assert_eq!(segments[0], 156, "the mount takes the tube's count");
    assert_eq!(segments[2], 156);
    let alone = planned(&model, &request("mount"));
    assert_eq!(alone.solids[0].segments, circle_segments(19.0, TOL));
    // In the body frame nothing is moved apart.
    let design = PartRequest {
        placement: Some(Placement::Design),
        ..r
    };
    let p = planned(&model, &design);
    assert_eq!(p.files[0].offsets_mm, [[0.0; 3]; 3]);

    // Every id is checked, and the error names the one at fault.
    let bad = |list: &[&str], format: PartFormat| {
        plan(
            &model,
            &PartRequest {
                components: ids(list),
                format,
                ..PartRequest::default()
            },
            BuildCaps::default(),
        )
        .unwrap_err()
    };
    let e = bad(&["body", "nope"], PartFormat::Stl);
    assert_eq!(e.kind, SolidErrorKind::UnknownComponent);
    assert_eq!(e.component.as_deref(), Some("nope"));
    let e = bad(&["body", "vents"], PartFormat::Stl);
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert_eq!(e.component.as_deref(), Some("vents"));
    let e = bad(&["fins", "chute"], PartFormat::Stl);
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert_eq!(e.component.as_deref(), Some("chute"));
    let e = bad(&["fins", "body"], PartFormat::Dxf);
    assert_eq!(e.kind, SolidErrorKind::WrongFormat);
    assert_eq!(e.component.as_deref(), Some("body"));
    // So is an error from a part's producer: a coupler with no wall.
    let mut no_wall = kit();
    let c = no_wall
        .components
        .iter_mut()
        .find(|c| c.id == "coupler")
        .unwrap();
    if let EvalShape::Coupler { od, id, .. } = &mut c.shape {
        *id = *od;
    }
    let r = PartRequest {
        components: ids(&["fins", "coupler", "body"]),
        ..PartRequest::default()
    };
    let e = plan(&no_wall, &r, BuildCaps::default()).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert_eq!(e.component.as_deref(), Some("coupler"));
}

#[test]
fn plan_merge_is_one_solid_named_after_the_first_id() {
    let model = kit();
    let merge_of = |list: &[&str]| PartRequest {
        components: list.iter().map(|s| (*s).to_string()).collect(),
        merge: true,
        ..PartRequest::default()
    };
    let p = planned(&model, &merge_of(&["body", "fins"]));
    assert!(p.options.merge);
    assert_eq!(p.solids.len(), 1);
    assert_eq!(p.files.len(), 1);
    assert_eq!(p.files[0].name, "body-merged.stl");
    assert_eq!(p.files[0].solids, [0]);
    let s = &p.solids[0];
    assert_eq!(s.name, "body-merged");
    assert_eq!(s.component_ids, ["body", "fins"]);
    assert_eq!(s.instance, None);
    assert_eq!(s.outline, None);
    assert_eq!(s.segments, 156);
    // The fins are in the solid, so the tube keeps its wall under them.
    assert_eq!((s.cuts, s.tab_slots), (0, 0));
    assert_eq!(s.expect, Topology::SIMPLE);
    assert!(matches!(s.tree.op, Op::Union(_)), "{:?}", s.tree.op);
    // A merged solid is not a flat part.
    let writable: Vec<bool> = p.formats.iter().map(|f| f.writable).collect();
    assert_eq!(writable, [true, true, false, false, false]);

    // R2.3, R2.5: one connected part of 196,247.2 mm^3 standing on its aft
    // end, the tube's 240 mm tall, all three fins on it.
    let solid = meshed(s);
    assert_eq!(solid.parts, 1);
    within_bound(&solid, 196_247.2);
    assert_eq!(solid.bbox.min[2], 0.0);
    assert_eq!(solid.bbox.size()[2], 240.0);
    let size = solid.bbox.size();
    assert!((190.0..=230.0).contains(&size[0]), "{size:?}");
    assert!((190.0..=230.0).contains(&size[1]), "{size:?}");
    let aft = apply(&s.place, [420.0, 0.0, 0.0]);
    assert!(aft[2].abs() < 1e-9, "aft end at z = {}", aft[2]);

    // In the body frame the same solid is not moved.
    let design = PartRequest {
        placement: Some(Placement::Design),
        ..merge_of(&["body", "fins"])
    };
    let p = planned(&model, &design);
    assert_eq!(p.solids[0].place, IDENTITY);
    assert_eq!(p.solids[0].tree, s.tree);

    // A merge always takes every instance, so asking for all of them is the
    // same request (R2.4).
    let all = PartRequest {
        instances: Instances::All,
        ..merge_of(&["body", "fins"])
    };
    assert_eq!(planned(&model, &all).solids, std::slice::from_ref(s));

    // The tube merged alone still gets its slots: the fins are not in it.
    let p = planned(&model, &merge_of(&["body"]));
    assert_eq!(p.solids[0].name, "body-merged");
    assert_eq!(p.solids[0].tab_slots, 3);
    // And none when the option is off.
    let off = PartRequest {
        tab_slots: Some(false),
        ..merge_of(&["body"])
    };
    assert_eq!(planned(&model, &off).solids[0].tab_slots, 0);

    // Cuts are in a merge too, and parts that do not touch stay apart: the
    // plan expects one solid until the caller has counted them (deviation 37).
    let p = planned(&model, &merge_of(&["ring_fwd", "ring_aft"]));
    let s = &p.solids[0];
    assert_eq!(s.name, "ring_fwd-merged");
    assert_eq!((s.cuts, s.tab_slots), (3, 0));
    assert_eq!(s.expect.solids, 1);
    let solid = meshed(s);
    assert_eq!(solid.parts, 2);
    let after = rw_solid::fuse::expect_after(s.expect, solid.parts);
    assert_eq!((after.solids, after.shells), (2, 2));
    within_bound(&solid, 30_253.5 + 34_834.0);

    // One 3MF file is named as the solid is.
    let threemf = PartRequest {
        format: PartFormat::ThreeMf,
        ..merge_of(&["body", "fins"])
    };
    let p = planned(&model, &threemf);
    assert_eq!(p.files[0].name, "body-merged.3mf");
    assert_eq!(p.files[0].offsets_mm, [[0.0; 3]]);

    // No outline of a merged solid, and every id is still checked.
    let e = plan(
        &model,
        &PartRequest {
            format: PartFormat::Dxf,
            ..merge_of(&["ring_fwd", "ring_aft"])
        },
        BuildCaps::default(),
    )
    .unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::WrongFormat);
    assert!(e.message.contains("merged solid"), "{e}");
    let e = plan(&model, &merge_of(&["body", "nope"]), BuildCaps::default()).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::UnknownComponent);
    assert_eq!(e.component.as_deref(), Some("nope"));
    let e = plan(&model, &merge_of(&["body", "vents"]), BuildCaps::default()).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert_eq!(e.component.as_deref(), Some("vents"));
}

#[test]
fn place_design_keeps_the_body_frame() {
    let model = kit();
    let design = |id: &str| PartRequest {
        placement: Some(Placement::Design),
        ..request(id)
    };
    // The nose is 180 mm long, so the body runs from station 180 to 420.
    let p = planned(&model, &design("body"));
    assert_eq!(p.options.placement, Placement::Design);
    let s = one_solid(&p, "body", "stl");
    assert_eq!(s.place, IDENTITY);
    let solid = meshed(s);
    assert_eq!((solid.bbox.min[0], solid.bbox.max[0]), (180.0, 420.0));
    for k in 1..3 {
        assert!((solid.bbox.min[k] + 49.0).abs() < 1e-9);
        assert!((solid.bbox.max[k] - 49.0).abs() < 1e-9);
    }

    // The first fin stands on +Y from the tube's surface at 49 mm, its root
    // leading edge at station 310, its tab 4 mm into the wall.
    let p = planned(&model, &design("fins"));
    let s = one_solid(&p, "fins", "stl");
    assert_eq!(s.place, IDENTITY);
    assert_eq!(s.tree.id, "fins/instance-1");
    let solid = meshed(s);
    assert_eq!(solid.triangles.len(), 28);
    assert!((solid.volume - 17_520.0).abs() < 1e-9);
    assert_eq!(solid.bbox.min, [310.0, 45.0, -1.5]);
    assert_eq!(solid.bbox.max, [410.0, 129.0, 1.5]);

    // The mount sits inside the body with its aft end flush.
    let p = planned(&model, &design("mount"));
    let solid = meshed(one_solid(&p, "mount", "stl"));
    assert_eq!((solid.bbox.min[0], solid.bbox.max[0]), (314.0, 420.0));
}

#[test]
fn produce_kit_fin_instances_are_rebuilt_from_rounded_angles() {
    let model = kit();
    let ctx = ProduceCtx {
        model: &model,
        tolerance_mm: TOL,
    };
    let c = component(&model, "fins");
    let part = produce(&ctx, c).unwrap();
    assert_eq!(part.id, "fins");
    assert_eq!(part.bodies.len(), 1);
    assert_eq!(part.expect, [Topology::SIMPLE]);
    assert_eq!(part.rest, Rest::AsBuilt);
    assert_eq!(part.coaxial_radius_mm, None);
    assert_eq!(part.instances.len(), 3);
    assert_eq!(c.instances.len(), 3);
    for (k, (m, inst)) in part.instances.iter().zip(&c.instances).enumerate() {
        // The rotation is exactly the deterministic one of the rounded roll.
        let roll = snap_angle(c.roll + inst.roll);
        let turn = rot_x(roll);
        for r in 0..3 {
            for col in 0..3 {
                assert_eq!(m[r][col], turn[r][col], "fin {k}");
            }
        }
        // The root leading edge is on the tube, 49 mm out, at station 310.
        let root_le = apply(m, [0.0, 0.0, 0.0]);
        let want = [310.0, 49.0 * roll.cos(), 49.0 * roll.sin()];
        for a in 0..3 {
            assert!((root_le[a] - want[a]).abs() < 1e-9, "fin {k}: {root_le:?}");
        }
        // The tip is 80 mm further out along the same roll.
        let tip = apply(m, [50.0, 80.0, 0.0]);
        let r = tip[1].hypot(tip[2]);
        assert!(
            (r - 129.0).abs() < 1e-9 && tip[0] == 360.0,
            "fin {k}: {tip:?}"
        );
    }
    // The fins are 120 degrees apart.
    let rolls: Vec<f64> = c.instances.iter().map(|i| i.roll).collect();
    assert!((rolls[1] - rolls[0] - 2.0 * PI / 3.0).abs() < 1e-12);
    assert!((rolls[2] - rolls[0] - 4.0 * PI / 3.0).abs() < 1e-12);
}

#[test]
fn produce_kit_revolved_parts_sit_at_their_stations() {
    let model = kit();
    let ctx = ProduceCtx {
        model: &model,
        tolerance_mm: TOL,
    };
    // id, fore station, aft station, outer radius: R8's stations are from
    // the fore end of `body`, which is 180 mm from the nose tip.
    for (id, fore, aft, r) in [
        ("body", 180.0, 420.0, 49.0),
        ("bulkhead", 272.0, 278.0, 47.0),
        ("coupler", 280.0, 310.0, 47.0),
        ("mount", 314.0, 420.0, 19.0),
        ("ring_fwd", 314.0, 320.0, 47.0),
        ("ring_aft", 402.0, 408.0, 47.0),
    ] {
        let part = produce(&ctx, component(&model, id)).unwrap();
        assert_eq!(part.bodies.len(), 1, "{id}");
        assert_eq!(part.instances, [IDENTITY], "{id}");
        assert_eq!(part.rest, Rest::AftDown, "{id}");
        assert_eq!(part.coaxial_radius_mm, Some(r), "{id}");
        let b = bounds(&part.bodies[0], &IDENTITY).unwrap();
        assert_eq!(b.min, [fore, -r, -r], "{id}");
        assert_eq!(b.max, [aft, r, r], "{id}");
        assert_eq!(part.body_at(0, 0).as_ref(), Some(&part.bodies[0]));
        assert_eq!(part.body_at(0, 1), None);
        assert_eq!(part.body_at(1, 0), None);
    }
    // The vent holes are three discs 33 mm off the axis, a third of a turn
    // apart from +Z (start = 90 deg): shifts only, the first exactly on Z.
    let vents = produce(&ctx, component(&model, "vents")).unwrap();
    assert_eq!(vents.instances.len(), 3);
    assert_eq!(vents.coaxial_radius_mm, None);
    assert_eq!(vents.instances[0][0][3], 0.0);
    assert_eq!(vents.instances[0][1][3], 0.0);
    assert_eq!(vents.instances[0][2][3], 33.0);
    for m in &vents.instances {
        let (y, z) = (m[1][3], m[2][3]);
        assert!((y.hypot(z) - 33.0).abs() < 1e-6);
        // Rotation part untouched: a disc looks the same at any roll.
        for r in 0..3 {
            for col in 0..3 {
                assert_eq!(m[r][col], IDENTITY[r][col]);
            }
        }
    }
    let placed = vents.body_at(0, 1).unwrap();
    assert_eq!(placed.id, "vents/instance-2");
    assert_eq!(placed.source.as_deref(), Some("vents"));
}

#[test]
fn produce_a_kind_with_no_solid_says_so() {
    let model = kit();
    let ctx = ProduceCtx {
        model: &model,
        tolerance_mm: TOL,
    };
    // A shaped fin is a loft (tests/fins.rs).
    let airfoil = produce(&ctx, component(&model, "fins_airfoil")).unwrap();
    assert!(matches!(airfoil.bodies[0].op, Op::Loft { .. }));
    let e = produce(&ctx, component(&model, "chute")).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert_eq!(e.to_string(), "chute: a parachute has no solid to export");
}

#[test]
fn produce_a_tube_with_no_wall_is_not_exportable() {
    let mut model = kit();
    let c = model
        .components
        .iter_mut()
        .find(|c| c.id == "coupler")
        .unwrap();
    if let EvalShape::Coupler { od, id, .. } = &mut c.shape {
        *id = *od;
    }
    let e = plan(&model, &request("coupler"), BuildCaps::default()).unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert_eq!(e.component.as_deref(), Some("coupler"));
    assert!(e.message.contains("no volume"), "{e}");
}

#[test]
fn plan_options_not_built_yet_are_not_implemented() {
    let model = kit();
    let cases = [
        (
            PartRequest {
                include_children: true,
                ..request("body")
            },
            "`include_children`",
        ),
        (
            PartRequest {
                include_children: true,
                merge: true,
                ..request("body")
            },
            "`include_children`",
        ),
        (
            PartRequest {
                instances: Instances::All,
                ..request("fins")
            },
            "`instances = all`",
        ),
    ];
    for (r, what) in cases {
        let e = plan(&model, &r, BuildCaps::default()).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::NotImplemented, "{what}");
        assert!(e.message.contains(what), "{e}");
        assert!(e.message.contains("not built yet"), "{e}");
    }
}

#[test]
fn plan_errors_name_what_is_wrong() {
    let model = kit();
    let caps = BuildCaps::default();
    let kind = |r: &PartRequest, caps: BuildCaps| plan(&model, r, caps).unwrap_err();

    let e = kind(&request("nosecone"), caps);
    assert_eq!(e.kind, SolidErrorKind::UnknownComponent);
    assert_eq!(e.component.as_deref(), Some("nosecone"));

    let e = kind(&request("chute"), caps);
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert_eq!(e.to_string(), "chute: a parachute has no solid to export");

    // A cut child is part of its parent, never a part of its own.
    let e = kind(&request("vents"), caps);
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert!(e.message.contains("cut"), "{e}");

    for format in [PartFormat::Dxf, PartFormat::Svg] {
        let e = kind(
            &PartRequest {
                format,
                ..request("body")
            },
            caps,
        );
        assert_eq!(e.kind, SolidErrorKind::WrongFormat);
        assert!(e.message.contains("flat parts"), "{e}");
        assert!(e.message.contains("body_tube"), "{e}");
    }

    let step = PartRequest {
        format: PartFormat::Step,
        ..request("body")
    };
    let e = kind(&step, caps);
    assert_eq!(e.kind, SolidErrorKind::StepUnavailable);
    assert_eq!(e.message, "This build cannot write STEP");
    // With the backend, the same request plans one STEP file.
    let p = plan(&model, &step, BuildCaps { step: true }).unwrap();
    one_solid(&p, "body", "step");

    // No ids: the whole rocket is not a part export.
    let e = kind(&PartRequest::default(), caps);
    assert_eq!(e.kind, SolidErrorKind::InvalidRequest);
    let e = kind(
        &PartRequest {
            format: PartFormat::ThreeMf,
            ..PartRequest::default()
        },
        caps,
    );
    assert_eq!(e.kind, SolidErrorKind::WrongFormat);
    assert!(
        e.message.starts_with("3mf export needs component ids"),
        "{e}"
    );
}

#[test]
fn plan_options_out_of_range_are_refused() {
    let model = kit();
    let bad = [
        PartRequest {
            tolerance: Some(0.5e-6),
            ..request("body")
        },
        PartRequest {
            tolerance: Some(1.1e-3),
            ..request("body")
        },
        PartRequest {
            tolerance: Some(f64::NAN),
            ..request("body")
        },
        PartRequest {
            slot_clearance: Some(-1.0e-4),
            ..request("body")
        },
        PartRequest {
            slot_clearance: Some(2.1e-3),
            ..request("body")
        },
        PartRequest {
            min_wall: Some(-1.0e-3),
            ..request("body")
        },
        PartRequest {
            bed: Some([0.256, 0.0, 0.256]),
            ..request("body")
        },
    ];
    for r in bad {
        let e = plan(&model, &r, BuildCaps::default()).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest, "{r:?}");
        assert!(e.message.contains("mm"), "{e}");
    }
}

#[test]
fn plan_fills_defaults_and_echoes_options_in_millimetres() {
    let model = kit();
    let p = planned(&model, &request("ring_aft"));
    assert_eq!(p.options, ExportOptions::default());

    let r = PartRequest {
        placement: Some(Placement::Design),
        tolerance: Some(0.05e-3),
        tab_slots: Some(false),
        slot_clearance: Some(0.2e-3),
        min_wall: Some(1.2e-3),
        bed: Some([0.22, 0.22, 0.25]),
        format: PartFormat::ThreeMf,
        ..request("ring_aft")
    };
    let p = planned(&model, &r);
    assert_eq!(
        p.options,
        ExportOptions {
            placement: Placement::Design,
            tolerance_mm: 0.05,
            tab_slots: false,
            slot_clearance_mm: 0.2,
            instances: Instances::One,
            merge: false,
            include_children: false,
            min_wall_mm: 1.2,
            bed_mm: [220.0, 220.0, 250.0],
        }
    );
    // A coarser tolerance takes fewer segments: the count follows the option.
    let s = one_solid(&p, "ring_aft", "3mf");
    assert_eq!(s.segments, circle_segments(47.0, 0.05));
    assert!(s.segments < circle_segments(47.0, TOL));
    // The limits themselves are allowed.
    for t in [1.0e-6, 1.0e-3] {
        let r = PartRequest {
            tolerance: Some(t),
            slot_clearance: Some(2.0e-3),
            ..request("ring_aft")
        };
        assert!(plan(&model, &r, BuildCaps::default()).is_ok());
    }
}

#[test]
fn plan_says_which_formats_fit_the_selection() {
    let model = kit();
    let formats = |id: &str, caps: BuildCaps| -> Vec<(PartFormat, bool, Option<String>)> {
        plan(&model, &request(id), caps)
            .unwrap()
            .formats
            .into_iter()
            .map(|f| (f.format, f.writable, f.reason))
            .collect()
    };
    let no_step = Some("This build cannot write STEP".to_string());
    let not_flat = Some("DXF and SVG require flat parts".to_string());
    // A fin is flat: everything but STEP in a build without it.
    assert_eq!(
        formats("fins", BuildCaps::default()),
        [
            (PartFormat::Stl, true, None),
            (PartFormat::ThreeMf, true, None),
            (PartFormat::Step, false, no_step.clone()),
            (PartFormat::Dxf, true, None),
            (PartFormat::Svg, true, None),
        ]
    );
    // A tube is not flat.
    assert_eq!(
        formats("coupler", BuildCaps { step: true }),
        [
            (PartFormat::Stl, true, None),
            (PartFormat::ThreeMf, true, None),
            (PartFormat::Step, true, None),
            (PartFormat::Dxf, false, not_flat.clone()),
            (PartFormat::Svg, false, not_flat),
        ]
    );
    assert!(formats("ring_aft", BuildCaps::default())[3].1);
    assert!(formats("bulkhead", BuildCaps::default())[4].1);
}

/// Every float in `v` nudged by a few parts in 1e16: the size of the
/// last-bit differences between platforms' trigonometry in model evaluation.
fn nudged(v: &mut Value, up: bool) {
    match v {
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap();
            let k = if up { 1.0 } else { -1.0 };
            *v = Value::from(x * (1.0 + k * 3.0 * f64::EPSILON));
        }
        Value::Array(items) => items.iter_mut().for_each(|i| nudged(i, up)),
        Value::Object(map) => map.values_mut().for_each(|i| nudged(i, up)),
        _ => {}
    }
}

#[test]
fn plan_is_blind_to_last_bit_noise_in_the_model() {
    // Lengths enter a tree rounded to 1e-6 mm and angles to 1e-12 rad, and
    // rotations are rebuilt from the rounded angle, so a model that differs
    // in its last bits plans the same bytes.
    let model = kit();
    for up in [true, false] {
        let mut v = serde_json::to_value(&model).unwrap();
        nudged(&mut v, up);
        let noisy: EvaluatedModel = serde_json::from_value(v).unwrap();
        assert_ne!(noisy, model);
        for id in [
            "fins", "body", "coupler", "bulkhead", "mount", "ring_aft", "ring_fwd",
        ] {
            for placement in [Placement::Print, Placement::Design] {
                let r = PartRequest {
                    placement: Some(placement),
                    ..request(id)
                };
                let a = serde_json::to_string(&planned(&model, &r)).unwrap();
                let b = serde_json::to_string(&planned(&noisy, &r)).unwrap();
                assert_eq!(a, b, "{id} {placement:?}");
            }
        }
        // The merged fin can, cuts, slots and fuse extensions included.
        for ids in [&["body", "fins"][..], &["ring_fwd", "ring_aft"], &["body"]] {
            let r = PartRequest {
                components: ids.iter().map(|s| (*s).to_string()).collect(),
                merge: true,
                ..PartRequest::default()
            };
            let a = serde_json::to_string(&planned(&model, &r)).unwrap();
            let b = serde_json::to_string(&planned(&noisy, &r)).unwrap();
            assert_eq!(a, b, "merged {ids:?}");
        }
        let ctx = |m| ProduceCtx {
            model: m,
            tolerance_mm: TOL,
        };
        for id in ["fins", "vents"] {
            let a = produce(&ctx(&model), component(&model, id)).unwrap();
            let b = produce(&ctx(&noisy), component(&noisy, id)).unwrap();
            assert_eq!(a, b, "{id}");
        }
    }
}

#[test]
fn plan_writes_no_negative_zero_and_round_trips() {
    let model = kit();
    // `ring_fwd` carries its cutters, whose shifts are on the 1e-6 mm grid.
    for id in ["fins", "coupler", "ring_fwd"] {
        let p = planned(&model, &request(id));
        let json = serde_json::to_string(&p).unwrap();
        assert!(!json.contains("-0.0"), "{json}");
        assert_eq!(serde_json::from_str::<ExportPlan>(&json).unwrap(), p);
    }
}
