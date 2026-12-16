#!/usr/bin/env bash
# make occt: builds OpenCascade (OCCT) from the pristine upstream source pinned
# in third_party/occt/PIN, as a static install and a shared install, release
# mode. Nothing of OpenCascade is committed and nothing is patched.
#
#   scripts/build-occt.sh [static] [shared]      (no argument: both)
#   scripts/build-occt.sh source <dir> [BUILD_INFO...]
#
# `source` puts the pinned source archive in <dir> as
# opencascade-<tag>-source.tar.gz: the PIN's tarball when its sha256 matches,
# else `git archive` of the PIN's commit. This is the corresponding source a
# release publishes beside its binaries (LGPL-2.1 section 6). Each BUILD_INFO
# named must be from a build of that same pinned source, not a modified one.
#
# The STEP backend (the `step` feature) finds the result through ONE variable:
#
#   RW_OCCT_ROOT   The install root. Default: <repo>/third_party/occt/install.
#                  It holds one prefix per link kind, in upstream's Unix layout:
#                    $RW_OCCT_ROOT/static/include/opencascade/*.hxx
#                    $RW_OCCT_ROOT/static/lib/libTK*.a
#                    $RW_OCCT_ROOT/shared/include/opencascade/*.hxx
#                    $RW_OCCT_ROOT/shared/lib/libTK*.dylib   (macOS)
#                    $RW_OCCT_ROOT/shared/lib/libTK*.so*     (Linux)
#                  This script installs there, and a build script that links
#                  OpenCascade reads the same variable (same default) and takes
#                  the prefix named by RW_OCCT_LINK (static, the default, or
#                  shared). Each prefix also holds BUILD_INFO (pin, compiler,
#                  seconds, sizes) and upstream's two licence texts in
#                  share/doc/opencascade/.
#
# This is the only place that fetches OpenCascade; cargo never does. Once the
# tarball is in third_party/occt/src/ the build is offline.
#
# Source: the PIN's `url` is downloaded and its sha256 checked. GitHub does not
# promise the bytes of a generated archive, so on a mismatch (or a failed
# download) the PIN's `commit` is fetched with git and the commit id checked.
#
# What is built (26 toolkits: the seven named below and what they depend on):
# every module switched off, then the modelling and STEP toolkits added back;
# no FreeType, Tk, Xlib or OpenGL, so no system packages are needed;
# BUILD_RELEASE_DISABLE_EXCEPTIONS=OFF, so the library keeps the checks that
# raise Standard_Failure (the shim turns those into typed errors). The shared
# libraries carry their own run path (@loader_path on macOS, $ORIGIN on Linux)
# and, on macOS, @rpath install names, so a folder of them can be moved.
#
# Size (R9.9 allows the kernel 20 MB of a stripped binary): both kinds are
# compiled with -Os in place of upstream's -O3, and the static archives with
# hidden visibility; set_options below says what each is worth.
#
# Stamp: each prefix gets a .stamp holding a key (the pin plus every configure
# option). A run whose key matches does nothing, so `make occt` twice is a
# no-op and a CI job that restored the prefix from its cache skips the build.
# The stamp is also how the script knows a prefix is its own: it refuses to
# replace a prefix that is not empty and has no stamp (RW_OCCT_ROOT may point
# anywhere, and a folder named `static` or `shared` there may be the user's).
# A build installs into a staging folder beside the prefix and swaps it in
# only once the install has passed its checks, so an interrupted run leaves
# the old install, or none, never half of one.
# After a successful install the build tree (about 1.2 GB with its copy of
# the source) is deleted; the 45 MB tarball stays.
#
# Other settings:
#   RW_OCCT_JOBS           parallel compile jobs (default: every CPU)
#   RW_OCCT_KEEP_BUILD=1   keep third_party/occt/build/<kind>/ after install
#   RW_OCCT_FETCH=git      skip the tarball and take the git path
#   RW_OCCT_SOURCE=<dir>   build this source tree instead of the pinned one,
#                          with the same options (to relink RocketWright with
#                          a modified OpenCascade). BUILD_INFO records it as
#                          modified; the stamp never matches, so every run
#                          rebuilds, and a later run without it rebuilds the
#                          pinned source. The tree must lie outside
#                          third_party/occt/build/ (cleared before a build;
#                          RW_OCCT_KEEP_BUILD's copy of the source is there)
#                          and outside the prefixes being built (replaced);
#                          the script refuses it before touching anything.
#   RW_OCCT_MIN_FREE_GIB   refuse to start a kind with less free disk (default
#                          3; 0 switches the check off)
#   FORCE=1                rebuild even when the stamp matches
#   CC, CXX                the compilers, as CMake reads them
#   MACOSX_DEPLOYMENT_TARGET   macOS only (default 11.0, as rw-cea-sys uses)
# Needs: a C++17 compiler, cmake 3.10 or later, make, curl or git, tar.

