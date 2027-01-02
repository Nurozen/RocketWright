//! Audit rules for the CAD worker: the second cargo workspace at `cad/`, which
//! the root workspace excludes, and the upstream CAD kernel only it may name.
//! The checks (all pass while `cad/` does not exist):
//! - **upstream**: no manifest or lock file outside `cad/` names a kernel crate;
//! - **licence**: every package `cad/` resolves has a licence that some choice
//!   satisfies without GPL, AGPL or LGPL;
//! - **banned**: no package in [`BANNED`] is resolved by `cad/`.

use super::{Check, Finding, cargo, finding};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

/// The only directory whose manifests may name an upstream kernel crate.
pub const CAD_DIR: &str = "cad/";
pub const CAD_MANIFEST: &str = "cad/Cargo.toml";

/// Upstream kernel crates, as [`name_matches`] patterns.
pub const UPSTREAM_CRATES: &[&str] = &[
    "solidcraft",
    "solidcraft-*",
    "solidcore*",
    "cad-geom",
    "cad-mesh",
    "cad-values",
    "cad-refusals",
];

/// The licence of RocketWright's own crates. They are exempt from the licence
/// rule under exactly this expression, so a copyleft crate copied into `cad/`
/// (where cargo makes it a workspace member) still fails unless it matches.
pub const OWN_LICENCE: &str = "AGPL-3.0-or-later";

const OCCT: &str = "the upstream kernel's OpenCascade backend (LGPL) stays off; OpenCascade is linked only through `rw-occt-sys`";
const NETWORK: &str = "network client; the CAD worker runs offline";
const CRYPTO: &str =
    "signing or cipher crate, which only the upstream `io` crate brings; do not use that crate";
const SCRIPT: &str = "script runtime; a part document never runs code";
const GPU_UI: &str = "GPU or UI toolkit; the CAD worker is headless";

/// Packages `cad/` may never resolve, as [`name_matches`] patterns, each with
/// the reason the finding prints.
pub const BANNED: &[(&str, &str)] = &[
    ("opencascade*", OCCT),
    ("occt*", OCCT),
    ("reqwest", NETWORK),
    ("hyper", NETWORK),
    ("ureq", NETWORK),
    ("curl", NETWORK),
    ("pgp", CRYPTO),
    ("ed25519-dalek", CRYPTO),
    ("x25519-dalek", CRYPTO),
    ("aes-gcm", CRYPTO),
    ("coset", CRYPTO),
    ("rquickjs*", SCRIPT),
    // Not `boa*`, which would also match names such as `board`.
    ("boa", SCRIPT),
    ("boa-*", SCRIPT),
    ("wgpu", GPU_UI),
    ("egui", GPU_UI),
    ("eframe", GPU_UI),
    ("winit", GPU_UI),
];

/// Matches a package name against a pattern: exact, or a prefix when the
/// pattern ends in `*`. `_` and `-` are the same, and case is ignored.
pub fn name_matches(name: &str, pattern: &str) -> bool {
    let name = name.to_ascii_lowercase().replace('_', "-");
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => name == pattern,
    }
}

fn is_upstream(name: &str) -> bool {
    UPSTREAM_CRATES.iter().any(|p| name_matches(name, p))
}

// ---- upstream names --------------------------------------------------------------

