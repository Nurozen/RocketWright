//! `cargo xtask audit --self-test`: builds a good and a bad fixture repository
//! in a temp dir, then checks that the good one is clean, the bad one trips
//! every check, and the `audit --root <dir>` binary exits 0 and 1 on them.
//!
//! Fixture text that would trip the audit of this repository itself (package
//! roots, `Ported from` notes, denylisted names) is assembled at run time.

use super::{Check, Scope, builtin_denylist, run, sha256_hex};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type Files = Vec<(String, String)>;

fn pf() -> String {
    ["Ported", "from"].join(" ")
}

const DENY_CLASS: &str = "FixtureAeroCalc";
const ORACLE_DENY_CLASS: &str = "FixtureOracleOnlyName";

fn common(
    files: &mut Files,
    members: &[&str],
    aero_toml: &str,
    project_toml: &str,
    aero_lib: &str,
) {
    let mut add = |p: &str, c: &str| files.push((p.to_string(), c.to_string()));
    let members: Vec<String> = members.iter().map(|m| format!("\"crates/{m}\"")).collect();
    add(
        "Cargo.toml",
        &format!(
            "[workspace]\nresolver = \"3\"\nmembers = [{}]\n",
            members.join(", ")
        ),
    );
    add(".gitignore", "target/\nCargo.lock\ntests/oracle/cache/\n");
    add("crates/rw-aero/Cargo.toml", aero_toml);
    add("crates/rw-aero/src/lib.rs", aero_lib);
    add("crates/rw-project/Cargo.toml", project_toml);
    add(
        "crates/rw-project/src/lib.rs",
        "//! Native crate.\npub fn open() {}\n",
    );
    add(
        "docs/dev/citations.toml",
        "[niskanen2013]\ntitle = \"fixture\"\n\n[[source]]\nid = \"ussa1976\"\n",
    );
    add(
        "docs/dev/clean-room-denylist.txt",
        &format!("# fixture denylist\n{DENY_CLASS}\n"),
    );
    add(
        "NOTICE.md",
        "# NOTICE\n\n## Ported source code\n\n| Project | License | Upstream | Used in |\n|---|---|---|---|\n| RocketPy | MIT | x | `crates/rw-aero/` |\n\n## Vendored code and data\n\n| Bogus | GPL | x | x |\n",
    );
    // Ignored cache: an .ork here is allowed.
    add("tests/oracle/cache/cached.ork", "<ork/>\n");
}

/// A stand-in package outside `crates/` (a path dependency, so the fixture
/// builds offline), named like a real third-party crate.
fn stand_in(files: &mut Files, name: &str, deps: &str) {
    files.push((
        format!("third_party/{name}/Cargo.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n{deps}"
        ),
    ));
    files.push((
        format!("third_party/{name}/src/lib.rs"),
        "//! Stand-in.\n".to_string(),
    ));
}

/// The solid crate: the one member that may name the boolean kernel.
fn solid_crate(files: &mut Files, extra_deps: &str) {
    files.push((
        "crates/rw-solid/Cargo.toml".into(),
        format!(
            "[package]\nname = \"rw-solid\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n\
             [dependencies]\n{kernel} = {{ path = \"../../third_party/{kernel}\" }}\n{extra_deps}",
            kernel = super::KERNEL_CRATE
        ),
    ));
    files.push((
        "crates/rw-solid/src/lib.rs".into(),
        "//! Solid layer.\n/// cite: n/a kernel adapter, no physics\npub fn evaluate() {}\n".into(),
    ));
}

/// The CAD worker's workspace, whose one crate has path dependencies `deps`
/// (paths from the repository root), and the pure crate it shares with the
/// root workspace, whose manifest ends with `part_deps`.
fn cad_workspace(files: &mut Files, deps: &[&str], part_deps: &str) {
    let mut add = |p: &str, c: String| files.push((p.to_string(), c));
    let package = |name: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\
             license = \"AGPL-3.0-or-later\"\npublish = false\n\n[dependencies]\n"
        )
    };
    let deps: String = deps
        .iter()
        .map(|d| {
            let name = d.rsplit('/').next().unwrap_or(d);
            format!("{name} = {{ path = \"../../../{d}\" }}\n")
        })
        .collect();
    add(
        "cad/Cargo.toml",
        "[workspace]\nresolver = \"3\"\nmembers = [\"crates/rw-cad\"]\n".into(),
    );
    add("cad/crates/rw-cad/Cargo.toml", package("rw-cad") + &deps);
    add("cad/crates/rw-cad/src/lib.rs", "//! CAD worker.\n".into());
    add("crates/rw-part/Cargo.toml", package("rw-part") + part_deps);
    add("crates/rw-part/src/lib.rs", "//! Part document.\n".into());
}

