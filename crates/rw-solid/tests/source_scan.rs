//! A scan of the source behind part export, for the two rules a compiler
//! cannot hold:
//!
//! 1. Only `src/mesh/kernel.rs` names the boolean kernel crate, so every
//!    kernel pitfall has one owner.
//! 2. Exported bytes must be identical on macOS arm64 and Linux x86_64
//!    (`tests/tree_hashes.rs`), so nothing between a typed contour and a
//!    mesh may call the platform's `sin`, `cos`, `powf` and the like (their
//!    last bits differ by host). That code is all of `rw-solid` and the `rw-geom` modules listed
//!    in [`GEOM_MODULES`]; it takes its transcendental math from
//!    `rw_geom::det`. The scan also stops that code from reaching any other
//!    `rw-geom` module, where platform math is allowed and kept (display and
//!    mass paths), except to name a plain type.
//!
//! The scan reads text, not syntax: it drops `//` comments and everything
//! from a file's trailing `#[cfg(test)] mod`, then looks for calls and
//! paths. Tests may use platform math; they compare within a tolerance.
//!
//! A step that adds an `rw-geom` module to the export path adds it to
//! [`GEOM_MODULES`], which puts the new file under the same rule.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

#[path = "support/fixtures.rs"]
mod fixtures;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fixtures::crate_dir;

/// The `rw-geom` modules part export may reach: typed segments, the
/// deterministic math wrapper, the typed contours of components, and what
/// those are built from (the samplers, the deterministic nose shapes, the
/// typed meridians of shaped bodies, and the typed sections and span
/// stations of shaped fins).
const GEOM_MODULES: &[&str] = &[
    "segments",
    "det",
    "contours",
    "sample",
    "nose_det",
    "meridian",
    "section_typed",
];

/// The one file that may name the kernel crate, relative to this crate.
const KERNEL_FILE: &str = "src/mesh/kernel.rs";

/// `f64` methods whose results depend on the platform's math library (or,
/// for `powi`, on the compiler's expansion). `sqrt`, `abs`, `floor`, `ceil`
/// and `round` are exact under IEEE 754 and are not here.
const PLATFORM_MATH: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sin_cos", "sinh", "cosh", "tanh",
    "asinh", "acosh", "atanh", "exp", "exp2", "exp_m1", "ln", "ln_1p", "log", "log2", "log10",
    "powf", "powi", "cbrt", "hypot",
];

/// The kernel crate's name as source code spells it, put together here so
/// that this file does not itself contain it.
fn kernel_name() -> String {
    ["manifold", "rust"].join("_")
}

fn geom_src() -> PathBuf {
    crate_dir().join("../rw-geom/src")
}

/// Every `.rs` file under `dir`, sorted. A missing directory has none.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(rust_files(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out.sort();
    out
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The code a shipped build runs: `text` without `//` comments and without
/// the trailing test module. A `#[cfg(test)]` on anything but a `mod` is an
/// error, since the scan would then skip code it should read.
fn shipped_code(text: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.trim() == "#[cfg(test)]" {
            let next = lines.find(|l| !l.trim().is_empty()).unwrap_or("");
            if !next.trim_start().starts_with("mod ") {
                return Err(format!(
                    "`#[cfg(test)]` is followed by `{}`, not by the trailing test module",
                    next.trim()
                ));
            }
            break;
        }
        let code = line.find("//").map_or(line, |at| &line[..at]);
        out.push_str(code);
        out.push('\n');
    }
    Ok(out)
}

/// Calls of platform math in `code`: `x.sin()` and `f64::sin` forms.
fn platform_math_calls(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for name in PLATFORM_MATH {
        let method = format!(".{name}(");
        let mut from = 0;
        while let Some(at) = code[from..].find(&method) {
            let at = from + at;
            // `0..sin(x)` is a range, not a method call.
            if !code[..at].ends_with('.') {
                found.push(format!(".{name}()"));
            }
            from = at + method.len();
        }
        for float in ["f64", "f32"] {
            let path = format!("{float}::{name}");
            let mut from = 0;
            while let Some(at) = code[from..].find(&path) {
                let end = from + at + path.len();
                if !code[end..].starts_with(is_ident) {
                    found.push(path.clone());
                }
                from = end;
            }
        }
    }
    found
}

