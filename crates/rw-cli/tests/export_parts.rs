//! Part export through the binary: `rw export <format> [path] --component
//! <id> ...` (component export, R7.3) and the errors of R6.3.
//! `cargo test -p rw-cli --test export_parts`.
//!
//! Components export to STL, one solid and one file each, or to 3MF, one
//! file with an object per solid; with tab slots and cut children applied,
//! children and every instance on request, or the whole selection merged
//! into one solid. The contract lists every part format before it is
//! built, so the rest of the cases pin the stable answer a surface can rely
//! on: STEP from a build without the backend, a
//! part format with nothing selected, a dry run that writes nothing and
//! records no history step.
//!
//! `every_exportable_component_exports` is the sweep (A2, plan step 4.1):
//! every exportable component of the fixtures in [`SWEEP`] goes to STL and
//! to 3MF, and every file is read back, welded and held to R4.8 and R3.4.
//! The sha256 of each file is a golden in `tests/golden/export/sha256.txt`
//! (owner `sweep`); `RW_BLESS=1` rewrites them after a reviewed change.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;
#[path = "common/solid.rs"]
mod solid;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Output;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use common::{Sidecar, TempProject};
use rw_project::History;
use rw_project::lock::{LockState, probe};
use rw_project::testutil::wait_until;
use serde_json::{Value, json};

const KIT: &str = "fixtures/printable-kit";

/// Whether this build links the STEP backend (`--features step`).
const STEP: bool = cfg!(feature = "step");

