//! Parts a cut changes, and a merge of one set, through the binary
//! (review 2): a part whose bottom face a shallow cut took away rests on
//! the bed at any tolerance (C6), a part a cut splits is one drawing of
//! every piece in DXF and SVG (C9), and a merged fin set is one part, not
//! "1 of 3". `cargo test -p rw-cli --test export_pieces`.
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

fn ok(o: &Output) -> String {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// `rw export <args> --json`, which must succeed.
fn json(project: &Path, args: &[&str]) -> Value {
    let mut all = vec!["export"];
    all.extend_from_slice(args);
    all.push("--json");
    let out = ok(&rw(project, &all));
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("not JSON ({e}): {out}"))
}

/// The kit with `extra` appended to its model, or its vents replaced by
/// `vents` when given.
fn kit(extra: &str, vents: Option<&str>) -> TempProject {
    let t = TempProject::fixture(KIT);
    let path = t.path().join("rocket.rw.toml");
    let mut text = std::fs::read_to_string(&path).unwrap();
    if let Some(v) = vents {
        let old =
            text[text.find("[c.vents]").unwrap()..text.find("[c.boattail]").unwrap()].to_string();
        text = text.replacen(&old, &format!("{v}\n"), 1);
    }
    text.push_str(extra);
    std::fs::write(&path, text).unwrap();
    t
}

/// C6 (X7, A11): a 0.5 mm trim of the bulkhead's aft face at a 1 mm
/// tolerance; the part rests on the bed in STL and 3MF.
#[test]
fn a_shallow_trim_rests_on_the_bed_at_a_coarse_tolerance() {
    let t = kit(
        "\n[c.trim]\ntype = \"bulkhead\"\nattach = { to = \"bulkhead.aft\", at = \"aft\" }\n\
         cut = true\nlength = \"0.5 mm\"\nod = \"94 mm\"\n",
        None,
    );
    for format in ["stl", "3mf"] {
        let v = json(
            t.path(),
            &[
                format,
                "out/",
                "--component",
                "bulkhead",
                "--tolerance",
                "1mm",
                "--dry-run",
            ],
        );
        let s = &v["solids"][0];
        assert_eq!(s["cuts"], 1, "{v}");
        assert!(
            s["min_mm"][2].as_f64().unwrap().abs() <= 1.0e-3,
            "{format}: {s}"
        );
        assert!(
            (s["size_mm"][2].as_f64().unwrap() - 5.5).abs() <= 1.0e-6,
            "{s}"
        );
    }
}

/// C9 (X8, A12): the kit's forward ring split into two rings by a coaxial
/// ring cut is one DXF and one SVG of both rings, with RW-W302.
#[test]
fn a_split_ring_is_one_drawing_of_both_pieces() {
    let t = kit(
        "",
        Some(
            "[c.vents]\ntype = \"centering_ring\"\nname = \"Groove\"\n\
             attach = { to = \"ring_fwd.fore\", at = \"fore\" }\ncut = true\n\
             length = \"6 mm\"\nod = \"70 mm\"\nid = \"60 mm\"\n",
        ),
    );
    for format in ["dxf", "svg"] {
        let v = json(t.path(), &[format, "out/", "--component", "ring_fwd"]);
        let file = &v["files"][0];
        assert_eq!(v["files"].as_array().unwrap().len(), 1, "{v}");
        let entities = &file["entities"];
        let count = |layer: &str| {
            entities
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["layer"] == layer)
                .map(|e| e["count"].as_u64().unwrap())
                .sum::<u64>()
        };
        assert_eq!(
            (count("OUTLINE"), count("HOLES")),
            (2, 2),
            "{format}: {file}"
        );
        assert_eq!(
            v["solids"][0]["size_mm"],
            serde_json::json!([94.0, 94.0, 0.0])
        );
        let loose: Vec<&Value> = v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["code"] == "RW-W302")
            .collect();
        assert_eq!(loose.len(), 1, "{v}");
        let m = loose[0]["message"].as_str().unwrap();
        assert!(m.contains("drawn together in one drawing"), "{m}");
        let text = std::fs::read_to_string(t.path().join(file["path"].as_str().unwrap())).unwrap();
        if format == "dxf" {
            assert_eq!(text.matches("\nCIRCLE\n").count(), 4);
        } else {
            assert_eq!(text.matches('M').count(), 4, "{text}");
        }
    }
}

/// A merge always holds every instance (R2.4): a merged fin set is one
/// part, with no instance count, and the options say every instance.
#[test]
fn a_merged_fin_set_is_one_part() {
    let t = TempProject::fixture(KIT);
    let args = [
        "stl",
        "out/f.stl",
        "--component",
        "fins",
        "--merge",
        "--dry-run",
    ];
    let v = json(t.path(), &args);
    let s = &v["solids"][0];
    assert!(s.get("instance_count").is_none_or(Value::is_null), "{s}");
    assert_eq!(v["options"]["instances"], "all", "{v}");
    let mut human = vec!["export"];
    human.extend_from_slice(&args);
    let out = ok(&rw(t.path(), &human));
    assert!(!out.contains("1 of 3"), "{out}");
    // One fin set exported without merge is still one of three.
    let v = json(
        t.path(),
        &["stl", "out/f.stl", "--component", "fins", "--dry-run"],
    );
    assert_eq!(v["solids"][0]["instance_count"], 3, "{v}");
}
