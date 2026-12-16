#!/usr/bin/env bash
# `make check-step-shared` (R9.9, plan step 6.5): the STEP backend with
# OpenCascade as shared libraries, run from a relocated copy, against the
# static build's files. Kept as a CI job run by hand (ci.yml, `step-shared`),
# so the option does not rot.
#
#   scripts/step/shared.sh [<out dir>]     (default target/step/shared)
#
# The out folder must be new, empty, or one this script stamped (see
# out-dir.sh).
#
# 1. Builds, with RW_OCCT_LINK=shared and in a target dir of its own
#    (target/rw-occt-shared, so the static builds in target/ are not
#    rebuilt), the release test binaries check.sh runs (rw-occt-sys's
#    suites; rw-project's session tests; rw-cli's export_parts and
#    export_step) and the `rocketwright` binary.
# 2. Moves them into <out>/reloc, away from the tree that built them, and
#    stages the OpenCascade libraries beside them with
#    scripts/step/stage-shared.sh, which also drops the build's absolute run
#    path (patchelf on Linux, when installed).
# 3. Shows where the loader finds them: `otool -L` and the run paths on
#    macOS plus the libraries dyld loads (DYLD_PRINT_LIBRARIES), `ldd` on
#    Linux. Every OpenCascade library must come from <out>/reloc.
# 4. Runs the STEP tests from there, as check.sh does: rw-occt-sys (the ten
#    reference solids written to <out>/shared/cases, the failure probes, the
#    kit's programs, the quiet subprocess, the sweep), the session's
#    step_dispatch and export_parts tests, and the CLI's export_parts and
#    export_step suites with CARGO_BIN_EXE_rocketwright naming the relocated
#    binary (assert_cmd reads it at run time).
# 5. The static build, in target/ as `make package` and check.sh leave it:
#    the ten reference solids again, and the release CLI.
# 6. The B5 exports (spec B5: body, one fin, ring_fwd, body and fins merged,
#    nose, one airfoil fin, boattail) from the printable kit with each CLI,
#    in a clean environment (env -i, so no DYLD_ or LD_ path helps); all
#    seventeen files (ten solids, seven exports) must be byte-identical
#    between the two builds.
#
# RW_SWEEP_ONLY=<text> narrows the sweep as it does for check.sh.
# Needs both installs `make occt` builds (static and shared) under
# RW_OCCT_ROOT (default third_party/occt/install). The report goes to
# stdout and, in CI, to the job summary.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
cd "$root"
cargo=${CARGO:-cargo}
target=${CARGO_TARGET_DIR:-$root/target}
case "$target" in /*) ;; *) target=$root/$target ;; esac
default_out=$target/step/shared
out=${1:-$default_out}
occt_root=${RW_OCCT_ROOT:-$root/third_party/occt/install}
shared_target=$target/rw-occt-shared

say() { printf 'step-shared: %s\n' "$*"; }
die() { printf 'step-shared: %s\n' "$*" >&2; exit 1; }

# The out folder is checked to be this script's before anything in it is
# deleted.
# shellcheck source=scripts/step/out-dir.sh
. "$root/scripts/step/out-dir.sh"
out=$(claim_out_dir "$out" scripts/step/shared.sh "$default_out") || exit 1

for kind in static shared; do
  [ -f "$occt_root/$kind/include/opencascade/Standard_Version.hxx" ] \
    || die "no $kind OpenCascade install under $occt_root; run make occt (both kinds)"
done
command -v node > /dev/null || die "needs node (reads cargo's JSON messages)"
libdir=$(cd "$occt_root/shared/lib" && pwd -P)

rm -rf "$out/reloc" "$out/shared" "$out/static"
mkdir -p "$out/reloc" "$out/shared" "$out/static"
report=$out/report.md
: > "$report"
note() { printf '%s\n' "$*" | tee -a "$report"; }

# `<name> <path>` for each executable a `cargo test --no-run` or `cargo
# build` JSON stream reports: tests as <package>-<target>, binaries by name.
executables() {
  node -e '
    const lines = require("fs").readFileSync(0, "utf8").split("\n");
    for (const l of lines) {
      if (!l.startsWith("{")) continue;
      const m = JSON.parse(l);
      if (m.reason !== "compiler-artifact" || !m.executable) continue;
      const kind = m.target.kind[0];
      const pkg = require("path").basename(require("path").dirname(m.manifest_path));
      if (kind === "bin") console.log(m.target.name + " " + m.executable);
      else if (m.profile.test) console.log(pkg.replace(/-/g, "_") + "-" + m.target.name.replace(/-/g, "_") + " " + m.executable);
    }'
}

# ---- 1. the shared build -------------------------------------------------------------------
say "building with RW_OCCT_LINK=shared in $shared_target"
list=$out/executables.txt
shared_cargo() { CARGO_TARGET_DIR="$shared_target" RW_OCCT_LINK=shared "$cargo" "$@"; }
{
  shared_cargo test --release --no-run --message-format=json-render-diagnostics -p rw-occt-sys --features step --tests
  shared_cargo test --release --no-run --message-format=json-render-diagnostics -p rw-project --features step --lib
  shared_cargo test --release --no-run --message-format=json-render-diagnostics -p rw-cli --features step \
    --test export_parts --test export_step
  shared_cargo build --release --message-format=json-render-diagnostics -p rw-cli --features step --bin rocketwright
} | executables > "$list"

# ---- 2. relocated --------------------------------------------------------------------------
# Moved, not copied: a test that found its binary by the path it was built at
# would fail rather than quietly run the unrelocated one.
reloc=$out/reloc
names=()
while read -r name path; do
  case " ${names[*]-} " in *" $name "*) continue ;; esac
  [ -f "$path" ] || die "cargo reported $path, which is not there"
  mv -f "$path" "$reloc/$name"
  names+=("$name")
done < "$list"
for want in rocketwright rw_occt_sys-cases rw_project-rw_project rw_cli-export_step rw_cli-export_parts; do
  [ -f "$reloc/$want" ] || die "no $want among the built executables: ${names[*]}"
done
case "$("$reloc/rocketwright" --version)" in *step*) ;; *) die "the shared build's --version does not name step" ;; esac
# The CLI's test binaries only run `rocketwright` and link no OpenCascade;
# everything that does gets the libraries and a relative run path.
links_occt() {
  local deps
  case "$(uname -s)" in
    Darwin) deps=$(otool -L "$1") ;;
    *) deps=$(readelf -d "$1") ;;
  esac
  grep -q 'libTK' <<< "$deps"
}
staged=()
for n in "${names[@]}"; do
  if links_occt "$reloc/$n"; then staged+=("$reloc/$n"); fi
done
links_occt "$reloc/rocketwright" || die "the shared build's rocketwright links no OpenCascade library"
"$root/scripts/step/stage-shared.sh" "$libdir" "${staged[@]}"

# ---- 3. where the loader finds them --------------------------------------------------------
note "## STEP with shared OpenCascade on $(uname -s) $(uname -m)"
note ""
note "Relocated to \`$reloc\`; the install was \`$libdir\`."
note ""
note '```'
case "$(uname -s)" in
  Darwin)
    note "\$ otool -L rocketwright"
    otool -L "$reloc/rocketwright" | sed 1d | tee -a "$report"
    note "\$ otool -l rocketwright | LC_RPATH"
    otool -l "$reloc/rocketwright" | awk '/cmd LC_RPATH/ { getline; getline; print "         " $2 }' | tee -a "$report"
    note "\$ DYLD_PRINT_LIBRARIES=1 rocketwright --version | OpenCascade"
    loaded=$(cd / && env -i PATH=/usr/bin:/bin DYLD_PRINT_LIBRARIES=1 "$reloc/rocketwright" --version 2>&1 > /dev/null)
    grep 'libTK' <<< "$loaded" | sed 's/^dyld\[[0-9]*\]: /         /' | tee -a "$report"
    ;;
  *)
    note "\$ ldd rocketwright"
    ldd "$reloc/rocketwright" | tee -a "$report"
    loaded=$(ldd "$reloc/rocketwright")
    ;;
esac
note '```'
tk=$(grep -o '[^ 	]*/libTK[^ ]*' <<< "$loaded" | sort -u || true)
[ -n "$tk" ] || die "the relocated binary loads no OpenCascade library"
outside=$(grep -v "^$reloc/" <<< "$tk" || true)
[ -z "$outside" ] || die "OpenCascade loaded from outside $reloc: $outside"
say "every OpenCascade library ($(wc -l <<< "$tk" | tr -d ' ')) loads from $reloc"