/// The formats this build can write, in contract order: STEP only with the
/// backend.
fn writable_formats() -> Vec<&'static str> {
    [
        "ork", "rasp", "glb", "stl", "csv", "3mf", "step", "dxf", "svg",
    ]
    .into_iter()
    .filter(|f| STEP || *f != "step")
    .collect()
}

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
        // One fin of the kit's set of three (`count = 3`).
        json!([{
            "name": "fins", "component_ids": ["fins"], "instance_count": 3,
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
            ("3mf", true),
            ("step", STEP),
            ("dxf", true),
            ("svg", true)
        ]
    );
    assert_eq!(v["writable_formats"], json!(writable_formats()));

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
        human.starts_with("would write out/fins.stl: 100 x 84 x 3 mm, 1 of 3 ("),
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
        // R7.2: every instance, or a part and its children, are several
        // solids; one STL path for them is refused, never narrowed to one,
        // and the path is shown as it was typed.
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
            2,
            "invalid_input",
            "`out/x.stl` is one file, but this export writes 3 (fins-1.stl, fins-2.stl, fins-3.stl); nothing written",
        ),
        (
            &[
                "export",
                "stl",
                "out/x.stl",
                "--component",
                "body",
                "--children",
            ],
            2,
            "invalid_input",
            "`out/x.stl` is one file, but this export writes 10 (body.stl, lug.stl, ",
        ),
        // R7.2: several solids cannot go into one STL file.
        (
            &[
                "export",
                "stl",
                "out/parts.stl",
                "--component",
                "body",
                "--component",
                "fins",
            ],
            2,
            "invalid_input",
            "`out/parts.stl` is one file, but this export writes 2 (body.stl, fins.stl); nothing written",
        ),
        // Every id of a merge is checked before anything is built.
        (
            &[
                "export",
                "stl",
                "out/",
                "--component",
                "lug",
                "--component",
                "nope",
                "--merge",
            ],
            1,
            "not_found",
            "no component `nope`",
        ),
        // R6.3 for 3MF: the same id and kind errors; the whole rocket's
        // tolerance is checked as a part's.
        (
            &["export", "3mf", "out/x.3mf", "--component", "nope"],
            1,
            "not_found",
            "no component `nope`",
        ),
        (
            &["export", "3mf", "out/x.3mf", "--component", "chute"],
            2,
            "invalid_input",
            "`chute` cannot be exported: ",
        ),
        (
            &["export", "3mf", "out/x.3mf", "--tolerance", "5mm"],
            2,
            "invalid_input",
            "the tolerance must be from 0.001 mm to 1 mm, not 5 mm",
        ),
        (
            &[
                "export",
                "3mf",
                "out/x.3mf",
                "--component",
                "fins",
                "--tolerance",
                "5mm",
            ],
            2,
            "invalid_input",
            "the tolerance must be from 0.001 mm to 1 mm, not 5 mm",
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

/// R2.1, R7.2, R7.3: `--component` repeats. Each part is a solid in its own
/// file inside the folder, in the order given, and the plain output has one
/// line per file. One STL path for several solids is an error with a hint.
/// A cut that takes the whole part is refused in every part format, with a
/// hint that says to move or shrink the cut, and nothing is written.
#[test]
fn a_cut_that_takes_the_whole_part_says_to_move_or_shrink_it() {
    let t = TempProject::fixture(KIT);
    let model = t.path().join("rocket.rw.toml");
    let text = std::fs::read_to_string(&model).unwrap();
    let vents = "attach = { to = \"ring_fwd.fore\", at = \"fore\", radial = \"33 mm\" }\n\
                 instances = { count = 3, pattern = \"radial\", start = \"90 deg\" }\n\
                 cut = true\nlength = \"6 mm\"\nod = \"18 mm\"";
    assert!(text.contains(vents), "the kit's vents changed");
    let whole = "attach = { to = \"ring_fwd.fore\", at = \"fore\" }\n\
                 cut = true\nlength = \"6 mm\"\nod = \"200 mm\"";
    std::fs::write(&model, text.replace(vents, whole)).unwrap();
    let before = files(t.path());
    for format in ["stl", "3mf", "step", "dxf", "svg"] {
        if format == "step" && !STEP {
            continue;
        }
        let path = format!("out/ring.{format}");
        let o = rw(
            t.path(),
            &["export", format, &path, "--component", "ring_fwd", "--json"],
        );
        assert_eq!(o.status.code(), Some(2), "{format}: {}", stderr(&o));
        let e = json_error(&o);
        assert_eq!(e["code"], "invalid_input", "{format}: {e}");
        let message = e["message"].as_str().unwrap();
        assert!(
            message.starts_with("`ring_fwd` cannot be exported: "),
            "{format}: {message}"
        );
        let hint = e["hint"].as_str().unwrap();
        assert!(
            hint.contains("move or shrink it if it takes the whole part"),
            "{format}: {hint}"
        );
    }
    assert_eq!(files(t.path()), before);
}

#[test]
fn several_components_write_a_file_each() {
    let t = TempProject::fixture(KIT);
    let args = [
        "export",
        "stl",
        "out/",
        "--component",
        "body",
        "--component",
        "fins",
        "--component",
        "ring_fwd",
    ];
    let mut with_json = args.to_vec();
    with_json.push("--json");
    let v = stdout_json(&rw(t.path(), &with_json));
    assert_eq!(v["path"], "out/body.stl");
    let paths: Vec<&str> = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["out/body.stl", "out/fins.stl", "out/ring_fwd.stl"]);
    let solids = v["solids"].as_array().unwrap();
    let names: Vec<&str> = solids.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["body", "fins", "ring_fwd"]);
    // R6.1: the tube's three tab slots and the ring's three vent holes.
    let counts: Vec<(u64, u64)> = solids
        .iter()
        .map(|s| {
            (
                s["cuts"].as_u64().unwrap(),
                s["tab_slots"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(counts, [(0, 3), (0, 0), (3, 0)]);
    for (solid, file) in solids.iter().zip(v["files"].as_array().unwrap()) {
        assert_eq!(solid["parts"], 1, "{solid}");
        assert_eq!(solid["min_mm"][2], 0.0, "{solid}");
        assert_eq!(file["solids"], json!([solid["name"]]));
        let bytes = std::fs::read(t.path().join(file["path"].as_str().unwrap())).unwrap();
        assert_eq!(bytes.len() as u64, file["bytes"].as_u64().unwrap());
        assert_eq!(
            u64::from(u32::from_le_bytes(bytes[80..84].try_into().unwrap())),
            solid["triangles"].as_u64().unwrap()
        );
    }
    assert_eq!(solids[0]["size_mm"], json!([98.0, 98.0, 240.0]));
    let ring = solids[2]["volume_mm3"].as_f64().unwrap();
    assert!((ring - 30_253.5).abs() < 10.0, "{ring}");

    let o = rw(t.path(), &args);
    assert!(o.status.success(), "{}", stderr(&o));
    let human = String::from_utf8_lossy(&o.stdout);
    let lines: Vec<&str> = human.lines().collect();
    assert_eq!(lines.len(), 3, "{human}");
    assert!(
        lines[0].starts_with("wrote out/body.stl: 98 x 98 x 240 mm, 3 tab slots ("),
        "{human}"
    );
    assert!(
        lines[1].starts_with("wrote out/fins.stl: 100 x 84 x 3 mm, 1 of 3 ("),
        "{human}"
    );
    assert!(
        lines[2].starts_with("wrote out/ring_fwd.stl: 94 x 94 x 6 mm, 3 cuts ("),
        "{human}"
    );

    // R7.2: the number of solids, not the path, decides the layout.
    let before = files(t.path());
    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "out/kit.stl",
            "--component",
            "body",
            "--component",
            "fins",
            "--component",
            "ring_fwd",
        ],
    );
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    assert!(o.stdout.is_empty());
    assert!(
        stderr(&o).contains(
            "error: `out/kit.stl` is one file, but this export writes 3 (body.stl, fins.stl, ring_fwd.stl); nothing written\n"
        ),
        "{}",
        stderr(&o)
    );
    assert!(stderr(&o).contains("hint: pass a folder"), "{}", stderr(&o));
    assert_eq!(files(t.path()), before, "nothing was written");
}

/// R2.3, R7.2, R7.3: `--merge` unions the selection into one solid named
/// `<first-id>-merged`, every fin on it, standing on its aft end.
#[test]
fn merge_writes_one_solid_named_after_the_first_id() {
    let t = TempProject::fixture(KIT);
    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "out/",
            "--component",
            "body",
            "--component",
            "fins",
            "--merge",
            "--json",
        ],
    );
    let v = stdout_json(&o);
    assert_eq!(v["path"], "out/body-merged.stl");
    assert_eq!(v["files"].as_array().unwrap().len(), 1);
    assert_eq!(v["files"][0]["component_ids"], json!(["body", "fins"]));
    assert_eq!(v["files"][0]["solids"], json!(["body-merged"]));
    assert_eq!(v["options"]["merge"], true);
    let solids = v["solids"].as_array().unwrap();
    assert_eq!(solids.len(), 1);
    let s = &solids[0];
    assert_eq!(s["name"], "body-merged");
    assert_eq!(s["component_ids"], json!(["body", "fins"]));
    assert_eq!(s["parts"], 1, "the fins are fused to the tube");
    // The fins are part of the solid, so no slots are cut for their tabs.
    assert_eq!((&s["cuts"], &s["tab_slots"]), (&json!(0), &json!(0)));
    assert_eq!(s["min_mm"][2], 0.0);
    assert_eq!(s["size_mm"][2], 240.0);
    for axis in 0..2 {
        let side = s["size_mm"][axis].as_f64().unwrap();
        assert!((190.0..=230.0).contains(&side), "{s}");
    }
    let volume = s["volume_mm3"].as_f64().unwrap();
    assert!((volume - 196_247.2).abs() < 60.0, "{volume}");
    let bytes = std::fs::read(t.path().join("out/body-merged.stl")).unwrap();
    assert!(bytes.starts_with(b"RocketWright STL body-merged (mm)"));
    assert_eq!(
        u64::from(u32::from_le_bytes(bytes[80..84].try_into().unwrap())),
        s["triangles"].as_u64().unwrap()
    );

    // One solid, so one file path works; the plain output is one line.
    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "out/can.stl",
            "--component",
            "body",
            "--component",
            "fins",
            "--merge",
        ],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let human = String::from_utf8_lossy(&o.stdout);
    assert_eq!(human.lines().count(), 1, "{human}");
    assert!(human.starts_with("wrote out/can.stl: "), "{human}");
    assert!(human.contains(" x 240 mm ("), "{human}");
    assert_eq!(
        std::fs::read(t.path().join("out/can.stl")).unwrap(),
        bytes,
        "the same solid under another file name"
    );

    // Parts that do not touch stay apart, and the result says how many.
    let o = rw(
        t.path(),
        &[
            "export",
            "stl",
            "--component",
            "ring_fwd",
            "--component",
            "ring_aft",
            "--merge",
            "--dry-run",
            "--json",
        ],
    );
    let v = stdout_json(&o);
    assert_eq!(v["path"], "ring_fwd-merged.stl");
    assert_eq!(v["solids"][0]["parts"], 2);
    assert_eq!(v["solids"][0]["cuts"], 3);
}