/// Every path in `code` that starts at `root` (`rw_geom`, `crate`), as its
/// segments after the root. A `use` group gives one path per leaf, a glob
/// ends in `*`.
fn paths_from(code: &str, root: &str) -> Vec<Vec<String>> {
    let chars: Vec<char> = code.chars().collect();
    let root_chars: Vec<char> = root.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + root_chars.len() <= chars.len() {
        let starts = chars[i..i + root_chars.len()] == root_chars[..]
            && (i == 0 || !(is_ident(chars[i - 1])));
        if starts {
            let mut at = i + root_chars.len();
            if separator(&chars, &mut at) {
                tree(&chars, &mut at, &[], &mut out);
                i = at;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn skip_space(chars: &[char], at: &mut usize) {
    while chars.get(*at).is_some_and(|c| c.is_whitespace()) {
        *at += 1;
    }
}

/// Consumes `::` (with any space before it); false when it is not there.
fn separator(chars: &[char], at: &mut usize) -> bool {
    let mut look = *at;
    skip_space(chars, &mut look);
    if chars.get(look) == Some(&':') && chars.get(look + 1) == Some(&':') {
        *at = look + 2;
        true
    } else {
        false
    }
}

/// Reads what follows a `::`: a name, a `{ .. }` group or a glob.
fn tree(chars: &[char], at: &mut usize, prefix: &[String], out: &mut Vec<Vec<String>>) {
    skip_space(chars, at);
    match chars.get(*at) {
        Some('{') => {
            *at += 1;
            loop {
                skip_space(chars, at);
                match chars.get(*at) {
                    Some('}') => {
                        *at += 1;
                        break;
                    }
                    Some(',') => *at += 1,
                    Some(_) => {
                        let before = *at;
                        tree(chars, at, prefix, out);
                        // ` as alias` and anything else up to the next item.
                        while chars.get(*at).is_some_and(|c| *c != ',' && *c != '}') {
                            *at += 1;
                        }
                        if *at == before {
                            *at += 1;
                        }
                    }
                    None => break,
                }
            }
        }
        Some('*') => {
            *at += 1;
            let mut path = prefix.to_vec();
            path.push("*".into());
            out.push(path);
        }
        _ => {
            let start = *at;
            while chars.get(*at).is_some_and(|c| is_ident(*c)) {
                *at += 1;
            }
            let mut path = prefix.to_vec();
            if *at > start {
                path.push(chars[start..*at].iter().collect());
            }
            if *at > start && separator(chars, at) {
                tree(chars, at, &path, out);
            } else {
                out.push(path);
            }
        }
    }
}

/// Names `rw-geom`'s `lib.rs` re-exports at its root, each with the module
/// it comes from: `pub use contours::{fin_outline, ..}`.
fn root_reexports(lib_rs: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let code = shipped_code(lib_rs).unwrap();
    let mut from = 0;
    while let Some(at) = code[from..].find("pub use ") {
        let start = from + at + "pub use ".len();
        let end = code[start..].find(';').map_or(code.len(), |e| start + e);
        let chars: Vec<char> = code[start..end].chars().collect();
        let mut paths = Vec::new();
        tree(&chars, &mut 0, &[], &mut paths);
        for path in paths {
            if let [module, .., leaf] = &path[..] {
                map.insert(leaf.clone(), module.clone());
            }
        }
        from = end;
    }
    map
}

fn is_type_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}

/// Why `path` (segments after the crate root) reaches `rw-geom` code the
/// export path may not use, or `None` when it is allowed: anything in a
/// listed module, a root name re-exported from one, or a plain type (or one
/// of its variants or constants) from anywhere.
fn forbidden(path: &[String], reexports: &BTreeMap<String, String>) -> Option<String> {
    let shown = path.join("::");
    let Some(first) = path.first() else {
        return Some("a bare path to the crate root".into());
    };
    if GEOM_MODULES.contains(&first.as_str()) {
        return None;
    }
    if path.len() == 1 {
        if is_type_name(first) {
            return None;
        }
        return match reexports.get(first) {
            Some(module) if GEOM_MODULES.contains(&module.as_str()) => None,
            Some(module) => Some(format!(
                "`{shown}` comes from the unlisted module `{module}`"
            )),
            None if first == "*" => Some("a glob import of the crate root".into()),
            None => Some(format!("`{shown}` is not in a listed module")),
        };
    }
    if is_type_name(first) {
        // A root type and something of its own.
        return None;
    }
    let leaf = &path[path.len() - 1];
    if is_type_name(leaf) {
        None
    } else {
        Some(format!(
            "`{shown}` reaches the unlisted module `{first}` for more than a plain type"
        ))
    }
}

/// The files whose code runs between a typed contour and exported bytes,
/// each with the path roots that mean "`rw-geom`" inside it.
fn export_path_files() -> Vec<(PathBuf, &'static [&'static str])> {
    let mut files: Vec<(PathBuf, &'static [&'static str])> = rust_files(&crate_dir().join("src"))
        .into_iter()
        .map(|f| (f, &["rw_geom"][..]))
        .collect();
    for module in GEOM_MODULES {
        files.push((
            geom_src().join(format!("{module}.rs")),
            &["crate", "super"][..],
        ));
    }
    files
}

fn shown(path: &Path) -> String {
    let root = crate_dir().join("../..");
    let (path, root) = (
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf()),
        root.canonicalize().unwrap_or(root),
    );
    path.strip_prefix(&root)
        .unwrap_or(&path)
        .display()
        .to_string()
}

