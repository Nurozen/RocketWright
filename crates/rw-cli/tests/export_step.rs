//! STEP part export through the binary (R9.1, R9.6, R9.7, R6.1):
//! `rw export step <path> --component <id> ...` in a build with the STEP
//! backend. `cargo test -p rw-cli --test export_step --features step`
//! (needs `make occt`); `make check-step` runs it.
//!
//! Each part is the exact solid of the tree the mesh backend checks: built,
//! checked against the plan's solid and shell counts, measured, written with
//! R9.1's header and read back. The volumes of the parts with a closed form
//! match it to 1e-6 relative, the faces per surface type are the bar's
//! (`bar/gold/step/metrics.json`), and two exports are byte-identical. Each
//! STEP error the session can give writes nothing.
//!
//! Without the feature only the last case runs: the build says it has no
//! STEP and the version does not name it.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use std::path::Path;
use std::process::Output;

use assert_cmd::Command;
use common::TempProject;
#[cfg(feature = "step")]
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

/// Every file under `dir` outside `.rw/`, relative, sorted.
#[cfg(feature = "step")]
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

#[cfg(feature = "step")]
fn stdout_json(o: &Output) -> Value {
    assert!(o.status.success(), "{}", stderr(o));
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {:?}", o.stdout))
}

/// The `error` object of a failed `--json` call.
#[cfg(feature = "step")]
fn json_error(o: &Output) -> Value {
    let v: Value = serde_json::from_slice(&o.stderr)
        .unwrap_or_else(|e| panic!("stderr is not JSON ({e}): {}", stderr(o)));
    v["error"].clone()
}

/// `{"plane": 14, "cylinder": 2}` as sorted pairs.
#[cfg(feature = "step")]
fn census(solid: &Value) -> Vec<(String, u64)> {
    solid["faces_by_surface"]
        .as_object()
        .unwrap_or_else(|| panic!("no faces_by_surface: {solid}"))
        .iter()
        .map(|(k, v)| (k.clone(), v.as_u64().unwrap()))
        .collect()
}

#[cfg(feature = "step")]
fn pairs(list: &[(&str, u64)]) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = list.iter().map(|(k, n)| (k.to_string(), *n)).collect();
    v.sort();
    v
}

/// The area of the strip `|y| <= h` between the circles `r` and `R` on one
/// side of the axis: `int (sqrt(R^2 - y^2) - sqrt(r^2 - y^2)) dy`.
#[cfg(feature = "step")]
fn strip(r: f64, big_r: f64, h: f64) -> f64 {
    let half = |c: f64, y: f64| 0.5 * (y * (c * c - y * y).sqrt() + c * c * (y / c).asin());
    2.0 * (half(big_r, h) - half(r, h))
}

#[cfg(feature = "step")]
fn close(got: f64, want: f64, rel: f64, what: &str) {
    assert!(
        ((got - want) / want).abs() <= rel,
        "{what}: {got} against {want} ({:.2e} relative, limit {rel:e})",
        ((got - want) / want).abs()
    );
}

/// Flags, stem, product, closed-form volume, faces per surface type, size.
#[cfg(feature = "step")]
type GoldCase = (
    &'static [&'static str],
    &'static str,
    &'static str,
    f64,
    &'static [(&'static str, u64)],
    [f64; 3],
);

