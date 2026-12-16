//! Compiles the C++ shim (`cpp/rwocc.cpp`) and links OpenCascade. Only runs
//! with the `step` feature; without it this script does nothing, so a plain
//! build needs no C++ toolchain and no OpenCascade.
//!
//! OpenCascade is never built here: `make occt` (`scripts/build-occt.sh`)
//! builds the pinned source once, and this script only reads the result.
//!
//! - `RW_OCCT_ROOT`: the install root (default `third_party/occt/install`).
//! - `RW_OCCT_LINK`: `static` (default) or `shared`; the prefix is
//!   `$RW_OCCT_ROOT/$RW_OCCT_LINK`, with `include/opencascade` and `lib`.
//! - `RW_STEP_KERNEL_CANDIDATE`: a developer check only (R9.11, `make
//!   step-kernel-cases`). A static library `lib<name>.a` that exports every
//!   symbol of `include/rwocc.h` is linked instead, and neither the shim nor
//!   OpenCascade is built or linked. See `src/lib.rs`.
//!
//! Static: the toolkits in [`TOOLKITS`] are passed to the final link as
//! archives, not copied into this crate's rlib (about 115 MB otherwise, once
//! per profile). The linker takes only the members a binary reaches.
//!
//! The C++ runtime (R9.9): macOS links the system `libc++`. Linux in static
//! mode links `libstdc++.a`, so a binary does not depend on the host's
//! `libstdc++.so` version. Linux in shared mode keeps `libstdc++.so`, which
//! the OpenCascade shared libraries load anyway.
//!
//! What reaches a dependent: every `rustc-link-lib` line here (the toolkits
//! and the C++ runtime) travels with this crate to any binary that links it.
//! `rustc-link-arg` does not: Cargo applies it to the emitting package's own
//! targets, here this crate's tests and examples. A package that links its
//! own binary with the shim emits the run path for shared mode itself (plan
//! D17, D25), reading `DEP_RWOCC_LINK` (`static` or `shared`) and
//! `DEP_RWOCC_LIB` (the library directory) that this script exports.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // native build script

use std::env;
use std::path::{Path, PathBuf};

/// The OpenCascade toolkits the shim reaches, all fifteen needed, dependents
/// first so a linker that reads each archive once resolves them. A shim call
/// into another toolkit (fillets are TKFillet) adds it here, before the
/// toolkits it depends on.
const TOOLKITS: &[&str] = &[
    "TKDESTEP",
    "TKXSBase",
    "TKOffset",
    "TKBool",
    "TKBO",
    "TKShHealing",
    "TKPrim",
    "TKTopAlgo",
    "TKGeomAlgo",
    "TKBRep",
    "TKGeomBase",
    "TKG3d",
    "TKG2d",
    "TKMath",
    "TKernel",
];