/// Names every package a manifest's dependency tables mention: normal, dev and
/// build, per target, `[workspace.dependencies]` and `[patch]`. A renamed
/// dependency gives both its key and its real name.
pub fn manifest_dependencies(manifest: &toml::Table) -> BTreeSet<String> {
    const TABLES: [&str; 5] = [
        "dependencies",
        "dev-dependencies",
        "dev_dependencies",
        "build-dependencies",
        "build_dependencies",
    ];
    let children = |key: &str| {
        manifest
            .get(key)
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(|t| t.values())
            .filter_map(toml::Value::as_table)
    };
    let workspace = manifest.get("workspace").and_then(toml::Value::as_table);
    let mut tables: Vec<&toml::Table> = Vec::new();
    for holder in std::iter::once(manifest)
        .chain(workspace)
        .chain(children("target"))
    {
        tables.extend(
            TABLES
                .iter()
                .filter_map(|t| holder.get(*t).and_then(toml::Value::as_table)),
        );
    }
    tables.extend(children("patch"));
    let mut names = BTreeSet::new();
    for (key, spec) in tables.into_iter().flatten() {
        names.insert(key.clone());
        if let Some(real) = spec.get("package").and_then(toml::Value::as_str) {
            names.insert(real.to_string());
        }
    }
    names
}

/// Names of the packages in a `Cargo.lock`.
fn locked_packages(lock: &toml::Table) -> BTreeSet<String> {
    lock.get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| p.get("name").and_then(toml::Value::as_str))
        .map(str::to_string)
        .collect()
}

/// `path:line` of the first line that names `name`, else `path`.
fn locate(path: &str, text: &str, name: &str) -> String {
    match text.lines().position(|l| l.contains(name)) {
        Some(i) => format!("{path}:{}", i + 1),
        None => path.to_string(),
    }
}

/// No `Cargo.toml` or `Cargo.lock` outside `cad/` may name an upstream kernel
/// crate. The lock file also catches a root crate that depends on a `cad/` one.
pub fn check_upstream_names(texts: &BTreeMap<String, String>) -> Vec<Finding> {
    let mut out = Vec::new();
    for (path, text) in texts {
        let file = path.rsplit('/').next().unwrap_or(path);
        let read: fn(&toml::Table) -> BTreeSet<String> = match file {
            "Cargo.toml" => manifest_dependencies,
            "Cargo.lock" => locked_packages,
            _ => continue,
        };
        if path.starts_with(CAD_DIR) {
            continue;
        }
        match text.parse::<toml::Table>() {
            Ok(doc) => out.extend(read(&doc).iter().filter(|n| is_upstream(n)).map(|n| {
                finding(
                    Check::Upstream,
                    locate(path, text, n),
                    format!(
                        "names the upstream CAD kernel crate `{n}`; only the workspace under `{CAD_DIR}` may (reach it through the CAD worker)"
                    ),
                )
            })),
            Err(e) => out.push(finding(
                Check::Upstream,
                path.clone(),
                format!("cannot parse: {e}"),
            )),
        }
    }
    out
}

// ---- licences --------------------------------------------------------------------

/// True for a GPL, AGPL or LGPL identifier in any spelling (`GPL-2.0+`,
/// `LGPLv3`, `LicenseRef-GPL-...`). A `WITH` exception does not change this.
fn is_copyleft(id: &str) -> bool {
    id.to_ascii_uppercase()
        .split(['-', ':', '.'])
        .any(|part| ["GPL", "AGPL", "LGPL"].iter().any(|g| part.starts_with(g)))
}

/// Whether an SPDX expression can be satisfied without a GPL, AGPL or LGPL
/// licence: `OR` (and cargo's old `/`) needs one such side, `AND` needs both.
/// An expression that does not parse is an error, not a pass.
pub fn licence_allows(expr: &str) -> Result<bool, String> {
    let spaced = expr
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace('/', " OR ");
    let mut parser = Licence {
        tokens: spaced.split_whitespace().collect(),
        at: 0,
    };
    let ok = parser.or()?;
    match parser.peek() {
        None => Ok(ok),
        Some(t) => Err(format!("unexpected `{t}`")),
    }
}

struct Licence<'a> {
    tokens: Vec<&'a str>,
    at: usize,
}

