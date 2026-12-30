#!/usr/bin/env bash
# make cad-fetch: puts the pinned SolidCraft source, patched, in
# third_party/solidcraft/src/. Nothing of it is committed.
#
#   scripts/cad/fetch.sh
#
# Steps: fetch the commit in third_party/solidcraft/PIN and check its commit
# and tree ids (git checks every object against them); write out only the
# PIN's `keep` paths less its `drop` paths; apply patches/NNNN-<name>.patch in
# order, exactly (no fuzz), stopping at the first that does not apply; give
# every file one fixed modification time; swap the result in. A run that fails
# leaves the old src/ as it was.
#
# Stamp: src/.stamp holds a key (the PIN's values and every patch). A run whose
# key matches does nothing. src/ is never compared with the key's sources, so
# edits made in it by hand are neither seen nor kept; see README.md there for
# how to write a patch.
#
# Modification times: cargo decides by them whether a path dependency changed.
# One fixed time lets it trust a target folder restored from a cache, over a
# fresh fetch. It also means cargo cannot see a changed patch, so when the key
# differs from the one the target folder was last used with, this script
# deletes the upstream crates' fingerprints there and cargo rebuilds them.
#
# Settings:
#   RW_SOLIDCRAFT_GIT   fetch from this URL in place of the PIN's (a mirror, or
#                       file:///path/to/a/clone). The ids are checked all the same.
#   FORCE=1             fetch even when the stamp matches
#   CARGO_TARGET_DIR    the target folder, as cargo reads it (default cad/target)
# Needs: git, and the network unless RW_SOLIDCRAFT_GIT is local.

set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DIR="$REPO/third_party/solidcraft"
PIN_FILE="$DIR/PIN"
SRC="$DIR/src"
PATCH_DIR="$DIR/patches"
TARGET="${CARGO_TARGET_DIR:-$REPO/cad/target}"
# Any time in the past will do; changing it changes every file's.
MTIME=202001010000.00
# Raise when this script changes what it writes for the same PIN and patches.
LAYOUT=1

say() { printf 'solidcraft: %s\n' "$*"; }
die() { printf 'solidcraft: %s\n' "$*" >&2; exit 1; }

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

command -v git >/dev/null 2>&1 || die "missing tool: git"
# A git hook's settings would point the commands below at another repository.
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_PREFIX

# ---- the pin -----------------------------------------------------------------
[[ -f "$PIN_FILE" ]] || die "missing $PIN_FILE"
TAG="$(pin_get tag)"
COMMIT="$(pin_get commit)"
TREE="$(pin_get tree)"
GIT_URL="$(pin_get git)"
[[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "PIN: tag '$TAG' is not like v0.77.0"
[[ "$COMMIT" =~ ^[0-9a-f]{40}$ ]] || die "PIN: commit '$COMMIT' is not a full commit id"
[[ "$TREE" =~ ^[0-9a-f]{40}$ ]] || die "PIN: tree '$TREE' is not a full tree id"
[[ "$GIT_URL" == https://* ]] || die "PIN: git '$GIT_URL' is not https"
URL="${RW_SOLIDCRAFT_GIT:-$GIT_URL}"

PATHSPECS=()
while IFS= read -r line; do
  case "$line" in
    keep=?*) PATHSPECS+=(":(top,glob)${line#keep=}") ;;
    drop=?*) PATHSPECS+=(":(top,exclude,glob)${line#drop=}") ;;
    tag=* | commit=* | tree=* | git=* | '#'* | '') ;;
    *) die "PIN: cannot read the line '$line'" ;;
  esac
