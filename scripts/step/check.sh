#!/usr/bin/env bash
# The STEP kernel check (the `step` CI job; R9.9): builds crates/rw-occt-sys
# with its `step` feature against the OpenCascade install `make occt` made,
# and proves what a plain `cargo test` cannot.
#
#   scripts/step/check.sh [<out dir>]     (default target/step)
#
# The out folder must be new, empty, or one this script stamped (see
# out-dir.sh); in it the script replaces only its own run1/, run2/, probe/,
# logs and report.
#
# 1. Lints the crate with the feature on.
# 2. Runs the crate's tests twice: the ten reference solids (tests/cases.rs,
#    trees lowered by rw-solid), the failure probes, the kit's lowered
#    programs, a subprocess test that the kernel prints nothing, and the
#    sweep of every exportable part (tests/sweep.rs: over 2,000 solids, each
#    against its mesh's volume, R9.6). Each run is its own process writing
#    the ten STEP files to <out>/run1 and <out>/run2; the two must hold the
#    same file list and the same bytes (the kernel keeps process-wide
#    counters). The second run is for that comparison, so its sweep takes
#    the printable kit's own parts only (RW_SWEEP_ONLY): the full sweep is
#    about three minutes on an Apple M4 and judges nothing twice.
# 3. Builds the linked probe with and without the kernel, strips copies, and
#    records both sizes and the difference against the 20 MB budget (a
#    warning, not a failure: the budget is enforced on the shipped binary,
#    by scripts/step/binary.sh).
#    Also records where the bytes are: the stripped probe's sections, and
#    the linker's map summed by archive (probe/sections.txt, archives.txt).
#    On Linux one more link, for information only, measures the probe with
#    packed relative relocations, and the newest glibc version it asks for.
# 4. Runs the probe: anything on stdout that is not its own, or anything on
#    stderr, came from the kernel and fails the check.
# 5. Lists the probe's shared libraries. Static linking (the default) must
#    leave only system libraries: on Linux no libstdc++ and nothing beyond
#    glibc and libgcc_s, which every Rust binary there already loads; on macOS
#    only libc++ and libSystem.
# 6. The product with the feature: lints rw-project and rw-cli with `step`,
#    runs the session's STEP dispatch tests (src/step_dispatch.rs: one
#    process exporting twice, each kit part against its mesh), the part
#    export's suites of the session (src/export_parts/tests.rs) and the CLI
#    (tests/export_parts.rs), which must hold in both builds, and the CLI's
#    STEP cases (tests/export_step.rs: closed forms to 1e-6, faces per
#    surface type, R9.1's header, byte-identical exports, a loose merge, one
#    case per STEP error), and the CLI's merge sweep
#    (tests/export_merges.rs: every template's and fixture's fin set, lug,
#    button and inner part merged, in STL, 3MF and STEP), and the committed
#    sha256 and volume of every exportable part's STEP file
#    (tests/export_step_golden.rs; its log holds this platform's lines).
#    Debug profile, so it shares the build `make bin-step` makes.
#
# Reads RW_OCCT_ROOT and RW_OCCT_LINK as the crate's build script does. The
# report goes to stdout and, in CI, to the job summary.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
cd "$root"
default_out=$root/target/step
out=${1:-$default_out}
link=${RW_OCCT_LINK:-static}
cargo=${CARGO:-cargo}
budget=20000000

say() { printf 'step: %s\n' "$*"; }
die() { printf 'step: %s\n' "$*" >&2; exit 1; }

# The out folder is checked to be this script's before anything in it is
# deleted.
# shellcheck source=scripts/step/out-dir.sh
. "$root/scripts/step/out-dir.sh"
out=$(claim_out_dir "$out" scripts/step/check.sh "$default_out") || exit 1
rm -rf "$out/run1" "$out/run2" "$out/probe"
mkdir -p "$out/probe"
report=$out/report.md
: > "$report"
note() { printf '%s\n' "$*" | tee -a "$report"; }

say "clippy with the step feature"
"$cargo" clippy -p rw-occt-sys --features step --all-targets --release -- -D warnings