impl<'a> Licence<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.tokens.get(self.at).copied()
    }

    fn next(&mut self) -> Option<&'a str> {
        let t = self.peek();
        self.at += 1;
        t
    }

    fn eat(&mut self, word: &str) -> bool {
        let hit = self.peek().is_some_and(|t| t.eq_ignore_ascii_case(word));
        self.at += usize::from(hit);
        hit
    }

    fn or(&mut self) -> Result<bool, String> {
        let mut ok = self.and()?;
        while self.eat("OR") {
            ok |= self.and()?;
        }
        Ok(ok)
    }

    fn and(&mut self) -> Result<bool, String> {
        let mut ok = self.term()?;
        while self.eat("AND") {
            ok &= self.term()?;
        }
        Ok(ok)
    }

    fn term(&mut self) -> Result<bool, String> {
        if self.eat("(") {
            let ok = self.or()?;
            return if self.eat(")") {
                Ok(ok)
            } else {
                Err("missing `)`".into())
            };
        }
        let id = self.id()?;
        if self.eat("WITH") {
            self.id()?;
        }
        Ok(!is_copyleft(id))
    }

    fn id(&mut self) -> Result<&'a str, String> {
        match self.next() {
            Some(t)
                if !["OR", "AND", "WITH", "(", ")"]
                    .iter()
                    .any(|w| t.eq_ignore_ascii_case(w)) =>
            {
                Ok(t)
            }
            Some(t) => Err(format!("expected a licence, found `{t}`")),
            None => Err("expected a licence, found the end".into()),
        }
    }
}

// ---- resolved packages -------------------------------------------------------------

