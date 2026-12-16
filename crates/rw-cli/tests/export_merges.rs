//! Merged part export through the binary (R2.3, R9.1, R9.5): every fin can
//! and every lug and button merge of every fixture and template, a parent
//! with the inner parts that fit its bore, and parts on tapered and curved
//! parents, as `rw export <format> --component <parent> --component <child>
//! --merge`, in all three solid formats. STL and 3MF always run; STEP runs
//! in a build with the STEP backend (`cargo test -p rw-cli --features step
//! --test export_merges`, needs `make occt`).
//!
//! A merge either writes one solid or is refused with the typed error of
//! parts that only touch; which merges are refused is listed here, and each
//! is a layout the model itself has (tube fins that touch each other, a
//! nose shoulder in the next tube).
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use std::path::Path;
use std::process::Output;

use assert_cmd::Command;
use common::{TempProject, repo_root};
use serde_json::Value;

/// The formats a merge is written in: STEP only where the build has it.
fn formats() -> &'static [&'static str] {
    if cfg!(feature = "step") {
        &["stl", "3mf", "step"]
    } else {
        &["stl", "3mf"]
    }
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

/// The evaluated components of a project, from `rw eval --json`.
fn components(project: &Path) -> Vec<Value> {
    let o = rw(project, &["eval", "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: Value = serde_json::from_slice(&o.stdout).expect("eval JSON");
    let model = v.get("model").unwrap_or(&v);
    model["components"].as_array().expect("components").clone()
}

/// How one merge came out: `Ok` with the solid count, or the error.
fn merge(project: &Path, format: &str, ids: &[&str]) -> Result<usize, String> {
    let mut args = vec!["export", format];
    for id in ids {
        args.extend(["--component", id]);
    }
    args.extend(["--merge", "--dry-run", "--json"]);
    let o = rw(project, &args);
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).into_owned());
    }
    let v: Value = serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {:?}", o.stdout));
    Ok(v["solids"].as_array().map_or(0, Vec::len))
}

/// Runs every format of every merge of `ids` lists in `project`; a merge in
/// `refused` must fail as parts that only touch, every other must write one
/// solid. Failures are collected as text.
fn run(
    name: &str,
    project: &Path,
    merges: &[Vec<String>],
    refused: &[&[&str]],
    failed: &mut Vec<String>,
) {
    for ids in merges {
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let expect_refusal = refused.contains(&ids.as_slice());
        for format in formats() {
            let what = format!("{name} {format} {}", ids.join("+"));
            match merge(project, format, &ids) {
                Ok(1) if !expect_refusal => {}
                Ok(n) => failed.push(format!("{what}: {n} solids")),
                Err(e) if expect_refusal && e.contains("share no volume") => {}
                Err(e) => failed.push(format!("{what}: {}", e.trim())),
            }
        }
    }
}

const MOUNTED: &[&str] = &[
    "trapezoidal_fin_set",
    "elliptical_fin_set",
    "freeform_fin_set",
    "tube_fin_set",
    "launch_lug",
    "rail_button",
];

const INNER: &[&str] = &[
    "inner_tube",
    "coupler",
    "centering_ring",
    "bulkhead",
    "engine_block",
];

/// Every fin set, lug and button with its parent, and every inner part
/// whose outer diameter is its parent's bore with that parent.
fn merges_of(comps: &[Value]) -> Vec<Vec<String>> {
    let by_id = |id: &str| comps.iter().find(|c| c["id"] == id);
    let mut out = Vec::new();
    for c in comps {
        if c["cut"].as_bool() == Some(true) {
            continue;
        }
        let Some(parent) = c["parent"].as_str() else {
            continue;
        };
        let kind = c["shape"]["type"].as_str().unwrap_or_default();
        // A part with no wall has no solid to merge (the plan refuses it
        // alone too).
        let walled = c["shape"]["id"]
            .as_f64()
            .is_none_or(|bore| c["shape"]["od"].as_f64().is_some_and(|od| bore < od));
        let fits_bore = INNER.contains(&kind) && walled && by_id(parent).is_some_and(|p| {
            let (od, bore) = (c["shape"]["od"].as_f64(), p["shape"]["id"].as_f64());
            matches!((od, bore), (Some(od), Some(bore)) if bore > 0.0 && (od - bore).abs() < 1e-9)
        });
        if MOUNTED.contains(&kind) || fits_bore {
            out.push(vec![
                parent.to_string(),
                c["id"].as_str().unwrap().to_string(),
            ]);
        }
    }
    out
}

