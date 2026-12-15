//! Cross-host byte goldens for part export through the binary.
//! `cargo test -p rw-cli --test export_golden`.
//!
//! Each case exports one component to STL and compares the sha256 of the
//! file with a constant committed here. The constants were recorded on
//! macOS (aarch64); the Linux CI Rust job runs the same test, so a pass
//! there proves both hosts write the same bytes. One case is a flat-sided
//! part (the kit's fins, no curved surface) and one is a revolved part (a
//! tube, whose circle sampling goes through the deterministic math in
//! `rw-geom`).
//!
//! When an intended change moves the bytes, the failure message prints the
//! new values for every case; paste them into `CASES`.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use assert_cmd::Command;
use common::TempProject;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// One golden: fixture, component id, sha256 of the STL the CLI writes.
struct Case {
    fixture: &'static str,
    component: &'static str,
    sha256: &'static str,
}

const CASES: &[Case] = &[
    Case {
        fixture: "fixtures/printable-kit",
        component: "fins",
        sha256: "0fc29c065757ee77dde8ff685d4f270d1679bf1037ec10cc013ee34a3f494193",
    },
    Case {
        fixture: "fixtures/case3",
        component: "body_tube",
        sha256: "1c61686987cb31658838868e37737b9ae8f36462df1601aa54753317b4f48975",
    },
];

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Exports `case.component` to `out/<id>.stl` in a temp copy of the fixture
/// and returns the sha256 of the file on disk.
fn export_sha(case: &Case) -> String {
    let t = TempProject::fixture(case.fixture);
    let rel = format!("out/{}.stl", case.component);
    let o = Command::cargo_bin("rocketwright")
        .unwrap()
        .env("RW_CLOCK", "2026-10-16T12:00:00Z")
        .env_remove("RW_TEST_HOOKS")
        .env("RW_MOTOR_CACHE", "")
        .arg("--project")
        .arg(t.path())
        .current_dir(t.path())
        .args(["export", "stl", &rel, "--component", case.component])
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "export of {} from {} failed: {}",
        case.component,
        case.fixture,
        String::from_utf8_lossy(&o.stderr)
    );
    let bytes = std::fs::read(t.path().join(&rel)).unwrap();
    let sha = sha256_hex(&bytes);
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(
        v["sha256"], sha,
        "the reported sha256 is the file's ({})",
        case.component
    );
    sha
}

/// R3.1, R4.7: the same model exports to the same bytes on every host.
#[test]
fn stl_bytes_match_committed_sha256() {
    let mut wrong = Vec::new();
    for case in CASES {
        let got = export_sha(case);
        if got != case.sha256 {
            wrong.push(format!(
                "{} {}: got {got}, committed {}",
                case.fixture, case.component, case.sha256
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "STL bytes differ from the committed goldens:\n{}",
        wrong.join("\n")
    );
}
