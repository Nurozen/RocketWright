#!/usr/bin/env bash
# The STEP kernel check (the `step` CI job; R9.9): builds crates/rw-occt-sys
# with its `step` feature against the OpenCascade install `make occt` made,
# and proves what a plain `cargo test` cannot.
#
#   scripts/step/check.sh [<out dir>]     (default target/step)
#
# 1. Lints the crate with the feature on.
# 2. Runs the ten reference solids twice, each run in its own process writing
#    its STEP files to <out>/run1 and <out>/run2, and requires the same file
#    list and the same bytes (the kernel keeps process-wide counters).
# 3. Builds the linked probe with and without the kernel, strips copies, and
#    records both sizes and the difference against the 20 MB budget (a
#    warning, not a failure: the budget is enforced on the shipped binary).
# 4. Runs the probe: anything on stdout that is not its own, or anything on
#    stderr, came from the kernel and fails the check.
# 5. Lists the probe's shared libraries. Static linking (the default) must
#    leave only system libraries: on Linux no libstdc++ and nothing beyond
#    glibc and libgcc_s, which every Rust binary there already loads; on macOS
#    only libc++ and libSystem.
#
# Reads RW_OCCT_ROOT and RW_OCCT_LINK as the crate's build script does. The
# report goes to stdout and, in CI, to the job summary.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
cd "$root"
out=${1:-$root/target/step}
link=${RW_OCCT_LINK:-static}
cargo=${CARGO:-cargo}
budget=20000000

say() { printf 'step: %s\n' "$*"; }
die() { printf 'step: %s\n' "$*" >&2; exit 1; }

mkdir -p "$out"
out=$(cd "$out" && pwd -P)
rm -rf "$out/run1" "$out/run2" "$out/probe"
mkdir -p "$out/probe"
report=$out/report.md
: > "$report"
note() { printf '%s\n' "$*" | tee -a "$report"; }

say "clippy with the step feature"
"$cargo" clippy -p rw-occt-sys --features step --all-targets --release -- -D warnings

for run in run1 run2; do
  say "the ten cases, $run"
  RW_STEP_CASES_OUT="$out/$run" "$cargo" test -p rw-occt-sys --features step --release -- --nocapture --test-threads=1 \
    2>&1 | tee "$out/$run.log"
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
"$cargo" build --release -p rw-occt-sys --features step --example probe
cp "$target_dir/release/examples/probe" "$out/probe/probe-step"

case "$(uname -s)" in
  Darwin) strip_args=(-x) ;;
  *) strip_args=(--strip-unneeded) ;;
esac
size_of() { wc -c < "$1" | tr -d ' '; }
for p in plain step; do
  cp "$out/probe/probe-$p" "$out/probe/probe-$p.stripped"
  strip "${strip_args[@]}" "$out/probe/probe-$p.stripped"
done
plain=$(size_of "$out/probe/probe-plain.stripped")
step=$(size_of "$out/probe/probe-step.stripped")
growth=$((step - plain))
note ""
note "| Probe, stripped | bytes |"
note "|---|---|"
note "| without the kernel | $plain |"
note "| with the kernel | $step |"
note "| the kernel adds | $growth (budget $budget) |"
if [ "$growth" -gt "$budget" ]; then
  echo "::warning::the STEP kernel adds $growth bytes to a stripped probe, over the $budget byte budget (R9.9)"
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

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then cat "$report" >> "$GITHUB_STEP_SUMMARY"; fi
say "report in $report"