/// The gold four of the bar (C2s): one solid each, the closed-form volume
/// to 1e-6, the gold's faces per surface type, R9.1's header and product,
/// no triangle count (R9.7), and the file on disk the one `--json` names.
#[cfg(feature = "step")]
#[test]
fn the_gold_four_match_their_closed_forms() {
    use std::f64::consts::PI;
    let t = TempProject::fixture(KIT);
    let version = env!("CARGO_PKG_VERSION");
    // Body: the 98/94 mm tube, 240 long, less three 60 x 3 mm tab slots
    // through the 2 mm wall.
    let body =
        PI * (49.0_f64.powi(2) - 47.0_f64.powi(2)) * 240.0 - 3.0 * 60.0 * strip(47.0, 49.0, 1.5);
    // Ring: 94/38 mm, 6 thick, less three 18 mm vent holes.
    let ring = PI * 6.0 * (47.0_f64.powi(2) - 19.0_f64.powi(2) - 3.0 * 9.0_f64.powi(2));
    let cases: [GoldCase; 4] = [
        (
            &["--component", "body"],
            "body",
            "Body tube (body)",
            body,
            &[("plane", 14), ("cylinder", 2)],
            [98.0, 98.0, 240.0],
        ),
        // The fin and its 60 x 4 mm tab, lying flat: a 5840 mm^2 outline, 3 thick.
        (
            &["--component", "fins"],
            "fins",
            "Fins (fins)",
            17_520.0,
            &[("plane", 10)],
            [100.0, 84.0, 3.0],
        ),
        (
            &["--component", "ring_fwd"],
            "ring_fwd",
            "Forward ring (ring_fwd)",
            ring,
            &[("plane", 2), ("cylinder", 5)],
            [94.0, 94.0, 6.0],
        ),
        // The body and its three fins fused (the bar's closed form,
        // bar/gold/step/metrics.json `fin-can-merged`).
        (
            &["--component", "body", "--component", "fins", "--merge"],
            "body-merged",
            "Body tube + Fins (body-merged)",
            196_247.169,
            &[("plane", 44), ("cylinder", 2)],
            [224.934554, 194.799038, 240.0],
        ),
    ];
    for (args, stem, product, volume, faces, size) in cases {
        let path = format!("out/{stem}.step");
        let mut call = vec!["export", "step", path.as_str()];
        call.extend_from_slice(args);
        call.push("--json");
        let v = stdout_json(&rw(t.path(), &call));
        assert_eq!(v["path"], path.as_str(), "{stem}");
        let solids = v["solids"].as_array().unwrap();
        assert_eq!(solids.len(), 1, "{stem}: one solid per STEP file");
        let s = &solids[0];
        assert_eq!(s["name"], stem);
        assert_eq!(s["parts"], 1, "{stem}");
        assert!(
            s.get("triangles").is_none(),
            "{stem}: R9.7, no triangles: {s}"
        );
        // 1e-6 here, and the bar's closed form is given to 1e-9 or so.
        close(s["volume_mm3"].as_f64().unwrap(), volume, 1e-6, stem);
        assert_eq!(census(s), pairs(faces), "{stem}");
        let total: u64 = faces.iter().map(|(_, n)| n).sum();
        assert_eq!(s["faces"], total, "{stem}");
        for (k, want) in size.iter().enumerate() {
            let got = s["size_mm"][k].as_f64().unwrap();
            assert!(
                (got - want).abs() <= 1e-4,
                "{stem}: size {k} is {got}, not {want}"
            );
            let span = s["max_mm"][k].as_f64().unwrap() - s["min_mm"][k].as_f64().unwrap();
            assert!((span - got).abs() <= 2e-6, "{stem}: box {k}");
        }
        assert!(
            s["min_mm"][2].as_f64().unwrap().abs() <= 1e-6,
            "{stem}: print placement rests on z = 0"
        );

        let bytes = std::fs::read(t.path().join(&path)).unwrap();
        assert_eq!(v["bytes"], bytes.len() as u64, "{stem}");
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with("ISO-10303-21;"), "{stem}");
        assert!(
            text.contains("AUTOMOTIVE_DESIGN { 1 0 10303 214"),
            "{stem}: AP214"
        );
        assert!(
            text.contains("SI_UNIT(.MILLI.,.METRE.)"),
            "{stem}: millimetres"
        );
        assert_eq!(text.matches("MANIFOLD_SOLID_BREP(").count(), 1, "{stem}");
        let header = format!(
            "FILE_NAME('{stem}.step','1970-01-01T00:00:00',(''),(''),'',\n  'RocketWright {version}','');"
        );
        assert!(text.contains(&header), "{stem}: header\n{}", &text[..400]);
        assert!(
            text.contains(&format!("PRODUCT('{product}',")),
            "{stem}: product"
        );

        // A plain export of the same part prints its faces, then, for one
        // of a set (the fins), how many of the set it holds (G4).
        let mut plain = vec!["export", "step", path.as_str()];
        plain.extend_from_slice(args);
        let o = rw(t.path(), &plain);
        assert!(o.status.success(), "{}", stderr(&o));
        let line = String::from_utf8_lossy(&o.stdout);
        assert!(
            line.contains(&format!(", {total} faces ("))
                || line.contains(&format!(", {total} faces, 1 of ")),
            "{stem}: {line}"
        );
    }
    assert_eq!(
        files(t.path())
            .into_iter()
            .filter(|f| f.starts_with("out/"))
            .collect::<Vec<_>>(),
        [
            "out/body-merged.step",
            "out/body.step",
            "out/fins.step",
            "out/ring_fwd.step"
        ]
    );
}