fn motor(files: &mut Files, name: &str, body: &str, listed_hash: Option<&str>) {
    let hash = listed_hash
        .map(str::to_string)
        .unwrap_or_else(|| sha256_hex(body.as_bytes()));
    files.push((format!("lib/motors/generic/{name}"), body.to_string()));
    files.push((
        "lib/motors/generic/PROVENANCE.md".to_string(),
        format!("# Provenance\n\n| file | sha256 |\n|---|---|\n| {name} | {hash} |\n"),
    ));
}

fn good_fixture() -> Files {
    let mut f = Files::new();
    let aero_lib = format!(
        "//! Pure physics.\n\
         mod types;\n\
         /// Normal-force slope.\n\
         /// cite: niskanen2013 eq 3.19 p 34\n\
         #[must_use]\n\
         pub fn cn_alpha() -> f64 {{ 2.0 }}\n\n\
         /// cite: ussa1976 tab 4 p 3-4\n\
         pub const fn layers() -> usize {{ 7 }}\n\n\
         // {pf} RocketPy (MIT) rocketpy/x.py:f\n\
         pub fn ported() {{}}\n\n\
         /// cite: n/a constructor, no physics\n\
         pub fn new() {{}}\n\n\
         pub(crate) fn internal() {{}}\n\n\
         #[cfg(test)]\n\
         mod tests {{\n    pub fn helper() {{}}\n}}\n",
        pf = pf()
    );
    // The native crate reaches the solid layer and, through it, the kernel:
    // that is the allowed path.
    common(
        &mut f,
        &["rw-aero", "rw-project", "rw-part"],
        "[package]\nname = \"rw-aero\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[features]\ndoubles = []\n",
        "[package]\nname = \"rw-project\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n\
         [dependencies]\nrw-aero = { path = \"../rw-aero\" }\nrw-solid = { path = \"../rw-solid\" }\n\n\
         [dev-dependencies]\nrw-aero = { path = \"../rw-aero\", features = [\"doubles\"] }\n",
        &aero_lib,
    );
    solid_crate(&mut f, "");
    stand_in(&mut f, super::KERNEL_CRATE, "");
    // Under cad/ the upstream kernel is allowed, and so is a package that
    // offers a permissive licence beside the GPL.
    cad_workspace(
        &mut f,
        &[
            "crates/rw-part",
            "third_party/solidcraft-kernel",
            "third_party/dual",
        ],
        "",
    );
    stand_in(
        &mut f,
        "solidcraft-kernel",
        "license = \"MIT OR Apache-2.0\"\n",
    );
    stand_in(&mut f, "dual", "license = \"MIT OR GPL-3.0-only\"\n");
    f.push((
        "crates/rw-aero/src/types.rs".into(),
        "pub fn eval() { todo!() }\n".into(),
    ));
    f.push((
        "Makefile".into(),
        "release:\n\tcargo build --release\ntest:\n\tcargo test --features doubles\n\
         wasm:\n\tcargo build -p rw-aero --profile wasm --target wasm32-unknown-unknown\n"
            .into(),
    ));
    // Panic: an aborting profile that only wasm32 builds use is allowed.
    f.push((
        ".cargo/config.toml".into(),
        "[profile.wasm]\ninherits = \"release\"\npanic = \"abort\"\n".into(),
    ));
    f.push((
        "tests/oracle/denylist.or.txt".into(),
        format!("# oracle export\n{ORACLE_DENY_CLASS}\n"),
    ));
    motor(&mut f, "RW_T1G.rse", "<engine-database/>\n", None);
    // Shipped binaries with plain provenance (target/ is ignored, not listed).
    f.push((
        "target/release/rocketwright".into(),
        format!("\0{}cea;\0", prov()),
    ));
    f.push((
        "target/rw-plain/rocketwright".into(),
        format!("\0{};\0", prov()),
    ));
    f
}

/// The rw-cli provenance prefix, assembled at run time.
fn prov() -> String {
    String::from_utf8_lossy(super::PROVENANCE_PREFIX).into_owned()
}

