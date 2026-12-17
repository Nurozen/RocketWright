//! The same bytes on every target (R4.7): a fixed set of committed trees,
//! evaluated natively and on wasm32, hashed, and compared.
//!
//! - `tests/trees/<name>.json` is one case: a tree, its mesh options and
//!   the name its STL header carries (`support/case.rs`, [`Case`]).
//! - `tests/golden/trees.sha256` holds two SHA-256 lines per case, in
//!   `sha256sum` form: `<name>.mesh` is every bit of the evaluated f64 mesh
//!   and its measures, `<name>.stl` is the binary STL file.
//! - [`committed_trees_match_their_golden_hashes`] runs under a plain
//!   `cargo test` on every host. The goldens are one file for all of them, so
//!   macOS arm64 and Linux x86_64 passing it means they agree bit for bit.
//! - [`wasm_equals_native`] needs the wasm32 module, so `make
//!   solid-wasm-test` runs it: that target builds `examples/wasm_eval.rs`
//!   for `wasm32-unknown-unknown`, then sets `RW_SOLID_WASM` to the module
//!   and `RW_SOLID_WASM_REQUIRED=1`. The test runs the module under Node
//!   (`scripts/solid-wasm-run.mjs`) and requires each hash to equal the
//!   native one. Without `RW_SOLID_WASM` it prints that it was skipped; with
//!   `RW_SOLID_WASM_REQUIRED=1` a missing module fails it instead. The test
//!   never runs cargo itself.
//!
//! To add a tree: write `tests/trees/<name>.json` (`serde_json` of a
//! [`Case`] whose `name` is the file's stem), record its hashes with
//! `RW_BLESS=1 cargo test -p rw-solid --test wasm_native`, then run `make
//! solid-wasm-test`. A golden that changes without a new tree means exported
//! files changed their bytes: say why in the commit.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

#[path = "support/case.rs"]
mod case;
#[path = "support/sha256.rs"]
mod sha256;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use case::{Case, HEAD_LEN, STATUS_OK};
use rw_solid::mesh::evaluate;
use rw_solid::tree::{Contour2, IDENTITY, Node, Op, Seg2};

/// Hashes by `<name>.mesh` and `<name>.stl`.
type Hashes = BTreeMap<String, String>;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn trees_dir() -> PathBuf {
    crate_dir().join("tests/trees")
}

fn golden_path() -> PathBuf {
    crate_dir().join("tests/golden/trees.sha256")
}

fn runner_script() -> PathBuf {
    crate_dir().join("../../scripts/solid-wasm-run.mjs")
}

fn env_is_one(name: &str) -> bool {
    std::env::var(name).ok().as_deref() == Some("1")
}

/// A line on stderr that the test harness does not capture, so a skipped
/// comparison shows in a plain `cargo test` and not only with `--nocapture`.
fn say(line: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Every committed case as `(name, JSON text)`, sorted by name.
fn committed() -> Vec<(String, Vec<u8>)> {
    let dir = trees_dir();
    let mut cases = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let name = path.file_stem().unwrap().to_str().unwrap().to_string();
            let text = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            cases.push((name, text));
        }
    }
    cases.sort();
    assert!(
        cases.len() >= 5,
        "only {} trees in {}: wrong directory?",
        cases.len(),
        dir.display()
    );
    cases
}

/// The parsed cases. A case is named for its file, so a hash line names both.
fn parsed() -> Vec<Case> {
    committed()
        .iter()
        .map(|(name, text)| {
            let case: Case = serde_json::from_slice(text)
                .unwrap_or_else(|e| panic!("tests/trees/{name}.json: {e}"));
            assert_eq!(&case.name, name, "tests/trees/{name}.json has another name");
            case
        })
        .collect()
}