/// Names a static library that implements `include/rwocc.h` in place of the
/// shim (R9.11). Unset for every shipped build.
const CANDIDATE: &str = "RW_STEP_KERNEL_CANDIDATE";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_STEP").is_none() {
        return;
    }
    let target = env::var("TARGET").unwrap_or_default();
    if target.starts_with("wasm32") {
        panic!("rw-occt-sys: the `step` feature is native-only (target {target})");
    }
    println!("cargo:rerun-if-env-changed={CANDIDATE}");
    if let Some(candidate) = env::var_os(CANDIDATE).filter(|v| !v.is_empty()) {
        link_candidate(Path::new(&candidate));
        return;
    }
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    println!("cargo:rerun-if-changed=cpp/rwocc.cpp");
    println!("cargo:rerun-if-changed=include/rwocc.h");
    for var in ["RW_OCCT_ROOT", "RW_OCCT_LINK", "MACOSX_DEPLOYMENT_TARGET"] {
        println!("cargo:rerun-if-env-changed={var}");
    }

    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = match env::var_os("RW_OCCT_ROOT") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => manifest.join("../../third_party/occt/install"),
    };
    let link = match env::var("RW_OCCT_LINK") {
        Ok(v) if !v.is_empty() => v,
        _ => "static".to_string(),
    };
    let shared = match link.as_str() {
        "static" => false,
        "shared" => true,
        other => panic!("rw-occt-sys: RW_OCCT_LINK must be `static` or `shared`, got `{other}`"),
    };
    let prefix = root.join(&link);
    let include = prefix.join("include/opencascade");
    let lib = prefix.join("lib");
    if !include.join("Standard_Version.hxx").is_file() {
        missing(&prefix, "include/opencascade/Standard_Version.hxx");
    }
    let lib = lib
        .canonicalize()
        .unwrap_or_else(|_| missing(&prefix, "the lib directory"));
    // The stamp changes when `make occt` rebuilds the install.
    println!("cargo:rerun-if-changed={}", prefix.join(".stamp").display());

    // The shim. The C++ runtime is linked below, after the toolkits that need
    // it, so `cc` is told not to emit its own line first.
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .file("cpp/rwocc.cpp")
        .include(manifest.join("include"))
        .include(&include)
        .flag_if_supported("-Wno-deprecated-declarations")
        .cpp_link_stdlib(None);
    if target_os == "macos" {
        // Left to itself `cc` may compile for the host SDK's version (26.x)
        // while rustc links for 11.0, and the linker warns about every
        // object. Pin the object to what the link and scripts/build-occt.sh
        // use.
        let deployment = env::var("MACOSX_DEPLOYMENT_TARGET")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "11.0".to_string());
        build.flag(format!("-mmacosx-version-min={deployment}"));
    }
    build.compile("rwocc");

    println!("cargo:rustc-link-search=native={}", lib.display());
    for tk in TOOLKITS {
        if shared {
            println!("cargo:rustc-link-lib=dylib={tk}");
        } else {
            if !lib.join(format!("lib{tk}.a")).is_file() {
                missing(&prefix, &format!("lib/lib{tk}.a"));
            }
            println!("cargo:rustc-link-lib=static:-bundle={tk}");
        }
    }

    match (target_os.as_str(), shared) {
        ("macos", _) => println!("cargo:rustc-link-lib=dylib=c++"),
        ("linux", false) => {
            // The linker driver finds libstdc++.a in the compiler's own
            // directory. `libgcc_s`, which every Rust binary on this target
            // already loads, supplies the unwinder.
            println!("cargo:rustc-link-lib=static:-bundle=stdc++");
            // Plan D25's arguments. rustc links through the C driver with its
            // default libraries off, where both are inert; they take effect
            // when a C++ driver does the link. The line above is what makes
            // libstdc++ static.
            println!("cargo:rustc-link-arg=-static-libstdc++");
            println!("cargo:rustc-link-arg=-static-libgcc");
        }
        _ => println!("cargo:rustc-link-lib=dylib=stdc++"),
    }

    if shared {
        // R9.9: shipped beside the binary and found by a relative run path.
        // This crate's own tests and examples run from `target/`, so they also
        // get the install's directory, searched second.
        let origin = if target_os == "macos" {
            "@loader_path"
        } else {
            "$ORIGIN"
        };
        println!("cargo:rustc-link-arg=-Wl,-rpath,{origin}");
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib.display());
    }

    // For dependents (DEP_RWOCC_*): the link kind and library directory, so a
    // package that links its own binary can emit the matching run path.
    println!("cargo:link={link}");
    println!("cargo:lib={}", lib.display());
}

/// R9.11: another B-rep kernel behind the same C ABI, for `make
/// step-kernel-cases` only. The library is linked in place of the shim and
/// OpenCascade, and nothing else is linked with it.
fn link_candidate(path: &Path) {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("lib"))
        .and_then(|n| n.strip_suffix(".a"));
    let (Some(name), Some(dir), true) = (name, path.parent(), path.is_absolute() && path.is_file())
    else {
        panic!(
            "rw-occt-sys: {CANDIDATE} must be the absolute path of a static library `lib<name>.a`, got `{}`",
            path.display()
        );
    };
    let dir = dir.canonicalize().expect("the candidate's directory");
    println!("cargo:rerun-if-changed={}", path.display());
    println!(
        "cargo:warning=rw-occt-sys: linking the candidate STEP kernel {} ({CANDIDATE}), not OpenCascade",
        path.display()
    );
    println!("cargo:rustc-link-search=native={}", dir.display());
    println!("cargo:rustc-link-lib=static:-bundle={name}");
    // Neither `static` nor `shared`: dependents emit no link arguments.
    println!("cargo:link=candidate");
    println!("cargo:lib={}", dir.display());
}

fn missing(prefix: &Path, what: &str) -> ! {
    panic!(
        "rw-occt-sys (feature `step`): {what} not found under {}; run `make occt` \
         (or point RW_OCCT_ROOT at an install made by scripts/build-occt.sh)",
        prefix.display()
    )
}