fn bad_fixture() -> Files {
    let mut f = Files::new();
    let pkg = &builtin_denylist()[1];
    let aero_lib = format!(
        "//! Pure physics.\n\
         // after {pkg}.aerodynamics\n\
         pub fn uncited() {{}}\n\n\
         /// cite: nobody2099 eq 1 p 1\n\
         pub fn unknown_lit() {{}}\n\n\
         /// cite: niskanen2013 page 4\n\
         pub fn malformed() {{}}\n\n\
         // {pf} Bogus (GPL-3.0) Thing.java\n\
         pub fn from_gpl() {{}}\n",
        pf = pf()
    );
    // Layering: a pure crate on a native one; a second crate that names the
    // boolean kernel (as a dev-dependency, which no normal tree shows); the
    // contract crate reaching the solid layer; and a thread pool under the
    // solid layer.
    let kernel = super::KERNEL_CRATE;
    common(
        &mut f,
        &["rw-aero", "rw-project", "rw-api", "rw-part"],
        &format!(
            "[package]\nname = \"rw-aero\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n\
             [features]\ndefault = [\"doubles\"]\ndoubles = []\n\n\
             [dependencies]\nrw-project = {{ path = \"../rw-project\" }}\n\n\
             [dev-dependencies]\n{kernel} = {{ path = \"../../third_party/{kernel}\" }}\n"
        ),
        "[package]\nname = \"rw-project\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n",
        &aero_lib,
    );
    solid_crate(&mut f, "rayon = { path = \"../../third_party/rayon\" }\n");
    stand_in(&mut f, kernel, "");
    stand_in(&mut f, "rayon", "");
    // Under cad/: a GPL package, one with no licence, and a banned one. The
    // shared crate is pure by name, so its native dependency is a layering
    // finding.
    cad_workspace(
        &mut f,
        &[
            "third_party/gpl-only",
            "third_party/unlicensed",
            "third_party/occt-capi",
        ],
        "rw-project = { path = \"../rw-project\" }\n",
    );
    stand_in(&mut f, "gpl-only", "license = \"GPL-3.0-only\"\n");
    stand_in(&mut f, "unlicensed", "");
    stand_in(&mut f, "occt-capi", "license = \"MIT\"\n");
    f.push((
        "crates/rw-api/Cargo.toml".into(),
        "[package]\nname = \"rw-api\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n\
         [dependencies]\nrw-solid = { path = \"../rw-solid\" }\n"
            .into(),
    ));
    f.push((
        "crates/rw-api/src/lib.rs".into(),
        "//! Contract crate.\n".into(),
    ));
    f.push((
        "tests/oracle/denylist.or.txt".into(),
        format!("{ORACLE_DENY_CLASS}\n"),
    ));
    f.push((
        "app/src/model.ts".into(),
        format!("export class {DENY_CLASS} {{}}\nconst x = new {ORACLE_DENY_CLASS}();\n"),
    ));
    f.push(("fixtures/case1/rocket.ork".into(), "<ork/>\n".into()));
    // Denylist: a file named after a denylisted class.
    f.push((format!("app/src/{DENY_CLASS}.ts"), "export {};\n".into()));
    // Notice: a ported file the RocketPy row does not list, a note with no
    // license, and (NOTICE override below) a listed path that does not exist.
    f.push((
        "app/src/ported.ts".into(),
        format!(
            "// {pf} RocketPy (MIT) rocketpy/x.py:g\n// {pf} elsewhere\nexport {{}};\n",
            pf = pf()
        ),
    ));
    // Notice: C++ is scanned too (the STEP kernel's shim is C++).
    f.push((
        "crates/rw-project/cpp/shim.cpp".into(),
        format!("// {pf} somewhere\nint shim() {{ return 0; }}\n", pf = pf()),
    ));
    f.push((
        "NOTICE.md".into(),
        "# NOTICE\n\n## Ported source code\n\n| Project | License | Upstream | Used in |\n|---|---|---|---|\n| RocketPy | MIT | x | `crates/rw-aero/`, `crates/{gone,rw-aero/src/lib}.rs` |\n".into(),
    ));
    // Citation: an unclassified crate (which also names the upstream CAD
    // kernel outside cad/, under another name) and a bad lit-id in a non-physics crate.
    f.push((
        "crates/rw-mystery/Cargo.toml".into(),
        "[package]\nname = \"rw-mystery\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [target.'cfg(unix)'.dev-dependencies]\nkernel = { package = \"solidcraft-kernel\", version = \"1\" }\n"
            .into(),
    ));
    f.push((
        "crates/rw-project/src/lib.rs".into(),
        "//! Native crate.\n/// cite: nobody2099 eq 1 p 1\npub fn open() {}\n".into(),
    ));
    f.push((
        "Makefile".into(),
        "release:\n\tcargo build --release --features rw-aero/doubles\n".into(),
    ));
    // Panic: the release profile aborts, so a kernel panic would kill the sidecar.
    f.push((
        ".cargo/config.toml".into(),
        "[profile.release]\npanic = \"abort\"\n".into(),
    ));
    motor(
        &mut f,
        "RW_T2G.rse",
        "<engine-database/>\n",
        Some(&"0".repeat(64)),
    );
    // A doubles release binary and a dev-app binary without provenance.
    f.push((
        "target/release/rocketwright".into(),
        format!("\0{}doubles;\0", prov()),
    ));
    f.push(("target/rw-plain/rocketwright".into(), "\0old\0".into()));
    f
}

