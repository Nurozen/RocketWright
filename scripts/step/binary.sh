#!/usr/bin/env bash
# R9.9 on the binary that ships (the `step` CI job, after check.sh): the
# release CLI built with and without the STEP backend, side by side.
#
#   scripts/step/binary.sh [<out dir>]     (default target/step/binary)
#
# The out folder must be new, empty, or one this script stamped (see
# out-dir.sh).
#
# 1. Builds `rocketwright` in release with `--features step`, then without,
#    and copies each aside (the plain build last, so target/release holds
#    what a plain `cargo build --release` leaves). Each `--version` must name
#    `step` exactly when the backend is in.
# 2. Strips copies as a release would (`strip -x` on macOS,
#    `--strip-unneeded` on Linux) and fails when the backend adds more than
#    20 MB (20,000,000 bytes) to the stripped binary.
# 3. Lists the step binary's shared libraries and fails on any that is not
#    the system's: on macOS only /usr/lib and /System/Library; on Linux only
#    glibc's own libraries, the loader, the vDSO and libgcc_s, so no
#    libstdc++ (linked statically, deviation 25) and no OpenCascade library.
#    Nothing the backend adds may be loaded that the plain binary does not
#    load, except libc++ on macOS, which is part of the system.
# 4. Runs the stripped step binary on a STEP export of the printable kit's
#    fin: it must succeed and print nothing on stderr.
#
# Reads RW_OCCT_ROOT and RW_OCCT_LINK as the crate's build script does; with
# RW_OCCT_LINK=shared the library check is skipped (the libraries sit beside
# the binary then, `make check-step-shared`). The report goes to stdout and,
# in CI, to the job summary.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
cd "$root"
default_out=$root/target/step/binary
out=${1:-$default_out}
link=${RW_OCCT_LINK:-static}
cargo=${CARGO:-cargo}
budget=20000000

say() { printf 'step-binary: %s\n' "$*"; }
die() { printf 'step-binary: %s\n' "$*" >&2; exit 1; }

# The out folder is checked to be this script's before anything in it is
# deleted, and only the files this script writes are removed.
# shellcheck source=scripts/step/out-dir.sh
. "$root/scripts/step/out-dir.sh"
out=$(claim_out_dir "$out" scripts/step/binary.sh "$default_out") || exit 1
for kind in step plain; do rm -f "$out/rocketwright-$kind" "$out/rocketwright-$kind.stripped"; done
for name in libs-step libs-plain unexpected added export-stdout export-stderr; do rm -f "$out/$name.txt"; done
report=$out/report.md
: > "$report"
note() { printf '%s\n' "$*" | tee -a "$report"; }

target_dir=$("$cargo" metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
[ -n "$target_dir" ] || die "cannot read cargo's target directory"

case "$(uname -s)" in
  Darwin) strip_args=(-x) ;;
  *) strip_args=(--strip-unneeded) ;;
esac
size_of() { wc -c < "$1" | tr -d ' '; }

for kind in step plain; do
  started=$(date +%s)
  if [ "$kind" = step ]; then
    say "the release CLI with the STEP backend"
    "$cargo" build --release -p rw-cli --features step
  else
    say "the release CLI without it"
    "$cargo" build --release -p rw-cli
  fi
  cp "$target_dir/release/rocketwright" "$out/rocketwright-$kind"
  say "built in $(($(date +%s) - started)) s"
  version=$("$out/rocketwright-$kind" --version)
  case "$kind:$version" in
    step:*step*) ;;
    plain:*step*) die "the plain build names step: $version" ;;
    step:*) die "the step build does not name step: $version" ;;
  esac
  cp "$out/rocketwright-$kind" "$out/rocketwright-$kind.stripped"
  strip "${strip_args[@]}" "$out/rocketwright-$kind.stripped"
done

plain=$(size_of "$out/rocketwright-plain.stripped")
step=$(size_of "$out/rocketwright-step.stripped")
growth=$((step - plain))
note "## The shipped binary on $(uname -s) $(uname -m), $link"
note ""
note "| rocketwright, release, stripped | bytes |"
note "|---|---|"
note "| without STEP | $plain |"
note "| with STEP | $step |"
note "| STEP adds | $growth (limit $budget) |"
if [ "$growth" -gt "$budget" ]; then
  echo "::error::the STEP backend adds $growth bytes to the stripped rocketwright, over the $budget byte limit (R9.9)"
  die "STEP adds $growth bytes, over the $budget byte limit"
fi
say "STEP adds $growth bytes to the stripped binary (limit $budget)"

libs() {
  case "$(uname -s)" in
    Darwin) otool -L "$1" | sed 1d | awk '{print $1}' ;;
    *) ldd "$1" | awk '{print $1}' ;;
  esac
}
libs "$out/rocketwright-step.stripped" | sort -u > "$out/libs-step.txt"
libs "$out/rocketwright-plain.stripped" | sort -u > "$out/libs-plain.txt"
note ""
note "Shared libraries of rocketwright with STEP:"
note ""
note '```'
tee -a "$report" < "$out/libs-step.txt"
note '```'
if [ "$link" = static ]; then
  case "$(uname -s)" in
    Darwin)
      system='^(/usr/lib/[^/]+\.dylib|/System/Library/Frameworks/[^ ]+)$'
      extra_ok='^/usr/lib/libc\+\+\.1\.dylib$'
      ;;
    *)
      system='^(linux-vdso\.so\.1|(/lib[^ ]*/)?ld-linux[^ ]*\.so\.[0-9]+|libc\.so\.6|libm\.so\.6|libdl\.so\.2|libpthread\.so\.0|librt\.so\.1|libgcc_s\.so\.1)$'
      extra_ok='^$'
      ;;
  esac
  if grep -Ev "$system" "$out/libs-step.txt" > "$out/unexpected.txt"; then
    cat "$out/unexpected.txt"
    die "rocketwright with STEP loads more than system libraries"
  fi
  comm -13 "$out/libs-plain.txt" "$out/libs-step.txt" > "$out/added.txt"
  if grep -Ev "$extra_ok" "$out/added.txt" > "$out/unexpected.txt"; then
    cat "$out/unexpected.txt"
    die "the STEP backend adds a shared library"
  fi
  say "rocketwright with STEP loads system libraries only"
else
  say "shared OpenCascade: the library check is make check-step-shared's"
fi

say "the stripped step binary exports a STEP part"
project=$(mktemp -d /tmp/rw-step-binary.XXXXXX)
trap 'rm -rf "$project"' EXIT
cp -R "$root/fixtures/printable-kit/." "$project/"
"$out/rocketwright-step.stripped" --project "$project" export step "$project/out/fins.step" \
  --component fins > "$out/export-stdout.txt" 2> "$out/export-stderr.txt" \
  || { cat "$out/export-stdout.txt" "$out/export-stderr.txt"; die "the export failed"; }
[ -s "$project/out/fins.step" ] || die "the export wrote no file"
[ ! -s "$out/export-stderr.txt" ] || { cat "$out/export-stderr.txt"; die "the export wrote to stderr"; }
say "the export wrote $(size_of "$project/out/fins.step") bytes and nothing on stderr"

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then cat "$report" >> "$GITHUB_STEP_SUMMARY"; fi
say "report in $report"
