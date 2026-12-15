//! Part export through the binary: `rw export <format> [path] --component
//! <id> ...` (component export, R7.3) and the errors of R6.3.
//! `cargo test -p rw-cli --test export_parts`.
//!
//! One component exports to STL. The contract lists every other part format
//! and option before it is built, so the rest of the cases pin the stable
//! answer a surface can rely on: STEP from a build without the backend, the
//! formats and options not built yet, a part format with nothing selected,
//! a dry run that writes nothing and records no history step.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Output;

use assert_cmd::Command;
use common::{Sidecar, TempProject};
use rw_project::History;
use rw_project::lock::{LockState, probe};
use rw_project::testutil::wait_until;
use serde_json::{Value, json};

const KIT: &str = "fixtures/printable-kit";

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

/// The `error` object of a failed `--json` call.
fn json_error(o: &Output) -> Value {
    let v: Value = serde_json::from_slice(&o.stderr)
        .unwrap_or_else(|e| panic!("stderr is not JSON ({e}): {}", stderr(o)));
    v["error"].clone()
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

/// Every file under `dir`, `.rw/` included, with its bytes.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                out.insert(rel, std::fs::read(&p).unwrap_or_default());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn stdout_json(o: &Output) -> Value {
    assert!(o.status.success(), "{}", stderr(o));
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {:?}", o.stdout))
}

fn steps(project: &Path) -> usize {
    History::open(project).unwrap().steps().unwrap().len()
}

/// R7.3, R6.1, R7.2: one component to STL. The file is a closed solid in
/// millimetres, `--json` describes it, and the plain output is one line per
/// file with its size.
#[test]
fn exports_one_kit_part_to_stl() {
    let t = TempProject::fixture(KIT);
    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "out/fins.stl",
            "--component",
            "fins",
            "--json",
        ],
    );
    let v = stdout_json(&o);
    let bytes = std::fs::read(t.path().join("out/fins.stl")).unwrap();
    assert_eq!(bytes.len(), 84 + 28 * 50, "header, count, 28 triangles");
    assert!(bytes.starts_with(b"RocketWright STL fins (mm)"));
    assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 28);

    assert_eq!(v["path"], "out/fins.stl");
    assert_eq!(v["bytes"], 1484);
    assert!(v.get("dry_run").is_none());
    assert_eq!(v["files"].as_array().unwrap().len(), 1);
    assert_eq!(
        v["files"][0],
        json!({"path": "out/fins.stl", "bytes": 1484, "sha256": v["sha256"],
            "component_ids": ["fins"], "solids": ["fins"]})
    );
    assert_eq!(
        v["solids"],
        json!([{
            "name": "fins", "component_ids": ["fins"],
            "size_mm": [100.0, 84.0, 3.0],
            "min_mm": [-50.0, -42.0, 0.0], "max_mm": [50.0, 42.0, 3.0],
            "volume_mm3": 17520.0, "parts": 1, "triangles": 28,
            "cuts": 0, "tab_slots": 0,
        }])
    );
    assert_eq!(
        v["options"],
        json!({"placement": "print", "tolerance_mm": 0.01, "tab_slots": true,
            "slot_clearance_mm": 0.0, "instances": "one", "merge": false,
            "include_children": false, "min_wall_mm": 0.8, "bed_mm": [256.0, 256.0, 256.0]})
    );
    let formats: Vec<(&str, bool)> = v["formats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["format"].as_str().unwrap(),
                f["writable"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        formats,
        [
            ("stl", true),
            ("3mf", false),
            ("step", false),
            ("dxf", false),
            ("svg", false)
        ]
    );
    assert_eq!(
        v["writable_formats"],
        json!(["ork", "rasp", "glb", "stl", "csv"])
    );

    // Plain output: one line per file, its size in millimetres.
    let o = rw(
        t.path(),
        &["export", "stl", "out/", "--component", "coupler"],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let human = String::from_utf8_lossy(&o.stdout);
    assert!(
        human.starts_with("wrote out/coupler.stl: 94 x 94 x 30 mm ("),
        "{human}"
    );
    assert_eq!(human.lines().count(), 1, "{human}");
    assert!(t.path().join("out/coupler.stl").is_file());

    // Every flag of a single-part export reaches the session.
    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "out/ring.stl",
            "--component",
            "ring_aft",
            "--placement",
            "design",
            "--tolerance",
            "0.05mm",
            "--no-tab-slots",
            "--slot-clearance",
            "0.2mm",
            "--min-wall",
            "1mm",
            "--bed",
            "180mm,180mm,200mm",
            "--instances",
            "one",
            "--json",
        ],
    );
    let v = stdout_json(&o);
    assert_eq!(
        v["options"],
        json!({"placement": "design", "tolerance_mm": 0.05, "tab_slots": false,
            "slot_clearance_mm": 0.2, "instances": "one", "merge": false,
            "include_children": false, "min_wall_mm": 1.0, "bed_mm": [180.0, 180.0, 200.0]})
    );
    assert_eq!(v["solids"][0]["size_mm"], json!([6.0, 94.0, 94.0]));
}