# ---- 4. the STEP tests, relocated ----------------------------------------------------------
# From the package's directory, as `cargo test` runs them (some read
# fixtures relative to it); only the executables have moved.
run_test() {
  local exe=$1 dir
  shift
  dir=$root/crates/$(sed 's/-.*//; s/_/-/g' <<< "$exe")
  say "$exe $*"
  (cd "$dir" && "$reloc/$exe" "$@" --test-threads=1) 2>&1 | tee "$out/shared/$exe.log"
  # A failure exits non-zero, which fails the pipe; this catches a run of
  # nothing. quiet.rs has no harness and prints its one line itself.
  grep -Eq '^test result: ok\. [1-9]|^test [a-z_]+ \.\.\. ok$' "$out/shared/$exe.log" || die "$exe ran no test"
}
for n in "${names[@]}"; do
  case "$n" in
    rw_occt_sys-cases) RW_STEP_CASES_OUT="$out/shared/cases" run_test "$n" --nocapture ;;
    rw_occt_sys-*) run_test "$n" ;;
  esac
done
run_test rw_project-rw_project step_dispatch
run_test rw_project-rw_project export_parts
CARGO_BIN_EXE_rocketwright="$reloc/rocketwright" run_test rw_cli-export_parts
CARGO_BIN_EXE_rocketwright="$reloc/rocketwright" run_test rw_cli-export_step
say "the STEP tests pass from the relocated copy"