for run in run1 run2; do
  if [ "$run" = run1 ]; then
    say "the tests, $run, with the full sweep"
    only=${RW_SWEEP_ONLY:-}
  else
    say "the tests, $run, for determinism, with the kit's parts of the sweep"
    only=fixtures/printable-kit
  fi
  started=$(date +%s)
  RW_SWEEP_ONLY="$only" RW_STEP_CASES_OUT="$out/$run" \
    "$cargo" test -p rw-occt-sys --features step --release -- --nocapture --test-threads=1 \
    2>&1 | tee "$out/$run.log"
  say "$run took $(($(date +%s) - started)) s"
done

cases="body-with-tab-slots fin-with-tab ring-with-vent-holes fin-can-merged nose fin-airfoil boattail ring-tangent-hole tube-flush-cut button-on-tube"
want=$(for c in $cases; do echo "$c.step"; done | sort)
for run in run1 run2; do
  got=$(find "$out/$run" -maxdepth 1 -type f -exec basename {} \; | sort)
  [ "$got" = "$want" ] || die "$run holds: $(echo "$got" | tr '\n' ' '); wanted: $(echo "$want" | tr '\n' ' ')"
done
for c in $cases; do
  cmp -s "$out/run1/$c.step" "$out/run2/$c.step" || die "$c.step differs between the two runs"
done
say "two runs, the same ten files, byte for byte"

note "## STEP kernel on $(uname -s) $(uname -m), $link"
note ""
note '```'
# The test harness prints its own "test <name> ..." before each line.
sed -n 's/^.*\(OpenCascade [0-9][0-9.]*\)$/\1/p; s/^.*\(case [a-z-]*: built in .*\)$/\1/p' "$out/run1.log" | tee -a "$report"
note '```'

say "the probe, without and with the kernel"
target_dir=$("$cargo" metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
[ -n "$target_dir" ] || die "cannot read cargo's target directory"
"$cargo" build --release -p rw-occt-sys --example probe
cp "$target_dir/release/examples/probe" "$out/probe/probe-plain"
case "$(uname -s)" in
  Darwin)
    strip_args=(-x)
    map_arg="-Wl,-map,$out/probe/link.map"
    ;;
  *)
    strip_args=(--strip-unneeded)
    map_arg="-Wl,-Map=$out/probe/link.map"
    ;;
esac
size_of() { wc -c < "$1" | tr -d ' '; }
stripped() {
  cp "$out/probe/probe-$1" "$out/probe/probe-$1.stripped"
  strip "${strip_args[@]}" "$out/probe/probe-$1.stripped"
  size_of "$out/probe/probe-$1.stripped"
}

# For information, Linux and static only: the same probe linked with packed
# relative relocations (DT_RELR), which shrinks the table the loader walks to
# relocate every vtable. A binary linked so needs glibc 2.36 to start, so it
# is a decision for the shipped binary, not a default here. First, so that
# the build left in target/ is the plain one.
relr=""
if [ "$(uname -s)" = Linux ] && [ "$link" = static ]; then
  if "$cargo" rustc --release -p rw-occt-sys --features step --example probe -- \
    -C link-arg=-Wl,-z,pack-relative-relocs; then
    cp "$target_dir/release/examples/probe" "$out/probe/probe-relr"
    relr=$(stripped relr)
  else
    say "the linker does not pack relative relocations; skipped"
  fi
fi

# The linker also writes its map, which does not change the binary.
"$cargo" rustc --release -p rw-occt-sys --features step --example probe -- -C "link-arg=$map_arg"
cp "$target_dir/release/examples/probe" "$out/probe/probe-step"

plain=$(stripped plain)
step=$(stripped step)
growth=$((step - plain))
note ""
note "| Probe, stripped | bytes |"
note "|---|---|"
note "| without the kernel | $plain |"
note "| with the kernel | $step |"
note "| the kernel adds | $growth (budget $budget) |"
if [ -n "$relr" ]; then
  note "| the kernel adds, with packed relative relocations (not the default) | $((relr - plain)) |"
fi
if [ "$growth" -gt "$budget" ]; then
  echo "::warning::the STEP kernel adds $growth bytes to a stripped probe, over the $budget byte budget (R9.9)"
fi

# Where the bytes are. None of this can fail the check: it is a reading for
# whoever next has to make the kernel smaller.
{
  case "$(uname -s)" in
    Darwin) size -m "$out/probe/probe-step.stripped" | grep -v -e __PAGEZERO -e '^total' ;;
    *) size -A "$out/probe/probe-step.stripped" ;;
  esac
} > "$out/probe/sections.txt" 2> /dev/null || true
awk -f "$root/scripts/step/link-map-archives.awk" "$out/probe/link.map" 2> /dev/null \
  | sort -rn > "$out/probe/archives.txt" || true