set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OCCT_DIR="$REPO/third_party/occt"
PIN_FILE="$OCCT_DIR/PIN"
SRC_DIR="$OCCT_DIR/src"
BUILD_DIR="$OCCT_DIR/build"
ROOT="${RW_OCCT_ROOT:-$OCCT_DIR/install}"

# The toolkits the shim calls into; CMake adds the ones they depend on.
TOOLKITS="TKDESTEP;TKFillet;TKOffset;TKPrim;TKBO;TKBool;TKShHealing"
# Libraries every install must hold (the names above plus the base toolkit).
REQUIRED_LIBS="TKernel TKDESTEP TKFillet TKOffset TKPrim TKBO TKBool TKShHealing"
# Upstream's licence texts and where its install step puts them.
LICENCE_TEXTS="LICENSE_LGPL_21.txt OCCT_LGPL_EXCEPTION.txt"
LICENCE_DIR="share/doc/opencascade"

say() { printf 'occt: %s\n' "$*"; }
die() { printf 'occt: %s\n' "$*" >&2; exit 1; }

need() {
  command -v "$1" >/dev/null 2>&1 || die "missing tool: $1 ($2)"
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

sha256_stdin() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum | cut -d' ' -f1
  else
    shasum -a 256 | cut -d' ' -f1
  fi
}

pin_get() {
  sed -n "s/^$1=//p" "$PIN_FILE" | tr -d '[:space:]'
}

kib_of() {
  du -sk "$1" 2>/dev/null | cut -f1
}

