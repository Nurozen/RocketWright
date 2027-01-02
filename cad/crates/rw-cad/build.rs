//! Reads what this is built from: the name of it all (`cad/identity.rs`) and the
//! versions in the fetched source's own manifests. Fails when the fetched source
//! is not the pin's with our patches as they are, which means `make cad-fetch` was
//! not run after one of them changed.
#![allow(clippy::disallowed_methods)] // a build script reads files

#[path = "../../identity.rs"]
mod identity;

use std::path::{Path, PathBuf};

use identity::{Identity, PATCHED_WITH};

fn main() {
    if let Err(error) = run() {
        println!("cargo::error={error}");
    }
}

fn run() -> Result<(), String> {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").ok_or("CARGO_MANIFEST_DIR is not set")?;
    let root = PathBuf::from(manifest).join("../../..");
    let upstream = root.join("third_party/solidcraft");
    let by = Identity::read(&root)?;
    for path in &by.from {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    let src = upstream.join("src");
    for path in [".stamp", PATCHED_WITH] {
        println!("cargo::rerun-if-changed={}", src.join(path).display());
    }
    by.check_source(&src)?;
    let solidcraft = read(&upstream.join("src/Cargo.toml"))?;
    let solidcore = read(&upstream.join("src/solidcore/crates/solidcore/Cargo.toml"))?;

    let name = by.name();
    let versions = [
        ("RW_CAD_PIN_TAG", by.tag.as_str()),
        ("RW_CAD_PIN_COMMIT", &by.commit),
        ("RW_CAD_IDENTITY", &name),
        (
            "RW_CAD_SOLIDCRAFT",
            version(&solidcraft, "[workspace.package]")?,
        ),
        ("RW_CAD_SOLIDCORE", version(&solidcore, "[package]")?),
    ];
    for (name, value) in versions {
        println!("cargo::rustc-env={name}={value}");
    }
    Ok(())
}

fn read(path: &Path) -> Result<String, String> {
    println!("cargo::rerun-if-changed={}", path.display());
    std::fs::read_to_string(path)
        .map_err(|e| format!("{}: {e} (run `make cad-fetch`)", path.display()))
}

/// The `version = "..."` of a manifest's `table`.
fn version<'a>(manifest: &'a str, table: &str) -> Result<&'a str, String> {
    manifest
        .lines()
        .skip_while(|line| line.trim() != table)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| {
            let value = line
                .strip_prefix("version")?
                .trim_start()
                .strip_prefix('=')?;
            value.trim().strip_prefix('"')?.strip_suffix('"')
        })
        .ok_or_else(|| format!("upstream's {table} states no version"))
}
