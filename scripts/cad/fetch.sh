#!/usr/bin/env bash
# make cad-fetch: puts the pinned SolidCraft source, patched, in
# third_party/solidcraft/src/. Nothing of it is committed.
#
#   scripts/cad/fetch.sh
#   scripts/cad/fetch.sh --range v0.77.0 v0.78.0   what upstream did between two
#                                                  releases (below); src/ stays
#
# Steps: fetch the commit in third_party/solidcraft/PIN and check its commit
# and tree ids (git checks every object against them); write out only the
# PIN's `keep` paths less its `drop` paths; apply patches/NNNN-<name>.patch in
# order, exactly (no fuzz), stopping at the first that does not apply; give
# every file one fixed modification time; swap the result in. A run that fails
# leaves the old src/ as it was.
#
# Stamp: src/.stamp holds a key (the PIN's values and every patch). A run whose
# key matches does nothing. src/.patches/ holds the patches that were applied:
# cad/'s build script compares them with patches/ (cad/identity.rs), so that no
# worker says it has a patch that its kernel was built without. src/ is never compared with the key's sources, so
# edits made in it by hand are neither seen nor kept; see README.md there for
# how to write a patch.
#
# Modification times: cargo decides by them whether a path dependency changed.
# One fixed time lets it trust a target folder restored from a cache, over a
# fresh fetch. It also means cargo cannot see a changed patch, so when the key
# differs from the one the target folder was last used with, this script
# deletes upstream crates' fingerprints there and cargo rebuilds them: of the
# crates whose files changed when the target folder was last used with the src/
# being replaced (cargo then rebuilds what depends on them), else of all.
#
# --range: for whoever moves the pin (docs/dev/cad-kernel-sync.md). Upstream
# writes why a result or the file format changed into a file of its own, in a
# folder named pending/, and deletes those files when it cuts a release, so they
# are only in the commits between two tags. This fetches the whole history
# without file contents (minutes and about 200 MB the first time) into
# third_party/solidcraft/upstream/git, a bare repository, then the contents that
# are needed, and writes in third_party/solidcraft/upstream/<from>..<to>/:
#   commits.txt    each commit that touched a kept path, newest first
#   pending/       the files deleted from a pending/ folder on the way, under
#                  their own paths, as they last were
#   still-pending/ those still there at <to>: in that release, and not folded
#   files.txt      kept and ported (PORTED.toml) files that differ, with counts
#   diff.patch     the same as one patch, all but the lock files
#   rust-toolchain.toml   upstream's at <to>
# upstream/ is ignored by git, like src/, and none of it may be committed.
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