#[test]
fn only_the_kernel_adapter_names_the_kernel() {
    let name = kernel_name();
    let adapter = crate_dir().join(KERNEL_FILE);
    assert!(
        read(&adapter).contains(&name),
        "{KERNEL_FILE} no longer names the kernel: has the adapter moved?"
    );
    let mut offenders = Vec::new();
    let mut scanned = 0;
    for dir in ["src", "tests", "examples", "benches"] {
        for file in rust_files(&crate_dir().join(dir)) {
            scanned += 1;
            if file != adapter && read(&file).contains(&name) {
                offenders.push(shown(&file));
            }
        }
    }
    assert!(scanned > 20, "only {scanned} files found: wrong directory?");
    assert!(
        offenders.is_empty(),
        "only {KERNEL_FILE} may name `{name}`; also found in {offenders:?}"
    );
}

#[test]
fn export_path_calls_no_platform_transcendentals() {
    let mut offenders = Vec::new();
    for (file, _) in export_path_files() {
        let code = shipped_code(&read(&file)).unwrap_or_else(|e| panic!("{}: {e}", shown(&file)));
        for call in platform_math_calls(&code) {
            offenders.push(format!("{}: {call}", shown(&file)));
        }
    }
    assert!(
        offenders.is_empty(),
        "platform math on the export path (use rw_geom::det): {offenders:#?}"
    );
}

#[test]
fn export_path_reaches_only_listed_geometry_modules() {
    let reexports = root_reexports(&read(&geom_src().join("lib.rs")));
    // The scan knows the re-exports it is about to rely on.
    assert_eq!(
        reexports.get("explode_dirs").map(String::as_str),
        Some("frames")
    );
    let mut offenders = Vec::new();
    let mut seen = 0;
    for (file, roots) in export_path_files() {
        let text = read(&file);
        assert!(
            !text.contains("rw_geom as ") && !text.contains("crate as "),
            "{}: a renamed crate would hide its paths from this scan",
            shown(&file)
        );
        let code = shipped_code(&text).unwrap_or_else(|e| panic!("{}: {e}", shown(&file)));
        for root in roots {
            for path in paths_from(&code, root) {
                seen += 1;
                // Inside rw-solid, `crate::` is rw-solid itself; only the
                // rw-geom files are scanned with that root.
                if let Some(why) = forbidden(&path, &reexports) {
                    offenders.push(format!("{}: {why}", shown(&file)));
                }
            }
        }
    }
    assert!(
        seen >= 5,
        "only {seen} rw-geom paths found: is the scan reading anything?"
    );
    assert!(
        offenders.is_empty(),
        "the export path may reach only rw-geom's {GEOM_MODULES:?} and plain types: {offenders:#?}"
    );
}

#[test]
fn listed_geometry_modules_exist() {
    let lib = read(&geom_src().join("lib.rs"));
    for module in GEOM_MODULES {
        assert!(
            geom_src().join(format!("{module}.rs")).is_file(),
            "rw-geom has no {module}.rs"
        );
        assert!(
            lib.contains(&format!("pub mod {module};")),
            "rw-geom does not declare `pub mod {module};`"
        );
    }
}

