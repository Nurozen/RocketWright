#!/usr/bin/env bash
# B3 kit (M2.11, D8, D20): `make kit` -> dist/kit/
#
#   bin/rocketwright           release CLI with native CEA and the STEP backend
#                              (`--features cea,step`, D16; generic motor library and
#                              templates built in; OpenCascade linked statically, or with
#                              RW_OCCT_LINK=shared its libraries beside it in bin/)
#   bin/rw -> rocketwright
#   bin/rw-cad-worker          the CAD kernel's program, which the CLI finds beside itself
#   bin/rocketwright-render    launcher for the unsigned renderer app below
#   lib/RocketWright Render.app  electron-builder --dir build of apps/desktop/src/render-main.ts
#                              with the web bundle at Contents/Resources/app/web
#   share/rocketwright/cea/    thermo.lib + trans.lib, the relocatable NASA CEA databases the
#                              binary finds beside itself (`<bin>/../share/rocketwright/cea/`),
#                              so non-tabulated propellants (CEA species such as "N2O(L)") work
#   docs/                      docs/agents/{rocketwright-model,custom-parts,SKILL,diagnostics}.md
#   data/                      `A simple model rocket.ork` (copied from ../openrocket at build
#                              time), case1-generic.ork (the cached variant,
#                              tests/oracle/cache/), case1-generic.json (the golden)
#   LICENSE, NOTICE.md         the project licence (AGPL-3.0-or-later) and third-party notices
#   LICENSES/                  the repo's LICENSES/ texts (OpenCascade's LGPL-2.1 and its
#                              exception among them) plus NASA CEA's LICENSE and NOTICE (for
#                              the CEA databases)
#
# The .ork files are data only and never committed (D8; dist/ and the cache are
# gitignored). Any missing input fails the build, naming the file. Last, scripts/kit/test-kit.sh
# designs a custom N2O(L)/IPA(L) engine with the kit binary through native CEA and
# exports a STEP part.
# Needs the CAD worker `make cad-worker` builds, gfortran and cmake (the CEA build; docs/dev/environment.md) and the
# OpenCascade install `make occt` builds (RW_OCCT_ROOT and RW_OCCT_LINK, as
# crates/rw-occt-sys reads them).
#
# Env overrides:
#   RW_OPENROCKET   OpenRocket checkout (default: ../openrocket, then ../../openrocket)
#   RW_KIT_EXAMPLE  the example .ork      RW_KIT_VARIANT  the cached variant .ork
#   RW_KIT_OUT      output dir (default dist/kit)
#   RW_KIT_NO_REGEN=1  do not run the oracle's openrocket/oracle/regen-cache.sh first
#   RW_KIT_SKIP_APP=1  keep an existing renderer app (faster rebuilds of bin/docs/data)
#   RW_KIT_NO_DATA=1   no data/ dir and none of its inputs (the release kit built in CI,
#                      which has no OpenRocket checkout and no oracle cache)
#   RW_OCCT_ROOT       the OpenCascade install root (default third_party/occt/install)
#   RW_OCCT_LINK       static (default) or shared (R9.9: libraries staged beside bin/)
#   RW_PACKAGE_CAD_WORKER  the CAD worker to ship (default: `make cad-worker`'s build)
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd -P)
out=${RW_KIT_OUT:-$root/dist/kit}
cargo=${CARGO:-$(command -v "$HOME/.cargo/bin/cargo" || command -v cargo)}
target=${CARGO_TARGET_DIR:-$root/target}
app_name="RocketWright Render"

die() { echo "make kit: $*" >&2; exit 1; }

# ---- inputs (fail loudly before building anything) ---------------------------------------
openrocket=${RW_OPENROCKET:-}
if [ -z "$openrocket" ]; then
  for c in "$root/../openrocket" "$root/../../openrocket"; do
    if [ -d "$c/core" ]; then openrocket=$(cd "$c" && pwd -P); break; fi
  done
fi
example=${RW_KIT_EXAMPLE:-${openrocket:+$openrocket/core/src/main/resources/datafiles/examples/A simple model rocket.ork}}
variant=${RW_KIT_VARIANT:-$root/tests/oracle/cache/case1-generic.ork}
golden=$root/tests/oracle/case1-generic.json

no_data=${RW_KIT_NO_DATA:-}
# The oracle's regenerator refreshes the cached variant when the checkout has it (D8).
regen=${openrocket:+$openrocket/oracle/regen-cache.sh}
if [ "$no_data" != 1 ] && [ -z "${RW_KIT_VARIANT:-}" ] && [ "${RW_KIT_NO_REGEN:-}" != 1 ] && [ -n "$regen" ] && [ -x "$regen" ]; then
  echo "make kit: regenerating the cached variant ($regen)"
  mkdir -p "$root/tests/oracle/cache"
  "$regen" "$root" || echo "make kit: warning: $regen failed (exit $?)" >&2