note ""
note "Sections of the stripped probe over 100 kB:"
note ""
note '```'
awk '{ for (i = 1; i <= NF; i++) if ($i ~ /^[0-9]+$/) { if ($i + 0 >= 100000) print; break } }' \
  "$out/probe/sections.txt" | tee -a "$report"
note '```'
note ""
note "Bytes linked from each archive (the linker's map, twelve largest):"
note ""
note '```'
head -n 12 "$out/probe/archives.txt" | tee -a "$report"
note '```'
if [ "$(uname -s)" = Linux ] && command -v objdump > /dev/null 2>&1; then
  glibc=$(objdump -T "$out/probe/probe-step" 2> /dev/null | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -n 1 || true)
  note ""
  note "Newest glibc symbol version the probe asks for: ${glibc:-unknown}"
fi

"$out/probe/probe-step.stripped" "$out/probe/probe.step" > "$out/probe/stdout.txt" 2> "$out/probe/stderr.txt" \
  || { cat "$out/probe/stdout.txt" "$out/probe/stderr.txt"; die "the probe failed"; }
grep -q '^probe: ok$' "$out/probe/stdout.txt" || die "the probe did not finish"
if grep -v '^probe:' "$out/probe/stdout.txt" > "$out/probe/foreign.txt"; then
  cat "$out/probe/foreign.txt"
  die "the kernel wrote to stdout"
fi
[ ! -s "$out/probe/stderr.txt" ] || { cat "$out/probe/stderr.txt"; die "the kernel wrote to stderr"; }
say "the probe ran and the kernel printed nothing"

note ""
note "Shared libraries of the probe:"
note ""
note '```'
case "$(uname -s)" in
  Darwin)
    otool -L "$out/probe/probe-step" | sed 1d | awk '{print $1}' > "$out/probe/libs.txt"
    allowed='^(/usr/lib/libc\+\+\.1\.dylib|/usr/lib/libSystem\.B\.dylib)$'
    ;;
  *)
    ldd "$out/probe/probe-step" | awk '{print $1}' > "$out/probe/libs.txt"
    # glibc's own libraries, the loader, the vDSO, and libgcc_s.
    allowed='^(linux-vdso\.so\.1|(/lib[^ ]*/)?ld-linux[^ ]*\.so\.[0-9]+|libc\.so\.6|libm\.so\.6|libdl\.so\.2|libpthread\.so\.0|librt\.so\.1|libgcc_s\.so\.1)$'
    ;;
esac
tee -a "$report" < "$out/probe/libs.txt"
note '```'
if [ "$link" = static ]; then
  if grep -Ev "$allowed" "$out/probe/libs.txt" > "$out/probe/unexpected.txt"; then
    cat "$out/probe/unexpected.txt"
    die "a statically linked probe loads more than system libraries"
  fi
  say "the probe loads system libraries only"
fi

say "the product with the step feature"
"$cargo" clippy -p rw-project -p rw-cli --features rw-project/step,rw-cli/step --all-targets -- -D warnings
"$cargo" test -p rw-project --features step --lib step_dispatch
# The part export's own suites must hold in both builds, so they run here
# with the backend too (the plain build runs them in `cargo test`).
"$cargo" test -p rw-project --features step --lib export_parts
"$cargo" test -p rw-cli --features step --test export_parts
"$cargo" test -p rw-cli --features step --test export_step 2>&1 | tee "$out/export_step.log"
grep -q '^test result: ok\. [1-9]' "$out/export_step.log" || die "the CLI's STEP tests ran nothing"
"$cargo" test -p rw-cli --features step --test export_merges 2>&1 | tee "$out/export_merges.log"
grep -q '^test result: ok\. [1-9]' "$out/export_merges.log" || die "the CLI's merge sweep ran nothing"
"$cargo" test -p rw-cli --features step --test export_step_golden -- --nocapture 2>&1 | tee "$out/export_step_golden.log"
grep -q '^test result: ok\. [1-9]' "$out/export_step_golden.log" || die "the CLI's STEP goldens ran nothing"
say "STEP exports through the session and the CLI"

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then cat "$report" >> "$GITHUB_STEP_SUMMARY"; fi
say "report in $report"
