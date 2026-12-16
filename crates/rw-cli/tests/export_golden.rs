//! Cross-host byte goldens for part export through the binary (A9).
//! `cargo test -p rw-cli --test export_golden`.
//!
//! Every exportable component of the sweep fixtures already has its STL and
//! 3MF sha256 pinned by `every_exportable_component_exports` in
//! `export_parts.rs` (owner `sweep`). The cases here are the exports that
//! sweep does not make: instances placed in the rocket's own frame, a part
//! with instanced cut children, and the merged fin can (owner `golden`).
//! Both owners share one committed list, `tests/golden/export/sha256.txt`;
//! the values were recorded on macOS (aarch64), and the Linux CI Rust job
//! runs the same tests, so a pass there proves both hosts write the same
//! bytes. Every file is also read back and held to R4.8.
//!
//! When an intended change moves the bytes, the failure lists every line
//! that differs; `RW_BLESS=1 cargo test -p rw-cli --test export_golden`
//! rewrites this owner's lines and keeps the others.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;
#[path = "common/solid.rs"]
mod solid;

use std::collections::BTreeMap;
use std::path::Path;

use assert_cmd::Command;
use common::TempProject;
use serde_json::Value;

const KIT: &str = "fixtures/printable-kit";
const NESTED: &str = "crates/rw-cli/tests/data/nested";

/// One golden export: a fixture and the arguments after `rw export`. The
/// path argument is a folder (`out/<case>/`) or a 3MF file.
struct Case {
    name: &'static str,
    fixture: &'static str,
    args: &'static [&'static str],
}

const CASES: &[Case] = &[
    // The merged fin can: the tube with every fin fused on (R2.3).
    Case {
        name: "kit-fin-can",
        fixture: KIT,
        args: &[
            "stl",
            "out/kit-fin-can/",
            "--component",
            "body",
            "--component",
            "fins",
            "--merge",
        ],
    },
    Case {
        name: "kit-fin-can-3mf",
        fixture: KIT,
        args: &[
            "3mf",
            "out/kit-fin-can.3mf",
            "--component",
            "body",
            "--component",
            "fins",
            "--merge",
        ],
    },
    // A ring with its three instanced vents cut, where the rocket has it.
    Case {
        name: "kit-ring-fwd-design",
        fixture: KIT,
        args: &[
            "stl",
            "out/kit-ring-fwd-design/",
            "--component",
            "ring_fwd",
            "--placement",
            "design",
        ],
    },
    // Every fin where the rocket has it: three rolled instances.
    Case {
        name: "kit-fins-all-design",
        fixture: KIT,
        args: &[
            "stl",
            "out/kit-fins-all-design/",
            "--component",
            "fins",
            "--instances",
            "all",
            "--placement",
            "design",
        ],
    },
    // Clustered tubes, each with the engine block it holds (R2.4).
    Case {
        name: "case3-cluster",
        fixture: "fixtures/case3",
        args: &[
            "stl",
            "out/case3-cluster/",
            "--component",
            "clustered_inner_tube",
            "--children",
            "--instances",
            "all",
            "--placement",
            "design",
        ],
    },
    // An instanced child on an instanced parent: two blocks in each of
    // three tubes.
    Case {
        name: "nested",
        fixture: NESTED,
        args: &[
            "stl",
            "out/nested/",
            "--component",
            "tubes",
            "--children",
            "--instances",
            "all",
            "--placement",
            "design",
        ],
    },
    // The whole rocket (R7.5): every solid where the model puts it, cuts
    // and tab slots applied, in one STL and one 3MF.
    Case {
        name: "kit-whole",
        fixture: KIT,
        args: &["stl", "out/kit-whole/"],
    },
    Case {
        name: "kit-whole-3mf",
        fixture: KIT,
        args: &["3mf", "out/kit-whole.3mf"],
    },
    Case {
        name: "nested-3mf",
        fixture: NESTED,
        args: &[
            "3mf",
            "out/nested.3mf",
            "--component",
            "tubes",
            "--children",
            "--instances",
            "all",
            "--placement",
            "design",
        ],
    },
];

/// Runs `rw export <args> --json` in `root`; it must succeed.
fn export(root: &Path, args: &[&str]) -> Value {
    let o = Command::cargo_bin("rocketwright")
        .unwrap()
        .env("RW_CLOCK", "2026-10-16T12:00:00Z")
        .env_remove("RW_TEST_HOOKS")
        .env("RW_MOTOR_CACHE", "")
        .arg("--project")
        .arg(root)
        .current_dir(root)
        .arg("export")
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "rw export {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&o.stderr)
    );
    serde_json::from_slice(&o.stdout).unwrap()
}

