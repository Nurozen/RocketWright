//! The committed trees evaluate to the same bytes on every host (R4.7):
//! each tree of `support/trees.rs` is evaluated, hashed, and held to a
//! golden hash.
//!
//! - A case is a tree, its mesh options and the name its STL header carries
//!   (`support/case.rs`, [`Case`]). Eight are JSON files under
//!   `tests/trees/`; five are fins the producer builds.
//! - `tests/golden/trees.sha256` holds two SHA-256 lines per case, in
//!   `sha256sum` form: `<name>.mesh` is every bit of the evaluated f64 mesh
//!   and its measures, `<name>.stl` is the binary STL file.
//! - [`committed_trees_match_their_golden_hashes`] runs under a plain
//!   `cargo test` on every host. The goldens are one file for all of them, so
//!   macOS arm64 and Linux x86_64 passing it means they agree bit for bit.
//!   For the five built fins it also means the producer still builds the
//!   tree that was recorded.
//!
//! To add a tree: write `tests/trees/<name>.json` (a [`Case`] whose `name`
//! is the file's stem) and list it in `support/trees.rs`, or build it there,
//! then record its hashes with `RW_BLESS=1 cargo test -p rw-solid --test
//! tree_hashes`. A golden that changes without a new tree means exported
//! files changed their bytes: say why in the commit.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

#[path = "support/case.rs"]
mod case;
#[path = "support/fin.rs"]
mod fin;
#[path = "support/fixtures.rs"]
mod fixtures;
#[path = "support/sha256.rs"]
mod sha256;
#[path = "support/trees.rs"]
mod trees;

use std::collections::BTreeMap;
use std::path::PathBuf;

use case::Case;
use fixtures::{blessing, crate_dir};
use rw_solid::mesh::evaluate;
use rw_solid::tree::{Contour2, IDENTITY, Node, Op, Seg2};

/// Hashes by `<name>.mesh` and `<name>.stl`.
type Hashes = BTreeMap<String, String>;

fn golden_path() -> PathBuf {
    crate_dir().join("tests/golden/trees.sha256")
}

/// Every case's two outputs, by name.
fn hashes() -> Hashes {
    let mut hashes = Hashes::new();
    for case in trees::cases() {
        let (mesh, stl) = case::outputs(&case);
        hashes.insert(format!("{}.mesh", case.name), sha256::hex(&mesh));
        hashes.insert(format!("{}.stl", case.name), sha256::hex(&stl));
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
    let cases = trees::cases();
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

/// Every file under `tests/trees/` is listed in `support/trees.rs`: a file
/// nobody lists would be pinned by nothing.
#[test]
fn every_tree_file_is_listed() {
    let mut on_disk: Vec<String> = std::fs::read_dir(crate_dir().join("tests/trees"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    on_disk.sort();
    assert_eq!(on_disk, trees::file_names());
}

#[test]
fn committed_trees_match_their_golden_hashes() {
    let now = hashes();
    let path = golden_path();
    if blessing() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, hash_lines(&now)).unwrap();
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "missing {}; run with RW_BLESS=1 to write it",
            path.display()
        )
    });
    let golden = read_hash_lines(&text, "tests/golden/trees.sha256");
    let off = differing(&now, &golden);
    assert!(
        off.is_empty(),
        "this build does not give the golden bytes for {off:?}.\n\
         On another host or toolchain that is a determinism bug (R4.7). After a change to the \
         solid layer or to the fin producer that is meant to change exported bytes, or after \
         adding a tree, run with RW_BLESS=1 and commit tests/golden/trees.sha256."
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
    let cases = trees::cases();
    let first: Vec<_> = cases.iter().map(case::outputs).collect();
    for (case, before) in cases.iter().zip(&first).rev() {
        assert!(
            case::outputs(case) == *before,
            "{} gave other bytes the second time",
            case.name
        );
    }
}
