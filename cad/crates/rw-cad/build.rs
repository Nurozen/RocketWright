//! Reads what the kernel was built from: the pin in `third_party/solidcraft/PIN`
//! and the versions in the fetched source's own manifests. Fails when the
//! fetched source is not the pin's, which means `make cad-fetch` was not run
//! after the pin moved.
#![allow(clippy::disallowed_methods)] // a build script reads files

use std::path::{Path, PathBuf};

fn main() {
    if let Err(error) = run() {
        println!("cargo::error={error}");
    }
}

fn run() -> Result<(), String> {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").ok_or("CARGO_MANIFEST_DIR is not set")?;
    let upstream = PathBuf::from(manifest).join("../../../third_party/solidcraft");
    let pin = read(&upstream.join("PIN"))?;
    let stamp = read(&upstream.join("src/.stamp"))?;
    let solidcraft = read(&upstream.join("src/Cargo.toml"))?;
    let solidcore = read(&upstream.join("src/solidcore/crates/solidcore/Cargo.toml"))?;

    let tag = value(&pin, "tag").ok_or("third_party/solidcraft/PIN has no tag")?;
    let commit = value(&pin, "commit").ok_or("third_party/solidcraft/PIN has no commit")?;
    let fetched = value(&stamp, "commit").unwrap_or("an unknown commit");
    if fetched != commit {
        return Err(format!(
            "third_party/solidcraft/src holds {fetched}, the PIN says {commit}; run `make cad-fetch`"
        ));
    }
    let versions = [
        ("RW_CAD_PIN_TAG", tag),
        ("RW_CAD_PIN_COMMIT", commit),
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

/// The value of a `key=value` line.
fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let line = |line: &'a str| line.strip_prefix(key)?.strip_prefix('=').map(str::trim);
    text.lines().find_map(line)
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
