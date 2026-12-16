//! The `export_file` contract for part export: `cargo test -p rw-api
//! --test export_contract`. New input options and output fields are all
//! optional, so a call or a result written before them still reads, and a
//! full part-export result validates against the published schema.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use rw_api::{
    ExportFileIn, ExportFormat, ExportInstances, ExportOut, ExportPlacement, schema_entry,
};
use serde_json::{Value, json};

const SHA: &str = "53bb9b0b38ac812554abeb88ea6d56760d07ec147a75e8761c4f57ecc298218f";

fn schema(name: &str) -> Value {
    schema_entry(name).unwrap().schema().as_value().clone()
}

#[test]
fn export_format_names_are_the_wire_names() {
    let names: Vec<&str> = ExportFormat::ALL.iter().map(|f| f.name()).collect();
    assert_eq!(
        names,
        [
            "ork", "rasp", "glb", "stl", "csv", "3mf", "step", "dxf", "svg"
        ]
    );
    for f in ExportFormat::ALL {
        assert_eq!(serde_json::to_value(f).unwrap(), json!(f.name()));
        assert_eq!(
            serde_json::from_value::<ExportFormat>(json!(f.name())).unwrap(),
            f
        );
        assert_eq!(ExportFormat::from_name(f.name()), Some(f));
        assert!(f.holds_parts() || f.holds_whole_rocket());
    }
    assert_eq!(ExportFormat::from_name("three_mf"), None);
    assert_eq!(ExportFormat::from_name("STL"), None, "names are lower case");
    // STL and 3MF hold either: the whole rocket, or chosen parts.
    let both: Vec<&str> = ExportFormat::ALL
        .iter()
        .filter(|f| f.holds_parts() && f.holds_whole_rocket())
        .map(|f| f.name())
        .collect();
    assert_eq!(both, ["stl", "3mf"]);
    // The schema is a plain enum of exactly these names.
    let input = schema("tools/export_file.input");
    assert_eq!(input["$defs"]["ExportFormat"]["enum"], json!(names));
}

#[test]
fn an_export_call_from_before_part_export_still_parses() {
    let old =
        json!({"format": "csv", "path": "exports/baseline.csv", "run": "baseline/f8eb21388e28"});
    assert!(common::errors(&schema("tools/export_file.input"), &old).is_empty());
    let i: ExportFileIn = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(i.path.as_deref(), Some("exports/baseline.csv"));
    assert!(i.part_options().is_empty());
    assert!(!i.dry_run);
    assert_eq!(
        serde_json::to_value(&i).unwrap(),
        old,
        "and is sent as it was"
    );
    // Only the format is required: a dry run may leave the path out.
    let input = schema("tools/export_file.input");
    assert_eq!(input["required"], json!(["format"]));
    let dry = json!({"format": "stl", "dry_run": true});
    assert!(common::errors(&input, &dry).is_empty());
    let i: ExportFileIn = serde_json::from_value(dry).unwrap();
    assert_eq!(i.path, None);
    assert!(i.part_options().is_empty(), "dry_run is not a part option");
}

#[test]
fn every_part_option_is_in_the_export_input() {
    let full = json!({
        "format": "3mf",
        "path": "exports/",
        "components": ["body", "fins"],
        "include_children": true,
        "merge": true,
        "instances": "all",
        "placement": "design",
        "tolerance": "0.05 mm",
        "tab_slots": false,
        "slot_clearance": "0.2 mm",
        "min_wall": "1 mm",
        "bed": ["200 mm", "200 mm", "180 mm"],
        "dry_run": true,
    });
    let input = schema("tools/export_file.input");
    assert_eq!(common::errors(&input, &full), Vec::<String>::new());
    let i: ExportFileIn = serde_json::from_value(full.clone()).unwrap();
    assert_eq!(i.format, ExportFormat::ThreeMf);
    assert_eq!(i.instances, Some(ExportInstances::All));
    assert_eq!(i.placement, Some(ExportPlacement::Design));
    assert_eq!(i.tab_slots, Some(false));
    assert_eq!(
        i.part_options(),
        [
            "components",
            "include_children",
            "merge",
            "instances",
            "placement",
            "tolerance",
            "tab_slots",
            "slot_clearance",
            "min_wall",
            "bed"
        ]
    );
    assert_eq!(serde_json::to_value(&i).unwrap(), full);
    // Each option alone is a part option, so none can slip past a whole-rocket call.
    for (key, value) in full.as_object().unwrap() {
        if matches!(key.as_str(), "format" | "path" | "dry_run") {
            continue;
        }
        let one: ExportFileIn =
            serde_json::from_value(json!({"format": "stl", "path": "x.stl", key: value})).unwrap();
        assert_eq!(one.part_options(), [key.as_str()]);
    }
    // Lengths are unit strings; a bare number, a two-sided bed and an unknown
    // enum value are schema errors.
    for bad in [
        json!({"format": "stl", "tolerance": 0.01}),
        json!({"format": "stl", "bed": ["200 mm", "200 mm"]}),
        json!({"format": "stl", "instances": "two"}),
        json!({"format": "stl", "placement": "upright"}),
        json!({"format": "obj"}),
    ] {
        assert!(!common::errors(&input, &bad).is_empty(), "{bad}");
    }
}

