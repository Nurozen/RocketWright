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

/// The pieces of the one solid a merge writes, or the error.
fn merged_parts(project: &Path, format: &str, args: &[&str]) -> Result<u64, String> {
    let mut all = vec!["export", format];
    all.extend(args);
    all.extend(["--merge", "--dry-run", "--json"]);
    let o = rw(project, &all);
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
    }
    let v: Value = serde_json::from_slice(&o.stdout).expect("JSON");
    match v["solids"].as_array().map(Vec::as_slice) {
        Some([solid]) => Ok(solid["parts"].as_u64().unwrap_or(0)),
        _ => Err(format!("not one solid: {v}")),
    }
}

/// A project of a parent `p` and a child `c` alone.
fn pair(parent: &str, child: &str) -> TempProject {
    let project = TempProject::new();
    std::fs::write(
        project.path().join("rocketwright.toml"),
        "format = 1\nname = \"m\"\n",
    )
    .unwrap();
    std::fs::write(
        project.path().join("rocket.rw.toml"),
        format!("name = \"m\"\n[c.p]\n{parent}\n\n[c.c]\n{child}\n"),
    )
    .unwrap();
    project
}

const OGIVE_NOSE: &str = "type = \"nose_cone\"\nshape = \"ogive\"\nlength = \"200 mm\"\nod = \"60 mm\"\nthickness = \"2 mm\"";
const POWER_NOSE: &str = "type = \"nose_cone\"\nshape = \"power\"\nshape_param = 0.5\nlength = \"200 mm\"\nod = \"60 mm\"\nthickness = \"2 mm\"";
const WIDENING: &str = "type = \"transition\"\nshape = \"conical\"\nlength = \"200 mm\"\nfore_od = \"36 mm\"\naft_od = \"60 mm\"\nthickness = \"2 mm\"";
const TUBE: &str = "type = \"body_tube\"\nlength = \"200 mm\"\nod = \"60 mm\"\nid = \"56 mm\"";
const TRAPEZOIDAL: &str = "type = \"trapezoidal_fin_set\"\ncount = 4\nroot_chord = \"60 mm\"\ntip_chord = \"30 mm\"\nspan = \"40 mm\"\nsweep = \"20 mm\"\nthickness = \"3 mm\"";
const ELLIPTICAL: &str = "type = \"elliptical_fin_set\"\ncount = 3\nroot_chord = \"60 mm\"\nspan = \"40 mm\"\nthickness = \"3 mm\"";