fn materialize(dir: &Path, files: &Files) -> Result<(), String> {
    for (rel, body) in files {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&p, body).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    for args in [&["init", "-q"][..], &["add", "-A"][..]] {
        let st = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .map_err(|e| format!("git: {e}"))?;
        if !st.success() {
            return Err(format!("git {args:?} failed in {}", dir.display()));
        }
    }
    Ok(())
}

fn exit_code_of_audit(dir: &Path) -> Result<i32, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let out = Command::new(exe)
        .env_remove("CARGO_TARGET_DIR")
        .args(["audit", "--root"])
        .arg(dir)
        .output()
        .map_err(|e| format!("spawn audit: {e}"))?;
    Ok(out.status.code().unwrap_or(-1))
}

fn self_test_in(base: &Path) -> Result<(), String> {
    let good = base.join("good");
    let bad = base.join("bad");
    materialize(&good, &good_fixture())?;
    materialize(&bad, &bad_fixture())?;

    let gf = run(&good, Scope::All);
    if !gf.is_empty() {
        let list: Vec<String> = gf.iter().map(ToString::to_string).collect();
        return Err(format!(
            "good fixture should pass but has findings:\n  {}",
            list.join("\n  ")
        ));
    }
    let bf = run(&bad, Scope::All);
    for f in &bf {
        println!("  bad fixture: {f}");
    }
    let seen: BTreeSet<Check> = bf.iter().map(|f| f.check).collect();
    let missing: Vec<&str> = Check::ALL
        .iter()
        .filter(|c| !seen.contains(c))
        .map(|c| c.name())
        .collect();
    if !missing.is_empty() {
        return Err(format!("bad fixture did not trip: {}", missing.join(", ")));
    }
    let expect = [
        (Check::Denylist, 4), // package root, denylist class, oracle class, file name
        (Check::Citation, 5), // uncited, unknown lit-id, malformed, unclassified crate, non-physics cite
        // Bogus project, unlisted file, no license (TypeScript and C++), stale NOTICE path
        (Check::Notice, 5),
        // rw-aero and rw-part -> rw-project; rw-aero names the kernel; rw-api reaches
        // rw-solid, the kernel, and (once, at the first pure crate that
        // reaches it) the thread pool
        (Check::Layering, 6),
        (Check::Doubles, 4), // default feature, release command, doubles binary, unmarked binary
        (Check::Ork, 1),     // tracked .ork (the ignored cache copy is fine)
        (Check::MotorProvenance, 1), // wrong sha256
        (Check::Panic, 1),   // release profile aborts (bench inherits it: one finding)
        (Check::Upstream, 1), // renamed kernel dependency outside cad/
        (Check::Licence, 2), // GPL only, no licence
        (Check::Banned, 1),  // OpenCascade backend
    ];
    for (check, n) in expect {
        let got = bf.iter().filter(|f| f.check == check).count();
        if got != n {
            return Err(format!(
                "bad fixture: expected {n} {} finding(s), got {got}",
                check.name()
            ));
        }
    }
    let cit = run(&bad, Scope::CitationsOnly);
    if cit.iter().any(|f| f.check != Check::Citation) || cit.len() != 5 {
        return Err(format!(
            "--citations-only on bad fixture returned {} unexpected finding(s)",
            cit.len()
        ));
    }
    let (g, b) = (exit_code_of_audit(&good)?, exit_code_of_audit(&bad)?);
    if g != 0 || b != 1 {
        return Err(format!(
            "`xtask audit --root` exit codes: good={g} (want 0), bad={b} (want 1)"
        ));
    }
    println!(
        "  good fixture: 0 findings, exit 0; bad fixture: {} findings, exit 1",
        bf.len()
    );
    Ok(())
}

pub fn run_self_test() -> ExitCode {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base: PathBuf =
        std::env::temp_dir().join(format!("rw-audit-selftest-{}-{nanos}", std::process::id()));
    let result = self_test_in(&base);
    match result {
        Ok(()) => {
            let _ = std::fs::remove_dir_all(&base);
            println!("xtask audit --self-test: ok");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!(
                "xtask audit --self-test: FAILED: {e}\n  fixtures kept at {}",
                base.display()
            );
            ExitCode::FAILURE
        }
    }
}
