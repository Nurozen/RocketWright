//! Embeds `templates/<name>/**` (the `rw init --template` projects, plan
//! M1.54c) so `project_create` needs no files beside the binary.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// The STEP kernel's link arguments for this package's own binaries and
/// tests (plan D17, D25): Cargo applies `rustc-link-arg` only to the
/// emitting package's targets, so `rw-occt-sys` cannot give them to a binary
/// it does not own. With the `step` feature: on Linux in static mode the C++
/// runtime is linked statically; in shared mode the OpenCascade libraries
/// are found beside the binary (`@loader_path`, `$ORIGIN`), then in the
/// install that built them, for runs from `target/`.
fn step_link_args() {
    println!("cargo:rerun-if-env-changed=RW_OCCT_LINK");
    if std::env::var_os("CARGO_FEATURE_STEP").is_none() {
        return;
    }
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let link = std::env::var("DEP_RWOCC_LINK").unwrap_or_default();
    match (os.as_str(), link.as_str()) {
        ("linux", "static") => {
            println!("cargo:rustc-link-arg=-static-libstdc++");
            println!("cargo:rustc-link-arg=-static-libgcc");
        }
        (_, "shared") => {
            let origin = if os == "macos" {
                "@loader_path"
            } else {
                "$ORIGIN"
            };
            println!("cargo:rustc-link-arg=-Wl,-rpath,{origin}");
            if let Ok(lib) = std::env::var("DEP_RWOCC_LIB") {
                println!("cargo:rustc-link-arg=-Wl,-rpath,{lib}");
            }
        }
        _ => {}
    }
}

/// The CAD kernel pin (`third_party/solidcraft/PIN`) as `<tag>@<commit>`, for
/// the handshake with the worker: a worker built from other source is refused.
fn cad_pin(manifest: &Path) {
    let pin = manifest.join("../../third_party/solidcraft/PIN");
    println!("cargo:rerun-if-changed={}", pin.display());
    let text = std::fs::read_to_string(&pin).unwrap_or_default();
    let value = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
            .map(str::trim)
            .filter(|v| !v.is_empty())
    };
    let id = match (value("tag"), value("commit")) {
        (Some(tag), Some(commit)) => format!("{tag}@{commit}"),
        _ => "unpinned".to_string(),
    };
    println!("cargo:rustc-env=RW_CAD_PIN={id}");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    step_link_args();
    cad_pin(Path::new(
        &std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"),
    ));
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let dir = manifest.join("../../templates");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut src = String::from(
        "/// `(template, path inside it, text)`, sorted.\npub static TEMPLATE_FILES: &[(&str, &str, &str)] = &[\n",
    );
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    for t in names {
        println!("cargo:rerun-if-changed={}", t.display());
        let name = t.file_name().expect("name").to_string_lossy().into_owned();
        let mut files = Vec::new();
        walk(&t, &mut files);
        files.sort();
        for f in files {
            println!("cargo:rerun-if-changed={}", f.display());
            let rel = f
                .strip_prefix(&t)
                .expect("under template")
                .to_string_lossy()
                .replace('\\', "/");
            let abs = f.canonicalize().expect("template path");
            src.push_str(&format!(
                "    ({name:?}, {rel:?}, include_str!({:?})),\n",
                abs.display().to_string()
            ));
        }
    }
    src.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("templates_gen.rs");
    std::fs::write(out, src).expect("write templates_gen.rs");
}