/// Licence and banned-package findings from the full `cargo metadata` of
/// `cad/`.
///
/// RocketWright's own crates (members of `cad/`, and path dependencies under
/// the root `crates/`) may carry [`OWN_LICENCE`]; members may also leave the
/// licence out.
pub fn package_findings(metadata: &serde_json::Value) -> Vec<Finding> {
    let members: BTreeSet<&str> = metadata["workspace_members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect();
    let root_crates = metadata["workspace_root"]
        .as_str()
        .and_then(|cad| Path::new(cad).parent())
        .map(|root| root.join("crates"));
    let mut out = Vec::new();
    for p in metadata["packages"].as_array().into_iter().flatten() {
        let name = p["name"].as_str().unwrap_or("?");
        let at = format!(
            "{CAD_DIR} {name} {}",
            p["version"].as_str().unwrap_or_default()
        );
        for (_, reason) in BANNED.iter().filter(|(pat, _)| name_matches(name, pat)) {
            out.push(finding(
                Check::Banned,
                at.clone(),
                format!("banned package: {reason}"),
            ));
        }
        let member = p["id"].as_str().is_some_and(|id| members.contains(id));
        let in_root_crates = p["source"].is_null()
            && p["manifest_path"]
                .as_str()
                .zip(root_crates.as_ref())
                .is_some_and(|(m, dir)| Path::new(m).starts_with(dir));
        let problem = match p["license"].as_str() {
            None if member => continue,
            None => "has no `license` field; read its licence text and replace the package if it is GPL, AGPL or LGPL".to_string(),
            Some(OWN_LICENCE) if member || in_root_crates => continue,
            Some(expr) => match licence_allows(expr) {
                Ok(true) => continue,
                Ok(false) => format!(
                    "licence `{expr}` can only be met under GPL, AGPL or LGPL, which may not be linked into the CAD worker"
                ),
                Err(e) => format!("cannot read licence `{expr}`: {e}"),
            },
        };
        out.push(finding(Check::Licence, at, problem));
    }
    out
}

/// Resolves `cad/` and checks its packages; nothing to do without a manifest.
pub fn check_cad_workspace(root: &Path) -> Vec<Finding> {
    if !root.join(CAD_MANIFEST).is_file() {
        return Vec::new();
    }
    match cad_metadata(root) {
        Ok(m) => package_findings(&m),
        Err(e) => vec![finding(Check::Licence, CAD_MANIFEST, e)],
    }
}

/// The resolved packages of `cad/`, for every target and with every member
/// feature on, so an optional feature cannot hide a package.
fn cad_metadata(root: &Path) -> Result<serde_json::Value, String> {
    let dir = root.join(CAD_DIR);
    let mut cmd = Command::new(cargo());
    cmd.current_dir(&dir)
        .args(["metadata", "--all-features", "--format-version", "1"]);
    // An audit must not rewrite a committed lock file.
    if dir.join("Cargo.lock").is_file() {
        cmd.arg("--locked");
    }
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata output: {e}"))
}

#[cfg(test)]
mod tests {
    use super::super::{NON_PHYSICS_CRATES, PURE_CRATES, layering_findings, parse_tree_depth};
    use super::*;
    use serde_json::json;

    fn upstream(files: &[(&str, &str)]) -> Vec<String> {
        let texts = files
            .iter()
            .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
            .collect();
        let found = check_upstream_names(&texts);
        assert!(found.iter().all(|f| f.check == Check::Upstream));
        found.into_iter().map(|f| f.location).collect()
    }

    #[test]
    fn upstream_names_are_refused_in_every_dependency_table() {
        for table in [
            "[dependencies]\nsolidcraft-kernel = \"1\"\n",
            "[dependencies.solidcore]\npath = \"x\"\n",
            "[dev-dependencies]\nsolidcore-brep = \"1\"\n",
            "[build-dependencies]\ncad-geom = \"1\"\n",
            "[workspace.dependencies]\ncad-mesh = \"1\"\n",
            "[target.'cfg(unix)'.dependencies]\ncad-values = \"1\"\n",
            "[target.wasm32-unknown-unknown.dev-dependencies]\ncad-refusals = \"1\"\n",
            "[dependencies]\nkernel = { package = \"solidcraft-doc\", version = \"1\" }\n",
            "[dependencies]\nsolidcraft_kernel = \"1\"\n",
            "[patch.crates-io]\nsolidcraft = { path = \"x\" }\n",
        ] {
            let found = upstream(&[("crates/rw-solid/Cargo.toml", table)]);
            assert_eq!(found.len(), 1, "{table}");
        }
    }

    #[test]
    fn upstream_names_are_refused_in_the_root_lock() {
        let lock = "version = 4\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"solidcore-topo\"\nversion = \"0.1.0\"\n";
        assert_eq!(upstream(&[("Cargo.lock", lock)]), ["Cargo.lock:8"]);
    }

    #[test]
    fn upstream_names_are_allowed_under_cad_only() {
        let dep = "[dependencies]\nsolidcraft-kernel = \"1\"\n";
        let lock = "[[package]]\nname = \"solidcraft-kernel\"\nversion = \"1.0.0\"\n";
        assert!(
            upstream(&[
                ("cad/Cargo.lock", lock),
                ("cad/crates/rw-cad/Cargo.toml", dep),
                // Similar names, and a mention outside the dependency tables.
                (
                    "crates/rw-part/Cargo.toml",
                    "[package]\nname = \"rw-part\"\ndescription = \"solidcraft-kernel\"\n[dependencies]\ncad-geometry = \"1\"\nserde = \"1\"\n",
                ),
                ("docs/dev/cad.md", dep),
            ])
            .is_empty()
        );
        assert_eq!(upstream(&[("cadence/Cargo.toml", dep)]).len(), 1);
    }

    #[test]
    fn an_unreadable_manifest_is_a_finding() {
        assert_eq!(
            upstream(&[("crates/x/Cargo.toml", "[dependencies\n")]).len(),
            1
        );
    }

    #[test]
    fn licences_that_have_a_permissive_choice_pass() {
        for ok in [
            "MIT",
            "MIT OR GPL-3.0",
            "MIT/GPL-3.0",
            "GPL-2.0-only OR Apache-2.0",
            "(MIT OR Apache-2.0) AND Unicode-3.0",
            "Apache-2.0 WITH LLVM-exception",
            "LGPL-2.1-or-later OR (Zlib AND BSD-3-Clause)",
            // AND binds tighter than OR.
            "MIT OR Apache-2.0 AND GPL-3.0-only",
        ] {
            assert_eq!(licence_allows(ok), Ok(true), "{ok}");
        }
    }

    #[test]
    fn licences_that_only_copyleft_satisfies_fail() {
        for bad in [
            "GPL-3.0-only",
            "GPL-2.0+",
            "GPLv3",
            "AGPL-3.0-or-later",
            "LGPL-2.1-only WITH OCCT-exception-1.0",
            "MIT AND GPL-3.0-or-later",
            "(MIT OR Apache-2.0) AND LGPL-3.0-only",
            "GPL-2.0-only OR LGPL-3.0-only",
            "LicenseRef-GPL-variant",
        ] {
            assert_eq!(licence_allows(bad), Ok(false), "{bad}");
        }
    }

    #[test]
    fn licences_that_do_not_parse_are_errors() {
        for bad in [
            "",
            "MIT OR",
            "(MIT",
            "MIT)",
            "AND MIT",
            "MIT WITH",
            "GNU General Public License",
        ] {
            assert!(licence_allows(bad).is_err(), "{bad}");
        }
    }

    /// Metadata of a repository at `/r`: `rw-cad` is the only member.
    fn metadata(packages: &[serde_json::Value]) -> serde_json::Value {
        json!({
            "workspace_root": "/r/cad",
            "workspace_members": ["rw-cad"],
            "packages": packages,
        })
    }

    fn package(name: &str, licence: Option<&str>, manifest: &str) -> serde_json::Value {
        let source = (!manifest.starts_with("/r/")).then_some("registry+x");
        json!({
            "id": name, "name": name, "version": "1.0.0", "license": licence,
            "source": source, "manifest_path": manifest,
        })
    }

    fn found(packages: &[serde_json::Value]) -> Vec<(Check, String)> {
        package_findings(&metadata(packages))
            .into_iter()
            .map(|f| (f.check, f.location))
            .collect()
    }

    #[test]
    fn package_licences() {
        const REG: &str = "/home/registry/x/Cargo.toml";
        let own = Some(OWN_LICENCE);
        assert_eq!(
            found(&[
                package("rw-cad", None, "/r/cad/crates/rw-cad/Cargo.toml"),
                package("rw-part", own, "/r/crates/rw-part/Cargo.toml"),
                package("self_cell", Some("Apache-2.0 OR GPL-2.0-only"), REG),
                package(
                    "solidcraft-doc",
                    Some("MIT OR Apache-2.0"),
                    "/r/third_party/doc/Cargo.toml"
                ),
            ]),
            []
        );
        assert_eq!(
            found(&[package("rw-cad", own, "/r/cad/crates/rw-cad/Cargo.toml")]),
            []
        );
        for bad in [
            package("gpl", Some("GPL-3.0-only"), REG),
            package("unlicensed", None, REG),
            package("odd", Some("see the readme"), REG),
            // Our own licence excuses only our own crates.
            package("agpl", own, REG),
            package("vendored", own, "/r/third_party/vendored/Cargo.toml"),
            // Not a member, so the missing field counts.
            package("rw-part", None, "/r/crates/rw-part/Cargo.toml"),
            // A member under a licence that is not ours.
            package("rw-cad", Some("GPL-3.0-only"), "/r/cad/copied/Cargo.toml"),
        ] {
            let f = found(std::slice::from_ref(&bad));
            assert_eq!(f.len(), 1, "{bad}");
            assert_eq!(f[0].0, Check::Licence);
        }
    }

    #[test]
    fn banned_packages() {
        let run = |name: &str| found(&[package(name, Some("MIT"), "/reg/Cargo.toml")]);
        for bad in [
            "opencascade-sys",
            "occt-capi",
            "reqwest",
            "hyper",
            "ureq",
            "curl",
            "pgp",
            "ed25519-dalek",
            "x25519-dalek",
            "aes-gcm",
            "coset",
            "rquickjs",
            "rquickjs-core",
            "boa",
            "boa_engine",
            "wgpu",
            "egui",
            "eframe",
            "winit",
        ] {
            assert_eq!(
                run(bad),
                [(Check::Banned, format!("cad/ {bad} 1.0.0"))],
                "{bad}"
            );
        }
        for ok in ["serde", "board", "hyperbolic", "solidcraft-kernel"] {
            assert_eq!(run(ok), [], "{ok}");
        }
        assert!(
            BANNED
                .iter()
                .all(|(p, why)| !p.is_empty() && !why.is_empty())
        );
    }

    /// The real `cargo metadata` call, on path dependencies only (offline).
    #[test]
    fn the_cad_workspace_is_resolved_with_every_feature() {
        let dir = std::env::temp_dir().join(format!("rw-audit-cad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let krate = |rel: &str, name: &str, rest: &str| {
            let at = dir.join(rel);
            std::fs::create_dir_all(at.join("src")).unwrap();
            std::fs::write(at.join("src/lib.rs"), "").unwrap();
            std::fs::write(
                at.join("Cargo.toml"),
                format!(
                    "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{rest}"
                ),
            )
            .unwrap();
        };
        std::fs::create_dir_all(&dir).unwrap();
        assert!(check_cad_workspace(&dir).is_empty(), "no cad/ at all");

        krate(
            "third_party/solidcraft-kernel",
            "solidcraft-kernel",
            "license = \"MIT OR Apache-2.0\"\n",
        );
        krate(
            "third_party/occt-capi",
            "occt-capi",
            "license = \"LGPL-2.1-only\"\n",
        );
        krate(
            "crates/rw-part",
            "rw-part",
            "license = \"AGPL-3.0-or-later\"\n",
        );
        let deps = "license = \"AGPL-3.0-or-later\"\n[dependencies]\nrw-part = { path = \"../../../crates/rw-part\" }\nsolidcraft-kernel = { path = \"../../../third_party/solidcraft-kernel\" }\n";
        krate("cad/crates/rw-cad", "rw-cad", deps);
        std::fs::write(
            dir.join(CAD_MANIFEST),
            "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n",
        )
        .unwrap();
        let f = check_cad_workspace(&dir);
        assert!(f.is_empty(), "{f:#?}");

        // Behind an optional dependency that no default feature turns on. The
        // first run wrote a lock file, now stale: `--locked` must say so.
        krate(
            "cad/crates/rw-cad",
            "rw-cad",
            &format!(
                "{deps}occt-capi = {{ path = \"../../../third_party/occt-capi\", optional = true }}\n"
            ),
        );
        let f = check_cad_workspace(&dir);
        assert_eq!(f.len(), 1, "{f:#?}");
        assert_eq!(f[0].location, CAD_MANIFEST);
        std::fs::remove_file(dir.join("cad/Cargo.lock")).unwrap();
        let checks: Vec<Check> = check_cad_workspace(&dir).iter().map(|f| f.check).collect();
        assert_eq!(checks.len(), 2, "{checks:?}");
        assert!(checks.contains(&Check::Licence) && checks.contains(&Check::Banned));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rw_part_is_pure_by_name() {
        assert!(PURE_CRATES.contains(&"rw-part"));
        assert!(NON_PHYSICS_CRATES.contains(&"rw-part"));
        let run = |tree: &str| layering_findings(&parse_tree_depth(tree));
        let f = run("0rw-part v0.1.0 (/x)\n1serde v1.0.0\n1tokio v1.0.0\n");
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].location, "rw-part");
        assert!(run("0rw-part v0.1.0 (/x)\n1serde v1.0.0\n").is_empty());
    }
}