/// R7.1: a dry run writes nothing at all. From the CLI alone it takes no
/// lock and makes no `.rw/`; forwarded to a live owner, that writer session
/// records no step. A real export is not a history step either.
#[test]
fn dry_run_writes_no_history() {
    let t = TempProject::fixture(KIT);
    let before = tree(t.path());
    assert!(
        !t.path().join(".rw").exists(),
        "a fresh copy has no history"
    );

    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "--component",
            "fins",
            "--dry-run",
            "--json",
        ],
    );
    let dry = stdout_json(&o);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["path"], "fins.stl");
    assert_eq!(dry["files"][0]["path"], "fins.stl");
    assert_eq!(dry["solids"][0]["triangles"], 28);
    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "out/fins.stl",
            "--component",
            "fins",
            "--dry-run",
        ],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let human = String::from_utf8_lossy(&o.stdout);
    assert!(
        human.starts_with("would write out/fins.stl: 100 x 84 x 3 mm ("),
        "{human}"
    );
    // The whole-rocket dry run goes the same way.
    let o = rw(t.path(), &["export", "stl", "--dry-run"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(
        tree(t.path()),
        before,
        "the file tree is unchanged, `.rw/` included"
    );

    // A live owner: the dry run is forwarded and its writer records no step.
    let app = Sidecar::started(t.path());
    assert!(
        wait_until(10_000, || matches!(
            probe(t.path()).unwrap(),
            LockState::Held(_)
        ) && t.socket().exists()),
        "the sidecar took the lock"
    );
    let recorded = steps(t.path());
    assert!(recorded >= 1, "the owner recorded its opening snapshot");
    let files_before = files(t.path());
    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "--component",
            "fins",
            "--dry-run",
            "--json",
        ],
    );
    let forwarded = stdout_json(&o);
    assert_eq!(forwarded["sha256"], dry["sha256"]);
    assert_eq!(forwarded["dry_run"], true);
    assert_eq!(steps(t.path()), recorded, "a dry run records no step");
    assert_eq!(files(t.path()), files_before, "and writes no file");

    // The real export writes the bytes the dry run described, through the
    // owner, and still records no step.
    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "out/fins.stl",
            "--component",
            "fins",
            "--json",
        ],
    );
    let real = stdout_json(&o);
    assert_eq!(real["sha256"], dry["sha256"]);
    assert!(real.get("dry_run").is_none());
    assert!(t.path().join("out/fins.stl").is_file());
    assert_eq!(steps(t.path()), recorded);
    drop(app);
}