// The scanner itself, on planted text: a scan that finds nothing must be
// one that could have found something.

#[test]
fn scan_finds_planted_platform_math() {
    let code = "fn f(x: f64) -> f64 {\n    let a = x.sin() + x\n        .powf(2.0);\n    \
                let b = v.iter().map(|v| f64::acos(*v)).sum::<f64>();\n    a + b + x.powi(2)\n}\n";
    let found = platform_math_calls(code);
    for want in [".sin()", ".powf()", "f64::acos", ".powi()"] {
        assert!(found.contains(&want.to_string()), "{want} not in {found:?}");
    }
    assert_eq!(found.len(), 4);
    // What is allowed: the deterministic wrapper, exact operations, ranges,
    // and names that only start like a math call.
    let clean = "let (s, c) = det::sin_cos(a); let r = det::sqrt(x).abs().sqrt();\n\
                 let d = rw_geom::det::hypot(x, y); for i in 0..cos(n) {}\n\
                 let t = x.sinuous(); let u = f64::consts::PI; let w = f64::sinister;\n\
                 let m = libm::pow(x, y).mul_add(a, b).round();\n";
    assert_eq!(platform_math_calls(clean), Vec::<String>::new());
}

#[test]
fn scan_skips_comments_and_the_trailing_test_module() {
    let text = "/// Uses `x.sin()` in prose only.\nfn f() {} // x.cos()\n\n#[cfg(test)]\nmod tests {\n    \
                fn t() { 1.0_f64.sin(); }\n}\n";
    let code = shipped_code(text).unwrap();
    assert!(code.contains("fn f() {}"));
    assert_eq!(platform_math_calls(&code), Vec::<String>::new());
    // A test-only item that is not the trailing module would hide code.
    let odd = "#[cfg(test)]\nfn helper() {}\nfn shipped(x: f64) -> f64 { x.sin() }\n";
    assert!(shipped_code(odd).is_err());
}

#[test]
fn scan_reads_paths_groups_and_globs() {
    let code = "use rw_geom::det;\nuse rw_geom::segments::{Contour2, Seg2 as S, circle_segments};\n\
                use rw_geom::{FinGeometry, profile::{self, tube_profile}, nose::*};\n\
                fn f() { let x = rw_geom::mesh::meridian_polygon(a, b); my_rw_geom::other(); }\n\
                fn g() -> rw_geom::types::ComponentGeometry { rw_geom :: fin_outline(s, t) }\n";
    let paths: Vec<String> = paths_from(code, "rw_geom")
        .iter()
        .map(|p| p.join("::"))
        .collect();
    assert_eq!(
        paths,
        [
            "det",
            "segments::Contour2",
            "segments::Seg2",
            "segments::circle_segments",
            "FinGeometry",
            "profile::self",
            "profile::tube_profile",
            "nose::*",
            "mesh::meridian_polygon",
            "types::ComponentGeometry",
            "fin_outline",
        ]
    );
}

#[test]
fn scan_tells_listed_modules_and_plain_types_from_the_rest() {
    let reexports = root_reexports(
        "pub mod contours;\npub use contours::{component_contours, fin_outline};\n\
         pub use frames::explode_dirs;\npub use types::*;\n",
    );
    assert_eq!(reexports["fin_outline"], "contours");
    assert_eq!(reexports["explode_dirs"], "frames");
    let verdict = |path: &str| {
        let path: Vec<String> = path.split("::").map(str::to_string).collect();
        forbidden(&path, &reexports).is_none()
    };
    for allowed in [
        "det",
        "det::sin_cos",
        "segments::circle_segments",
        "contours::component_contours",
        "contours::*",
        "fin_outline",
        "FinGeometry",
        "ComponentGeometry::default",
        "types::ComponentGeometry",
        "profile::ProfilePoint",
        "nose::NoseShape::Ogive",
        "segments::MAX_CIRCLE_SEGMENTS",
    ] {
        assert!(verdict(allowed), "{allowed} should be allowed");
    }
    for refused in [
        "profile::tube_profile",
        "profile::self",
        "profile",
        "nose::*",
        "*",
        "mesh::meridian_polygon",
        "explode_dirs",
        "geometry",
        "profile::ProfilePoint::new",
        "frames::explode_dirs",
    ] {
        assert!(!verdict(refused), "{refused} should be refused");
    }
}