#[test]
fn an_export_result_from_before_part_export_still_reads() {
    let old = json!({"path": "exports/baseline.csv", "bytes": 48213, "sha256": SHA});
    let output = schema("tools/export_file.output");
    assert_eq!(output["required"], json!(["path", "bytes", "sha256"]));
    assert!(common::errors(&output, &old).is_empty());
    let o: ExportOut = serde_json::from_value(old.clone()).unwrap();
    assert!(o.files.is_empty() && o.solids.is_empty() && o.options.is_none());
    assert_eq!(
        serde_json::to_value(&o).unwrap(),
        old,
        "empty fields stay off the wire"
    );
}

/// R6.1 and R9.7: everything a caller needs to trust the files and to show a
/// preview without computing anything.
#[test]
fn a_full_part_export_result_validates_and_round_trips() {
    let full = json!({
        "path": "exports/body.step",
        "bytes": 20480,
        "sha256": SHA,
        "skipped": ["chute"],
        "approximated": ["fins_airfoil: airfoil section written as a flat outline"],
        "dry_run": true,
        "files": [
            {"path": "exports/body.step", "bytes": 20480, "sha256": SHA,
             "component_ids": ["body"], "solids": ["body"]},
            {"path": "exports/fins-2.stl", "bytes": 1484, "sha256": SHA,
             "component_ids": ["fins"], "solids": ["fins-2"]},
            {"path": "exports/ring_fwd.dxf", "bytes": 900, "sha256": SHA,
             "component_ids": ["ring_fwd"], "solids": ["ring_fwd"],
             "entities": [
                {"layer": "HOLES", "kind": "CIRCLE", "count": 4},
                {"layer": "OUTLINE", "kind": "CIRCLE", "count": 1}
             ]}
        ],
        "solids": [
            {"name": "body", "component_ids": ["body"],
             "size_mm": [98.0, 98.0, 240.0], "min_mm": [-49.0, -49.0, 0.0], "max_mm": [49.0, 49.0, 240.0],
             "volume_mm3": 147_780.5, "parts": 1, "cuts": 1, "tab_slots": 3,
             "faces": 20, "faces_by_surface": {"cylinder": 2, "plane": 18}},
            {"name": "fins-2", "component_ids": ["fins"], "instance": 2,
             "size_mm": [100.0, 84.0, 3.0], "min_mm": [-50.0, -42.0, 0.0], "max_mm": [50.0, 42.0, 3.0],
             "volume_mm3": 19_800.0, "parts": 1, "triangles": 28, "cuts": 0, "tab_slots": 0},
            {"name": "ring_fwd", "component_ids": ["ring_fwd"],
             "size_mm": [94.0, 94.0, 4.0], "min_mm": [-47.0, -47.0, 0.0], "max_mm": [47.0, 47.0, 4.0],
             "volume_mm3": 11_000.0, "parts": 1, "triangles": 1900, "cuts": 4, "tab_slots": 0}
        ],
        "diagnostics": [
            {"code": "RW-W300", "severity": "warning", "path": "/c/fins",
             "message": "fins is 0.5 mm thick, under the 0.8 mm minimum wall"}
        ],
        "skipped_reasons": [{"id": "chute", "reason": "A parachute is not a printable part."}],
        "options": {
            "placement": "print", "tolerance_mm": 0.01, "tab_slots": true, "slot_clearance_mm": 0.2,
            "instances": "all", "merge": false, "include_children": true,
            "min_wall_mm": 0.8, "bed_mm": [256.0, 256.0, 256.0]
        },
        "formats": [
            {"format": "stl", "writable": true},
            {"format": "3mf", "writable": true},
            {"format": "step", "writable": false, "reason": "this build cannot write STEP"},
            {"format": "dxf", "writable": false, "reason": "DXF and SVG need a flat part"},
            {"format": "svg", "writable": false, "reason": "DXF and SVG need a flat part"}
        ],
        "writable_formats": ["ork", "rasp", "glb", "stl", "csv", "3mf", "dxf", "svg"]
    });
    let output = schema("tools/export_file.output");
    assert_eq!(common::errors(&output, &full), Vec::<String>::new());
    let o: ExportOut = serde_json::from_value(full.clone()).unwrap();
    assert_eq!(o.solids[1].instance, Some(2));
    assert_eq!(
        o.solids[0].triangles, None,
        "a STEP solid has faces, not triangles"
    );
    assert_eq!(o.solids[0].faces_by_surface["plane"], 18);
    assert_eq!(o.files[2].entities[0].count, 4);
    assert_eq!(o.options.as_ref().unwrap().bed_mm, [256.0, 256.0, 256.0]);
    assert_eq!(serde_json::to_value(&o).unwrap(), full);

    // Millimetre fields say so in their names (deviation 9): no bare
    // `size`, `min`, `max`, `volume`, `tolerance` on the output side.
    let defs = &output["$defs"];
    let solid: Vec<&str> = defs["ExportedSolid"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for name in ["size_mm", "min_mm", "max_mm", "volume_mm3"] {
        assert!(solid.contains(&name), "{name}: {solid:?}");
    }
    let options: Vec<&str> = defs["ExportOptionsUsed"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for name in ["tolerance_mm", "slot_clearance_mm", "min_wall_mm", "bed_mm"] {
        assert!(options.contains(&name), "{name}: {options:?}");
    }
    // A solid must carry its identity and its box; the rest is per format.
    assert_eq!(
        defs["ExportedSolid"]["required"],
        json!([
            "name",
            "component_ids",
            "size_mm",
            "min_mm",
            "max_mm",
            "volume_mm3",
            "parts"
        ])
    );
}

/// A9: a field a tool does not have is an error, never ignored, on every
/// tool that takes `dry_run`: a misspelled `dryRun` would otherwise turn a
/// dry run into a write. The schema says so too (`additionalProperties:
/// false`), so a client that validates first learns it before calling.
#[test]
fn every_tool_with_a_dry_run_refuses_a_field_it_does_not_have() {
    let mut checked = Vec::new();
    for entry in rw_api::schema_registry() {
        let name = entry.name.to_string();
        let Some(tool) = name
            .strip_prefix("tools/")
            .and_then(|n| n.strip_suffix(".input"))
        else {
            continue;
        };
        let s = entry.schema().as_value().clone();
        if s.pointer("/properties/dry_run").is_none() {
            continue;
        }
        assert_eq!(s["additionalProperties"], json!(false), "{tool}");
        checked.push(tool.to_string());
    }
    for tool in ["export_file", "import_file", "model_patch", "component_add"] {
        assert!(checked.iter().any(|t| t == tool), "{tool}: {checked:?}");
    }
    let wrong =
        json!({"format": "stl", "components": ["fins"], "path": "fins.stl", "dryRun": true});
    let e = serde_json::from_value::<ExportFileIn>(wrong).unwrap_err();
    assert!(e.to_string().contains("dryRun"), "{e}");
}

/// The approval a dry run reports round-trips as the write's
/// input, its options digest included; an approval without the digest is
/// not one.
#[test]
fn the_approval_of_a_dry_run_is_the_input_of_its_write() {
    let out: ExportOut = serde_json::from_value(json!({
        "path": "fins.stl", "bytes": 1, "sha256": SHA, "dry_run": true,
        "approval": {"model_hash": SHA, "files": ["fins.stl"], "options_digest": SHA},
    }))
    .unwrap();
    let bare = json!({"format": "stl", "components": ["fins"], "path": "out/",
        "approved": {"model_hash": SHA, "files": ["fins.stl"]}});
    assert!(serde_json::from_value::<ExportFileIn>(bare.clone()).is_err());
    assert!(!common::errors(&schema("tools/export_file.input"), &bare).is_empty());
    let approval = out.approval.clone().unwrap();
    let i: ExportFileIn = serde_json::from_value(json!({
        "format": "stl", "components": ["fins"], "path": "out/",
        "approved": serde_json::to_value(&approval).unwrap(),
    }))
    .unwrap();
    assert_eq!(i.approved, Some(approval));
    // Optional: a call without it reads as before.
    let plain: ExportFileIn =
        serde_json::from_value(json!({"format": "glb", "path": "r.glb"})).unwrap();
    assert_eq!(plain.approved, None);
    let input = schema("tools/export_file.input");
    assert!(
        !input["required"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "approved"),
        "{input}"
    );
}