# ---- 5. the static build -------------------------------------------------------------------
# RW_OCCT_LINK unset, not `static`: the build scripts rerun when its value
# changes, and every other build in target/ leaves it unset.
say "the static build's reference files"
env -u RW_OCCT_LINK RW_STEP_CASES_OUT="$out/static/cases" \
  "$cargo" test --release -p rw-occt-sys --features step --test cases -- --test-threads=1 > "$out/static/cases.log" 2>&1 \
  || { tail -30 "$out/static/cases.log"; die "the static cases failed"; }
env -u RW_OCCT_LINK "$cargo" build --release -q -p rw-cli --features step --bin rocketwright
static_bin=$out/static/rocketwright
cp "$target/release/rocketwright" "$static_bin"
case "$("$static_bin" --version)" in *step*) ;; *) die "the static release CLI does not name step: another build replaced it; rerun" ;; esac
case "$(uname -s)" in
  Darwin) static_libs=$(otool -L "$static_bin") ;;
  *) static_libs=$(ldd "$static_bin") ;;
esac
! grep -q 'libTK' <<< "$static_libs" || die "target/release/rocketwright links OpenCascade dynamically; it is not the static build"

# ---- 6. byte for byte ----------------------------------------------------------------------
exports() {
  local rw=$1 dir=$2
  cp -R "$root/fixtures/printable-kit" "$dir"
  rm -rf "$dir/.rw" "$dir/out"
  mkdir -p "$dir/out"
  local spec name
  while IFS='|' read -r name spec; do
    # shellcheck disable=SC2086  # the component flags, split on purpose
    (cd "$dir" && env -i PATH=/usr/bin:/bin HOME="$dir" RW_OFFLINE=1 RW_CLOCK=2026-10-16T12:00:00Z RW_MOTOR_CACHE= \
      "$rw" --project "$dir" export step "$dir/out/$name" $spec > /dev/null 2> "$dir/out/$name.err") \
      || die "$(basename "$(dirname "$rw")")/rocketwright export step $name failed: $(cat "$dir/out/$name.err")"
    [ ! -s "$dir/out/$name.err" ] || die "export step $name wrote to stderr: $(cat "$dir/out/$name.err")"
    rm -f "$dir/out/$name.err"
  done << 'B5'
body.step|--component body
fins.step|--component fins
ring_fwd.step|--component ring_fwd
body-merged.step|--component body --component fins --merge
nose.step|--component nose
fins_airfoil.step|--component fins_airfoil
boattail.step|--component boattail
B5
}
say "the B5 exports from each build"
exports "$reloc/rocketwright" "$out/shared/kit"
exports "$static_bin" "$out/static/kit"

note ""
note "| File | bytes | shared = static |"
note "|---|---|---|"
same=0
for d in cases kit/out; do
  files=$(cd "$out/static/$d" && find . -type f -name '*.step' | sed 's|^\./||' | sort)
  shared_files=$(cd "$out/shared/$d" && find . -type f -name '*.step' | sed 's|^\./||' | sort)
  [ "$files" = "$shared_files" ] || die "$d: the builds wrote different files: static $(echo "$files" | tr '\n' ' '), shared $(echo "$shared_files" | tr '\n' ' ')"
  for f in $files; do
    if cmp -s "$out/static/$d/$f" "$out/shared/$d/$f"; then
      note "| $d/$f | $(wc -c < "$out/shared/$d/$f" | tr -d ' ') | yes |"
      same=$((same + 1))
    else
      note "| $d/$f | $(wc -c < "$out/shared/$d/$f" | tr -d ' ') | **no** |"
      die "$d/$f differs between the shared and the static build"
    fi
  done
done
[ "$same" -eq 17 ] || die "compared $same files; wanted 17 (ten reference solids, seven B5 exports)"
say "$same STEP files, byte-identical between the shared and the static build"

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then cat "$report" >> "$GITHUB_STEP_SUMMARY"; fi
say "report in $report"