RANGE=()
case "${1:-}" in
  '') [[ $# -eq 0 ]] || { echo "usage: $0 [--range <from tag> <to tag>]" >&2; exit 2; } ;;
  --range)
    [[ $# -eq 3 ]] || { echo "usage: $0 [--range <from tag> <to tag>]" >&2; exit 2; }
    RANGE=("$2" "$3")
    ;;
  *) echo "usage: $0 [--range <from tag> <to tag>]" >&2; exit 2 ;;
esac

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

# ---- a commit range ------------------------------------------------------------
fetch_range() {
  local from="$1" to="$2" up="$DIR/upstream" tag out work got
  for tag in "$from" "$to"; do
    [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "tag '$tag' is not like v0.77.0"
  done
  r() { git --git-dir="$up/git" -c core.hooksPath=/dev/null "$@"; }
  [[ -d "$up/git" ]] || { mkdir -p "$up" && git init -q --bare "$up/git"; }
  # The remote's address is not kept: it may be another one next time.
  r config remote.origin.url "$URL"
  say "fetching the history of $from and $to from $URL"
  r fetch -q --no-tags --filter=blob:none origin "refs/tags/$from:refs/tags/$from" "refs/tags/$to:refs/tags/$to" ||
    die "git could not fetch $from and $to from $URL"
  if [[ "$from" == "$TAG" ]]; then
    got="$(r rev-parse --verify "$from^{commit}")"
    [[ "$got" == "$COMMIT" ]] || die "tag $from is commit $got, the PIN says $COMMIT"
  fi
  r merge-base --is-ancestor "$from" "$to" || die "$to does not come after $from"

  work="$(mktemp -d "$DIR/.staging.XXXXXX")"
  # shellcheck disable=SC2064
  trap "rm -rf '$work'" EXIT
  # What we took files from, beside what we build.
  local specs=("${PATHSPECS[@]}") path
  while IFS= read -r path; do
    specs+=(":(top,literal)$path")
  done < <({ sed -n '/^\[ported\]/,$p' "$DIR/PORTED.toml" 2>/dev/null || true; } |
    sed -e 's/^"[^"]*" *=//' -e '/^#/d' | grep -o '"[^"]*"' | tr -d '"' | LC_ALL=C sort -u)

  # Blob, then path, of each file a commit took out of a pending/ folder. The
  # newest deletion of a path comes first and is the one kept.
  r log --no-renames --diff-filter=D --raw --no-abbrev --format= "$from..$to" -- "${PATHSPECS[@]}" |
    awk -F'\t' '$2 ~ /(^|\/)pending\// && $2 !~ /README/ { split($1, f, " "); if (!seen[$2]++) print f[3] "\t" $2 }' >"$work/folded"
  r ls-tree -r --full-tree "$to" -- |
    awk -F'\t' '$2 ~ /(^|\/)pending\// && $2 !~ /README/ { split($1, f, " "); print f[3] "\t" $2 }' >"$work/all-pending"
  # ls-tree knows no pathspecs of this kind, so ask the kept paths of a diff
  # against nothing. (The README of such a folder is no change.)
  r diff-tree -r --root --no-commit-id --name-only "$(r hash-object -t tree /dev/null)" "$to" -- "${PATHSPECS[@]}" >"$work/kept"
  awk -F'\t' 'NR == FNR { keep[$0] = 1; next } keep[$2]' "$work/kept" "$work/all-pending" >"$work/open"
  r diff --no-renames --raw --no-abbrev "$from" "$to" -- "${specs[@]}" >"$work/raw"

  # Every file content needed below, in one request (see the fetch of src/).
  {
    cut -f1 "$work/folded" "$work/open"
    awk '{ print $3; print $4 }' "$work/raw" | grep -v '^0*$' || true
    r rev-parse --verify -q "$to:rust-toolchain.toml" || true
  } | LC_ALL=C sort -u >"$work/need"
  # Asking for a file fetches it, one at a time, unless git is told not to.
  GIT_NO_LAZY_FETCH=1 r cat-file --batch-check <"$work/need" | sed -n 's/ missing$//p' >"$work/wanted"
  if [[ -s "$work/wanted" ]]; then
    say "fetching the contents of $(wc -l <"$work/wanted" | tr -d ' ') files"
    # Without telling the server which commits are here: it would take their
    # files to be here too, and leave those out.
    r -c fetch.negotiationAlgorithm=noop fetch -q --no-tags --no-write-fetch-head --filter=blob:none --stdin origin <"$work/wanted" ||
      die "git could not fetch the files that changed from $URL"
  fi

  out="$work/out"
  mkdir -p "$out/pending" "$out/still-pending"
  local list to_dir blob
  for list in folded:pending open:still-pending; do
    to_dir="$out/${list#*:}"
    while IFS=$'\t' read -r blob path; do
      mkdir -p "$to_dir/$(dirname "$path")"
      r cat-file blob "$blob" >"$to_dir/$path"
    done <"$work/${list%%:*}"
  done
  r log --no-merges --date=short --format='%h %ad %s' "$from..$to" -- "${specs[@]}" >"$out/commits.txt"
  r diff --no-renames --numstat "$from" "$to" -- "${specs[@]}" >"$out/files.txt"
  r diff --no-renames "$from" "$to" -- "${specs[@]}" ':(top,exclude,glob)**/Cargo.lock' >"$out/diff.patch"
  r show "$to:rust-toolchain.toml" >"$out/rust-toolchain.toml" 2>/dev/null || rm -f "$out/rust-toolchain.toml"
  rm -rf "$up/$from..$to"
  mv "$out" "$up/$from..$to"
  say "third_party/solidcraft/upstream/$from..$to: $(r rev-list --count "$from..$to") commits, $(wc -l <"$up/$from..$to/commits.txt" | tr -d ' ') of them to files we keep; $(wc -l <"$work/folded" | tr -d ' ') pending files folded, $(wc -l <"$work/open" | tr -d ' ') still pending"
}
if [[ ${#RANGE[@]} -gt 0 ]]; then
  fetch_range "${RANGE[@]}"
  exit 0
fi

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
# With arguments: the key of the src/ that was replaced, then the names of the
# crates that differ from it.
sync_target() {
  local mark="$TARGET/.solidcraft-key" prints name what="every upstream crate"
  local clear=(-name 'solidcraft-*' -o -name solidcore -o -name 'solidcore-*' -o -name 'cad-*')
  if [[ -f "$mark" && "$(cat "$mark")" == "$KEY" ]]; then
    return
  fi
  if [[ $# -gt 1 && -f "$mark" && "$(cat "$mark")" == "$1" ]]; then
    shift
    what="$*"
    clear=()
    for name in "$@"; do
      # The older layout adds a hash to the folder's name.
      clear+=(${clear[@]+-o} -name "$name" -o -name "$name-????????????????")
    done
  fi
  if [[ -d "$TARGET" ]]; then
    # Cargo has two layouts: <profile>/.fingerprint/<crate>-<hash>/, and, in the
    # version cad/ uses, <profile>/build/<crate>/<hash>/fingerprint/. Both may
    # sit under a target triple.
    for prints in "$TARGET"/*/.fingerprint "$TARGET"/*/*/.fingerprint \
      "$TARGET"/*/build "$TARGET"/*/*/build; do
      [[ -d "$prints" ]] || continue
      say "the source changed: clearing fingerprints in $prints ($what)"
      find "$prints" -mindepth 1 -maxdepth 1 \( "${clear[@]}" \) -exec rm -rf {} +
    done
  fi
  mkdir -p "$TARGET"
  printf '%s\n' "$KEY" >"$mark"
}

# The patches a source was made with, for cad/'s build script.
keep_patches() {
  local to="$1/.patches"
  rm -rf "$to"
  mkdir "$to"
  [[ ${#PATCHES[@]} -eq 0 ]] || cp "${PATCHES[@]}" "$to/"
  find "$to" -exec env TZ=UTC0 touch -h -t "$MTIME" {} +
}

if [[ -z "${FORCE:-}" && -f "$SRC/.stamp" && "$(sed -n 's/^key=//p' "$SRC/.stamp")" == "$KEY" ]]; then
  sync_target
  # A source from before they were kept: the key says that these are the ones.
  if [[ ! -d "$SRC/.patches" ]]; then
    keep_patches "$SRC"
    TZ=UTC0 touch -t "$MTIME" "$SRC"
  fi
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
keep_patches "$STAGE"
find "$STAGE" -exec env TZ=UTC0 touch -h -t "$MTIME" {} +
OLD=()
if [[ -e "$SRC" ]]; then
  mv "$SRC" "$WORK/old"
  # The old key and the crates that differ, or nothing when a file outside a
  # crate's folder does: any crate may read that one.
  while IFS= read -r path; do
    case "$path" in
      .stamp | .patches/*) ;;
      crates/*/* | solidcore/crates/*/*)
        dir="${path%"${path#*crates/*/}"}"
        [[ -f "$STAGE/${dir}Cargo.toml" ]] || { OLD=(); break; }
        name="$(sed -n 's/^name *= *"\(.*\)"/\1/p' "$STAGE/${dir}Cargo.toml" | head -1)"
        [[ " ${OLD[*]-} " == *" $name "* ]] || OLD+=("$name")
        ;;
      *) OLD=(); break ;;
    esac
  done < <(git diff --no-index --name-only --no-renames "$WORK/old" "$STAGE" |
    sed -e "s|^$STAGE/||" -e "s|^/*${STAGE#/}/||" -e "s|^$WORK/old/||" -e "s|^/*${WORK#/}/old/||" | LC_ALL=C sort -u)
  if [[ ${#OLD[@]} -gt 0 ]]; then
    OLD=("$(sed -n 's/^key=//p' "$WORK/old/.stamp" 2>/dev/null)" "${OLD[@]}")
  fi
fi
mv "$STAGE" "$SRC"
sync_target ${OLD[@]+"${OLD[@]}"}
say "$TAG is in third_party/solidcraft/src ($(find "$SRC" -type f | wc -l | tr -d ' ') files, $(du -sk "$SRC" | cut -f1) KiB)"