/// R6.3 for STL, one case per error: the id, the kind, an option out of
/// range, the path, and the options not built yet. Each exits non-zero with
/// a stable code and writes nothing.
#[test]
fn stl_part_errors_write_nothing() {
    let t = TempProject::fixture(KIT);
    let before = files(t.path());
    for (args, exit, code, text) in [
        // Unknown component id.
        (
            &["export", "stl", "out/x.stl", "--component", "nope"][..],
            1,
            "not_found",
            "no component `nope`",
        ),
        // A kind with no solid of its own.
        (
            &["export", "stl", "out/x.stl", "--component", "chute"],
            2,
            "invalid_input",
            "`chute` cannot be exported: ",
        ),
        // A cut is part of its parent.
        (
            &["export", "stl", "out/x.stl", "--component", "vents"],
            2,
            "invalid_input",
            "`vents` cannot be exported: a cut",
        ),
        // An option out of range.
        (
            &[
                "export",
                "stl",
                "out/x.stl",
                "--component",
                "fins",
                "--tolerance",
                "5mm",
            ],
            2,
            "invalid_input",
            "the tolerance must be from 0.001 mm to 1 mm, not 5 mm",
        ),
        (
            &[
                "export",
                "stl",
                "out/x.stl",
                "--component",
                "fins",
                "--slot-clearance",
                "3mm",
            ],
            2,
            "invalid_input",
            "the slot clearance must be from 0 mm to 2 mm, not 3 mm",
        ),
        // A length that is not a length.
        (
            &[
                "export",
                "stl",
                "out/x.stl",
                "--component",
                "fins",
                "--min-wall",
                "2kg",
            ],
            2,
            "invalid_input",
            "`min_wall`: ",
        ),
        // Outside the project.
        (
            &[
                "export",
                "stl",
                "/tmp/rw-export-parts-outside/x.stl",
                "--component",
                "fins",
            ],
            2,
            "invalid_input",
            "is outside the project; nothing written",
        ),
        // Selections that give several solids are refused until they are
        // built, never narrowed to one.
        (
            &[
                "export",
                "stl",
                "out/x.stl",
                "--component",
                "fins",
                "--instances",
                "all",
            ],
            1,
            "not_implemented",
            "`instances = all` is not built yet",
        ),
        (
            &[
                "export",
                "stl",
                "out/",
                "--component",
                "body",
                "--component",
                "fins",
                "--merge",
            ],
            1,
            "not_implemented",
            "is not built yet",
        ),
        (
            &["export", "3mf", "out/fins.3mf", "--component", "fins"],
            1,
            "not_implemented",
            "3mf export is not available yet",
        ),
    ] {
        let mut with_json = args.to_vec();
        with_json.push("--json");
        let o = rw(t.path(), &with_json);
        assert_eq!(o.status.code(), Some(exit), "{args:?}: {}", stderr(&o));
        assert!(o.stdout.is_empty(), "{args:?}");
        let e = json_error(&o);
        assert_eq!(e["code"], code, "{args:?}: {e}");
        assert!(
            e["message"].as_str().unwrap().contains(text),
            "{args:?}: {e}"
        );
    }
    // The plain form: the message, then the hint a person can act on.
    let o = rw(
        t.path(),
        &["export", "stl", "out/x.stl", "--component", "nope"],
    );
    assert!(
        stderr(&o).contains("error: no component `nope`\n"),
        "{}",
        stderr(&o)
    );
    assert!(
        stderr(&o).contains("hint: components: ") && stderr(&o).contains("fins"),
        "{}",
        stderr(&o)
    );
    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "/tmp/rw-export-parts-outside/x.stl",
            "--component",
            "fins",
        ],
    );
    assert!(
        stderr(&o).contains("hint: pass --allow-outside to write there"),
        "{}",
        stderr(&o)
    );
    assert_eq!(files(t.path()), before, "nothing was written");
    assert!(!Path::new("/tmp/rw-export-parts-outside").exists());
}

