#!/bin/sh
# Builds the lit rocket's four parts and their variants with the CAD kernel and
# has the print judge compare each with its gold part. One line per part; ends
# with 1 when one of them failed.
#
#   scripts/cad/checkpoint-a.sh [OUT_DIR]
#
# Needs the kernel (`make cad-fetch`) and what the judge needs
# (tests/bar/cad/README.md). The files and the judge's full report stay in
# OUT_DIR, by default a new folder under /tmp. RW_CAD_PART names a shell tool
# (cad/crates/rw-cad/examples/part.rs) that is already built.
set -u
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$(mktemp -d /tmp/rw-checkpoint-a.XXXXXX)}
docs="$root/crates/rw-part/tests/data"
mkdir -p "$out" || exit 2
out=$(cd "$out" && pwd)

part=${RW_CAD_PART:-}
if [ -z "$part" ]; then
  # rustup picks the kernel's compiler by the folder cargo runs in. Unoptimised
  # for the reason scripts/cad/test.sh gives.
  (cd "$root/cad" && cargo rustc --release --locked -p rw-cad --example part -- -C opt-level=0) || exit 2
  target=$(cd "$root/cad" && cargo metadata --format-version 1 --no-deps --locked |
    sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
  part="$target/release/examples/part"
fi

failed=0
# one GOLD DOCUMENT [NAME=VALUE]
one() {
  gold=$1 doc=$2
  shift 2
  dir="$out/$gold"
  rm -rf "$dir"
  mkdir -p "$dir"
  if ! "$part" "$docs/$doc.part.toml" "$dir" "$@" >"$dir/build.txt" 2>&1; then
    echo "FAIL  $gold: not built: $(head -1 "$dir/build.txt")"
    failed=1
    return
  fi
  "$root/tests/bar/cad/judge.sh" --gold "$gold" --step "$dir/$doc.step" --stl "$dir/$doc.stl" \
    >"$dir/judge.txt" 2>&1
  case $? in
    0) echo "pass  $gold" ;;
    1) echo "FAIL  $gold: see $dir/judge.txt"; failed=1 ;;
    *) echo "FAIL  $gold: the judge could not run, see $dir/judge.txt"; failed=1 ;;
  esac
}

one led led
one light-strip light_strip
one light-strip-n12 light_strip "led_count=12"
one carrier carrier_tube
one carrier-wirehole-20 carrier_tube "Wire hole position/Wire hole from end=20 mm"
one sled electronics_sled
one sled-L170 electronics_sled "sled_length=170 mm"
one sled-walls-24 electronics_sled "wall_height=24 mm"
one sled-switch-10 electronics_sled "Switch position/Switch hole from end=10 mm"
one sled-third-slot electronics_sled_third_slot
echo "files in $out"
exit $failed
