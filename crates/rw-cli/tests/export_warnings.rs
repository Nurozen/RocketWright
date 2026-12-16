//! Export warnings through the binary: `rw export <format> --component
//! <id> ...` (R6.2, R6.4). `cargo test -p rw-cli --test export_warnings`.
//!
//! Each warning has its own case: thin wall (`RW-W300`), too big
//! (`RW-W301`), loose parts (`RW-W302`, a merge whose parts do not touch and
//! the three noses whose shell and shoulder share no material), a shaped fin
//! drawn flat (`RW-W303`) and a sealed cavity (`RW-W304`). Warnings go in
//! `diagnostics` with a component path and a hint, print after the file
//! lines, and never stop the export or change `rw check`.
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

fn stdout_json(o: &Output) -> Value {
    assert!(o.status.success(), "{}", stderr(o));
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {:?}", o.stdout))
}

/// A dry run of `args` (after `export`) with `--json`.
fn dry(project: &Path, args: &[&str]) -> Value {
    let mut all = vec!["export"];
    all.extend_from_slice(args);
    all.extend_from_slice(&["--dry-run", "--json"]);
    stdout_json(&rw(project, &all))
}

/// The diagnostics of a result.
fn diags(v: &Value) -> Vec<Value> {
    v["diagnostics"].as_array().cloned().unwrap_or_default()
}

/// The diagnostics with `code`.
fn with_code(v: &Value, code: &str) -> Vec<Value> {
    diags(v).into_iter().filter(|d| d["code"] == code).collect()
}

/// Every export warning is a warning with a component path, a message and
/// a hint.
fn well_formed(v: &Value) {
    for d in diags(v) {
        assert_eq!(d["severity"], "warning", "{d}");
        assert!(d["path"].as_str().unwrap().starts_with("/c/"), "{d}");
        assert!(!d["message"].as_str().unwrap().is_empty(), "{d}");
        assert!(!d["hint"].as_str().unwrap().is_empty(), "{d}");
    }
}

