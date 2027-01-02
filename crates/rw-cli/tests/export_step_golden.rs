//! Byte and volume goldens for STEP part export through the binary (A9,
//! R9.6). `cargo test -p rw-cli --features step --test export_step_golden
//! -- --nocapture` (needs `make occt`); `make check-step` runs it.
//!
//! Every exportable component of every fixture and template (the projects
//! `export_merges.rs` merges) and of the tank `export_step.rs` exports goes
//! to STEP. `tests/golden/export/step.txt` holds one line per value,
//! `<value>  <set>:<fixture>/<solid>.step`:
//!
//! - set `<os>-<arch>` (`macos-aarch64`): the file's sha256. The kernel's
//!   arithmetic goes through the platform's compiler and math library, so
//!   each platform has its own lines and compares only those. The file's
//!   header names the RocketWright version, so a version bump moves them all.
//! - set `volume`: the solid's volume in mm^3 as the kernel measured it, one
//!   set for every platform, held to [`VOLUME_REL`].
//!
//! The test prints this platform's lines whether it passes or not. On a
//! platform with no lines it fails: put the printed ones in the file, or run
//! it there with `RW_BLESS=1`. That also records an intended change; it
//! keeps other platforms' lines and every committed volume that still holds.
#![cfg(feature = "step")]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::{TempProject, blessing, export_json, repo_root, sha256_hex};

/// How far a volume may be from the committed one, relative: the product's
/// own round-trip limit (R9.6).
const VOLUME_REL: f64 = 1e-6;

/// The set name of the volume lines.
const VOLUME: &str = "volume";

/// Every project the STEP tests export from, relative to the repository.
fn projects() -> Vec<String> {
    let mut out = vec!["crates/rw-cli/tests/data/tank".to_string()];
    for root in ["fixtures", "templates"] {
        for e in std::fs::read_dir(repo_root().join(root)).unwrap() {
            let dir = e.unwrap().path();
            if dir.join("rocket.rw.toml").is_file() {
                let name = dir.file_name().unwrap().to_string_lossy().into_owned();
                out.push(format!("{root}/{name}"));
            }
        }
    }
    out.sort();
    out
}

/// The components of a project that export as a solid, in model order: not a
/// cut, of a kind with a solid, and with a volume (`export_parts.rs` holds
/// the refusal of one without). A custom part goes out by itself, through the
/// CAD worker.
fn exportable(root: &Path) -> Vec<String> {
    use rw_model::ComponentType as T;
    let session = rw_project::Session::open(root, rw_project::SessionOptions::read_only()).unwrap();
    rw_geom::build(session.model())
        .components
        .iter()
        .filter(|g| {
            !g.cut
                && g.volume > 0.0
                && !matches!(
                    g.kind,
                    T::Parachute | T::Streamer | T::ShockCord | T::MassComponent | T::Part
                )
        })
        .map(|g| g.id.clone())
        .collect()
}

/// The sha256 and the volume, mm^3, of every STEP file of one project, by
/// `<fixture>/<solid>.step`.
fn export(fixture: &str, out: &mut BTreeMap<String, (String, f64)>) {
    let t = TempProject::fixture(fixture);
    let ids = exportable(t.path());
    if ids.is_empty() {
        println!("{fixture}: no exportable component");
        return;
    }
    let mut args = vec!["step", "out/"];
    for id in &ids {
        args.extend(["--component", id]);
    }
    let v = export_json(t.path(), &args);
    let files = v["files"].as_array().unwrap();
    let solids = v["solids"].as_array().unwrap();
    assert_eq!(files.len(), solids.len(), "{fixture}: one solid per file");
    for id in &ids {
        assert!(
            solids.iter().any(|s| s["component_ids"][0] == id.as_str()),
            "{fixture}: no file for {id}"
        );
    }
    for (file, solid) in files.iter().zip(solids) {
        let name = solid["name"].as_str().unwrap();
        let path = file["path"].as_str().unwrap();
        assert_eq!(path, format!("out/{name}.step"), "{fixture}");
        let sha = sha256_hex(&std::fs::read(t.path().join(path)).unwrap());
        assert_eq!(file["sha256"], sha.as_str(), "{fixture} {name}");
        let volume = solid["volume_mm3"].as_f64().unwrap();
        assert!(volume > 0.0, "{fixture} {name}: {volume} mm^3");
        let key = format!("{fixture}/{name}.step");
        assert!(out.insert(key.clone(), (sha, volume)).is_none(), "{key}");
    }
}