/// R5.6, R6.3: this build has no STEP backend, and says so in one stable
/// sentence whatever else the call asks for. (A build with the backend does
/// not run this case.)
#[test]
fn step_without_backend_is_the_stable_error() {
    let t = TempProject::fixture(KIT);
    let before = files(t.path());
    for args in [
        &["export", "step", "out/fins.step", "--component", "fins"][..],
        &["export", "step", "out/rocket.step"],
        &[
            "export",
            "step",
            "out/",
            "--component",
            "body",
            "--children",
        ],
        &["export", "step", "--component", "fins", "--dry-run"],
        &["export", "STEP", "out/fins.step", "--component", "fins"],
    ] {
        let o = rw(t.path(), args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(
            stderr(&o).contains("error: this build cannot write STEP\n"),
            "{args:?}: {}",
            stderr(&o)
        );
        assert!(o.stdout.is_empty(), "{args:?}");
    }
    let o = rw(
        t.path(),
        &[
            "export",
            "step",
            "out/fins.step",
            "--component",
            "fins",
            "--json",
        ],
    );
    let e = json_error(&o);
    assert_eq!(e["message"], "this build cannot write STEP");
    assert_eq!(e["code"], "invalid_input");
    assert!(e["hint"].as_str().unwrap().contains("stl or 3mf"), "{e}");
    assert_eq!(files(t.path()), before, "nothing was written");
}

/// R5.6: the format names are the contract's, and an unknown one lists them.
#[test]
fn an_unknown_format_lists_the_contract_formats() {
    let t = TempProject::fixture(KIT);
    let o = rw(t.path(), &["export", "obj", "out/rocket.obj"]);
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    assert!(
        stderr(&o).contains(
            "unknown export format `obj` (ork, rasp, glb, stl, csv, 3mf, step, dxf, svg)"
        ),
        "{}",
        stderr(&o)
    );
}

/// R5.6: DXF and SVG are in the contract before their writers.
#[test]
fn dxf_and_svg_are_not_available_yet() {
    let t = TempProject::fixture(KIT);
    let before = files(t.path());
    for format in ["dxf", "svg"] {
        let path = format!("out/fins.{format}");
        let o = rw(
            t.path(),
            &["export", format, &path, "--component", "fins", "--json"],
        );
        assert_eq!(o.status.code(), Some(1), "{format}: {}", stderr(&o));
        let e = json_error(&o);
        assert_eq!(e["code"], "not_implemented", "{e}");
        assert_eq!(
            e["message"],
            format!("{format} export is not available yet")
        );
    }
    assert_eq!(files(t.path()), before);
}

/// R2.1: 3MF holds parts, so it needs ids; and a part option without ids
/// has nothing to apply to.
#[test]
fn a_part_format_or_option_needs_components() {
    let t = TempProject::fixture(KIT);
    let before = files(t.path());
    for (args, text) in [
        (
            &["export", "3mf", "out/rocket.3mf"][..],
            "3mf export needs `components`",
        ),
        (
            &["export", "stl", "out/rocket.stl", "--merge"],
            "`merge` needs `components`",
        ),
        (
            &["export", "stl", "out/rocket.stl", "--no-tab-slots"],
            "`tab_slots` needs `components`",
        ),
        (
            &["export", "glb", "out/rocket.glb", "--component", "fins"],
            "`components` does not apply to glb",
        ),
    ] {
        let o = rw(t.path(), args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains(text), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains("hint: "), "{args:?}: {}", stderr(&o));
    }
    assert_eq!(files(t.path()), before);
}

/// R7.3: flags are checked before the project is touched.
#[test]
fn bad_flag_values_are_usage_errors() {
    let t = TempProject::fixture(KIT);
    for (args, text) in [
        (
            &[
                "export",
                "stl",
                "out/",
                "--component",
                "fins",
                "--bed",
                "200mm,200mm",
            ][..],
            "--bed takes three lengths",
        ),
        (
            &[
                "export",
                "stl",
                "out/",
                "--component",
                "fins",
                "--instances",
                "two",
            ],
            "--instances",
        ),
        (
            &[
                "export",
                "stl",
                "out/",
                "--component",
                "fins",
                "--placement",
                "upright",
            ],
            "--placement",
        ),
        (&["export", "glb"], "needs a path (or --dry-run"),
    ] {
        let o = rw(t.path(), args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains(text), "{args:?}: {}", stderr(&o));
    }
}

/// R7.1: `--dry-run` computes the export and writes no file; the path may be
/// left out, and the result then names the file a real export would write.
#[test]
fn a_dry_run_writes_no_file_and_needs_no_path() {
    let t = TempProject::fixture(KIT);
    let before = files(t.path());

    let o = rw(t.path(), &["export", "stl", "--dry-run", "--json"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let dry: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(dry["path"], "rocket.stl");
    assert_eq!(dry["dry_run"], true);
    assert!(dry["bytes"].as_u64().unwrap() > 84);
    assert_eq!(
        dry["writable_formats"],
        serde_json::json!(["ork", "rasp", "glb", "stl", "csv"]),
        "this build's formats; no STEP backend"
    );

    let o = rw(t.path(), &["export", "stl", "out/rocket.stl", "--dry-run"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let human = String::from_utf8_lossy(&o.stdout);
    assert!(human.starts_with("would write out/rocket.stl ("), "{human}");
    assert_eq!(files(t.path()), before, "a dry run writes no file");

    // The real export writes exactly the bytes the dry run described.
    let o = rw(t.path(), &["export", "stl", "out/rocket.stl", "--json"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let real: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(real["sha256"], dry["sha256"]);
    assert_eq!(real["bytes"], dry["bytes"]);
    assert!(real.get("dry_run").is_none() && real.get("writable_formats").is_none());
    assert!(t.path().join("out/rocket.stl").is_file());
}