/// R1.8, R7.3: `--no-tab-slots` leaves the tube whole, and
/// `--slot-clearance` grows each slot by that much a side.
#[test]
fn tab_slot_flags_change_the_slots() {
    let t = TempProject::fixture(KIT);
    let body = |flags: &[&str]| {
        let mut args = vec!["export", "stl", "--component", "body", "--dry-run"];
        args.extend_from_slice(flags);
        args.push("--json");
        stdout_json(&rw(t.path(), &args))
    };
    let volume = |v: &Value| v["solids"][0]["volume_mm3"].as_f64().unwrap();

    let slotted = body(&[]);
    assert_eq!(slotted["solids"][0]["tab_slots"], 3);
    assert_eq!(slotted["options"]["tab_slots"], true);
    assert_eq!(slotted["options"]["slot_clearance_mm"], 0.0);

    let plain = body(&["--no-tab-slots"]);
    assert_eq!(plain["solids"][0]["tab_slots"], 0);
    assert_eq!(plain["options"]["tab_slots"], false);
    // Three slots of 60 x 3 mm through the 2 mm wall.
    let removed = volume(&plain) - volume(&slotted);
    assert!((removed - 1_080.0).abs() < 0.5, "{removed}");

    let loose = body(&["--slot-clearance", "0.2mm"]);
    assert_eq!(loose["solids"][0]["tab_slots"], 3);
    assert_eq!(loose["options"]["slot_clearance_mm"], 0.2);
    // Each slot is now 60.4 x 3.4 mm: 143,532.2 mm^3 in closed form.
    let removed = volume(&plain) - volume(&loose);
    assert!((removed - 1_232.16).abs() < 0.5, "{removed}");
    assert!((volume(&loose) - 143_532.2).abs() < 60.0);
    for v in [&slotted, &plain, &loose] {
        assert_eq!(v["solids"][0]["size_mm"], json!([98.0, 98.0, 240.0]));
        assert_eq!(v["solids"][0]["parts"], 1);
    }
    // With the option off the clearance has nothing to act on.
    let both = body(&["--no-tab-slots", "--slot-clearance", "0.2mm"]);
    assert_eq!(both["sha256"], plain["sha256"]);
}

/// R5.6, R6.3: this build has no STEP backend, and says so in one stable
/// sentence whatever else the call asks for. (A build with the backend
/// exports STEP instead: `tests/export_step.rs`.)
#[cfg(not(feature = "step"))]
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