done <"$PIN_FILE"
[[ ${#PATHSPECS[@]} -gt 0 ]] || die "PIN: no keep= lines"

PATCHES=()
for patch in "$PATCH_DIR"/*; do
  [[ -e "$patch" ]] || continue
  name="$(basename "$patch")"
  [[ "$name" =~ ^[0-9]{4}-[A-Za-z0-9._-]+\.patch$ ]] || die "patches/$name is not named NNNN-<name>.patch"
  PATCHES+=("$patch")
done

# The PIN's comments and URL are not part of the key: they do not change src/,
# and a new key costs a rebuild of the kernel.
KEY="$({
  printf 'layout=%s\nmtime=%s\n' "$LAYOUT" "$MTIME"
  grep -E '^(tag|commit|tree|keep|drop)=' "$PIN_FILE"
  for patch in ${PATCHES[@]+"${PATCHES[@]}"}; do
    printf 'patch=%s %s\n' "$(basename "$patch")" "$(sha256_stdin <"$patch")"
  done
} | sha256_stdin)"

# ---- the target folder -------------------------------------------------------
# Records the key the target folder is used with; when it held another one, or
# none, cargo is made to rebuild the upstream crates (see the header).
sync_target() {
  local mark="$TARGET/.solidcraft-key" prints
  if [[ -f "$mark" && "$(cat "$mark")" == "$KEY" ]]; then
    return
  fi
  if [[ -d "$TARGET" ]]; then
    # Cargo has two layouts: <profile>/.fingerprint/<crate>-<hash>/, and, in the
    # version cad/ uses, <profile>/build/<crate>/<hash>/fingerprint/. Both may
    # sit under a target triple.
    for prints in "$TARGET"/*/.fingerprint "$TARGET"/*/*/.fingerprint \
      "$TARGET"/*/build "$TARGET"/*/*/build; do
      [[ -d "$prints" ]] || continue
      say "the source changed: clearing the upstream crates' fingerprints in $prints"
      find "$prints" -mindepth 1 -maxdepth 1 \
        \( -name 'solidcraft-*' -o -name solidcore -o -name 'solidcore-*' -o -name 'cad-*' \) -exec rm -rf {} +
    done
  fi
  mkdir -p "$TARGET"
  printf '%s\n' "$KEY" >"$mark"
}

if [[ -z "${FORCE:-}" && -f "$SRC/.stamp" && "$(sed -n 's/^key=//p' "$SRC/.stamp")" == "$KEY" ]]; then
  sync_target
  say "$TAG is up to date in third_party/solidcraft/src (nothing to do)"
  exit 0
fi

# ---- fetch -------------------------------------------------------------------
WORK="$(mktemp -d "$DIR/.staging.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
STAGE="$WORK/src"
mkdir "$STAGE"

# The repository is kept apart from the files, so src/ is not a git checkout.
# The user's own git settings must not change the bytes written.
g() {
  git --git-dir="$WORK/git" --work-tree="$STAGE" \
    -c core.autocrlf=false -c core.hooksPath=/dev/null -c advice.detachedHead=false "$@"
}
git init -q --bare "$WORK/git"
g remote add origin "$URL"
say "fetching $TAG ($COMMIT) from $URL"
# Without file contents first, so that only the kept files' are downloaded. A
# server that cannot filter sends everything, which is as good.
g fetch -q --no-tags --depth 1 --filter=blob:none origin "$COMMIT" ||
  die "git could not fetch commit $COMMIT from $URL"
got="$(g rev-parse --verify 'FETCH_HEAD^{commit}')"
[[ "$got" == "$COMMIT" ]] || die "git fetched commit $got, the PIN says $COMMIT"
got="$(g rev-parse --verify "$COMMIT^{tree}")"
[[ "$got" == "$TREE" ]] || die "commit $COMMIT has tree $got, the PIN says $TREE"
# The kept files the server left out, in one request: left to itself, checkout
# asks for them one at a time, and there are thousands.
g read-tree "$COMMIT"
(cd "$STAGE" && g ls-files -s -- "${PATHSPECS[@]}") | cut -d' ' -f2 | LC_ALL=C sort -u >"$WORK/kept"
g rev-list --objects --missing=print "$COMMIT" | sed -n 's/^?//p' | LC_ALL=C sort -u >"$WORK/missing"
LC_ALL=C comm -12 "$WORK/kept" "$WORK/missing" >"$WORK/wanted"
if [[ -s "$WORK/wanted" ]]; then
  say "fetching the $(wc -l <"$WORK/wanted" | tr -d ' ') files to keep"
  g fetch -q --no-tags --no-write-fetch-head --filter=blob:none --stdin origin <"$WORK/wanted" ||
    die "git could not fetch the kept files from $URL"
fi
(cd "$STAGE" && g checkout -q "$COMMIT" -- "${PATHSPECS[@]}") ||
  die "the PIN's keep paths could not be written out"

# ---- patch -------------------------------------------------------------------
for patch in ${PATCHES[@]+"${PATCHES[@]}"}; do
  name="$(basename "$patch")"
  (cd "$STAGE" && g apply --whitespace=nowarn "$patch") ||
    die "patches/$name does not apply to $TAG"
  say "applied patches/$name"
done

# ---- install -----------------------------------------------------------------
printf 'key=%s\ntag=%s\ncommit=%s\n' "$KEY" "$TAG" "$COMMIT" >"$STAGE/.stamp"
find "$STAGE" -exec env TZ=UTC0 touch -h -t "$MTIME" {} +
if [[ -e "$SRC" ]]; then
  mv "$SRC" "$WORK/old"
fi
mv "$STAGE" "$SRC"
sync_target
say "$TAG is in third_party/solidcraft/src ($(find "$SRC" -type f | wc -l | tr -d ' ') files, $(du -sk "$SRC" | cut -f1) KiB)"