# ---- the pin -----------------------------------------------------------------
[[ -f "$PIN_FILE" ]] || die "missing $PIN_FILE"
TAG="$(pin_get tag)"
COMMIT="$(pin_get commit)"
SHA256="$(pin_get sha256)"
URL="$(pin_get url)"
GIT_URL="$(pin_get git)"
[[ "$TAG" =~ ^V[0-9]+_[0-9]+_[0-9]+$ ]] || die "PIN: tag '$TAG' is not like V8_0_2"
[[ "$COMMIT" =~ ^[0-9a-f]{40}$ ]] || die "PIN: commit '$COMMIT' is not a full commit id"
[[ "$SHA256" =~ ^[0-9a-f]{64}$ ]] || die "PIN: sha256 '$SHA256' is not a sha256"
[[ "$URL" == https://* ]] || die "PIN: url '$URL' is not https"
[[ "$GIT_URL" == https://* ]] || die "PIN: git '$GIT_URL' is not https"
VERSION="$(printf '%s' "${TAG#V}" | tr '_' '.')"
TARBALL="$SRC_DIR/occt-$TAG.tar.gz"
GIT_REPO="$SRC_DIR/git"

# A modified source tree (RW_OCCT_SOURCE), as an absolute path.
MODIFIED_SRC=""
if [[ -n "${RW_OCCT_SOURCE:-}" ]]; then
  [[ -d "$RW_OCCT_SOURCE" ]] || die "RW_OCCT_SOURCE '$RW_OCCT_SOURCE' is not a folder"
  # Its physical path (links followed, `..` taken after them, and, from the
  # system's pwd rather than bash's, the file system's own letter case): the
  # tree that is checked below is the tree that is configured.
  MODIFIED_SRC="$(CDPATH='' cd -P -- "$RW_OCCT_SOURCE" && env pwd -P)"
  [[ -f "$MODIFIED_SRC/CMakeLists.txt" ]] ||
    die "RW_OCCT_SOURCE '$MODIFIED_SRC' has no CMakeLists.txt (it must be an OpenCascade source tree)"
fi

# ---- kinds -------------------------------------------------------------------
MODE=build
if [[ "${1:-}" == source ]]; then
  MODE=source
  shift
  [[ $# -ge 1 ]] || die "usage: scripts/build-occt.sh source <dir> [BUILD_INFO...]"
  [[ -z "$MODIFIED_SRC" ]] || die "source: RW_OCCT_SOURCE is set; only the pinned source is published"
  SOURCE_OUT="$1"
  shift
  BUILD_INFOS=("$@")
  set --
fi
KINDS=()
for arg in "$@"; do
  case "$arg" in
    static | shared) KINDS+=("$arg") ;;
    *) die "unknown argument '$arg' (expected: static, shared)" ;;
  esac
done
if [[ ${#KINDS[@]} -eq 0 ]]; then
  KINDS=(static shared)
fi

# The physical path of $1, which need not exist: its deepest existing folder
# resolved as above, the rest appended as given.
phys_path() {
  local p="$1" parent base
  if [[ -d "$p" ]]; then
    (CDPATH='' cd -P -- "$p" && env pwd -P)
    return
  fi
  parent="$(dirname -- "$p")"
  if [[ "$parent" == "$p" ]]; then
    printf '%s\n' "$p"
    return
  fi
  base="$(phys_path "$parent")"
  printf '%s/%s\n' "${base%/}" "$(basename -- "$p")"
}

# True when $1 is $2 or lies inside it (both physical paths).
path_within() {
  [[ "$1" == "$2" || "$1" == "${2%/}/"* ]]
}

# A modified tree is never inside a folder a run deletes or replaces: the
# build folder (each kind's work folder is cleared before it is built, and
# removed after), the install prefix of a kind being built (replaced on
# success) and its staging folders; nor may it hold the build folder. The
# check runs before anything is touched; the user's edits are never at risk.
check_source_apart() {
  local build kind prefix
  build="$(phys_path "$BUILD_DIR")"
  if path_within "$MODIFIED_SRC" "$build"; then
    die "RW_OCCT_SOURCE '$MODIFIED_SRC' lies inside $build, which this script clears before building; copy the tree somewhere else first (cp -R '$MODIFIED_SRC' <your folder>)"
  fi
  if path_within "$build" "$MODIFIED_SRC"; then
    die "RW_OCCT_SOURCE '$MODIFIED_SRC' holds $build, which this script clears before building; give an OpenCascade source tree of its own"
  fi
  for kind in "${KINDS[@]}"; do
    prefix="$(phys_path "$ROOT/$kind")"
    if path_within "$MODIFIED_SRC" "$prefix" || [[ "$MODIFIED_SRC" == "$(dirname -- "$prefix")/.$kind.staging."* ]]; then
      die "RW_OCCT_SOURCE '$MODIFIED_SRC' lies inside $prefix, the $kind install this script replaces; copy the tree somewhere else first"
    fi
  done
}

OS="$(uname -s)"
case "$OS" in
  Darwin | Linux) ;;
  *) die "unsupported system '$OS' (macOS and Linux only)" ;;
esac
[[ -z "$MODIFIED_SRC" ]] || check_source_apart
JOBS="${RW_OCCT_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)}"
DEPLOYMENT="${MACOSX_DEPLOYMENT_TARGET:-11.0}"
MIN_FREE_GIB="${RW_OCCT_MIN_FREE_GIB:-3}"

# ---- configure options -------------------------------------------------------
# Everything that shapes the result is here and nowhere else: the stamp key is
# a hash of this list and the pin. Paths are added later and are not part of it.
OPTS=()
set_options() {
  local kind="$1"
  OPTS=(
    -DCMAKE_BUILD_TYPE=Release
    -DBUILD_MODULE_ApplicationFramework=OFF
    -DBUILD_MODULE_DataExchange=OFF
    -DBUILD_MODULE_Draw=OFF
    -DBUILD_MODULE_FoundationClasses=OFF
    -DBUILD_MODULE_ModelingAlgorithms=OFF
    -DBUILD_MODULE_ModelingData=OFF
    -DBUILD_MODULE_Visualization=OFF
    "-DBUILD_ADDITIONAL_TOOLKITS=$TOOLKITS"
    -DBUILD_RELEASE_DISABLE_EXCEPTIONS=OFF
    -DBUILD_CPP_STANDARD=C++17
    -DBUILD_OPT_PROFILE=Default
    -DBUILD_USE_PCH=OFF
    -DBUILD_GTEST=OFF
    -DBUILD_DOC_Overview=OFF
    -DBUILD_DOC_RefMan=OFF
    -DBUILD_RESOURCES=OFF
    -DINSTALL_TEST_CASES=OFF
    -DINSTALL_DIR_LAYOUT=Unix
    -DUSE_FREETYPE=OFF
    -DUSE_TK=OFF
    -DUSE_XLIB=OFF
    -DUSE_OPENGL=OFF
    -DUSE_FREEIMAGE=OFF
    -DUSE_FFMPEG=OFF
    -DUSE_OPENVR=OFF
    -DUSE_TBB=OFF
    -DUSE_MMGR_TYPE=NATIVE
    -DCMAKE_POSITION_INDEPENDENT_CODE=ON
  )
  if [[ "$OS" == Darwin ]]; then
    OPTS+=("-DCMAKE_OSX_DEPLOYMENT_TARGET=$DEPLOYMENT")
  fi
  # Size (R9.9). Upstream's release flags are -O3; at -O3 the kernel added
  # 19.5 MB to a stripped probe on macOS arm64 and 24.2 MB on Linux x86_64,
  # against a budget of 20. -Os takes a third off the machine code (4.6 MB on
  # macOS) and costs about a fifth in speed on parts that build in
  # milliseconds. Both kinds get it, so static and shared run the same code:
  # the level reaches the last digits of a fitted curve in a STEP file. These
  # two replace CMake's defaults for a release build.
  OPTS+=(
    "-DCMAKE_C_FLAGS_RELEASE=-Os -DNDEBUG"
    "-DCMAKE_CXX_FLAGS_RELEASE=-Os -DNDEBUG"
  )
  case "$kind" in
    static)
      # Hidden visibility: the archives end up inside one binary and nothing
      # outside it calls them. Left exported, every kernel symbol stays in
      # the binary's symbol table and export list through a strip (2.6 MB on
      # macOS). Upstream's export macro is empty off Windows, so this reaches
      # every symbol; the shared kind must not have it.
      local c_flags="-fvisibility=hidden"
      local cxx_flags="-fvisibility=hidden -fvisibility-inlines-hidden"
      if [[ "$OS" == Linux ]]; then
        # One section per function and datum, so the final link's
        # --gc-sections (rustc passes it) can drop what the shim never
        # reaches.
        c_flags+=" -ffunction-sections -fdata-sections"
        cxx_flags+=" -ffunction-sections -fdata-sections"
        if [[ "$(uname -m)" == x86_64 ]]; then
          # Distribution compilers mark every function entry and landing pad
          # for control-flow enforcement (four bytes each). A binary is
          # protected only when every object in it is marked, and rustc's
          # are not, so in ours the marks would be dead bytes.
          c_flags+=" -fcf-protection=none"
          cxx_flags+=" -fcf-protection=none"
        fi
      fi
      # Upstream appends its own flags to these.
      OPTS+=(
        "-DCMAKE_C_FLAGS=$c_flags"
        "-DCMAKE_CXX_FLAGS=$cxx_flags"
        -DBUILD_LIBRARY_TYPE=Static
      )
      ;;
    shared)
      OPTS+=(-DBUILD_LIBRARY_TYPE=Shared -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON)
      if [[ "$OS" == Darwin ]]; then
        # @rpath install names; each library looks beside itself for the rest.
        OPTS+=(
          -DCMAKE_MACOSX_RPATH=ON
          -DINSTALL_NAME_DIR=@rpath
          -DCMAKE_INSTALL_RPATH=@loader_path
        )
      else
        # A binary's run path does not apply to what its libraries load, so
        # each OpenCascade library carries $ORIGIN itself (ld.so(8)).
        # shellcheck disable=SC2016  # the literal text $ORIGIN, for ld.so
        OPTS+=('-DCMAKE_INSTALL_RPATH=$ORIGIN')
      fi
      ;;
  esac
}

key_of() {
  set_options "$1"
  {
    printf 'layout=1\n'
    printf 'tag=%s\ncommit=%s\nsha256=%s\n' "$TAG" "$COMMIT" "$SHA256"
    printf 'system=%s %s\n' "$OS" "$(uname -m)"
    printf 'kind=%s\n' "$1"
    printf '%s\n' "${OPTS[@]}"
    if [[ -n "$MODIFIED_SRC" ]]; then
      printf 'source=modified %s\n' "$MODIFIED_SRC"
    fi
  } | sha256_stdin
}

# ---- source ------------------------------------------------------------------
SOURCE_HOW=""

have_tarball() {
  [[ -f "$TARBALL" ]] && [[ "$(sha256_of "$TARBALL")" == "$SHA256" ]]
}

have_git_commit() {
  [[ -d "$GIT_REPO" ]] && git -C "$GIT_REPO" cat-file -e "$COMMIT^{commit}" 2>/dev/null
}

download_tarball() {
  command -v curl >/dev/null 2>&1 || { say "curl not found; using git"; return 1; }
  local part="$TARBALL.part.$$"
  mkdir -p "$SRC_DIR"
  say "downloading $URL"
  if ! curl -fsSL --retry 3 --retry-delay 5 --connect-timeout 30 -o "$part" "$URL"; then
    rm -f "$part"
    say "download failed; falling back to git"
    return 1
  fi
  local got
  got="$(sha256_of "$part")"
  if [[ "$got" != "$SHA256" ]]; then
    rm -f "$part"
    say "the archive's sha256 is $got, the PIN says $SHA256; falling back to git"
    return 1
  fi
  mv -f "$part" "$TARBALL"
}

fetch_git_commit() {
  need git "the tarball did not match the PIN, so the pinned commit is fetched with git"
  local tmp="$GIT_REPO.tmp.$$"
  rm -rf "$tmp"
  mkdir -p "$SRC_DIR"
  say "fetching commit $COMMIT from $GIT_URL"
  git init -q "$tmp"
  git -C "$tmp" fetch -q --depth 1 "$GIT_URL" "$COMMIT" || {
    rm -rf "$tmp"
    die "git could not fetch $COMMIT from $GIT_URL"
  }
  local got
  got="$(git -C "$tmp" rev-parse --verify 'FETCH_HEAD^{commit}')"
  if [[ "$got" != "$COMMIT" ]]; then
    rm -rf "$tmp"
    die "git fetched commit $got, the PIN says $COMMIT"
  fi
  rm -rf "$GIT_REPO"
  mv "$tmp" "$GIT_REPO"
}

# Writes the pinned source archive to $1 and sets SOURCE_HOW: the PIN's
# tarball when it is here or downloads with the PIN's sha256, else a
# `git archive` of the PIN's commit (gzip -n, so the bytes are the same each
# time). Either way it is the pinned commit's tree.
pinned_archive() {
  local out="$1"
  if [[ "${RW_OCCT_FETCH:-}" != git ]] && { have_tarball || download_tarball; }; then
    cp -f "$TARBALL" "$out"
    SOURCE_HOW="tarball sha256 $SHA256"
  else
    have_git_commit || fetch_git_commit
    git -C "$GIT_REPO" archive --format=tar --prefix="OCCT-$TAG/" "$COMMIT" | gzip -n -9 >"$out"
    SOURCE_HOW="git commit $COMMIT"
  fi
}

# Checks that a BUILD_INFO is from a build of the pinned, unmodified source.
check_build_info() {
  local info="$1" got
  [[ -f "$info" ]] || die "source: no BUILD_INFO at $info"
  got="$(sed -n 's/^tag=//p' "$info")"
  [[ "$got" == "$TAG" ]] || die "source: $info is from tag '$got', the PIN says $TAG"
  got="$(sed -n 's/^commit=//p' "$info")"
  [[ "$got" == "$COMMIT" ]] || die "source: $info is from commit '$got', the PIN says $COMMIT"
  got="$(sed -n 's/^source=//p' "$info")"
  case "$got" in
    "tarball sha256 $SHA256" | "git commit $COMMIT") ;;
    *) die "source: $info was built from '$got', not the pinned source; a release must not ship it" ;;
  esac
  [[ "$(sed -n 's/^modified=//p' "$info")" != yes ]] ||
    die "source: $info is a modified build; a release must not ship it"
}

publish_source() {
  local info name part
  for info in ${BUILD_INFOS[@]+"${BUILD_INFOS[@]}"}; do
    check_build_info "$info"
  done
  mkdir -p "$SOURCE_OUT"
  name="opencascade-$TAG-source.tar.gz"
  part="$SOURCE_OUT/.$name.part.$$"
  pinned_archive "$part"
  # A sanity check on the archive: a source tree with its top-level CMakeLists.txt.
  local listing
  listing="$(tar -tzf "$part")" || { rm -f "$part"; die "source: $name is not a gzip tar"; }
  grep -qE '^[^/]+/CMakeLists\.txt$' <<<"$listing" ||
    { rm -f "$part"; die "source: $name has no top-level CMakeLists.txt"; }
  mv -f "$part" "$SOURCE_OUT/$name"
  say "source: $SOURCE_OUT/$name ($SOURCE_HOW; sha256 $(sha256_of "$SOURCE_OUT/$name"); ${#BUILD_INFOS[@]} BUILD_INFO checked)"
}

if [[ "$MODE" == source ]]; then
  publish_source
  exit 0
fi

# Unpacks the pinned source into $1 (which must not exist) and sets SOURCE_HOW.
unpack_source() {
  local dest="$1"
  local use_git=""
  if [[ "${RW_OCCT_FETCH:-}" == git ]]; then
    use_git=1
  elif ! have_tarball; then
    if have_git_commit; then
      use_git=1
    elif ! download_tarball; then
      use_git=1
    fi
  fi
  mkdir -p "$dest"
  if [[ -z "$use_git" ]]; then
    tar -xzf "$TARBALL" -C "$dest" --strip-components=1
    SOURCE_HOW="tarball sha256 $SHA256"
  else
    have_git_commit || fetch_git_commit
    git -C "$GIT_REPO" archive --format=tar "$COMMIT" | tar -xf - -C "$dest"
    SOURCE_HOW="git commit $COMMIT"
  fi
  [[ -f "$dest/CMakeLists.txt" ]] || die "the unpacked source has no CMakeLists.txt ($dest)"
}

# ---- checks on an install ----------------------------------------------------
lib_count() {
  local prefix="$1" kind="$2"
  if [[ "$kind" == static ]]; then
    find "$prefix/lib" -maxdepth 1 -type f -name 'libTK*.a' | wc -l | tr -d ' '
  elif [[ "$OS" == Darwin ]]; then
    find "$prefix/lib" -maxdepth 1 -type f -name 'libTK*.dylib' | wc -l | tr -d ' '
  else
    find "$prefix/lib" -maxdepth 1 -type f -name 'libTK*.so*' | wc -l | tr -d ' '
  fi
}

# Fails with a message when the prefix is not a usable install of this kind.
check_install() {
  local prefix="$1" kind="$2" tk ext
  local header="$prefix/include/opencascade/Standard_Version.hxx"
  [[ -f "$header" ]] || die "$kind: no headers in $prefix/include/opencascade"
  # A modified tree may carry another version number; the pinned one may not.
  [[ -n "$MODIFIED_SRC" ]] || grep -q "define OCC_VERSION_COMPLETE \"$VERSION\"" "$header" ||
    die "$kind: the headers in $prefix are not OpenCascade $VERSION"
  for tk in $LICENCE_TEXTS; do
    [[ -f "$prefix/$LICENCE_DIR/$tk" ]] || die "$kind: missing $prefix/$LICENCE_DIR/$tk"
  done
  if [[ "$kind" == static ]]; then
    ext="a"
  elif [[ "$OS" == Darwin ]]; then
    ext="dylib"
  else
    ext="so"
  fi
  for tk in $REQUIRED_LIBS; do
    [[ -e "$prefix/lib/lib$tk.$ext" ]] || die "$kind: missing $prefix/lib/lib$tk.$ext"
  done
  [[ "$kind" == shared ]] || return 0
  # Run paths, on the real files (the unversioned names are links to them).
  # The tool's output is captured whole before it is searched: a `grep -q`
  # at the end of a pipe exits early and, under pipefail, fails the pipe.
  local lib out
  if [[ "$OS" == Darwin ]]; then
    while IFS= read -r lib; do
      out="$(otool -D "$lib")"
      [[ "$out" == *$'\n'@rpath/* ]] ||
        die "shared: $(basename "$lib") has no @rpath install name"
      out="$(otool -l "$lib")"
      grep -A2 'cmd LC_RPATH' <<<"$out" | grep -c 'path @loader_path ' >/dev/null ||
        die "shared: $(basename "$lib") has no @loader_path run path"
    done < <(find "$prefix/lib" -maxdepth 1 -type f -name 'libTK*.dylib')
  else
    need readelf "binutils; it reads the run path of the shared libraries"
    while IFS= read -r lib; do
      out="$(readelf -d "$lib")"
      # shellcheck disable=SC2016  # the literal text $ORIGIN
      grep -E '\((RPATH|RUNPATH)\)' <<<"$out" | grep -c '\$ORIGIN' >/dev/null ||
        die "shared: $(basename "$lib") has no \$ORIGIN run path"
    done < <(find "$prefix/lib" -maxdepth 1 -type f -name 'libTK*.so*')
  fi
}

# True when $1 is a stamp this script wrote: one line, `key=<sha256>`.
our_stamp() {
  [[ -f "$1" ]] && grep -Eqx 'key=[0-9a-f]{64}' "$1"
}

# Refuses to go on when the prefix holds anything this script did not make:
# a prefix is replaced only when it is missing, empty, or carries our stamp.
check_prefix_ours() {
  local kind="$1" prefix="$2"
  [[ -e "$prefix" || -L "$prefix" ]] || return 0
  [[ -d "$prefix" && ! -L "$prefix" ]] ||
    die "$kind: $prefix is not a folder this script made; refusing to replace it (move it, or set RW_OCCT_ROOT elsewhere)"
  if [[ -z "$(ls -A "$prefix")" ]] || our_stamp "$prefix/.stamp"; then
    return 0
  fi
  die "$kind: $prefix is not empty and has no .stamp from this script; refusing to replace it (move it, or set RW_OCCT_ROOT elsewhere)"
}

# The marker file of a staging folder, so a leftover one from an interrupted
# run is recognised and removed, and nothing else is.
STAGING_MARK=".rw-occt-staging"

remove_leftover_staging() {
  local kind="$1" old
  for old in "$ROOT/.$kind.staging."*; do
    [[ -d "$old" && ! -L "$old" && -f "$old/$STAGING_MARK" ]] || continue
    rm -rf "$old"
  done
}

check_free_disk() {
  [[ "$MIN_FREE_GIB" != 0 ]] || return 0
  mkdir -p "$BUILD_DIR"
  local free_kib
  free_kib="$(df -Pk "$BUILD_DIR" | awk 'NR==2 {print $4}')"
  if ((free_kib < MIN_FREE_GIB * 1024 * 1024)); then
    die "$1: $((free_kib / 1024 / 1024)) GiB free under $BUILD_DIR, need $MIN_FREE_GIB (RW_OCCT_MIN_FREE_GIB)"
  fi
}

# ---- one kind ----------------------------------------------------------------
build_kind() {
  local kind="$1"
  local prefix="$ROOT/$kind"
  local stamp="$prefix/.stamp"
  local work="$BUILD_DIR/$kind"
  local log="$BUILD_DIR/$kind.log"
  local key
  key="$(key_of "$kind")"

  if [[ -z "${FORCE:-}" && -z "$MODIFIED_SRC" && -f "$stamp" && "$(sed -n 's/^key=//p' "$stamp")" == "$key" ]]; then
    check_install "$prefix" "$kind"
    touch "$stamp"
    say "$kind: current ($prefix)"
    return 0
  fi
  # Before any tool, download or build: a prefix that is not ours stops here.
  check_prefix_ours "$kind" "$prefix"

  need cmake "https://cmake.org; brew install cmake, apt-get install cmake"
  need make "Xcode command line tools, or apt-get install build-essential"
  need tar "tar"
  local cxx="${CXX:-c++}"
  need "$cxx" "a C++17 compiler: Xcode command line tools, or apt-get install build-essential"
  check_free_disk "$kind"

  local started=$SECONDS
  say "$kind: building OpenCascade $VERSION ($TAG, $COMMIT) with $JOBS jobs"
  say "$kind: log $log"
  # The install goes to a staging folder beside the prefix (same disk, so the
  # swap is a rename); the prefix is touched only once it has passed.
  mkdir -p "$ROOT"
  remove_leftover_staging "$kind"
  local staging="$ROOT/.$kind.staging.$$"
  mkdir "$staging"
  : >"$staging/$STAGING_MARK"
  rm -rf "$work"
  mkdir -p "$work"
  : >"$log"

  # A modified tree is configured where it is (the build is out of source).
  local src="$work/src"
  if [[ -n "$MODIFIED_SRC" ]]; then
    src="$MODIFIED_SRC"
    SOURCE_HOW="modified tree $MODIFIED_SRC"
    say "$kind: building a MODIFIED OpenCascade from $MODIFIED_SRC (RW_OCCT_SOURCE)"
  else
    unpack_source "$src"
  fi
  say "$kind: source from $SOURCE_HOW"
  local source_kib
  source_kib="$(kib_of "$src")"

  set_options "$kind"
  cmake -S "$src" -B "$work/cmake" -G "Unix Makefiles" \
    "${OPTS[@]}" "-DINSTALL_DIR=$staging" >>"$log" 2>&1 ||
    { tail -n 40 "$log" >&2; die "$kind: configure failed (log: $log)"; }
  # Upstream's release default defines No_Exception, which removes the checks
  # the shim's error reporting relies on. Refuse a build that has it.
  if grep -rqs --include=flags.make -e '-DNo_Exception' "$work/cmake"; then
    die "$kind: the build defines No_Exception (BUILD_RELEASE_DISABLE_EXCEPTIONS did not take)"
  fi

  # The log takes everything; the terminal gets one line per finished toolkit.
  cmake --build "$work/cmake" --parallel "$JOBS" 2>&1 | tee -a "$log" |
    { grep --line-buffered -E 'Built target TK' || true; } ||
    { tail -n 60 "$log" >&2; die "$kind: build failed (log: $log)"; }
  cmake --install "$work/cmake" >>"$log" 2>&1 ||
    { tail -n 40 "$log" >&2; die "$kind: install failed (log: $log)"; }

  # Upstream's two licence texts travel with every install; upstream's own
  # install step puts them here, and this covers a version that does not.
  local text
  mkdir -p "$staging/$LICENCE_DIR"
  for text in $LICENCE_TEXTS; do
    [[ -f "$staging/$LICENCE_DIR/$text" ]] || cp "$src/$text" "$staging/$LICENCE_DIR/$text"
  done

  check_install "$staging" "$kind"

  local build_kib install_kib seconds
  build_kib="$(kib_of "$work/cmake")"
  install_kib="$(kib_of "$staging")"
  seconds=$((SECONDS - started))
  local modified=no
  [[ -z "$MODIFIED_SRC" ]] || modified=yes
  {
    if [[ "$modified" == yes ]]; then
      printf 'OpenCascade, MODIFIED (not the pinned %s), built by scripts/build-occt.sh\n' "$VERSION"
    else
      printf 'OpenCascade %s, built by scripts/build-occt.sh\n' "$VERSION"
    fi
    printf 'tag=%s\ncommit=%s\nsource=%s\nmodified=%s\n' "$TAG" "$COMMIT" "$SOURCE_HOW" "$modified"
    printf 'kind=%s\n' "$kind"
    printf 'system=%s %s\n' "$OS" "$(uname -m)"
    printf 'compiler=%s\n' "$("$cxx" --version | sed -n 1p)"
    printf 'cmake=%s\n' "$(cmake --version | sed -n 1p)"
    printf 'jobs=%s\n' "$JOBS"
    printf 'wall_seconds=%s\n' "$seconds"
    printf 'source_kib=%s\nbuild_kib=%s\ninstall_kib=%s\n' "$source_kib" "$build_kib" "$install_kib"
    printf 'libraries=%s\n' "$(lib_count "$staging" "$kind")"
    # Shell-quoted (printf %q), so the options come back whole:
    #   eval "set -- $(sed -n 's/^options=//p' BUILD_INFO)"; cmake ... "$@"
    printf 'options=%s\n' "$(printf '%q ' "${OPTS[@]}" | sed 's/ $//')"
  } >"$staging/BUILD_INFO"

  if [[ -z "${RW_OCCT_KEEP_BUILD:-}" ]]; then
    rm -rf "$work"
  fi
  # The stamp goes in last, then the swap: an interrupted run never leaves a
  # prefix that looks finished. The old prefix is ours (checked above). The
  # libraries' run paths are relative, so the rename moves a working install
  # (upstream's CMake package files under lib/cmake name the staging folder;
  # nothing here reads them).
  rm -f "$staging/$STAGING_MARK"
  printf 'key=%s\n' "$key" >"$staging/.stamp"
  check_prefix_ours "$kind" "$prefix"
  local old="$ROOT/.$kind.old.$$"
  if [[ -e "$prefix" ]]; then
    mv "$prefix" "$old"
  fi
  mv "$staging" "$prefix"
  rm -rf "$old"
  say "$kind: installed $(lib_count "$prefix" "$kind") libraries in $prefix ($((seconds / 60)) min $((seconds % 60)) s; source $((source_kib / 1024)) MiB, build tree $((build_kib / 1024)) MiB, install $((install_kib / 1024)) MiB)"
}

for kind in "${KINDS[@]}"; do
  build_kind "$kind"
done
