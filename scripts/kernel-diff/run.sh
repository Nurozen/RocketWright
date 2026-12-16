#!/usr/bin/env bash
# `make kernel-diff` (R7.8): rw-solid's mesh kernel against upstream Manifold.
#
#   scripts/kernel-diff/run.sh [<tree.json>...]   (default: every tree of
#                                                 crates/rw-solid/tests/trees/)
#
# Why it exists: the mesh kernel is `manifold-rust`, a port of the C++
# Manifold kernel 3.5.4 with one maintainer. Before adoption a spike ran it
# against the C++ kernel and found them in agreement (docs/dev/solid-kernel.md);
# nothing in the gates repeats that comparison. Rerun this whenever the
# `manifold-rust` pin in crates/rw-solid/Cargo.toml moves, and move PIN_VERSION
# below to the C++ release the new port follows.
#
# 1. Fetches the manifold-3d npm package (Apache-2.0, the C++ kernel built for
#    WebAssembly) at PIN_VERSION into target/kernel-diff/, checking the
#    tarball against PIN_INTEGRITY (npm's sha512 form). Fetched once; it is
#    never a dependency of the workspace or of app/, and nothing ships it.
# 2. Runs crates/rw-solid/examples/kernel_diff.rs over the trees: rw-solid's
#    measures of each, and the same tree with every leaf replaced by the
#    mesh rw-solid builds for it, so both kernels run the same booleans on
#    the same triangles.
# 3. Runs those programs through upstream (scripts/kernel-diff/compare.mjs)
#    and compares volume, area, bounding box and shell count within the
#    tolerances stated there. Prints a table; exits 1 on any difference.
#
# Needs: node, curl, tar, openssl. Not part of any gate.
set -euo pipefail

PIN_VERSION=3.5.4
PIN_INTEGRITY=sha512-WWsme5HabwLHVcWPHT9m+s7mdmDVSEvCny+uXH1E7jEc8FbFUgM75C3Dh6NVw57Eeh3Ow7+xHCuXfxDMOemi9A==

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
cd "$root"
cargo=${CARGO:-cargo}
out=$root/target/kernel-diff
pkg=$out/manifold-3d-$PIN_VERSION

say() { printf 'kernel-diff: %s\n' "$*" >&2; }
die() { say "$*"; exit 2; }

for tool in node curl tar openssl; do
  command -v "$tool" > /dev/null 2>&1 || die "needs $tool"
done
mkdir -p "$out"

if [ ! -f "$pkg/.verified" ]; then
  url=https://registry.npmjs.org/manifold-3d/-/manifold-3d-$PIN_VERSION.tgz
  tgz=$out/manifold-3d-$PIN_VERSION.tgz
  say "fetching $url"
  curl -fsSL --retry 3 --connect-timeout 30 -o "$tgz.part" "$url" || die "download failed"
  got=sha512-$(openssl dgst -sha512 -binary "$tgz.part" | openssl base64 -A)
  if [ "$got" != "$PIN_INTEGRITY" ]; then
    rm -f "$tgz.part"
    die "manifold-3d $PIN_VERSION: integrity $got, pinned $PIN_INTEGRITY"
  fi
  mv "$tgz.part" "$tgz"
  rm -rf "$pkg"
  mkdir -p "$pkg"
  tar -xzf "$tgz" -C "$pkg" --strip-components 1
  touch "$pkg/.verified"
fi
[ -f "$pkg/manifold.js" ] || die "$pkg holds no manifold.js"

if [ "$#" -eq 0 ]; then
  set -- crates/rw-solid/tests/trees/*.json
fi
say "rw-solid on $# trees"
"$cargo" run --quiet -p rw-solid --example kernel_diff -- "$@" > "$out/rw.json"
say "upstream manifold-3d $PIN_VERSION on the same programs"
node scripts/kernel-diff/compare.mjs "$pkg/manifold.js" "$out/rw.json"