/// F13: two exports of the same part, in two processes and in two projects,
/// are byte-identical, and a dry run computes the same bytes.
#[cfg(feature = "step")]
#[test]
fn exports_are_byte_identical() {
    let a = TempProject::fixture(KIT);
    let b = TempProject::fixture(KIT);
    for id in ["ring_fwd", "nose"] {
        let path = format!("out/{id}.step");
        let args = ["export", "step", path.as_str(), "--component", id];
        for t in [&a, &b] {
            let o = rw(t.path(), &args);
            assert!(o.status.success(), "{id}: {}", stderr(&o));
        }
        let first = std::fs::read(a.path().join(&path)).unwrap();
        let second = std::fs::read(b.path().join(&path)).unwrap();
        assert!(first == second, "{id}: two exports differ");
        let dry = stdout_json(&rw(
            a.path(),
            &["export", "step", "--component", id, "--dry-run", "--json"],
        ));
        assert_eq!(dry["dry_run"], true);
        assert_eq!(dry["bytes"], first.len() as u64, "{id}");
        let again = std::fs::read(a.path().join(&path)).unwrap();
        assert!(again == first, "{id}: a dry run rewrote the file");
    }
}

/// R9.3 for the shaped kinds landed: a nose of revolved arcs, a conical
/// boattail, an airfoil fin lofted through B-spline sections. Each is one
/// sound solid whose volume is the mesh's within R3.4's bound (the STL of
/// the same part, which sums the mesh's triangles, stands in for it).
#[cfg(feature = "step")]
#[test]
fn shaped_parts_carry_exact_surfaces() {
    let t = TempProject::fixture(KIT);
    let cases: [(&str, &[&str]); 3] = [
        ("nose", &["plane", "cylinder", "revolution"]),
        ("boattail", &["plane", "cone"]),
        ("fins_airfoil", &["plane", "bspline"]),
    ];
    for (id, kinds) in cases {
        let step = stdout_json(&rw(
            t.path(),
            &["export", "step", "--component", id, "--dry-run", "--json"],
        ));
        let s = &step["solids"][0];
        let got: Vec<String> = census(s).into_iter().map(|(k, _)| k).collect();
        let mut want: Vec<String> = kinds.iter().map(|k| k.to_string()).collect();
        want.sort();
        assert_eq!(got, want, "{id}: surface types");
        assert!(s.get("triangles").is_none(), "{id}");
        let stl = stdout_json(&rw(
            t.path(),
            &["export", "stl", "--component", id, "--dry-run", "--json"],
        ));
        let exact = s["volume_mm3"].as_f64().unwrap();
        let mesh = stl["solids"][0]["volume_mm3"].as_f64().unwrap();
        // R3.4: within 2 x tolerance x area. The output has no area; twice
        // the bounding box's stands above it for these parts (each wall is
        // counted at most twice).
        let [x, y, z] = [0, 1, 2].map(|k| s["size_mm"][k].as_f64().unwrap());
        let bound = 2.0 * 0.01 * 2.0 * 2.0 * (x * y + y * z + z * x);
        assert!(
            (exact - mesh).abs() <= bound,
            "{id}: {exact} mm^3 exact against the mesh's {mesh} (bound {bound})"
        );
        // A STEP export also lists what this build writes.
        assert!(
            step["writable_formats"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f == "step"),
            "{id}: {}",
            step["writable_formats"]
        );
        let row = step["formats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["format"] == "step")
            .unwrap();
        assert_eq!(row["writable"], true, "{id}: {row}");
    }
}

/// Exports `ring_fwd` as STEP after `edit` of the kit's text, which must fail
/// with `code` and write nothing. Returns the JSON error.
#[cfg(feature = "step")]
fn ring_step_error(code: i32, edit: impl FnOnce(&str) -> String) -> Value {
    let t = TempProject::fixture(KIT);
    let src = t.path().join("rocket.rw.toml");
    let text = std::fs::read_to_string(&src).unwrap();
    let edited = edit(&text);
    assert_ne!(edited, text, "the kit's vents moved");
    std::fs::write(&src, edited).unwrap();
    let before = files(t.path());
    let o = rw(
        t.path(),
        &[
            "export",
            "step",
            "out/ring.step",
            "--component",
            "ring_fwd",
            "--json",
        ],
    );
    assert_eq!(o.status.code(), Some(code), "{}", stderr(&o));
    assert_eq!(files(t.path()), before, "nothing was written");
    json_error(&o)
}

/// R9.6, F14: two vent holes that touch each other leave an edge on four
/// faces. The exact solid fails its check, the error names the ring, and
/// nothing is written.
#[cfg(feature = "step")]
#[test]
fn touching_holes_fail_the_edge_check() {
    let e = ring_step_error(1, |text| {
        // 10 mm holes 28 mm and 38 mm out at the same angles touch 33 mm
        // out, in the middle of the 19 mm to 47 mm ring.
        let at = text.find("[c.vents]").unwrap();
        let end = at + text[at..].find("\n\n").unwrap();
        let hole = text[at..end].replace("od = \"18 mm\"", "od = \"10 mm\"");
        let inner = hole.replace("radial = \"33 mm\"", "radial = \"28 mm\"");
        let outer = hole
            .replace("[c.vents]", "[c.vents_outer]")
            .replace("radial = \"33 mm\"", "radial = \"38 mm\"");
        format!("{}{inner}\n\n{outer}{}", &text[..at], &text[end..])
    });
    assert_eq!(e["code"], "internal", "{e}");
    let message = e["message"].as_str().unwrap();
    assert!(message.contains("`ring_fwd`"), "{message}");
    assert!(message.contains("more than two faces"), "{message}");
    assert!(message.ends_with("nothing was written"), "{message}");
}

/// F5: a vent hole tangent to the ring's rim is refused before any solid is
/// built, in words that name the ring and the cut and say what to change.
#[cfg(feature = "step")]
#[test]
fn a_tangent_hole_is_refused_by_name() {
    // The 18 mm holes at 38 mm from the axis touch the 47 mm rim.
    let e = ring_step_error(2, |text| {
        text.replace("radial = \"33 mm\"", "radial = \"38 mm\"")
    });
    assert_eq!(e["code"], "invalid_input", "{e}");
    let message = e["message"].as_str().unwrap();
    assert!(
        message.starts_with(
            "`ring_fwd` cannot be exported: the cut `vents` only touches the outer surface"
        ),
        "{message}"
    );
    assert_eq!(
        e["hint"],
        "move or resize the cut so it stays clear of that surface or breaks through it"
    );
}

/// R7.2, R6.3: the session's other STEP errors, each with nothing written.
#[cfg(feature = "step")]
#[test]
fn step_request_errors_write_nothing() {
    let t = TempProject::fixture(KIT);
    let before = files(t.path());
    let cases: [(&[&str], i32, &str, &str); 3] = [
        // One file per solid: three fin instances cannot go to one path.
        (
            &[
                "export",
                "step",
                "out/fins.step",
                "--component",
                "fins",
                "--instances",
                "all",
            ],
            2,
            "invalid_input",
            "is one file, but this export writes 3",
        ),
        // STEP holds parts, never the whole rocket.
        (
            &["export", "step", "out/rocket.step"],
            2,
            "invalid_input",
            "needs `components`",
        ),
        (
            &[
                "export",
                "step",
                "out/x.step",
                "--component",
                "no_such_part",
            ],
            1,
            "not_found",
            "no component `no_such_part`",
        ),
    ];
    for (args, code, kind, text) in cases {
        let mut call = args.to_vec();
        call.push("--json");
        let o = rw(t.path(), &call);
        assert!(!o.status.success(), "{args:?}");
        let e = json_error(&o);
        assert_eq!(e["code"], kind, "{args:?}: {e}");
        assert!(
            e["message"].as_str().unwrap().contains(text),
            "{args:?}: {e}"
        );
        let plain = rw(t.path(), args);
        assert_eq!(
            plain.status.code(),
            Some(code),
            "{args:?}: {}",
            stderr(&plain)
        );
        assert!(plain.stdout.is_empty(), "{args:?}");
    }
    assert_eq!(files(t.path()), before, "nothing was written");
}

/// Deviations 33 and 37, R9.6: the solid and shell counts each file reads
/// back with. A sealed tank is one solid of two shells (its cavity); each
/// body of a nose whose shoulder does not touch its shell is a file of one
/// solid; the kit's `bulkhead`, `ring_fwd` and `ring_aft` merged, which do
/// not touch, are one file of three solids. None differs from its mesh's
/// volume past R3.4's bound (no `RW-W305`).
#[cfg(feature = "step")]
#[test]
fn shells_split_bodies_and_loose_merges_read_back_counted() {
    fn text(dir: &Path, path: &str) -> String {
        String::from_utf8(std::fs::read(dir.join(path)).unwrap()).unwrap()
    }
    fn codes(v: &Value) -> Vec<String> {
        v["diagnostics"]
            .as_array()
            .map(|d| {
                d.iter()
                    .map(|d| d["code"].as_str().unwrap().to_string())
                    .collect()
            })
            .unwrap_or_default()
    }
    // (project, flags, files, solids per file, shells per file, a code it must give)
    type Case = (
        &'static str,
        &'static [&'static str],
        &'static [&'static str],
        usize,
        usize,
        &'static str,
    );
    let cases: [Case; 3] = [
        (
            "crates/rw-cli/tests/data/tank",
            &["--component", "tank_hemi"],
            &["out/tank_hemi.step"],
            1,
            2,
            "RW-W304",
        ),
        (
            "fixtures/case3",
            &["--component", "nose_cone"],
            &["out/nose_cone-part1.step", "out/nose_cone-part2.step"],
            1,
            1,
            "RW-W302",
        ),
        (
            KIT,
            &[
                "--component",
                "bulkhead",
                "--component",
                "ring_fwd",
                "--component",
                "ring_aft",
                "--merge",
            ],
            &["out/bulkhead-merged.step"],
            3,
            3,
            "RW-W302",
        ),
    ];
    for (project, flags, want, solids, shells, code) in cases {
        let t = TempProject::fixture(project);
        let mut call = vec!["export", "step", "out/"];
        call.extend_from_slice(flags);
        call.push("--json");
        let v = stdout_json(&rw(t.path(), &call));
        let got: Vec<String> = files(t.path())
            .into_iter()
            .filter(|f| f.starts_with("out/"))
            .collect();
        assert_eq!(got, want, "{project} {flags:?}");
        let codes = codes(&v);
        assert!(codes.iter().any(|c| c == code), "{flags:?}: {codes:?}");
        assert!(
            !codes.iter().any(|c| c == "RW-W305"),
            "{flags:?}: {codes:?}"
        );
        for (k, path) in want.iter().enumerate() {
            let s = &v["solids"][k];
            assert_eq!(s["parts"], solids as u64, "{path}: {s}");
            let step = text(t.path(), path);
            // A solid with a cavity is a BREP_WITH_VOIDS, the one kind of
            // MANIFOLD_SOLID_BREP that holds more than one shell.
            let breps = step.matches("MANIFOLD_SOLID_BREP(").count()
                + step.matches("BREP_WITH_VOIDS(").count();
            assert_eq!(breps, solids, "{path}: solids");
            // Each shell is one `= CLOSED_SHELL(` record; a cavity's is
            // also named by an ORIENTED_CLOSED_SHELL, which is not counted.
            assert_eq!(
                step.matches("= CLOSED_SHELL(").count(),
                shells,
                "{path}: shells"
            );
        }
    }
}

/// R9.9: the version names `step` exactly when the backend is linked
/// (`make bin-step` installs a binary only then), and a build without it
/// answers R5.6's stable error.
#[test]
fn the_version_names_the_backend() {
    let t = TempProject::fixture(KIT);
    let o = rw(t.path(), &["--version"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let version = String::from_utf8_lossy(&o.stdout);
    assert_eq!(
        version.contains("step"),
        cfg!(feature = "step"),
        "{version}"
    );
    if !cfg!(feature = "step") {
        let o = rw(
            t.path(),
            &["export", "step", "out/fins.step", "--component", "fins"],
        );
        assert_eq!(o.status.code(), Some(2));
        assert!(
            stderr(&o).contains("this build cannot write STEP"),
            "{}",
            stderr(&o)
        );
    }
}