/// The two payloads of a result of [`case::run`]: the mesh bytes and the STL
/// file. A case that failed to evaluate panics with its error.
fn payloads<'a>(name: &str, out: &'a [u8]) -> (&'a [u8], &'a [u8]) {
    let word = |at: usize| u32::from_le_bytes(out[at..at + 4].try_into().unwrap());
    let (first, second) = (word(4) as usize, word(8) as usize);
    assert_eq!(out.len(), HEAD_LEN + first + second, "{name}: bad framing");
    let (a, b) = out[HEAD_LEN..].split_at(first);
    assert_eq!(
        word(0),
        STATUS_OK,
        "{name} did not evaluate: {}",
        String::from_utf8_lossy(a)
    );
    assert!(!a.is_empty() && !b.is_empty(), "{name}: an empty payload");
    (a, b)
}

fn native_hashes() -> Hashes {
    let mut hashes = Hashes::new();
    for (name, text) in committed() {
        let out = case::run(&text);
        let (mesh, stl) = payloads(&name, &out);
        hashes.insert(format!("{name}.mesh"), sha256::hex(mesh));
        hashes.insert(format!("{name}.stl"), sha256::hex(stl));
    }
    hashes
}

/// Hashes as `sha256sum` writes them: `<hex>  <name>`, sorted by name.
fn hash_lines(hashes: &Hashes) -> String {
    hashes
        .iter()
        .map(|(name, hash)| format!("{hash}  {name}\n"))
        .collect()
}

fn read_hash_lines(text: &str, from: &str) -> Hashes {
    let mut hashes = Hashes::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (hash, name) = line
            .split_once("  ")
            .unwrap_or_else(|| panic!("{from}: not a hash line: {line}"));
        assert!(
            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "{from}: not a SHA-256: {line}"
        );
        let fresh = hashes.insert(name.to_string(), hash.to_string()).is_none();
        assert!(fresh, "{from}: {name} is listed twice");
    }
    hashes
}

/// The names whose hashes differ, or that only one side has.
fn differing(a: &Hashes, b: &Hashes) -> Vec<String> {
    let mut names: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|name| a.get(*name) != b.get(*name))
        .cloned()
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Every node of a tree, the root first.
fn nodes(root: &Node) -> Vec<&Node> {
    let mut out = vec![root];
    let mut at = 0;
    while at < out.len() {
        match &out[at].op {
            Op::Transform { child, .. } => out.push(child),
            Op::Union(parts) | Op::Intersection(parts) => out.extend(parts),
            Op::Difference { base, cutters } => {
                out.push(base);
                out.extend(cutters);
            }
            Op::Revolve { .. } | Op::Extrude { .. } | Op::Loft { .. } | Op::Mesh { .. } => {}
        }
        at += 1;
    }
    out
}

/// True when the node is a cylinder under any transforms: a full circle
/// extruded, or a revolve.
fn is_cylinder(node: &Node) -> bool {
    match &node.op {
        Op::Transform { child, .. } => is_cylinder(child),
        Op::Extrude { region, .. } => {
            matches!(region.outer, Contour2::Circle { .. }) && region.holes.is_empty()
        }
        Op::Revolve { .. } => true,
        _ => false,
    }
}

#[test]
fn committed_trees_cover_the_required_shapes() {
    let cases = parsed();
    let has = |test: &dyn Fn(&Case, &Node) -> bool| {
        cases
            .iter()
            .any(|c| nodes(&c.tree).into_iter().any(|n| test(c, n)))
    };

    assert!(
        has(&|_, n| matches!(&n.op, Op::Extrude { region, .. } if !region.holes.is_empty())),
        "no tree extrudes a region with a hole"
    );
    assert!(
        has(&|_, n| match &n.op {
            Op::Revolve {
                profile: Contour2::Path { segs, .. },
            } => {
                segs.iter().any(|s| matches!(s, Seg2::Line { .. }))
                    && segs.iter().any(|s| matches!(s, Seg2::Arc { .. }))
            }
            _ => false,
        }),
        "no tree revolves a profile of lines and an arc"
    );
    assert!(
        has(
            &|_, n| matches!(&n.op, Op::Difference { cutters, .. } if cutters.iter().any(is_cylinder))
        ),
        "no tree cuts with a cylinder"
    );
    assert!(
        has(&|_, n| matches!(&n.op, Op::Transform { m, .. } if *m != IDENTITY)),
        "no tree moves a solid"
    );
    assert!(
        has(&|_, n| match &n.op {
            Op::Loft { sections } => sections.iter().all(|s| match &s.contour {
                Contour2::Path { segs, .. } => {
                    segs.iter().any(|s| matches!(s, Seg2::Line { .. }))
                        && segs.iter().any(|s| matches!(s, Seg2::Sampled { .. }))
                }
                Contour2::Circle { .. } => false,
            }),
            _ => false,
        }),
        "no tree lofts sections of a line and sampled curves"
    );
    // Two solids overlap when their union holds less than the two apart.
    assert!(
        has(&|c, n| match &n.op {
            Op::Union(parts) if parts.len() >= 2 => {
                let volume = |node: &Node| evaluate(node, &c.options).unwrap().volume;
                let apart: f64 = parts.iter().map(volume).sum();
                volume(n) < apart - 1.0
            }
            _ => false,
        }),
        "no tree unions two overlapping solids"
    );
}

