//! 1:1 cutting outlines through the binary: `rw export dxf|svg <path>
//! --component <id> ...` (R5.3, R5.4, R5.5, R6.1, R7.2, R7.3).
//! `cargo test -p rw-cli --test export_outlines`.
//!
//! Flat parts (fin sets, centering rings, bulkheads, engine blocks) export
//! to DXF and SVG, one file per solid, through the same plan, check and
//! write as STL. `--json` lists each file's entities per layer and kind and
//! describes each solid in the drawing's frame; the plain output prints the
//! drawing's two sizes. A part that is not flat is an error that names the
//! kinds that are, and writes nothing.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use std::path::Path;
use std::process::Output;

use assert_cmd::Command;
use common::TempProject;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const KIT: &str = "fixtures/printable-kit";

/// The kinds R5.3 calls flat, as the model spells them.
const FLAT_KINDS: [&str; 6] = [
    "trapezoidal_fin_set",
    "elliptical_fin_set",
    "freeform_fin_set",
    "centering_ring",
    "bulkhead",
    "engine_block",
];

fn rw(project: &Path, args: &[&str]) -> Output {
    Command::cargo_bin("rocketwright")
        .unwrap()
        .env("RW_CLOCK", "2026-10-16T12:00:00Z")
        .env_remove("RW_TEST_HOOKS")
        .env("RW_MOTOR_CACHE", "")
        .arg("--project")
        .arg(project)
        .current_dir(project)
        .args(args)
        .output()
        .unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn stdout_json(o: &Output) -> Value {
    assert!(o.status.success(), "{}", stderr(o));
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {:?}", o.stdout))
}

/// The `error` object of a failed `--json` call.
fn json_error(o: &Output) -> Value {
    let v: Value = serde_json::from_slice(&o.stderr)
        .unwrap_or_else(|e| panic!("stderr is not JSON ({e}): {}", stderr(o)));
    v["error"].clone()
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Every file under `dir` outside `.rw/`, relative, sorted.
fn files(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.file_name().is_some_and(|n| n == ".rw") {
                continue;
            }
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// `(layer, kind, count)` of each entity row of a listed file.
fn entities(file: &Value) -> Vec<(String, String, u64)> {
    file["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["layer"].as_str().unwrap().to_string(),
                e["kind"].as_str().unwrap().to_string(),
                e["count"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn row(layer: &str, kind: &str, count: u64) -> (String, String, u64) {
    (layer.to_string(), kind.to_string(), count)
}

/// R5.3, R6.1, R7.2: a fin and a ring with vent holes, one DXF each, every
/// file on disk the one `--json` describes, with its entities.
#[test]
fn fins_and_ring_export_as_dxf() {
    let t = TempProject::fixture(KIT);
    let v = stdout_json(&rw(
        t.path(),
        &[
            "export",
            "dxf",
            "out/",
            "--component",
            "fins",
            "--component",
            "ring_fwd",
            "--json",
        ],
    ));
    let listed = v["files"].as_array().unwrap();
    let paths: Vec<&str> = listed.iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["out/fins.dxf", "out/ring_fwd.dxf"]);
    for f in listed {
        let bytes = std::fs::read(t.path().join(f["path"].as_str().unwrap())).unwrap();
        assert_eq!(f["bytes"].as_u64(), Some(bytes.len() as u64));
        assert_eq!(f["sha256"].as_str(), Some(sha256(&bytes).as_str()));
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("$ACADVER\n  1\nAC1015"), "{}", f["path"]);
        assert!(text.contains("$INSUNITS\n 70\n4"), "{}", f["path"]);
        assert!(text.ends_with("  0\nEOF\n"), "{}", f["path"]);
    }
    // The first file is the top-level path, for old readers.
    assert_eq!(v["path"], "out/fins.dxf");
    assert_eq!(v["sha256"], listed[0]["sha256"]);

    // B2's entity lines: a fin is one closed polyline; the ring is circles.
    assert_eq!(entities(&listed[0]), [row("OUTLINE", "LWPOLYLINE", 1)]);
    assert_eq!(
        entities(&listed[1]),
        [row("HOLES", "CIRCLE", 4), row("OUTLINE", "CIRCLE", 1)]
    );

    // Each solid in the drawing's frame: from the origin, no depth; its
    // volume is the part's.
    assert_eq!(
        v["solids"],
        json!([
            // One fin of the kit's set of three (`count = 3`).
            {"name": "fins", "component_ids": ["fins"], "instance_count": 3,
             "size_mm": [100.0, 84.0, 0.0], "min_mm": [0.0, 0.0, 0.0], "max_mm": [100.0, 84.0, 0.0],
             "volume_mm3": 17520.0, "parts": 1, "cuts": 0, "tab_slots": 0},
            {"name": "ring_fwd", "component_ids": ["ring_fwd"],
             "size_mm": [94.0, 94.0, 0.0], "min_mm": [0.0, 0.0, 0.0], "max_mm": [94.0, 94.0, 0.0],
             "volume_mm3": v["solids"][1]["volume_mm3"], "parts": 1, "cuts": 3, "tab_slots": 0},
        ])
    );
    assert!(v["solids"][1]["volume_mm3"].as_f64().unwrap() > 0.0);
}

/// R5.4, R7.3: SVG of the same parts, and the plain output's line per file
/// with the drawing's two sizes.
#[test]
fn fins_and_ring_export_as_svg() {
    let t = TempProject::fixture(KIT);
    let o = rw(
        t.path(),
        &[
            "export",
            "svg",
            "out/",
            "--component",
            "fins",
            "--component",
            "ring_fwd",
        ],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let human = String::from_utf8_lossy(&o.stdout);
    let lines: Vec<&str> = human.lines().collect();
    assert_eq!(lines.len(), 2, "{human}");
    assert!(
        lines[0].starts_with("wrote out/fins.svg: 100 x 84 mm, 1 of 3 ("),
        "{human}"
    );
    assert!(
        lines[1].starts_with("wrote out/ring_fwd.svg: 94 x 94 mm, 3 cuts ("),
        "{human}"
    );

    let ring = std::fs::read_to_string(t.path().join("out/ring_fwd.svg")).unwrap();
    assert!(
        ring.contains(r#"width="94mm" height="94mm" viewBox="0 0 94 94""#),
        "{ring}"
    );
    assert_eq!(ring.matches("<path ").count(), 1, "{ring}");
    assert!(
        ring.contains(r#"fill="none" fill-rule="evenodd""#),
        "{ring}"
    );
    // Five circles, each two arcs: no polygon.
    assert_eq!(ring.matches(" A ").count(), 10, "{ring}");
    assert!(!ring.contains(" L "), "{ring}");

    let v = stdout_json(&rw(
        t.path(),
        &[
            "export",
            "svg",
            "out/",
            "--component",
            "fins",
            "--component",
            "ring_fwd",
            "--json",
        ],
    ));
    assert_eq!(entities(&v["files"][0]), [row("OUTLINE", "PATH", 1)], "{v}");
    assert_eq!(
        entities(&v["files"][1]),
        [row("HOLES", "CIRCLE", 4), row("OUTLINE", "CIRCLE", 1)]
    );
}

/// R6.1: the build lists DXF and SVG among what it writes, and for a flat
/// selection both are writable; for a selection with a part that is not
/// flat, an STL export says why they are not.
#[test]
fn writable_formats_list_the_outlines() {
    let t = TempProject::fixture(KIT);
    let v = stdout_json(&rw(
        t.path(),
        &[
            "export",
            "dxf",
            "--component",
            "fins",
            "--dry-run",
            "--json",
        ],
    ));
    assert_eq!(
        v["writable_formats"],
        json!(["ork", "rasp", "glb", "stl", "csv", "3mf", "dxf", "svg"])
    );
    let writable = |v: &Value, f: &str| {
        v["formats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["format"] == f)
            .cloned()
            .unwrap()
    };
    assert_eq!(
        writable(&v, "dxf"),
        json!({"format": "dxf", "writable": true})
    );
    assert_eq!(
        writable(&v, "svg"),
        json!({"format": "svg", "writable": true})
    );

    let v = stdout_json(&rw(
        t.path(),
        &[
            "export",
            "stl",
            "--component",
            "fins",
            "--component",
            "nose",
            "--dry-run",
            "--json",
        ],
    ));
    for f in ["dxf", "svg"] {
        let row = writable(&v, f);
        assert_eq!(row["writable"], false, "{row}");
        assert!(
            row["reason"]
                .as_str()
                .unwrap()
                .contains("require flat parts"),
            "{row}"
        );
    }
}

/// R5.5, R6.3: a part that is not flat, a merge, or no part at all is an
/// error; the flat kinds are named; nothing is written.
#[test]
fn outlines_of_parts_that_are_not_flat_are_errors() {
    let t = TempProject::fixture(KIT);
    let before = files(t.path());
    for (args, message) in [
        (
            vec!["export", "dxf", "out/nose.dxf", "--component", "nose"],
            "`nose`: DXF and SVG require flat parts (a fin, centering ring, bulkhead or engine block), not a nose_cone",
        ),
        (
            vec![
                "export",
                "svg",
                "out/",
                "--component",
                "fins",
                "--component",
                "body",
            ],
            "`body`: DXF and SVG require flat parts (a fin, centering ring, bulkhead or engine block), not a body_tube",
        ),
        (
            vec![
                "export",
                "dxf",
                "out/",
                "--component",
                "ring_fwd",
                "--component",
                "ring_aft",
                "--merge",
            ],
            "DXF and SVG require flat parts, not a merged solid",
        ),
    ] {
        let mut args = args;
        args.push("--json");
        let o = rw(t.path(), &args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(o.stdout.is_empty(), "{args:?}");
        let e = json_error(&o);
        assert_eq!(e["code"], "invalid_input", "{e}");
        assert_eq!(e["message"], message, "{e}");
        let hint = e["hint"].as_str().unwrap();
        for kind in FLAT_KINDS {
            assert!(hint.contains(kind), "{kind} not in {hint}");
        }
    }

    // DXF and SVG hold parts, never the whole rocket.
    for format in ["dxf", "svg"] {
        let path = format!("out/rocket.{format}");
        let o = rw(t.path(), &["export", format, &path, "--json"]);
        assert_eq!(o.status.code(), Some(2), "{format}: {}", stderr(&o));
        let e = json_error(&o);
        assert_eq!(
            e["message"],
            format!("{format} export needs `components`: it holds parts, not the whole rocket")
        );
    }

    // The plain error says the same, with the hint.
    let o = rw(
        t.path(),
        &["export", "svg", "out/nose.svg", "--component", "nose"],
    );
    assert_eq!(o.status.code(), Some(2));
    let err = stderr(&o);
    assert!(err.contains("require flat parts"), "{err}");
    assert!(err.contains("centering_ring"), "{err}");
    assert_eq!(files(t.path()), before, "nothing was written");
}

/// R7.2: several outlines need a folder; one per file, one file per
/// instance with `--instances all`, each the same drawing.
#[test]
fn several_outlines_need_a_folder_and_each_instance_is_a_file() {
    let t = TempProject::fixture(KIT);
    let before = files(t.path());
    let o = rw(
        t.path(),
        &[
            "export",
            "dxf",
            "out/parts.dxf",
            "--component",
            "fins",
            "--component",
            "ring_fwd",
            "--json",
        ],
    );
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    let e = json_error(&o);
    assert_eq!(e["code"], "invalid_input");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("is one file, but this export writes 2 (fins.dxf, ring_fwd.dxf)"),
        "{e}"
    );
    assert_eq!(files(t.path()), before, "nothing was written");

    let v = stdout_json(&rw(
        t.path(),
        &[
            "export",
            "svg",
            "out/",
            "--component",
            "fins",
            "--instances",
            "all",
            "--json",
        ],
    ));
    let paths: Vec<&str> = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        ["out/fins-1.svg", "out/fins-2.svg", "out/fins-3.svg"]
    );
    let instances: Vec<u64> = v["solids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["instance"].as_u64().unwrap())
        .collect();
    assert_eq!(instances, [1, 2, 3]);
    let shas: Vec<&str> = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["sha256"].as_str().unwrap())
        .collect();
    assert!(shas.iter().all(|s| *s == shas[0]), "{shas:?}");
}

/// R7.1, R4.7: a dry run names the file it would write and writes nothing;
/// the real export writes those bytes, the same on every run.
#[test]
fn an_outline_dry_run_writes_nothing_and_matches_the_real_export() {
    let t = TempProject::fixture(KIT);
    let before = files(t.path());
    let dry = stdout_json(&rw(
        t.path(),
        &[
            "export",
            "dxf",
            "--component",
            "ring_fwd",
            "--dry-run",
            "--json",
        ],
    ));
    assert_eq!(dry["path"], "ring_fwd.dxf");
    assert_eq!(dry["dry_run"], true);
    assert_eq!(files(t.path()), before, "a dry run writes no file");

    let o = rw(
        t.path(),
        &[
            "export",
            "dxf",
            "out/ring.dxf",
            "--component",
            "ring_fwd",
            "--dry-run",
        ],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let human = String::from_utf8_lossy(&o.stdout);
    assert!(
        human.starts_with("would write out/ring.dxf: 94 x 94 mm, 3 cuts ("),
        "{human}"
    );

    for path in ["out/ring.dxf", "out/again.dxf"] {
        let real = stdout_json(&rw(
            t.path(),
            &["export", "dxf", path, "--component", "ring_fwd", "--json"],
        ));
        assert_eq!(real["sha256"], dry["sha256"], "{path}");
        let bytes = std::fs::read(t.path().join(path)).unwrap();
        assert_eq!(dry["sha256"].as_str(), Some(sha256(&bytes).as_str()));
        assert!(real.get("dry_run").is_none());
    }
}
