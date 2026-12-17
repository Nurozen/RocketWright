#!/usr/bin/env bash
# `make check-scripts`: the LGPL-2.1 side of scripts/build-occt.sh.
#
#   - `source <dir>` publishes the pinned source archive (the PIN's tarball,
#     or `git archive` of the PIN's commit) and refuses a BUILD_INFO that is
#     not from that pinned, unmodified source;
#   - RW_OCCT_SOURCE builds a modified tree with the release's options,
#     records it as modified, never counts as current, and a later run
#     without it rebuilds the pinned source;
#   - BUILD_INFO's `options=` line comes back whole through the eval that
#     NOTICE.md gives, and real CMake reads it as the release's configuration.
#
# Nothing here downloads or builds OpenCascade: the script runs from a copy in
# a temp "repository" with a PIN for a small fake source, curl is a stub that
# fails, and cmake and the compiler are stubs that record their arguments and
# lay out an install. Real git makes the fake pinned commit; real cmake (when
# present) configures an empty project with the recorded options.
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# Physical (macOS's /tmp is a link): the script records the real path of a
# modified tree, and the checks below compare with it.
TMP="$(cd "$(mktemp -d /tmp/rw-occt-recipe.XXXXXX)" && pwd -P)"
trap 'rm -rf "$TMP"' EXIT

fails=0
fail() { printf 'build-occt-recipe-test: FAIL %s\n' "$*" >&2; fails=$((fails + 1)); }
pass() { printf 'build-occt-recipe-test: ok   %s\n' "$*"; }
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

REAL_CMAKE="$(command -v cmake || true)"
TAG=V8_0_2

# ---- a fake repository: the script, a PIN, the pinned source ----------------
FAKE="$TMP/repo"
mkdir -p "$FAKE/scripts" "$FAKE/third_party/occt/src"
# BUILD_OCCT: another copy of the script to test (default: this checkout's).
cp "${BUILD_OCCT:-$REPO/scripts/build-occt.sh}" "$FAKE/scripts/build-occt.sh"
SCRIPT="$FAKE/scripts/build-occt.sh"

# The "upstream" source: a git commit holding a CMakeLists.txt and the two
# licence texts.
UP="$TMP/upstream"
mkdir -p "$UP"
printf 'cmake_minimum_required(VERSION 3.10)\n' >"$UP/CMakeLists.txt"
printf 'lgpl\n' >"$UP/LICENSE_LGPL_21.txt"
printf 'exception\n' >"$UP/OCCT_LGPL_EXCEPTION.txt"
git -C "$UP" init -q
git -C "$UP" -c user.email=t@example.invalid -c user.name=t add -A
git -C "$UP" -c user.email=t@example.invalid -c user.name=t commit -q -m pinned
COMMIT="$(git -C "$UP" rev-parse HEAD)"
TARBALL="$FAKE/third_party/occt/src/occt-$TAG.tar.gz"
git -C "$UP" archive --format=tar --prefix="OCCT-$TAG/" HEAD | gzip -n >"$TARBALL"
SHA="$(sha "$TARBALL")"
cp "$TARBALL" "$TMP/pinned.tar.gz"
# The script's git path reads the commit from third_party/occt/src/git.
git clone -q --bare "$UP" "$FAKE/third_party/occt/src/git"
cat >"$FAKE/third_party/occt/PIN" <<EOF
tag=$TAG
commit=$COMMIT
sha256=$SHA
url=https://example.invalid/occt.tar.gz
git=https://example.invalid/occt.git
EOF

# ---- stubs: curl fails; cmake and c++ record and lay out an install ---------
STUBS="$TMP/stubs"
mkdir -p "$STUBS"
printf '#!/bin/sh\necho "stub curl called" >&2\nexit 97\n' >"$STUBS/curl"
printf '#!/bin/sh\necho "stub-c++ 1.0"\n' >"$STUBS/stub-cxx"
# cmake: `-S` records the arguments (one per line) and the install folder;
# `--build` says it built; `--install` lays out headers (version
# $STUB_VERSION), the required libraries and nothing else.
cat >"$STUBS/cmake" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
case "${1:-}" in
  --version) echo "cmake version 0-stub"; exit 0 ;;
  --build) echo "[100%] Built target TKernel"; exit 0 ;;
  --install)
    dest="$(cat "$2/install-dir")"
    mkdir -p "$dest/include/opencascade" "$dest/lib"
    printf '#define OCC_VERSION_COMPLETE "%s"\n' "$STUB_VERSION" >"$dest/include/opencascade/Standard_Version.hxx"
    for tk in TKernel TKDESTEP TKFillet TKOffset TKPrim TKBO TKBool TKShHealing; do
      : >"$dest/lib/lib$tk.a"
    done
    exit 0 ;;