fi

missing=()
if [ "$no_data" != 1 ]; then
  [ -n "$example" ] && [ -f "$example" ] || missing+=("${example:-A simple model rocket.ork (no OpenRocket checkout at ../openrocket; set RW_OPENROCKET or RW_KIT_EXAMPLE, or RW_KIT_NO_DATA=1)}")
  [ -f "$variant" ] || missing+=("$variant (the cached generic-curve variant; \`make parity\` or the oracle regenerates it; or RW_KIT_NO_DATA=1)")
  [ -f "$golden" ] || missing+=("$golden")
fi
for f in rocketwright-model.md custom-parts.md SKILL.md diagnostics.md; do
  [ -f "$root/docs/agents/$f" ] || missing+=("$root/docs/agents/$f")
done
for f in LICENSE NOTICE.md LICENSES third_party/cea/LICENSE.txt third_party/cea/NOTICE.txt; do
  [ -e "$root/$f" ] || missing+=("$root/$f")
done
for tool in gfortran cmake; do
  command -v "$tool" >/dev/null || missing+=("$tool on PATH (native CEA build: brew install gcc cmake)")
done
# The STEP backend (D16) links OpenCascade statically by default. With
# RW_OCCT_LINK=shared (R9.9) its libraries are staged beside bin/rocketwright.
occt_root=${RW_OCCT_ROOT:-$root/third_party/occt/install}
occt_link=${RW_OCCT_LINK:-static}
case "$occt_link" in
  static | shared) ;;
  *) missing+=("RW_OCCT_LINK=static or shared (got '$occt_link')") ;;
esac
[ -f "$occt_root/$occt_link/include/opencascade/Standard_Version.hxx" ] \
  || missing+=("$occt_root/$occt_link (the OpenCascade install for --features step: make occt OCCT_KINDS=$occt_link)")
# Not built here: compiling the kernel can take hours.
cad_worker=${RW_PACKAGE_CAD_WORKER:-${CARGO_TARGET_DIR:-$root/cad/target}/release/rw-cad-worker}
[ -x "$cad_worker" ] || missing+=("$cad_worker (the CAD worker: make cad-worker, or set RW_PACKAGE_CAD_WORKER)")
if [ ${#missing[@]} -gt 0 ]; then
  printf 'make kit: missing input:\n' >&2
  printf '  %s\n' "${missing[@]}" >&2
  exit 1
fi

# ---- CLI ----------------------------------------------------------------------------------
tmp=$(mktemp -d "${TMPDIR:-/tmp}/rw-kit.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
echo "make kit: building the release CLI (--features cea,step)"
"$cargo" build -q --release -p rw-cli --features cea,step --bin rocketwright
[ -x "$target/release/rocketwright" ] || die "no CLI at $target/release/rocketwright"
# Copied aside at once: another cargo build in this target dir (a plain
# release build) may replace target/release/rocketwright while the app builds.
bin=$tmp/rocketwright
cp "$target/release/rocketwright" "$bin"
case "$("$bin" --version)" in *cea*) ;; *) die "$bin was not built with native CEA ($("$bin" --version))" ;; esac
case "$("$bin" --version)" in *step*) ;; *) die "$bin was not built with the STEP backend ($("$bin" --version))" ;; esac
# Before the slow part: a worker made from another pin would be refused.
RW_CAD_WORKER="$cad_worker" "$bin" cad doctor || die "$cad_worker does not work with this build"

# ---- renderer app (D20: unsigned electron-builder --dir) ----------------------------------
app_out=$out/lib/$app_name.app
if [ "${RW_KIT_SKIP_APP:-}" = 1 ] && [ -d "$app_out" ]; then
  echo "make kit: keeping $app_out"