#[test]
fn committed_trees_match_their_golden_hashes() {
    let native = native_hashes();
    let path = golden_path();
    if env_is_one("RW_BLESS") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, hash_lines(&native)).unwrap();
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "missing {}; run with RW_BLESS=1 to write it",
            path.display()
        )
    });
    let golden = read_hash_lines(&text, "tests/golden/trees.sha256");
    let off = differing(&native, &golden);
    assert!(
        off.is_empty(),
        "this build does not give the golden bytes for {off:?}.\n\
         On another host or toolchain that is a determinism bug (R4.7). After a change to the \
         solid layer that is meant to change exported bytes, or after adding a tree, run with \
         RW_BLESS=1 and commit tests/golden/trees.sha256."
    );
    assert_eq!(
        text,
        hash_lines(&golden),
        "the golden file is not sorted by name"
    );
}

#[test]
fn committed_trees_evaluate_the_same_twice() {
    // Once in order and once in reverse: what the kernel did before a tree
    // does not reach its bytes.
    let cases = committed();
    let first: Vec<Vec<u8>> = cases.iter().map(|(_, text)| case::run(text)).collect();
    for ((name, text), before) in cases.iter().zip(&first).rev() {
        assert!(
            case::run(text) == *before,
            "{name} gave other bytes the second time"
        );
    }
}

#[test]
fn wasm_equals_native() {
    let required = env_is_one("RW_SOLID_WASM_REQUIRED");
    let module = std::env::var_os("RW_SOLID_WASM")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let missing = match &module {
        None => Some("RW_SOLID_WASM is not set".to_string()),
        Some(path) if !path.is_file() => Some(format!(
            "RW_SOLID_WASM names {}, which is not a file",
            path.display()
        )),
        Some(_) => None,
    };
    if let Some(why) = missing {
        assert!(
            !required,
            "RW_SOLID_WASM_REQUIRED=1 but {why}; run `make solid-wasm-test`"
        );
        say(&format!(
            "wasm_equals_native: SKIPPED ({why}); `make solid-wasm-test` runs it"
        ));
        return;
    }
    let module = module.unwrap();

    let run = Command::new("node")
        .arg(runner_script())
        .arg(&module)
        .arg(trees_dir())
        .env_remove("ELECTRON_RUN_AS_NODE")
        .output()
        .unwrap_or_else(|e| panic!("could not run node: {e}"));
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "scripts/solid-wasm-run.mjs failed ({})\n{stderr}",
        run.status
    );
    let wasm = read_hash_lines(
        &String::from_utf8_lossy(&run.stdout),
        "scripts/solid-wasm-run.mjs",
    );

    let native = native_hashes();
    let trees = committed().len();
    assert_eq!(native.len(), 2 * trees);
    assert_eq!(
        wasm.len(),
        native.len(),
        "the wasm32 run hashed {} outputs and the native run {}",
        wasm.len(),
        native.len()
    );
    let off = differing(&native, &wasm);
    assert!(
        off.is_empty(),
        "wasm32 and native bytes differ for {off:?} (R4.7)\n{stderr}"
    );
    say(&format!(
        "wasm_equals_native: {trees} trees compared, {} hashes identical (mesh and STL of each)\n{}",
        native.len(),
        stderr.trim_end()
    ));
}