/// Merges of fins on noses, transitions and a tube that once wrote: fins
/// flush with an ogive nose's base, flush with the aft end of a widening
/// transition, airfoil fins on a power nose, rounded fins canted on a tube.
/// Each writes one solid of one piece in every format.
#[test]
fn fins_flush_with_ends_shaped_and_canted_merge_whole() {
    let cases: Vec<(String, &str, String)> = {
        let mut v = Vec::new();
        for section in ["square", "airfoil", "wedge"] {
            v.push((
                format!("ogive nose base {section}"),
                OGIVE_NOSE,
                format!("{ELLIPTICAL}\nattach = {{ to = \"p.base\", at = \"root_te\" }}\ncross_section = \"{section}\""),
            ));
        }
        for section in ["square", "airfoil"] {
            v.push((
                format!("widening aft {section}"),
                WIDENING,
                format!("{TRAPEZOIDAL}\nattach = {{ to = \"p.aft\", at = \"root_te\" }}\ncross_section = \"{section}\""),
            ));
        }
        v.push((
            "power nose airfoil".into(),
            POWER_NOSE,
            format!("{TRAPEZOIDAL}\nattach = {{ to = \"p.tip\", at = \"root_le\", offset = \"120 mm\" }}\ncross_section = \"airfoil\""),
        ));
        for cant in ["1.5", "3", "-3"] {
            v.push((
                format!("tube rounded cant {cant}"),
                TUBE,
                format!("{TRAPEZOIDAL}\nattach = {{ to = \"p.fore\", at = \"root_le\", offset = \"120 mm\" }}\ncross_section = \"rounded\"\ncant = \"{cant} deg\""),
            ));
        }
        v
    };
    let mut failed = Vec::new();
    for (name, parent, child) in &cases {
        let project = pair(parent, child);
        for format in formats() {
            match merged_parts(
                project.path(),
                format,
                &["--component", "p", "--component", "c"],
            ) {
                Ok(1) => {}
                Ok(n) => failed.push(format!("{name} {format}: {n} pieces")),
                Err(e) => failed.push(format!("{name} {format}: {e}")),
            }
        }
    }
    assert!(
        failed.is_empty(),
        "{} failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// Tabbed fins on the kit's boattail that once failed off the swept grid:
/// three wedge fins canted 1 degree and three airfoil fins canted -3.
#[test]
fn tabbed_fins_on_the_boattail_merge_canted() {
    let source =
        std::fs::read_to_string(repo_root().join("fixtures/printable-kit/rocket.rw.toml")).unwrap();
    let on = r#"{ to = "boattail.fore", at = "root_le", offset = "10 mm" }"#;
    let tab = r#"tab = { height = "4 mm", length = "20 mm", offset = "10 mm" }"#;
    let mut failed = Vec::new();
    for (section, cant) in [("wedge", "1"), ("airfoil", "-3")] {
        let project = TempProject::fixture("fixtures/printable-kit");
        let fins = boattail_fins(
            "bfins",
            section,
            on,
            &format!("{tab}\ncant = \"{cant} deg\""),
        );
        std::fs::write(
            project.path().join("rocket.rw.toml"),
            format!("{source}{fins}"),
        )
        .unwrap();
        for format in formats() {
            let args = ["--component", "boattail", "--component", "bfins"];
            match merged_parts(project.path(), format, &args) {
                Ok(1) => {}
                Ok(n) => failed.push(format!("{section} {cant} {format}: {n} pieces")),
                Err(e) => failed.push(format!("{section} {cant} {format}: {e}")),
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Fin cans whose tabs go through the wall to the motor mount and end on
/// the centering rings merge with all their children: the tabs join the
/// mount and the rings, and every format has the same pieces (case7's two
/// fin sections; case5's tube with its fins and inner tube).
#[test]
fn fin_cans_merge_with_their_mounts_and_rings() {
    let mut failed = Vec::new();
    for (fixture, parent, whole) in [
        ("fixtures/case7", "booster_fin_section", true),
        ("fixtures/case7", "sustainer_fin_section", false),
        ("fixtures/case5", "body_tube_4", true),
    ] {
        let project = TempProject::fixture(fixture);
        let mut pieces = Vec::new();
        for format in formats() {
            match merged_parts(
                project.path(),
                format,
                &["--component", parent, "--children"],
            ) {
                Ok(n) => pieces.push(n),
                Err(e) => failed.push(format!("{fixture} {parent} {format}: {e}")),
            }
        }
        if pieces.windows(2).any(|w| w[0] != w[1]) {
            failed.push(format!(
                "{fixture} {parent}: pieces {pieces:?} differ by format"
            ));
        }
        if whole && pieces.iter().any(|n| *n != 1) {
            failed.push(format!("{fixture} {parent}: pieces {pieces:?}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// A nose whose shoulder only touches its shell cannot be merged into one
/// solid; the refusal names the nose and its pieces, and says to export it
/// without merge.
#[test]
fn a_nose_of_two_pieces_is_refused_by_name() {
    let project = TempProject::fixture("templates/sample");
    for args in [
        &["--component", "nose"][..],
        &["--component", "nose", "--children"],
    ] {
        let e = merged_parts(project.path(), "stl", args).expect_err("refused");
        assert!(
            e.contains("`nose`") && e.contains("pieces") && e.contains("without merge"),
            "{e}"
        );
        assert!(!e.contains("next tube"), "{e}");
    }
}

/// Tube fins on a tube and on a boattail, a lug on a conical boattail,
/// fins on a boattail whose root runs inside its wall, and two lugs on the
/// two shoulders of a transition: each merge writes one solid of one piece
/// in every format.
#[test]
fn tube_fins_lugs_and_boattail_fins_merge_whole() {
    let boattail = "type = \"transition\"\nshape = \"conical\"\nlength = \"60 mm\"\nfore_od = \"54 mm\"\naft_od = \"40 mm\"\nthickness = \"2 mm\"";
    let short = "type = \"transition\"\nshape = \"conical\"\nlength = \"40 mm\"\nfore_od = \"54 mm\"\naft_od = \"38 mm\"\nthickness = \"2 mm\"";
    let tube = "type = \"body_tube\"\nlength = \"250 mm\"\nod = \"54 mm\"\nid = \"50 mm\"";
    let shouldered = "type = \"transition\"\nshape = \"conical\"\nlength = \"100 mm\"\nfore_od = \"96 mm\"\naft_od = \"100 mm\"\nthickness = \"0.6 mm\"\nfore_shoulder = { length = \"40 mm\", od = \"95.4 mm\", thickness = \"2.4 mm\" }\naft_shoulder = { length = \"40 mm\", od = \"99.4 mm\", thickness = \"2.4 mm\" }";
    let cases = [
        (
            "lug on a conical boattail",
            boattail,
            "type = \"launch_lug\"\nattach = { to = \"p.fore\", at = \"fore\", offset = \"10 mm\" }\nlength = \"30 mm\"\nod = \"10 mm\"\nid = \"8 mm\"",
        ),
        (
            "tube fins on a tube",
            tube,
            "type = \"tube_fin_set\"\nattach = { to = \"p.fore\", at = \"fore\", offset = \"170 mm\" }\ncount = 4\nlength = \"70 mm\"\nod = \"30 mm\"\nid = \"27 mm\"",
        ),
        (
            "tube fins on a boattail",
            short,
            "type = \"tube_fin_set\"\nattach = { to = \"p.fore\", at = \"fore\", offset = \"5 mm\" }\ncount = 3\nlength = \"30 mm\"\nod = \"12 mm\"\nid = \"10 mm\"",
        ),
        (
            "fins on a boattail",
            short,
            "type = \"trapezoidal_fin_set\"\nattach = { to = \"p.fore\", at = \"root_le\" }\ncount = 3\nroot_chord = \"40 mm\"\ntip_chord = \"20 mm\"\nspan = \"40 mm\"\nsweep = \"25 mm\"\nthickness = \"3 mm\"",
        ),
        (
            "lugs on two shoulders",
            shouldered,
            "type = \"launch_lug\"\nattach = { to = \"p.fore\", at = \"fore\", offset = \"-30 mm\", radial = \"55 mm\" }\nlength = \"20 mm\"\nod = \"10 mm\"\nid = \"8 mm\"\ninstances = { count = 2, pattern = \"linear\", spacing = \"140 mm\" }",
        ),
    ];
    let mut failed = Vec::new();
    for (name, parent, child) in cases {
        let project = pair(parent, child);
        for format in formats() {
            match merged_parts(
                project.path(),
                format,
                &["--component", "p", "--component", "c"],
            ) {
                Ok(1) => {}
                Ok(n) => failed.push(format!("{name} {format}: {n} pieces")),
                Err(e) => failed.push(format!("{name} {format}: {e}")),
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