else
  echo "make kit: building the web bundle and the renderer app"
  "$root/scripts/build-wasm.sh" >/dev/null
  # From inside app/, so pnpm resolves app/package.json's packageManager version.
  (cd "$root/app" && pnpm --filter @rw/web build) >/dev/null 2>&1 || die "web bundle build failed (cd app && pnpm --filter @rw/web build)"
  desktop=$root/app/apps/desktop
  electron_dist=$desktop/node_modules/electron/dist
  [ -d "$electron_dist" ] || die "no Electron at $electron_dist (run pnpm --dir app install)"
  builder=$desktop/node_modules/.bin/electron-builder
  [ -x "$builder" ] || die "no electron-builder at $builder (run pnpm --dir app install)"
  stage=$tmp/app
  mkdir -p "$stage/app/src"
  # render-main.ts and its local imports only (Electron 44 strips the types; asar is off).
  for f in render-main.ts capture.ts render-request.ts serve.ts; do
    cp "$desktop/src/$f" "$stage/app/src/$f"
  done
  cp -R "$root/app/apps/web/dist" "$stage/app/src/web"
  electron_version=$(node -p "require('$desktop/node_modules/electron/package.json').version")
  cat >"$stage/app/package.json" <<JSON
{
  "name": "rocketwright-render",
  "productName": "$app_name",
  "version": "$(node -p "require('$desktop/package.json').version")",
  "private": true,
  "type": "module",
  "main": "src/render-main.ts",
  "description": "RocketWright headless 3D renderer (rw render --view iso|top|side|front|rear)",
  "license": "AGPL-3.0-or-later"
}
JSON
  # The packaged app looks for the bundle at <app>/web; app.getAppPath() is the app dir.
  mv "$stage/app/src/web" "$stage/app/web"
  cat >"$stage/builder.json" <<JSON
{
  "appId": "dev.rocketwright.render",
  "productName": "$app_name",
  "directories": { "app": "$stage/app", "output": "$stage/out" },
  "electronDist": "$electron_dist",
  "electronVersion": "$electron_version",
  "asar": false,
  "npmRebuild": false,
  "nodeGypRebuild": false,
  "files": ["**/*"],
  "mac": { "identity": null, "target": ["dir"], "extendInfo": { "LSUIElement": true, "ApplePersistenceIgnoreState": true } }
}
JSON
  (cd "$stage" && CSC_IDENTITY_AUTO_DISCOVERY=false "$builder" --dir --config "$stage/builder.json" --projectDir "$stage/app" >"$stage/builder.log" 2>&1) \
    || { tail -30 "$stage/builder.log" >&2; die "electron-builder failed"; }
  built=$(find "$stage/out" -maxdepth 2 -name "$app_name.app" -type d | head -1)
  [ -n "$built" ] || { tail -30 "$stage/builder.log" >&2; die "electron-builder produced no $app_name.app"; }
  rm -rf "$app_out"
  mkdir -p "$out/lib"
  mv "$built" "$app_out"
fi

# ---- assemble -----------------------------------------------------------------------------
rm -rf "$out/bin" "$out/docs" "$out/data" "$out/share" "$out/LICENSES"
mkdir -p "$out/bin" "$out/docs"
cp "$root/LICENSE" "$root/NOTICE.md" "$out/"
cp -R "$root/LICENSES" "$out/LICENSES"
cp "$root/third_party/cea/LICENSE.txt" "$out/LICENSES/NASA-CEA-Apache-2.0.txt"
cp "$root/third_party/cea/NOTICE.txt" "$out/LICENSES/NASA-CEA-NOTICE.txt"
cp "$bin" "$out/bin/rocketwright"
cp "$cad_worker" "$out/bin/rw-cad-worker"
if [ "$occt_link" = shared ]; then
  # The libraries the binary loads, beside it, and its run path left relative
  # only; fails on a statically linked binary.
  "$root/scripts/step/stage-shared.sh" "$occt_root/shared/lib" "$out/bin/rocketwright" \
    || die "staging the shared OpenCascade libraries beside $out/bin/rocketwright failed"
fi
# The CEA databases this build compiled, installed relocatably beside bin/.
"$cargo" run -q --release -p rw-cea-sys --features cea --bin rw-cea-probe -- --install-data "$out" >/dev/null \
  || die "installing the CEA databases into $out/share/rocketwright/cea failed"
chmod 644 "$out/share/rocketwright/cea/"*
ln -s rocketwright "$out/bin/rw"
cat >"$out/bin/rocketwright-render" <<'SH'
#!/bin/sh
# rocketwright-render (B3 kit): runs the bundled renderer app. `rw render --view
# iso|top|side|front|rear` finds this file beside the rocketwright binary.
set -eu
self=$0
while [ -L "$self" ]; do
  link=$(readlink "$self")
  case $link in /*) self=$link ;; *) self=$(dirname "$self")/$link ;; esac
done
kit=$(cd "$(dirname "$self")/.." && pwd -P)
exec env -u ELECTRON_RUN_AS_NODE "$kit/lib/RocketWright Render.app/Contents/MacOS/RocketWright Render" "$@" -ApplePersistenceIgnoreState YES
SH
chmod 755 "$out/bin/rocketwright-render"
for f in rocketwright-model.md custom-parts.md SKILL.md diagnostics.md; do cp "$root/docs/agents/$f" "$out/docs/$f"; done
if [ "$no_data" = 1 ]; then
  echo "make kit: no data/ (RW_KIT_NO_DATA=1)"
else
  mkdir -p "$out/data"
  cp "$example" "$out/data/A simple model rocket.ork"
  cp "$variant" "$out/data/case1-generic.ork"
  cp "$golden" "$out/data/case1-generic.json"
  chmod 644 "$out/data/"*
fi

"$out/bin/rw" --version >/dev/null || die "$out/bin/rw --version failed"
"$root/scripts/kit/test-kit.sh" "$out" || die "kit test failed (scripts/kit/test-kit.sh $out)"
echo "make kit: $out ($("$out/bin/rw" --version))"
