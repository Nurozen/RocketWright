//! Part export through the binary: `rw export <format> [path] --component
//! <id> ...` (component export, R7.3) and the errors of R6.3.
//! `cargo test -p rw-cli --test export_parts`.
//!
//! The contract lists every part format and option before its writer lands,
//! so each case here pins the stable answer a surface can rely on: STEP from
//! a build without the backend, the formats not written yet, a part format
//! with nothing selected, a dry run that writes nothing.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use std::path::Path;
use std::process::Output;

use assert_cmd::Command;
use common::TempProject;
use serde_json::Value;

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
