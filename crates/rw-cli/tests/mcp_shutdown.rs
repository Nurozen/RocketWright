//! `cargo test -p rw-cli --test mcp_shutdown`: closing the sidecar's stdin
//! while a part export is still building ends the process at once and
//! cleanly. A STEP build (with `--features step`) runs in the kernel's C++
//! code on a worker thread; a normal exit would destroy that library's
//! statics under it and crash.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

/// The kit with a freeform fin set of many points on the body: a build
/// that takes a while.
fn slow_kit() -> TempProject {
    let p = TempProject::fixture("fixtures/printable-kit");
    let n = 800;
    let mut points = vec!["[\"0 mm\", \"0 mm\"]".to_string()];
    for k in 1..n {
        let t = f64::from(k) / f64::from(n);
        let arc = (std::f64::consts::PI * t).sin();
        let (x, y) = (100.0 * t + 20.0 * arc, 40.0 * arc);
        points.push(format!("[\"{x:.4} mm\", \"{y:.4} mm\"]"));
    }
    points.push("[\"100 mm\", \"0 mm\"]".to_string());
    let model = p.path().join("rocket.rw.toml");
    let mut text = std::fs::read_to_string(&model).unwrap();
    text.push_str(&format!(
        "\n[c.ff]\ntype = \"freeform_fin_set\"\nname = \"Slow fins\"\nattach = {{ to = \"body.fore\", at = \"root_le\", offset = \"20 mm\", spin = \"30 deg\" }}\ncount = 3\nthickness = \"3 mm\"\npoints = [{}]\n",
        points.join(", ")
    ));
    std::fs::write(&model, text).unwrap();
    p
}

#[test]
fn closing_stdin_during_a_part_build_exits_at_once_and_cleanly() {
    let p = slow_kit();
    let format = if cfg!(feature = "step") {
        "step"
    } else {
        "stl"
    };
    for wait in [500, 2000] {
        let mut s = Sidecar::started(p.path());
        s.rpc.send(&json!({"jsonrpc": "2.0", "id": 99, "method": "tools/call", "params": {
            "name": "export_file",
            "arguments": {"format": format, "components": ["body", "ff"], "merge": true, "dry_run": true},
        }}));
        std::thread::sleep(Duration::from_millis(wait));
        let t0 = Instant::now();
        let status = s.stop();
        let took = t0.elapsed();
        assert!(
            status.success(),
            "{format}, closed after {wait} ms: {status:?}"
        );
        assert!(
            took < Duration::from_secs(5),
            "{format}: quitting waited {took:?}"
        );
    }
}