/// R6.2 thin wall: a model dimension under `min_wall`, from the parameters,
/// once per component and dimension; `--min-wall 0` turns it off.
#[test]
fn thin_wall_flags_walls_under_min_wall() {
    let t = TempProject::fixture(KIT);
    // The kit's walls are all at least 1 mm: no warning at the default.
    let v = dry(t.path(), &["stl", "--component", "body"]);
    assert!(diags(&v).is_empty(), "{v}");

    let v = dry(
        t.path(),
        &["stl", "--component", "body", "--min-wall", "2.5mm"],
    );
    well_formed(&v);
    let w = with_code(&v, "RW-W300");
    assert_eq!(w.len(), 1, "{v}");
    assert_eq!(w[0]["path"], "/c/body/id");
    let m = w[0]["message"].as_str().unwrap();
    assert!(m.contains("2 mm") && m.contains("2.5 mm"), "{m}");
    assert_eq!(v["options"]["min_wall_mm"], 2.5);

    // A fin set's thickness and a plate's length; every instance of the
    // fins is one finding.
    let v = dry(
        t.path(),
        &[
            "stl",
            "--component",
            "fins",
            "--component",
            "ring_fwd",
            "--instances",
            "all",
            "--min-wall",
            "6.5mm",
        ],
    );
    let paths: Vec<String> = with_code(&v, "RW-W300")
        .iter()
        .map(|d| d["path"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(paths, ["/c/fins/thickness", "/c/ring_fwd/length"], "{v}");

    // The research vehicle's nose is 0.6 mm thick, shell and shoulder.
    let rv = TempProject::fixture("fixtures/research-vehicle");
    let v = dry(rv.path(), &["stl", "--component", "nose"]);
    let paths: Vec<String> = with_code(&v, "RW-W300")
        .iter()
        .map(|d| d["path"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(paths, ["/c/nose/thickness", "/c/nose/shoulder/thickness"]);
    let v = dry(
        rv.path(),
        &["stl", "--component", "nose", "--min-wall", "0mm"],
    );
    assert!(with_code(&v, "RW-W300").is_empty(), "{v}");
}

/// R6.2 too big: in print placement, a solid larger than the bed along an
/// axis, named with its size; not in design placement.
#[test]
fn too_big_flags_a_solid_larger_than_the_bed() {
    let t = TempProject::fixture(KIT);
    // The default bed (256 mm) holds the 240 mm body.
    let v = dry(t.path(), &["stl", "--component", "body"]);
    assert!(with_code(&v, "RW-W301").is_empty(), "{v}");

    let v = dry(
        t.path(),
        &["stl", "--component", "body", "--bed", "200mm,200mm,200mm"],
    );
    well_formed(&v);
    let w = with_code(&v, "RW-W301");
    assert_eq!(w.len(), 1, "{v}");
    assert_eq!(w[0]["path"], "/c/body");
    let m = w[0]["message"].as_str().unwrap();
    assert!(m.contains("98 x 98 x 240 mm"), "{m}");
    assert!(m.contains("200 x 200 x 200 mm bed along z"), "{m}");
    assert_eq!(
        v["options"]["bed_mm"],
        serde_json::json!([200.0, 200.0, 200.0])
    );

    // Several solids: only the one that does not fit.
    let v = dry(
        t.path(),
        &[
            "3mf",
            "--component",
            "body",
            "--component",
            "coupler",
            "--bed",
            "200mm,200mm,200mm",
        ],
    );
    let w = with_code(&v, "RW-W301");
    assert_eq!(w.len(), 1, "{v}");
    assert!(w[0]["message"].as_str().unwrap().starts_with("`body` "));

    // Design placement is not for a printer.
    let v = dry(
        t.path(),
        &[
            "stl",
            "--component",
            "body",
            "--placement",
            "design",
            "--bed",
            "200mm,200mm,200mm",
        ],
    );
    assert!(with_code(&v, "RW-W301").is_empty(), "{v}");
}

/// R6.2 loose parts: a merged solid with more than one connected part.
#[test]
fn loose_parts_flags_a_merge_that_does_not_touch() {
    let t = TempProject::fixture(KIT);
    let v = dry(
        t.path(),
        &[
            "stl",
            "--component",
            "ring_fwd",
            "--component",
            "ring_aft",
            "--merge",
        ],
    );
    well_formed(&v);
    assert_eq!(v["solids"][0]["parts"], 2);
    let w = with_code(&v, "RW-W302");
    assert_eq!(w.len(), 1, "{v}");
    assert_eq!(w[0]["path"], "/c/ring_fwd");
    let m = w[0]["message"].as_str().unwrap();
    assert!(
        m == "`ring_fwd-merged` is 2 separate pieces because `ring_fwd` and `ring_aft` do not touch; \
              the pieces keep their places in the design, so 1 of them hangs above the bed",
        "{m}"
    );

    // A merge whose parts touch is one piece and draws no warning.
    let v = dry(
        t.path(),
        &[
            "stl",
            "--component",
            "body",
            "--component",
            "fins",
            "--merge",
        ],
    );
    assert_eq!(v["solids"][0]["parts"], 1);
    assert!(with_code(&v, "RW-W302").is_empty(), "{v}");
}

/// Deviation 3, ruling 4: the three noses whose shell and shoulder share no
/// material (a gap in `fixtures/case3`, a zero-width joint in
/// `fixtures/research-vehicle` and `templates/sample`) export as two parts,
/// and the loose-parts warning names the joint.
#[test]
fn loose_parts_names_the_joint_of_the_three_split_noses() {
    for (dir, id, joint_mm) in [
        ("fixtures/case3", "nose_cone", "100"),
        ("fixtures/research-vehicle", "nose", "150"),
        ("templates/sample", "nose", "150"),
    ] {
        let t = TempProject::fixture(dir);
        let v = dry(t.path(), &["stl", "--component", id]);
        well_formed(&v);
        let names: Vec<&str> = v["solids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        let (p1, p2) = (format!("{id}-part1"), format!("{id}-part2"));
        assert_eq!(names, [p1.as_str(), p2.as_str()], "{dir}");
        let w = with_code(&v, "RW-W302");
        assert_eq!(w.len(), 1, "{dir}: {v}");
        assert_eq!(w[0]["path"], format!("/c/{id}"), "{dir}");
        let m = w[0]["message"].as_str().unwrap();
        assert!(m.contains("2 separate pieces"), "{dir}: {m}");
        assert!(
            m.contains(&format!(
                "its shell ({p1}) and shoulder ({p2}) meet at x = {joint_mm} mm from the nose tip"
            )),
            "{dir}: {m}"
        );

        // Every instance and format says the same: 3MF holds both objects.
        let v = dry(t.path(), &["3mf", "--component", id]);
        assert_eq!(with_code(&v, "RW-W302").len(), 1, "{dir}: {v}");
    }
}

/// R5.3, R6.2: a fin with a shaped section drawn as a flat outline is
/// listed in `approximated` and warned of; a square one is not.
#[test]
fn flat_outline_flags_a_shaped_fin_section() {
    let t = TempProject::fixture(KIT);
    for format in ["dxf", "svg"] {
        let v = dry(
            t.path(),
            &[format, "--component", "fins", "--component", "fins_airfoil"],
        );
        well_formed(&v);
        assert_eq!(
            v["approximated"],
            serde_json::json!(["fins_airfoil: airfoil section written as its flat planform"]),
            "{format}"
        );
        let w = with_code(&v, "RW-W303");
        assert_eq!(w.len(), 1, "{format}: {v}");
        assert_eq!(w[0]["path"], "/c/fins_airfoil/cross_section");
        let m = w[0]["message"].as_str().unwrap();
        assert!(
            m.contains(&format!("the {} outline", format.to_uppercase())),
            "{m}"
        );
    }
    // The same fin as a solid is not approximated.
    let v = dry(t.path(), &["stl", "--component", "fins_airfoil"]);
    assert!(with_code(&v, "RW-W303").is_empty(), "{v}");
    assert!(
        v["approximated"].as_array().is_none_or(Vec::is_empty),
        "{v}"
    );
}

/// Ruling 5: a hollow nose closed by a capped shoulder that reaches its
/// wall encloses a sealed cavity: one solid, two shells, exported with the
/// warning.
#[test]
fn sealed_cavity_flags_a_capped_hollow_nose() {
    let t = TempProject::fixture("fixtures/case1");
    let v = dry(t.path(), &["stl", "--component", "nose"]);
    well_formed(&v);
    assert_eq!(v["solids"][0]["parts"], 1);
    let w = with_code(&v, "RW-W304");
    assert_eq!(w.len(), 1, "{v}");
    assert_eq!(w[0]["path"], "/c/nose");
    assert!(
        w[0]["message"]
            .as_str()
            .unwrap()
            .contains("encloses 1 sealed cavity")
    );
    // The kit's open nose has none.
    let kit = TempProject::fixture(KIT);
    let v = dry(kit.path(), &["stl", "--component", "nose"]);
    assert!(with_code(&v, "RW-W304").is_empty(), "{v}");
}

/// R6.4: warnings never block. An export that draws four kinds of warning
/// writes every file, exits 0, prints the warnings after the file lines,
/// and `rw check` reports none of them.
#[test]
fn warnings_do_not_block() {
    let t = TempProject::fixture("fixtures/research-vehicle");
    let check_before = stdout_json(&rw(t.path(), &["check", "--json"]));
    let args = [
        "export",
        "3mf",
        "out/",
        "--component",
        "nose",
        "--bed",
        "100mm,100mm,100mm",
    ];
    let mut json_args = args.to_vec();
    json_args.push("--json");
    let v = stdout_json(&rw(t.path(), &json_args));
    well_formed(&v);
    let codes: Vec<String> = diags(&v)
        .iter()
        .map(|d| d["code"].as_str().unwrap().to_string())
        .collect();
    // RW-W306: the shell and the shoulder side by side are wider than the
    // 100 mm bed.
    assert_eq!(
        codes,
        ["RW-W300", "RW-W300", "RW-W301", "RW-W302", "RW-W306"],
        "{v}"
    );
    let path = v["path"].as_str().unwrap();
    assert_eq!(path, "out/nose.3mf");
    assert_ne!(v["dry_run"], true);
    let bytes = std::fs::read(t.path().join(path)).unwrap();
    assert_eq!(bytes.len() as u64, v["bytes"].as_u64().unwrap());

    // A shaped fin drawn flat is written too.
    let kit = TempProject::fixture(KIT);
    let o = rw(
        kit.path(),
        &["export", "dxf", "out/", "--component", "fins_airfoil"],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(kit.path().join("out/fins_airfoil.dxf").is_file());

    // Plain output: the file line, then one line per warning.
    std::fs::remove_dir_all(t.path().join("out")).unwrap();
    let o = rw(t.path(), &args);
    assert!(o.status.success(), "{}", stderr(&o));
    let human = String::from_utf8_lossy(&o.stdout);
    let lines: Vec<&str> = human.lines().collect();
    assert!(lines[0].starts_with("wrote out/nose.3mf: "), "{human}");
    for code in ["RW-W300", "RW-W301", "RW-W302"] {
        assert!(
            lines[1..].iter().any(|l| l.starts_with(code)),
            "{code}: {human}"
        );
    }
    assert!(t.path().join("out/nose.3mf").is_file());

    // `rw check` is unchanged by an export and never reports its warnings.
    let check_after = stdout_json(&rw(t.path(), &["check", "--json"]));
    assert_eq!(check_before["diagnostics"], check_after["diagnostics"]);
    for d in diags(&check_after) {
        let code = d["code"].as_str().unwrap();
        let n: u32 = code[4..].parse().unwrap();
        assert!(
            !(code.starts_with("RW-W") && (300..350).contains(&n)),
            "{code}"
        );
    }
}