/// Exports one case and checks every file it wrote: the reported sha256 is
/// the file's, and the file reads back as closed solids, one connected part
/// each. Returns the `--json` output and each file's sha256 by
/// `<case>/<file name>`.
fn run(case: &Case) -> (Value, BTreeMap<String, String>) {
    let t = TempProject::fixture(case.fixture);
    let v = export(t.path(), case.args);
    let mut shas = BTreeMap::new();
    for file in v["files"].as_array().unwrap() {
        let path = file["path"].as_str().unwrap();
        let bytes = std::fs::read(t.path().join(path)).unwrap();
        let sha = solid::sha256_hex(&bytes);
        assert_eq!(file["sha256"], sha.as_str(), "{}: {path}", case.name);
        let solids = file["solids"].as_array().unwrap().len();
        if path.ends_with(".3mf") {
            let objects =
                solid::read_3mf(&bytes).unwrap_or_else(|e| panic!("{}: {path}: {e}", case.name));
            assert_eq!(objects.len(), solids, "{}: {path}", case.name);
            assert!(objects.iter().all(|(_, m)| m.parts == 1), "{}", case.name);
        } else {
            // One solid per part STL; the whole rocket (R7.5) is every
            // solid's triangles in turn under one header. Solids that touch
            // in the rocket share positions, so each is read on its own.
            let mut from = 84;
            for name in file["solids"].as_array().unwrap() {
                let solid = v["solids"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|s| s["name"] == *name)
                    .unwrap();
                let n = solid["triangles"].as_u64().unwrap() as usize;
                let mut one = bytes[..80].to_vec();
                one.extend_from_slice(&u32::try_from(n).unwrap().to_le_bytes());
                one.extend_from_slice(&bytes[from..from + 50 * n]);
                from += 50 * n;
                let m = solid::read_stl(&one)
                    .unwrap_or_else(|e| panic!("{}: {path}: {}: {e}", case.name, solid["name"]));
                assert_eq!(m.parts, 1, "{}: {path}: {}", case.name, solid["name"]);
            }
            assert_eq!(from, bytes.len(), "{}: {path}", case.name);
        }
        let name = path.rsplit('/').next().unwrap();
        shas.insert(format!("{}/{name}", case.name), sha);
    }
    (v, shas)
}

/// The centre of a solid's box across the body axis (y, z), mm.
fn centre_yz(solid: &Value) -> [f64; 2] {
    let c = |k: usize| {
        0.5 * (solid["min_mm"][k].as_f64().unwrap() + solid["max_mm"][k].as_f64().unwrap())
    };
    [c(1), c(2)]
}

/// A9, R3.1, R4.7: the same model exports to the same bytes on every host.
/// The instance cases also say where each instance went: in the rocket's
/// frame every instance is its own file with its own bytes, and each nested
/// block sits inside one of the tubes.
#[test]
fn part_bytes_match_committed_sha256() {
    let mut shas = BTreeMap::new();
    let mut outputs = BTreeMap::new();
    for case in CASES {
        let (v, s) = run(case);
        shas.extend(s);
        outputs.insert(case.name, v);
    }

    // The fin can is one solid; the 3MF holds the same one.
    let can = &outputs["kit-fin-can"]["solids"];
    assert_eq!(can.as_array().unwrap().len(), 1);
    assert_eq!(can[0]["name"], "body-merged");
    assert_eq!(
        outputs["kit-fin-can-3mf"]["solids"][0]["volume_mm3"],
        can[0]["volume_mm3"]
    );
    assert_eq!(outputs["kit-ring-fwd-design"]["solids"][0]["cuts"], 3);

    // In the rocket's frame no two instances are the same file.
    for name in ["kit-fins-all-design", "case3-cluster", "nested"] {
        let files = outputs[name]["files"].as_array().unwrap();
        let mut seen: Vec<&str> = files
            .iter()
            .map(|f| f["sha256"].as_str().unwrap())
            .collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(
            seen.len(),
            files.len(),
            "{name}: every instance has its own bytes"
        );
    }
    assert_eq!(
        outputs["kit-fins-all-design"]["files"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        outputs["case3-cluster"]["files"].as_array().unwrap().len(),
        8
    );

    // Nested: three tubes, six blocks, two inside each tube.
    let solids = outputs["nested"]["solids"].as_array().unwrap();
    let names: Vec<&str> = solids.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "tubes-1", "tubes-2", "tubes-3", "blocks-1", "blocks-2", "blocks-3", "blocks-4",
            "blocks-5", "blocks-6"
        ]
    );
    let tubes: Vec<[f64; 2]> = solids[..3].iter().map(centre_yz).collect();
    let mut per_tube = [0; 3];
    for block in &solids[3..] {
        let c = centre_yz(block);
        let k = tubes
            .iter()
            .position(|t| (t[0] - c[0]).hypot(t[1] - c[1]) < 1e-6)
            .unwrap_or_else(|| panic!("{block} is in no tube: {tubes:?}"));
        per_tube[k] += 1;
    }
    assert_eq!(per_tube, [2, 2, 2]);
    assert_eq!(
        outputs["nested-3mf"]["files"][0]["solids"]
            .as_array()
            .unwrap()
            .len(),
        9
    );

    common::export_goldens("golden", &shas);
}