/// R2.1, R7.5: STEP, DXF and SVG hold parts, so they need ids; the whole
/// rocket as STL or 3MF refuses the options that choose or place parts.
#[test]
fn a_part_format_or_option_needs_components() {
    let t = TempProject::fixture(KIT);
    let before = files(t.path());
    for (args, text) in [
        (
            &["export", "dxf", "out/rocket.dxf"][..],
            "dxf export needs `components`",
        ),
        (
            &["export", "stl", "out/rocket.stl", "--merge"],
            "`merge` needs `components`",
        ),
        (
            &["export", "3mf", "out/rocket.3mf", "--children"],
            "`include_children` needs `components`",
        ),
        (
            &["export", "stl", "out/rocket.stl", "--instances", "one"],
            "`instances` needs `components`",
        ),
        (
            &["export", "3mf", "out/rocket.3mf", "--placement", "print"],
            "`placement` needs `components`",
        ),
        (
            &[
                "export",
                "stl",
                "out/rocket.stl",
                "--bed",
                "200mm,200mm,200mm",
            ],
            "`bed` needs `components`",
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
        serde_json::json!(writable_formats()),
        "this build's formats"
    );

    let o = rw(t.path(), &["export", "stl", "out/rocket.stl", "--dry-run"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let human = String::from_utf8_lossy(&o.stdout);
    // The whole rocket's line: its box, what was cut, then what was left out.
    assert!(
        human.starts_with("would write out/rocket.stl: 480 x 258 x 226.44 mm, "),
        "{human}"
    );
    assert!(
        human.contains("skipped chute: A parachute has no solid to export."),
        "{human}"
    );
    assert_eq!(files(t.path()), before, "a dry run writes no file");

    // The real export writes exactly the bytes the dry run described.
    let o = rw(t.path(), &["export", "stl", "out/rocket.stl", "--json"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let real: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(real["sha256"], dry["sha256"]);
    assert_eq!(real["bytes"], dry["bytes"]);
    // Reported as a part export is (R7.5): the file, its solids, the build's formats.
    assert!(real.get("dry_run").is_none());
    assert_eq!(real["files"][0]["path"], "out/rocket.stl");
    assert_eq!(real["writable_formats"], dry["writable_formats"]);
    assert!(t.path().join("out/rocket.stl").is_file());
}

/// R5.2, R7.2, R7.3, R2.2: a part and its children to 3MF is one file with
/// ten objects; the plain output is the file's line, then what was left out
/// and why.
#[test]
fn children_to_3mf_write_one_file() {
    let t = TempProject::fixture(KIT);
    let args = [
        "export",
        "3mf",
        "exports/kit.3mf",
        "--component",
        "body",
        "--children",
    ];
    let mut with_json = args.to_vec();
    with_json.push("--json");
    let v = stdout_json(&rw(t.path(), &with_json));
    assert_eq!(v["path"], "exports/kit.3mf");
    let files_out = v["files"].as_array().unwrap();
    assert_eq!(files_out.len(), 1);
    assert_eq!(files_out[0]["solids"].as_array().unwrap().len(), 10);
    let bytes = std::fs::read(t.path().join("exports/kit.3mf")).unwrap();
    assert!(bytes.starts_with(b"PK"), "a zip");
    assert_eq!(bytes.len() as u64, v["bytes"].as_u64().unwrap());
    let solids = v["solids"].as_array().unwrap();
    assert_eq!(solids.len(), 10);
    for pair in solids.windows(2) {
        let gap = pair[1]["min_mm"][0].as_f64().unwrap() - pair[0]["max_mm"][0].as_f64().unwrap();
        assert!((gap - 10.0).abs() < 1e-6, "{gap}");
        assert!(pair[0]["triangles"].as_u64().unwrap() > 0);
    }
    assert_eq!(v["skipped"], json!(["chute"]));
    assert_eq!(v["skipped_reasons"][0]["id"], "chute");
    assert_eq!(v["options"]["include_children"], true);

    let o = rw(t.path(), &args);
    assert!(o.status.success(), "{}", stderr(&o));
    let human = String::from_utf8_lossy(&o.stdout);
    let lines: Vec<&str> = human.lines().collect();
    // The file line, the skipped parachute, and RW-W306: ten parts in a
    // row along X are longer than the default bed.
    assert_eq!(lines.len(), 3, "{human}");
    assert!(lines[2].starts_with("RW-W306 warning"), "{human}");
    assert!(lines[0].starts_with("wrote exports/kit.3mf: "), "{human}");
    assert!(
        lines[0].contains(" mm, 3 cuts, 3 tab slots, fins 1 of 3, fins_airfoil 1 of 3 ("),
        "{human}"
    );
    assert!(lines[1].starts_with("skipped chute: "), "{human}");
    // The same export again gives the same bytes.
    let again = stdout_json(&rw(t.path(), &with_json));
    assert_eq!(again["sha256"], v["sha256"]);
}

/// R2.4, R7.2: every instance to a folder that does not exist yet, named by
/// its trailing `/`; and the project root itself as the folder.
#[test]
fn all_instances_go_to_a_new_folder_or_the_project_root() {
    let t = TempProject::fixture(KIT);
    let v = stdout_json(&rw(
        t.path(),
        &[
            "export",
            "stl",
            "new/fins/",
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
        [
            "new/fins/fins-1.stl",
            "new/fins/fins-2.stl",
            "new/fins/fins-3.stl"
        ]
    );
    let instances: Vec<u64> = v["solids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["instance"].as_u64().unwrap())
        .collect();
    assert_eq!(instances, [1, 2, 3]);
    for p in paths {
        assert!(t.path().join(p).is_file(), "{p}");
    }
    let v = stdout_json(&rw(
        t.path(),
        &[
            "export",
            "stl",
            ".",
            "--component",
            "lug",
            "--component",
            "button",
            "--json",
        ],
    ));
    assert_eq!(v["files"][0]["path"], "lug.stl");
    assert_eq!(v["files"][1]["path"], "button.stl");
    assert!(t.path().join("lug.stl").is_file() && t.path().join("button.stl").is_file());
}

/// A folder where one of several files goes is refused before any file is
/// written, by the dry run that names the path as by the write.
#[test]
fn a_folder_at_one_files_name_is_refused_before_any_write() {
    let t = TempProject::fixture(KIT);
    std::fs::create_dir_all(t.path().join("out/fins.stl/x")).unwrap();
    for dry in [true, false] {
        let mut args = vec![
            "export",
            "stl",
            "out/",
            "--component",
            "lug",
            "--component",
            "fins",
            "--json",
        ];
        if dry {
            args.push("--dry-run");
        }
        let o = rw(t.path(), &args);
        assert!(!o.status.success());
        let e = json_error(&o);
        assert_eq!(e["code"], "invalid_input", "{e}");
        let message = e["message"].as_str().unwrap();
        assert!(
            message.starts_with("`out/fins.stl` is a folder")
                && message.ends_with("nothing written"),
            "{message}"
        );
        assert!(e["hint"].as_str().unwrap().contains("out/fins.stl"), "{e}");
        assert!(!t.path().join("out/lug.stl").exists());
    }
}

/// The fixtures the sweep exports every part of (A2, deviation 21).
const SWEEP: &[&str] = &[
    KIT,
    "fixtures/simple",
    "fixtures/research-vehicle",
    "templates/sample",
    "fixtures/case1",
    "fixtures/case3",
    "fixtures/case4",
    "fixtures/case6",
    "crates/rw-cli/tests/data/tank",
];

/// Noses whose shell and shoulder are two connected bodies, written as
/// `-part1` and `-part2` (deviation 3): a gap in `case3`, a joint with no
/// material in the other two.
const SPLIT: &[(&str, &str)] = &[
    ("fixtures/case3", "nose_cone"),
    ("fixtures/research-vehicle", "nose"),
    ("templates/sample", "nose"),
];

/// The default tolerance, mm: R3.4's bound is `2 x tolerance x area`.
const TOL_MM: f64 = 0.01;

/// One exportable component of a sweep fixture, from the model.
struct Exportable {
    id: String,
    /// `ComponentGeometry.volume` of one instance, mm^3.
    volume_mm3: f64,
}

/// What the sweep found in one fixture.
struct SweepRow {
    fixture: &'static str,
    components: usize,
    /// Exportable kinds whose solid has no volume: an error each.
    empty: Vec<String>,
    files: usize,
    /// Worst `|volume - analytic| / bound`, and the component.
    worst: (f64, String),
    /// Components with no closed-form volume (a cut child applied).
    unbounded: Vec<String>,
    /// The slowest single-part 3MF export, and its component.
    slowest: (Duration, String),
}

/// The exportable components of the project at `root`, in model order:
/// not a cut, and of a kind with a solid (`rw_solid::produce::EXPORTABLE`;
/// a parachute, streamer, shock cord or mass has none).
fn exportable(root: &Path) -> Vec<Exportable> {
    use rw_model::ComponentType as T;
    let session = rw_project::Session::open(root, rw_project::SessionOptions::read_only()).unwrap();
    let geometry = rw_geom::build(session.model());
    geometry
        .components
        .iter()
        .filter(|g| {
            !g.cut
                && !matches!(
                    g.kind,
                    T::Parachute | T::Streamer | T::ShockCord | T::MassComponent
                )
        })
        .map(|g| Exportable {
            id: g.id.clone(),
            volume_mm3: g.volume * 1.0e9 / g.instances.len().max(1) as f64,
        })
        .collect()
}

/// The solid names a component is written as: two for the split noses.
fn expected_names(fixture: &str, id: &str) -> Vec<String> {
    if SPLIT.contains(&(fixture, id)) {
        vec![format!("{id}-part1"), format!("{id}-part2")]
    } else {
        vec![id.to_string()]
    }
}

/// Runs a part export that must succeed; returns its `--json` output.
fn export_json(root: &Path, args: &[&str]) -> Value {
    let mut all = vec!["export"];
    all.extend_from_slice(args);
    all.push("--json");
    let o = rw(root, &all);
    assert!(o.status.success(), "rw {}: {}", all.join(" "), stderr(&o));
    serde_json::from_slice(&o.stdout).unwrap()
}

/// R3.4 for one component: the read-back volume of its solids against the
/// model's, as a share of the bound.
fn bound_share(id: &str, measured: &[solid::Measured], analytic: f64) -> f64 {
    let volume: f64 = measured.iter().map(|m| m.volume).sum();
    let area: f64 = measured.iter().map(|m| m.area).sum();
    let bound = 2.0 * TOL_MM * area;
    let off = (volume - analytic).abs();
    assert!(
        off <= bound,
        "{id}: read-back volume {volume} mm^3 is {off} from the model's {analytic}, bound {bound}"
    );
    off / bound
}

/// Exports every exportable component of `fixture` to STL (one call, a
/// file each) and to 3MF (a call each), reads every file back and checks
/// it. Returns the row and the sha256 of every file by `<fixture>/<file>`.
fn sweep(fixture: &'static str) -> (SweepRow, BTreeMap<String, String>) {
    let t = TempProject::fixture(fixture);
    let (parts, empty): (Vec<Exportable>, Vec<Exportable>) = exportable(t.path())
        .into_iter()
        .partition(|p| p.volume_mm3 > 0.0);
    assert!(!parts.is_empty(), "{fixture}");
    // R1.5, R6.3: a part whose solid has no volume is an error, not a file.
    for p in &empty {
        let o = rw(
            t.path(),
            &["export", "stl", "--component", &p.id, "--dry-run", "--json"],
        );
        assert_eq!(
            o.status.code(),
            Some(2),
            "{fixture} {}: {}",
            p.id,
            stderr(&o)
        );
        let e = json_error(&o);
        assert_eq!(e["code"], "invalid_input", "{e}");
        assert_eq!(
            e["message"],
            format!(
                "`{}` cannot be exported: the part has no volume: it needs a length, an outer diameter and a wall",
                p.id
            )
        );
    }
    let mut shas = BTreeMap::new();
    let mut row = SweepRow {
        fixture,
        components: parts.len(),
        empty: empty.into_iter().map(|p| p.id).collect(),
        files: 0,
        worst: (0.0, String::new()),
        unbounded: Vec::new(),
        slowest: (Duration::ZERO, String::new()),
    };
    let note = |row: &mut SweepRow, share: f64, id: &str| {
        if share >= row.worst.0 {
            row.worst = (share, id.to_string());
        }
    };

    // STL: every part in one call, a file per solid, in the order given.
    let mut args = vec!["stl", "out/stl/"];
    for p in &parts {
        args.extend(["--component", p.id.as_str()]);
    }
    let v = export_json(t.path(), &args);
    let files = v["files"].as_array().unwrap();
    let solids = v["solids"].as_array().unwrap();
    assert_eq!(files.len(), solids.len(), "{fixture}: one solid per file");
    let mut by_id: BTreeMap<String, Vec<(String, solid::Measured, Value)>> = BTreeMap::new();
    for (file, s) in files.iter().zip(solids) {
        let name = s["name"].as_str().unwrap();
        let path = file["path"].as_str().unwrap();
        assert_eq!(
            file["solids"],
            json!([name]),
            "{fixture}: one part per file"
        );
        assert_eq!(path, format!("out/stl/{name}.stl"));
        let bytes = std::fs::read(t.path().join(path)).unwrap();
        let sha = solid::sha256_hex(&bytes);
        assert_eq!(file["sha256"], sha.as_str(), "{fixture} {name}");
        let m = solid::read_stl(&bytes).unwrap_or_else(|e| panic!("{fixture} {path}: {e}"));
        assert_eq!(m.parts, 1, "{fixture} {path}: one connected part");
        assert_eq!(s["parts"], 1, "{fixture} {name}");
        assert_eq!(
            m.triangles as u64,
            s["triangles"].as_u64().unwrap(),
            "{fixture} {path}: the weld drops nothing"
        );
        shas.insert(format!("{fixture}/stl/{name}.stl"), sha);
        let id = s["component_ids"][0].as_str().unwrap().to_string();
        by_id
            .entry(id)
            .or_default()
            .push((name.to_string(), m, s.clone()));
    }
    row.files += files.len();

    let mut slotted = Vec::new();
    for p in &parts {
        let written = by_id
            .get(&p.id)
            .unwrap_or_else(|| panic!("{fixture}: no file for {}", p.id));
        let names: Vec<&str> = written.iter().map(|(n, ..)| n.as_str()).collect();
        assert_eq!(names, expected_names(fixture, &p.id), "{fixture}");
        let cuts: u64 = written
            .iter()
            .map(|(.., s)| s["cuts"].as_u64().unwrap())
            .sum();
        let slots: u64 = written
            .iter()
            .map(|(.., s)| s["tab_slots"].as_u64().unwrap())
            .sum();
        if cuts > 0 {
            row.unbounded.push(p.id.clone());
        } else if slots > 0 {
            slotted.push(p);
        } else {
            let measured: Vec<solid::Measured> = written.iter().map(|(_, m, _)| *m).collect();
            let share = bound_share(&p.id, &measured, p.volume_mm3);
            note(&mut row, share, &p.id);
        }
    }

    // A tube with tab slots has the model's volume once the slots are off.
    if !slotted.is_empty() {
        let mut args = vec!["stl", "out/whole/", "--no-tab-slots"];
        for p in &slotted {
            args.extend(["--component", p.id.as_str()]);
        }
        let v = export_json(t.path(), &args);
        for p in &slotted {
            let measured: Vec<solid::Measured> = v["files"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|f| f["component_ids"][0] == p.id.as_str())
                .map(|f| {
                    let bytes = std::fs::read(t.path().join(f["path"].as_str().unwrap())).unwrap();
                    solid::read_stl(&bytes).unwrap_or_else(|e| panic!("{fixture} {f}: {e}"))
                })
                .collect();
            let share = bound_share(&p.id, &measured, p.volume_mm3);
            note(&mut row, share, &p.id);
        }
    }

    // 3MF: one file per component, an object per solid, the same solids.
    for p in &parts {
        let path = format!("out/3mf/{}.3mf", p.id);
        let start = Instant::now();
        let v = export_json(t.path(), &["3mf", &path, "--component", &p.id]);
        let took = start.elapsed();
        if took >= row.slowest.0 {
            row.slowest = (took, p.id.clone());
        }
        let bytes = std::fs::read(t.path().join(&path)).unwrap();
        let sha = solid::sha256_hex(&bytes);
        assert_eq!(v["sha256"], sha.as_str(), "{fixture} {path}");
        let objects = solid::read_3mf(&bytes).unwrap_or_else(|e| panic!("{fixture} {path}: {e}"));
        let stl = &by_id[&p.id];
        assert_eq!(
            objects.len(),
            stl.len(),
            "{fixture} {path}: an object per solid"
        );
        for ((name, m), (solid_name, from_stl, _)) in objects.iter().zip(stl) {
            assert!(
                name.ends_with(&format!("({solid_name})")),
                "{fixture} {name}"
            );
            assert_eq!(m.parts, 1, "{fixture} {path} {name}: one connected part");
            assert_eq!(m.triangles, from_stl.triangles, "{fixture} {name}");
            assert_eq!(m.shells, from_stl.shells, "{fixture} {name}");
            // The STL's corners are the 3MF's rounded to f32: about 1e-5 mm
            // each, so the volumes differ by about that times the area.
            let off = (m.volume - from_stl.volume).abs();
            assert!(
                off < 1e-4 * m.area,
                "{fixture} {name}: 3MF {} vs STL {} mm^3",
                m.volume,
                from_stl.volume
            );
        }
        shas.insert(format!("{fixture}/3mf/{}.3mf", p.id), sha);
        row.files += 1;
    }
    (row, shas)
}

/// A2, R3.4, R4.8, deviation 3: every exportable component of every sweep
/// fixture exports to STL and 3MF; each file read back and welded is one
/// closed, positively oriented part; each solid with a closed-form volume
/// is within R3.4's bound of it (tubes with their tab slots off; a part with
/// a cut child has none); the three split noses are two solids each; and
/// every file's bytes match the committed sha256.
#[test]
fn every_exportable_component_exports() {
    let results: Vec<(SweepRow, BTreeMap<String, String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = SWEEP
            .iter()
            .map(|&fixture| scope.spawn(move || sweep(fixture)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    let mut shas = BTreeMap::new();
    println!("fixture | components | files | worst volume / bound | slowest 3MF part");
    for (row, s) in &results {
        println!(
            "{} | {} | {} | {:.4} ({}) | {:.2} s ({}){}{}",
            row.fixture,
            row.components,
            row.files,
            row.worst.0,
            row.worst.1,
            row.slowest.0.as_secs_f64(),
            row.slowest.1,
            if row.unbounded.is_empty() {
                String::new()
            } else {
                format!("; no closed form: {}", row.unbounded.join(", "))
            },
            if row.empty.is_empty() {
                String::new()
            } else {
                format!("; no volume, refused: {}", row.empty.join(", "))
            }
        );
        shas.extend(s.clone());
    }
    for (fixture, id) in SPLIT {
        for part in ["part1", "part2"] {
            let key = format!("{fixture}/stl/{id}-{part}.stl");
            assert!(shas.contains_key(&key), "{key}");
        }
    }
    common::export_goldens("sweep", &shas);
}

/// R2.5, R7.3: `--placement design` leaves a part where the rocket has it;
/// the default lays it on the bed. The solid is the same either way, only
/// moved: the same triangles, volume and size.
#[test]
fn placement_flag_moves_the_solid_not_its_shape() {
    let t = TempProject::fixture(KIT);
    let fins = |placement: &str| {
        let v = export_json(
            t.path(),
            &[
                "stl",
                &format!("out/{placement}/"),
                "--component",
                "fins",
                "--placement",
                placement,
            ],
        );
        assert_eq!(v["options"]["placement"], placement);
        let bytes = std::fs::read(t.path().join(v["path"].as_str().unwrap())).unwrap();
        let m = solid::read_stl(&bytes).unwrap();
        (v["solids"][0].clone(), m)
    };
    let (print, on_bed) = fins("print");
    let (design, in_rocket) = fins("design");
    assert_eq!(print["min_mm"][2], 0.0, "on the bed: {print}");
    assert_eq!(print["size_mm"], json!([100.0, 84.0, 3.0]));
    // In the body frame (x aft from the nose tip) the fin's root sits on
    // the tube, so its box starts well away from the origin.
    assert!(design["min_mm"] != print["min_mm"], "{design}");
    let x_min = design["min_mm"][0].as_f64().unwrap();
    assert!(x_min > 300.0, "the fins are at the aft end: {design}");
    let mut sizes: Vec<f64> = (0..3)
        .map(|k| design["size_mm"][k].as_f64().unwrap())
        .collect();
    sizes.sort_by(f64::total_cmp);
    assert!((sizes[0] - 3.0).abs() < 1e-6, "{design}");
    assert_eq!(design["triangles"], print["triangles"]);
    assert!(
        (on_bed.volume - in_rocket.volume).abs() < 1e-3,
        "{on_bed:?} {in_rocket:?}"
    );
    assert_eq!(on_bed.parts, 1);
    assert_eq!(in_rocket.parts, 1);
}

/// R3.1, R3.4, R7.3: `--tolerance` sets how closely the facets follow a
/// curve: a coarser tolerance writes fewer triangles, and each export stays
/// within R3.4's bound for its own tolerance.
#[test]
fn tolerance_flag_sets_the_facets() {
    let t = TempProject::fixture(KIT);
    let model = exportable(t.path());
    let analytic = model.iter().find(|p| p.id == "coupler").unwrap().volume_mm3;
    let mut triangles = Vec::new();
    for (flag, tol) in [("0.1mm", 0.1), ("0.01mm", 0.01), ("0.002mm", 0.002)] {
        let v = export_json(
            t.path(),
            &[
                "stl",
                &format!("out/{flag}/"),
                "--component",
                "coupler",
                "--tolerance",
                flag,
            ],
        );
        assert_eq!(v["options"]["tolerance_mm"], tol);
        let bytes = std::fs::read(t.path().join(v["path"].as_str().unwrap())).unwrap();
        let m = solid::read_stl(&bytes).unwrap();
        assert_eq!(m.parts, 1);
        let off = (m.volume - analytic).abs();
        assert!(off <= 2.0 * tol * m.area, "{flag}: {off} mm^3 off");
        // Inscribed polygons: never more material than the true circles.
        assert!(m.volume < analytic, "{flag}");
        triangles.push((m.triangles, off));
    }
    assert!(
        triangles[0].0 < triangles[1].0 && triangles[1].0 < triangles[2].0,
        "{triangles:?}"
    );
    assert!(
        triangles[0].1 > triangles[1].1 && triangles[1].1 > triangles[2].1,
        "{triangles:?}"
    );
}

/// R7.3: `--allow-outside` lets a part file go outside the project.
#[test]
fn allow_outside_writes_outside_the_project() {
    let t = TempProject::fixture(KIT);
    let outside =
        std::path::PathBuf::from(format!("/tmp/rw-export-parts-allow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&outside);
    let target = outside.join("fins.stl");
    let v = export_json(
        t.path(),
        &[
            "stl",
            target.to_str().unwrap(),
            "--component",
            "fins",
            "--allow-outside",
        ],
    );
    let bytes = std::fs::read(&target).unwrap();
    let _ = std::fs::remove_dir_all(&outside);
    assert_eq!(v["sha256"], solid::sha256_hex(&bytes).as_str());
    assert_eq!(solid::read_stl(&bytes).unwrap().parts, 1);
    assert!(!t.path().join("fins.stl").exists());
}

/// `--allow-outside` is no way around the project's own
/// files: a path whose `..` lands back on the model is the model, from the
/// project or from a folder in it, for a part and for the whole rocket.
#[test]
fn allow_outside_never_replaces_the_model_through_dotdot() {
    let t = TempProject::fixture(KIT);
    std::fs::create_dir_all(t.path().join("sub")).unwrap();
    let model = std::fs::read(t.path().join("rocket.rw.toml")).unwrap();
    let manifest = std::fs::read(t.path().join("rocketwright.toml")).unwrap();
    for args in [
        &[
            "export",
            "stl",
            "configs/../rocket.rw.toml",
            "--component",
            "fins",
            "--allow-outside",
        ][..],
        &["export", "glb", "sub/../rocket.rw.toml", "--allow-outside"][..],
        &[
            "export",
            "3mf",
            "sub/../rocketwright.toml",
            "--allow-outside",
        ][..],
    ] {
        let o = rw(t.path(), args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains("nothing written"), "{}", stderr(&o));
    }
    // From a folder inside the project, `..` reaches the root.
    let o = Command::cargo_bin("rocketwright")
        .unwrap()
        .env("RW_CLOCK", "2026-10-16T12:00:00Z")
        .env("RW_MOTOR_CACHE", "")
        .current_dir(t.path().join("sub"))
        .args([
            "export",
            "stl",
            "../rocket.rw.toml",
            "--component",
            "nose",
            "--allow-outside",
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    assert!(stderr(&o).contains("project source"), "{}", stderr(&o));
    assert_eq!(
        std::fs::read(t.path().join("rocket.rw.toml")).unwrap(),
        model
    );
    assert_eq!(
        std::fs::read(t.path().join("rocketwright.toml")).unwrap(),
        manifest
    );
}

/// R6.3, deviation 37: a merge whose parts touch only along a line is
/// refused, naming the two parts; nothing is written. Unmerged they are two
/// good parts.
#[test]
fn a_merge_of_parts_that_only_touch_is_refused() {
    let t = TempProject::fixture(KIT);
    let source = t.path().join("rocket.rw.toml");
    let mut text = std::fs::read_to_string(&source).unwrap();
    // Two 20 mm tubes 10 mm either side of the axis: they meet along a line.
    text.push_str(
        r#"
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
"#,
    );
    std::fs::write(&source, text).unwrap();
    let before = files(t.path());
    let args = [
        "export",
        "stl",
        "out/",
        "--component",
        "stuffer_a",
        "--component",
        "stuffer_b",
        "--merge",
        "--json",
    ];
    let o = rw(t.path(), &args);
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    let e = json_error(&o);
    assert_eq!(e["code"], "invalid_input");
    assert_eq!(
        e["message"],
        "`stuffer_a` and `stuffer_b`: these parts share no volume; they cannot be merged into one solid"
    );
    assert!(e["hint"].as_str().unwrap().contains("without merge"), "{e}");
    assert_eq!(files(t.path()), before, "nothing was written");

    let v = export_json(
        t.path(),
        &[
            "stl",
            "out/",
            "--component",
            "stuffer_a",
            "--component",
            "stuffer_b",
        ],
    );
    for file in v["files"].as_array().unwrap() {
        let bytes = std::fs::read(t.path().join(file["path"].as_str().unwrap())).unwrap();
        assert_eq!(solid::read_stl(&bytes).unwrap().parts, 1, "{file}");
    }
}