fn path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/export/step.txt")
}

/// The committed lines: value by key, by set.
fn committed() -> BTreeMap<String, BTreeMap<String, String>> {
    let text = match std::fs::read_to_string(path()) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => panic!("{}: {e}", path().display()),
    };
    let mut sets: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (value, set, key) = line
            .split_once("  ")
            .and_then(|(value, rest)| rest.split_once(':').map(|(set, key)| (value, set, key)))
            .unwrap_or_else(|| panic!("bad line `{line}` in {}", path().display()));
        let old = sets
            .entry(set.to_string())
            .or_default()
            .insert(key.to_string(), value.to_string());
        assert!(
            old.is_none(),
            "{set}:{key} is twice in {}",
            path().display()
        );
    }
    sets
}

fn lines(set: &str, rows: &BTreeMap<String, String>) -> String {
    rows.iter()
        .map(|(key, value)| format!("{value}  {set}:{key}\n"))
        .collect()
}

fn same_volume(committed: &str, got: f64) -> bool {
    let want: f64 = committed
        .parse()
        .unwrap_or_else(|e| panic!("volume `{committed}`: {e}"));
    ((got - want) / want).abs() <= VOLUME_REL
}

#[test]
fn step_bytes_and_volumes_match_the_committed_table() {
    let mut exported = BTreeMap::new();
    println!();
    for fixture in projects() {
        export(&fixture, &mut exported);
    }
    assert!(!exported.is_empty());

    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let shas: BTreeMap<String, String> = exported
        .iter()
        .map(|(key, (sha, _))| (key.clone(), sha.clone()))
        .collect();
    let volumes: BTreeMap<String, String> = exported
        .iter()
        .map(|(key, (_, volume))| (key.clone(), volume.to_string()))
        .collect();
    println!("STEP goldens of {platform}, {} files:", exported.len());
    print!("{}{}", lines(&platform, &shas), lines(VOLUME, &volumes));

    let mut sets = committed();
    let mut wrong = Vec::new();
    let want_volumes = sets.remove(VOLUME).unwrap_or_default();
    for (key, (_, got)) in &exported {
        match want_volumes.get(key) {
            Some(want) if same_volume(want, *got) => {}
            Some(want) => wrong.push(format!(
                "changed {VOLUME}:{key}: committed {want}, got {got}"
            )),
            None => wrong.push(format!("new {VOLUME}:{key}: {got}")),
        }
    }
    let want_shas = sets.remove(&platform);
    match &want_shas {
        None => wrong.push(format!("no lines for {platform}")),
        Some(want_shas) => {
            for (key, got) in &shas {
                match want_shas.get(key) {
                    Some(want) if want == got => {}
                    Some(want) => wrong.push(format!(
                        "changed {platform}:{key}: committed {want}, got {got}"
                    )),
                    None => wrong.push(format!("new {platform}:{key}: {got}")),
                }
            }
        }
    }
    for (set, want) in [
        (VOLUME, &want_volumes),
        (platform.as_str(), &want_shas.unwrap_or_default()),
    ] {
        for key in want.keys().filter(|key| !exported.contains_key(*key)) {
            wrong.push(format!("gone {set}:{key}"));
        }
    }

    if blessing() {
        println!("recorded in {}:\n{}", path().display(), wrong.join("\n"));
        // A volume that still holds keeps its committed digits, so recording
        // a second platform does not rewrite the first one's.
        let volumes = exported
            .iter()
            .map(|(key, (_, got))| {
                let kept = want_volumes.get(key).filter(|want| same_volume(want, *got));
                (
                    key.clone(),
                    kept.cloned().unwrap_or_else(|| got.to_string()),
                )
            })
            .collect();
        sets.insert(platform, shas);
        sets.insert(VOLUME.to_string(), volumes);
        let text: String = sets.iter().map(|(set, rows)| lines(set, rows)).collect();
        std::fs::write(path(), text).unwrap();
        return;
    }
    assert!(
        wrong.is_empty(),
        "STEP exports differ from {} (the lines to commit are printed above; RW_BLESS=1 records them after a reviewed change):\n{}",
        path().display(),
        wrong.join("\n")
    );
}