esac
build=""
args=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    -S | -G) shift 2 ;;
    -B) build="$2"; shift 2 ;;
    -DINSTALL_DIR=*) install="${1#-DINSTALL_DIR=}"; shift ;;
    *) args+=("$1"); shift ;;
  esac
done
mkdir -p "$build"
printf '%s\n' "$install" >"$build/install-dir"
printf '%s\n' "${args[@]}" >"$STUB_ARGS"
EOF
chmod +x "$STUBS"/*

# run <env...> -- <args...>: the script's status and output.
run() {
  local envs=()
  while [[ "$1" != -- ]]; do envs+=("$1"); shift; done
  shift
  set +e
  OUT="$(env PATH="$STUBS:$PATH" CXX="$STUBS/stub-cxx" RW_OCCT_MIN_FREE_GIB=0 \
    STUB_ARGS="$TMP/cmake-args" STUB_VERSION=8.0.2 ${envs[@]+"${envs[@]}"} "$SCRIPT" "$@" 2>&1)"
  STATUS=$?
  set -e
}

ROOT="$TMP/install root"
INFO="$ROOT/static/BUILD_INFO"

# ---- 1. the release's source asset ------------------------------------------
NAME="opencascade-$TAG-source.tar.gz"
run -- source "$TMP/rel"
if [[ $STATUS -eq 0 && "$(sha "$TMP/rel/$NAME")" == "$SHA" && "$OUT" == *"tarball sha256 $SHA"* ]]; then
  pass "source: the PIN's tarball, sha256 as pinned"
else
  fail "source with the tarball (status $STATUS): $OUT"
fi

# The tarball's bytes changed upstream (or it is gone, and curl fails): the
# pinned commit is archived instead, the same tree.
printf 'changed\n' >"$TARBALL"
run -- source "$TMP/rel-git"
if [[ $STATUS -eq 0 && "$OUT" == *"git commit $COMMIT"* ]] &&
  tar -tzf "$TMP/rel-git/$NAME" | grep -qx "OCCT-$TAG/CMakeLists.txt" &&
  [[ "$(tar -xOzf "$TMP/rel-git/$NAME" "OCCT-$TAG/LICENSE_LGPL_21.txt")" == lgpl ]]; then
  pass "source: a tarball that does not match the PIN falls back to the pinned commit"
else
  fail "source through git (status $STATUS): $OUT"
fi
cp "$TMP/pinned.tar.gz" "$TARBALL"

# ---- 2. the pinned build: options quoted, recorded as not modified ----------
run RW_OCCT_ROOT="$ROOT" -- static
if [[ $STATUS -eq 0 && -f "$INFO" ]] && grep -qx 'modified=no' "$INFO" &&
  grep -qx "source=tarball sha256 $SHA" "$INFO"; then
  pass "pinned build: BUILD_INFO says modified=no and names the tarball"
else
  fail "pinned build (status $STATUS): $OUT"
fi

# The options line, through NOTICE.md's eval, is the configure's arguments.
# (In a child shell: an unquoted line would run its `;`-separated words.)
opts="$(sed -n 's/^options=//p' "$INFO")"
back="$(bash -c 'eval "set -- $1" && printf "%s\n" "$@"' _ "$opts" 2>/dev/null || true)"
set --
while IFS= read -r line; do set -- "$@" "$line"; done <<<"$back"
if [[ "$back" == "$(cat "$TMP/cmake-args")" && $# -gt 20 ]]; then
  pass "BUILD_INFO options come back whole ($# arguments)"
else
  fail "BUILD_INFO options do not round-trip: $opts"
fi
for want in "-DCMAKE_CXX_FLAGS_RELEASE=-Os -DNDEBUG" \
  "-DBUILD_ADDITIONAL_TOOLKITS=TKDESTEP;TKFillet;TKOffset;TKPrim;TKBO;TKBool;TKShHealing"; do
  found=""
  for a in "$@"; do [[ "$a" == "$want" ]] && found=1; done
  [[ -n "$found" ]] || fail "options lost '$want'"
done

# Real CMake reads them as the release's configuration.
if [[ -n "$REAL_CMAKE" ]]; then
  mkdir -p "$TMP/dummy"
  printf 'cmake_minimum_required(VERSION 3.10)\nproject(dummy NONE)\n' >"$TMP/dummy/CMakeLists.txt"
  if "$REAL_CMAKE" -S "$TMP/dummy" -B "$TMP/dummy-build" "$@" >"$TMP/dummy.log" 2>&1; then
    cache="$TMP/dummy-build/CMakeCache.txt"
    if grep -qx 'CMAKE_CXX_FLAGS_RELEASE:[A-Z]*=-Os -DNDEBUG' "$cache" &&
      grep -qx 'CMAKE_CXX_FLAGS:[A-Z]*=-fvisibility=hidden -fvisibility-inlines-hidden.*' "$cache" &&
      grep -qx 'BUILD_ADDITIONAL_TOOLKITS:[A-Z]*=TKDESTEP;TKFillet;TKOffset;TKPrim;TKBO;TKBool;TKShHealing' "$cache"; then
      pass "real cmake configures with the release's flags from BUILD_INFO"
    else
      fail "real cmake cache: $(grep -E '^(CMAKE_CXX_FLAGS|CMAKE_CXX_FLAGS_RELEASE|BUILD_ADDITIONAL_TOOLKITS):' "$cache")"
    fi
  else
    fail "real cmake refused the options: $(tail -n 5 "$TMP/dummy.log")"
  fi
else
  pass "no cmake here; the real-configure case is skipped"
fi

# The pinned build is current on a second run.
run RW_OCCT_ROOT="$ROOT" -- static
[[ $STATUS -eq 0 && "$OUT" == *"static: current"* ]] || fail "a second pinned run is not current: $OUT"

# ---- 3. a modified tree ------------------------------------------------------
MOD="$TMP/my occt"
mkdir -p "$MOD"
cp "$UP"/*.txt "$MOD/"
run RW_OCCT_SOURCE="$TMP/missing" RW_OCCT_ROOT="$ROOT" -- static
[[ $STATUS -ne 0 && "$OUT" == *"is not a folder"* ]] || fail "a missing RW_OCCT_SOURCE: $OUT"
run RW_OCCT_SOURCE="$UP/.git" RW_OCCT_ROOT="$ROOT" -- static
[[ $STATUS -ne 0 && "$OUT" == *"no CMakeLists.txt"* ]] || fail "an RW_OCCT_SOURCE without CMakeLists.txt: $OUT"

: >"$TMP/cmake-args"
run RW_OCCT_SOURCE="$MOD" RW_OCCT_ROOT="$ROOT" STUB_VERSION=8.0.2-mine -- static
if [[ $STATUS -eq 0 && "$OUT" == *"MODIFIED"* ]] && grep -qx 'modified=yes' "$INFO" &&
  grep -qx "source=modified tree $MOD" "$INFO" && grep -q '^OpenCascade, MODIFIED' "$INFO" &&
  [[ "$(sed -n 's/^options=//p' "$INFO")" == "$opts" ]]; then
  pass "modified tree: built with the release's options, recorded as modified"
else
  fail "modified build (status $STATUS): $OUT"
fi
cp "$INFO" "$TMP/modified-BUILD_INFO"
run RW_OCCT_SOURCE="$MOD" RW_OCCT_ROOT="$ROOT" STUB_VERSION=8.0.2-mine -- static
[[ $STATUS -eq 0 && "$OUT" != *"current"* && "$OUT" == *"MODIFIED"* ]] ||
  fail "a modified tree must rebuild every run: $OUT"

# Without RW_OCCT_SOURCE the modified install is not current: the pinned
# source is built again.
run RW_OCCT_ROOT="$ROOT" -- static
if [[ $STATUS -eq 0 && "$OUT" != *"current"* ]] && grep -qx 'modified=no' "$INFO"; then
  pass "a pinned run after a modified one rebuilds the pinned source"
else
  fail "pinned run after modified (status $STATUS): $OUT"
fi

# ---- 3b. a modified tree inside a folder the script clears ------------------
# The kept build's own copy of the source, edited, is refused (it lies in the
# work folder the run clears), however it is named; the edit survives. So is a
# tree inside an install prefix (replaced on success) or one that holds the
# build folder. The refusal comes before anything is deleted.
run RW_OCCT_ROOT="$ROOT" RW_OCCT_KEEP_BUILD=1 FORCE=1 -- static
KEPT="$FAKE/third_party/occt/build/static/src"
if [[ $STATUS -eq 0 && -f "$KEPT/CMakeLists.txt" ]]; then
  printf 'my edit\n' >"$KEPT/edited.txt"
  ln -s "$FAKE/third_party/occt/build/static" "$TMP/kept-link"
  mkdir -p "$TMP/elsewhere"
  ln -s "$FAKE/third_party/occt/build/static/src" "$TMP/elsewhere/to-src"
  given=("$KEPT" "$TMP/kept-link/src" "$TMP/kept-link/./src" "$TMP/elsewhere/to-src/../src")
  upper="$(printf '%s' "$KEPT" | tr '[:lower:]' '[:upper:]')"
  [[ ! -d "$upper" ]] || given+=("$upper")
  for src in "${given[@]}"; do
    for kinds in static "static shared" shared; do
      # shellcheck disable=SC2086  # the kinds are separate words
      run RW_OCCT_SOURCE="$src" RW_OCCT_ROOT="$ROOT" -- $kinds
      if [[ $STATUS -ne 0 && "$OUT" == *"lies inside"* && "$OUT" != *"MODIFIED"* &&
        "$(cat "$KEPT/edited.txt" 2>/dev/null)" == "my edit" ]]; then
        pass "a modified tree in the kept build ($src, $kinds) is refused and kept"
      else
        fail "a modified tree in the kept build ($src, $kinds; status $STATUS; edit $([[ -f "$KEPT/edited.txt" ]] && echo kept || echo GONE)): $OUT"
      fi
    done
  done
else
  fail "a kept pinned build (status $STATUS): $OUT"
fi

# Inside the install prefix that a successful build replaces.
mkdir -p "$ROOT/static/my-src"
cp "$UP"/*.txt "$ROOT/static/my-src/"
run RW_OCCT_SOURCE="$ROOT/static/my-src" RW_OCCT_ROOT="$ROOT" -- static
if [[ $STATUS -ne 0 && "$OUT" == *"lies inside"* && -f "$ROOT/static/my-src/CMakeLists.txt" ]]; then
  pass "a modified tree inside the install prefix is refused and kept"
else
  fail "a modified tree inside the prefix (status $STATUS): $OUT"
fi
rm -rf "$ROOT/static/my-src"

# A tree that holds the build folder.
cp "$UP/CMakeLists.txt" "$FAKE/third_party/occt/CMakeLists.txt"
run RW_OCCT_SOURCE="$FAKE/third_party/occt" RW_OCCT_ROOT="$ROOT" -- static
if [[ $STATUS -ne 0 && "$OUT" == *"holds"* && -f "$KEPT/edited.txt" ]]; then
  pass "a modified tree that holds the build folder is refused"
else
  fail "a modified tree holding the build folder (status $STATUS): $OUT"
fi
rm -f "$FAKE/third_party/occt/CMakeLists.txt"

# The same tree, copied out of the build folder, builds.
cp -R "$KEPT" "$TMP/my copy"
run RW_OCCT_SOURCE="$TMP/my copy" RW_OCCT_ROOT="$ROOT" -- static
if [[ $STATUS -eq 0 && "$OUT" == *"MODIFIED"* ]] && grep -qx "source=modified tree $TMP/my copy" "$INFO"; then
  pass "the kept source, copied out of the build folder, builds as modified"
else
  fail "a copied-out modified tree (status $STATUS): $OUT"
fi
run RW_OCCT_ROOT="$ROOT" -- static
if [[ $STATUS -ne 0 ]] || ! grep -qx 'modified=no' "$INFO"; then
  fail "the pinned rebuild after 3b (status $STATUS): $OUT"
fi

# ---- 4. the release refuses a build that is not of the pinned source --------
run -- source "$TMP/rel-ok" "$INFO"
[[ $STATUS -eq 0 && -f "$TMP/rel-ok/$NAME" && "$OUT" == *"1 BUILD_INFO checked"* ]] ||
  fail "source with the pinned build's BUILD_INFO (status $STATUS): $OUT"
run -- source "$TMP/rel-mod" "$INFO" "$TMP/modified-BUILD_INFO"
if [[ $STATUS -ne 0 && ! -e "$TMP/rel-mod/$NAME" && "$OUT" == *"not the pinned source"* ]]; then
  pass "source refuses a modified build, and writes nothing"
else
  fail "source with a modified BUILD_INFO (status $STATUS): $OUT"
fi
before=$fails
sed "s/^commit=.*/commit=$(printf '%040d' 1)/" "$INFO" >"$TMP/old-BUILD_INFO"
run -- source "$TMP/rel-old" "$TMP/old-BUILD_INFO"
[[ $STATUS -ne 0 && ! -e "$TMP/rel-old/$NAME" && "$OUT" == *"the PIN says $COMMIT"* ]] ||
  fail "source with another pin's BUILD_INFO (status $STATUS): $OUT"
run RW_OCCT_SOURCE="$MOD" -- source "$TMP/rel-env"
[[ $STATUS -ne 0 && ! -e "$TMP/rel-env/$NAME" ]] || fail "source with RW_OCCT_SOURCE set: $OUT"
run -- source
[[ $STATUS -ne 0 && "$OUT" == *"usage"* ]] || fail "source without a folder: $OUT"
[[ $fails -ne $before ]] || pass "source refuses another pin's build, RW_OCCT_SOURCE, and a missing folder"

if [[ $fails -ne 0 ]]; then
  printf 'build-occt-recipe-test: %d failed\n' "$fails" >&2
  exit 1
fi
echo "build-occt-recipe-test: all passed"