#[test]
fn every_fixture_and_template_merges_its_fin_cans_lugs_and_inner_parts() {
    let mut failed = Vec::new();
    let mut ran = 0;
    for root in ["fixtures", "templates"] {
        let mut dirs: Vec<_> = std::fs::read_dir(repo_root().join(root))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.join("rocket.rw.toml").is_file())
            .collect();
        dirs.sort();
        for dir in dirs {
            let rel = format!("{root}/{}", dir.file_name().unwrap().to_string_lossy());
            let project = TempProject::fixture(&rel);
            let merges = merges_of(&components(project.path()));
            ran += merges.len();
            // The model stands case4's tube fins so that each touches the
            // next along a line: a merge of them is refused, as it must be.
            let refused: &[&[&str]] = &[&["body_tube", "tube_fin_set"]];
            run(&rel, project.path(), &merges, refused, &mut failed);
        }
    }
    assert!(ran >= 30, "only {ran} merges found");
    assert!(
        failed.is_empty(),
        "{} failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

#[test]
fn the_kit_merges_with_all_its_children_and_refuses_a_shoulder() {
    let project = TempProject::fixture("fixtures/printable-kit");
    let mut failed = Vec::new();
    let merges: Vec<Vec<String>> = [
        &["body", "coupler"][..],
        &["body", "ring_fwd"],
        &["body", "bulkhead"],
        &["mount", "ring_fwd"],
        &["body", "mount", "ring_fwd", "ring_aft"],
        &["nose", "body"],
    ]
    .iter()
    .map(|ids| ids.iter().map(|s| (*s).to_string()).collect())
    .collect();
    run(
        "kit",
        project.path(),
        &merges,
        &[&["nose", "body"]],
        &mut failed,
    );
    for format in formats() {
        let o = rw(
            project.path(),
            &[
                "export",
                format,
                "--component",
                "body",
                "--children",
                "--merge",
                "--dry-run",
            ],
        );
        if !o.status.success() {
            failed.push(format!(
                "kit {format} body --children: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ));
        }
    }
    // The refusal says what a merge joins and what it cannot.
    let o = rw(
        project.path(),
        &[
            "export",
            "stl",
            "--component",
            "nose",
            "--component",
            "body",
            "--merge",
            "--dry-run",
            "--json",
        ],
    );
    let e: Value = serde_json::from_slice(&o.stderr).expect("a JSON error");
    let hint = e["error"]["hint"]
        .as_str()
        .or(e["hint"].as_str())
        .unwrap_or_default();
    assert!(
        hint.contains("only touch") && hint.contains("shoulder"),
        "{e}"
    );
    assert!(
        failed.is_empty(),
        "{} failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// Parts on tapered and curved parents (X4): a lug on a cone and on an
/// ogive, a button on the boattail, and fins of every section on it, at its
/// aft end, with and without tabs.
const TAPERED: &str = r#"
[c.tr]
type = "transition"
name = "Taper"
attach = { to = "boattail.aft" }
shape = "conical"
length = "100 mm"
fore_od = "100 mm"
aft_od = "50 mm"
thickness = "2 mm"

[c.tlug]
type = "launch_lug"
name = "Taper lug"
attach = { to = "tr.fore", at = "fore", offset = "10 mm" }
length = "40 mm"
od = "10 mm"
id = "8 mm"

[c.og]
type = "transition"
name = "Ogive taper"
attach = { to = "tr.aft" }
shape = "ogive"
shape_param = 1.0
length = "120 mm"
fore_od = "100 mm"
aft_od = "60 mm"
thickness = "2 mm"

[c.olug]
type = "launch_lug"
name = "Ogive lug"
attach = { to = "og.fore", at = "fore", offset = "20 mm" }
length = "40 mm"
od = "10 mm"
id = "8 mm"

[c.bbtn]
type = "rail_button"
name = "Boattail button"
attach = { to = "boattail.fore", at = "fore", offset = "25 mm" }
od = "11 mm"
id = "6 mm"
height = "10 mm"
"#;

fn boattail_fins(id: &str, section: &str, at: &str, tab: &str) -> String {
    format!(
        r#"
[c.{id}]
type = "trapezoidal_fin_set"
name = "Boattail fins {id}"
attach = {at}
count = 3
root_chord = "40 mm"
tip_chord = "20 mm"
span = "30 mm"
sweep = "10 mm"
thickness = "3 mm"
cross_section = "{section}"
{tab}
"#
    )
}

#[test]
fn parts_on_tapered_and_curved_parents_merge() {
    let source =
        std::fs::read_to_string(repo_root().join("fixtures/printable-kit/rocket.rw.toml")).unwrap();
    let mut failed = Vec::new();
    let project = TempProject::fixture("fixtures/printable-kit");
    std::fs::write(
        project.path().join("rocket.rw.toml"),
        format!("{source}{TAPERED}"),
    )
    .unwrap();
    let merges: Vec<Vec<String>> = vec![
        vec!["tr".into(), "tlug".into()],
        vec!["og".into(), "olug".into()],
        vec!["boattail".into(), "bbtn".into()],
    ];
    run("kit tapered", project.path(), &merges, &[], &mut failed);
    // One fin set at a time: two sets in one place would each have the
    // other's tab slots cut where their roots stand.
    let on = r#"{ to = "boattail.fore", at = "root_le", offset = "10 mm" }"#;
    let aft = r#"{ to = "boattail.aft", at = "root_te" }"#;
    let tab = r#"tab = { height = "4 mm", length = "20 mm", offset = "10 mm" }"#;
    for section in ["square", "rounded", "airfoil", "wedge"] {
        for (at, tab) in [(on, ""), (on, tab), (aft, "")] {
            let project = TempProject::fixture("fixtures/printable-kit");
            let text = format!("{source}{}", boattail_fins("bfins", section, at, tab));
            std::fs::write(project.path().join("rocket.rw.toml"), text).unwrap();
            let name = format!("kit {section} fins {at} {tab}");
            run(
                &name,
                project.path(),
                &[vec!["boattail".into(), "bfins".into()]],
                &[],
                &mut failed,
            );
        }
    }
    assert!(
        failed.is_empty(),
        "{} failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
}
