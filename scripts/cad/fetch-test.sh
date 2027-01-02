#!/usr/bin/env bash
# `make check-scripts`: scripts/cad/fetch.sh writes the pinned commit's kept
# files, patched and with one date; does nothing the second time; fetches
# again when the PIN or a patch changed; and refuses a commit that is not
# there, a tree that is not the commit's and a patch that does not apply,
# leaving the old source in place. And --range writes what happened between two
# releases, the reasons a release deletes with it.
#
# Runs on a small repository made here, so it needs neither the network nor
# SolidCraft. Every folder is a fresh temp one.
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TMP="$(mktemp -d /tmp/rw-cad-fetch-test.XXXXXX)"
trap 'rm -rf "$TMP"' EXIT
unset FORCE CARGO_TARGET_DIR GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE

fails=0
fail() { printf 'cad-fetch-test: FAIL %s\n' "$*" >&2; fails=$((fails + 1)); }
pass() { printf 'cad-fetch-test: ok   %s\n' "$*"; }
# check <what> <command...>
check() {
  local what="$1"
  shift
  if "$@"; then pass "$what"; else fail "$what: $OUT"; fi
}

# ---- an upstream, and a checkout that pins it --------------------------------
UP="$TMP/up"
mkdir -p "$UP/crates/a/src" "$UP/crates/a/tests" "$UP/apps"
printf 'one\ntwo\nthree\n' >"$UP/crates/a/src/lib.rs"
printf 'mark\n' >"$UP/crates/a/src/mark.rs"
printf '[package]\nname = "solidcore-a"\n' >"$UP/crates/a/Cargo.toml"
printf 'test\n' >"$UP/crates/a/tests/t.rs"
printf 'app\n' >"$UP/apps/app.rs"
printf 'notice\n' >"$UP/NOTICE"
up() { git -C "$UP" -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false "$@"; }
up init -q
up add -A
up commit -q -m one
COMMIT="$(up rev-parse HEAD)"
TREE="$(up rev-parse 'HEAD^{tree}')"

ROOT="$TMP/a checkout"
DIR="$ROOT/third_party/solidcraft"
SRC="$DIR/src"
mkdir -p "$ROOT/scripts/cad" "$DIR/patches"
cp "$REPO/scripts/cad/fetch.sh" "$ROOT/scripts/cad/"
write_pin() {
  printf '%s\n' '# a comment' 'tag=v1.2.3' "commit=$1" "tree=$2" 'git=https://example.invalid/up.git' \
    'keep=NOTICE' 'keep=crates/a/**' 'drop=crates/*/tests/**' 'drop=crates/a/src/mark.rs' >"$DIR/PIN"
}
write_patch() { # <file> <line to replace> <its replacement>
  printf 'Why.\n\ndiff --git a/crates/a/src/lib.rs b/crates/a/src/lib.rs\n--- a/crates/a/src/lib.rs\n+++ b/crates/a/src/lib.rs\n@@ -1,3 +1,3 @@\n one\n-%s\n+%s\n three\n' "$2" "$3" >"$DIR/patches/$1"
}
run() {
  set +e
  OUT="$(env RW_SOLIDCRAFT_GIT="file://$UP" "$@" "$ROOT/scripts/cad/fetch.sh" 2>&1)"
  STATUS=$?
  set -e
}
ok() { [[ $STATUS -eq 0 ]]; }
refused() { [[ $STATUS -ne 0 && "$OUT" == *"$1"* ]]; }
idle() { ok && [[ "$OUT" == *"nothing to do"* ]]; }
line_is() { [[ "$(sed -n 2p "$SRC/crates/a/src/lib.rs")" == "$1" ]]; }
clean() { [[ -z "$(find "$DIR" -name '.staging.*')" ]]; }

# ---- a first run -------------------------------------------------------------
write_pin "$COMMIT" "$TREE"
write_patch 0001-two.patch two TWO
run
check "a first run succeeds" ok
check "the patch is applied" line_is TWO
kept="$(cd "$SRC" && find . -type f | sort | tr '\n' ' ')"
check "only the kept files and our patches are there" test "$kept" = "./.patches/0001-two.patch ./.stamp ./NOTICE ./crates/a/Cargo.toml ./crates/a/src/lib.rs "
new="$(find "$SRC" -newermt '2020-01-02' | head -1)"
check "every file and folder has the fixed date" test -z "$new"
check "no staging folder is left" clean

# ---- the second run, and what makes a third fetch ----------------------------
run
check "a second run does nothing" idle
rm -r "$SRC/.patches"
run
check "a source from before the patches were kept gets them without a fetch" idle
check "and they are ours" diff -r "$DIR/patches" "$SRC/.patches"
check "and have the fixed date" test -z "$(find "$SRC" -newermt '2020-01-02' | head -1)"
printf '# another comment\n' >>"$DIR/PIN"
run
check "a comment in the PIN changes nothing" idle

prints="$ROOT/cad/target/release/.fingerprint"
mkdir -p "$prints/solidcraft-doc-1" "$prints/solidcore-2" "$prints/cad-geom-3" "$prints/serde-4" "$prints/rw-cad-5" \
  "$prints/solidcore-a-0123456789abcdef" "$prints/solidcore-a-more-0123456789abcdef"
# The same, as the cargo cad/ uses lays it out.
units="$ROOT/cad/target/release/build"
mkdir -p "$units/solidcore-a/6/fingerprint" "$units/solidcraft-kernel/1/fingerprint" "$units/solidcore/5/fingerprint" "$units/cad-geom/2/fingerprint" "$units/serde/3/fingerprint" "$units/rw-cad/4/fingerprint"
run
check "an unchanged source keeps cargo's fingerprints" test -d "$prints/solidcraft-doc-1"
write_patch 0001-two.patch two Zwei
run
check "a changed patch fetches again" line_is Zwei
check "and is the one that is kept" diff -r "$DIR/patches" "$SRC/.patches"
check "and clears the fingerprints of the crate it changed" test ! -d "$prints/solidcore-a-0123456789abcdef" -a ! -d "$units/solidcore-a"
check "and of no other" test -d "$prints/solidcore-a-more-0123456789abcdef" -a -d "$prints/solidcore-2" -a -d "$units/solidcraft-kernel"
run FORCE=1
check "FORCE=1 fetches again" test "$STATUS" -eq 0 -a "${OUT#*fetching}" != "$OUT"
echo another >"$ROOT/cad/target/.solidcraft-key"
write_patch 0001-two.patch two Deux
run
check "a target folder of another source loses the upstream crates' fingerprints only" test "$(ls "$prints" | tr '\n' ' ')" = "rw-cad-5 serde-4 "
check "and those of cargo's newer layout" test "$(ls "$units" | tr '\n' ' ')" = "rw-cad serde "
write_patch 0001-two.patch two Zwei
run

# ---- refusals ----------------------------------------------------------------
write_patch 0002-gone.patch missing here
run
check "a patch that does not apply is named" refused "patches/0002-gone.patch does not apply"
check "and the old source stays" line_is Zwei
rm "$DIR/patches/0002-gone.patch"
touch "$DIR/patches/fix.patch"
run
check "a misnamed patch is refused" refused "patches/fix.patch is not named"
rm "$DIR/patches/fix.patch"
write_pin "${COMMIT%?????}00000" "$TREE"
run
check "a commit that is not there is refused" refused "could not fetch commit"
write_pin "$COMMIT" "${TREE%?????}00000"
run
check "a tree that is not the commit's is refused" refused "has tree $TREE"
write_pin "$COMMIT" "$TREE"
printf 'keep=gone/**\n' >>"$DIR/PIN"
run
check "a keep path that is gone is refused" refused "gone/**"
check "the old source is still there" line_is Zwei
check "no staging folder is left after a refusal" clean

# ---- a range of commits ------------------------------------------------------
# Upstream works on main and merges it into release, so a tag's first parent is
# the tag before. A reason is added on main, changed, and folded there.
write_pin "$COMMIT" "$TREE"
printf '[ported]\n# "x" = ["crates/no/not.rs"]\n"cad/ours.rs" = [\n    "crates/b/ported.rs",\n]\n' >"$DIR/PORTED.toml"
note() { printf '%s\n' "$2" >"$UP/$1"; up add -A; up commit -q -m "$3"; }
main="$(up symbolic-ref --short HEAD)"
up tag v1.2.3
mkdir -p "$UP/crates/a/pending" "$UP/crates/b" "$UP/apps/pending"
note crates/a/pending/README.md 'how to' 'Say how'
note crates/a/pending/blend-wide.txt 'blend: first words' 'Blend wider'
note crates/a/pending/blend-wide.txt 'blend: a wide round is built' 'Say it better'
note crates/a/pending/late.txt 'offset: still to come' 'Offset'
note crates/b/ported.rs 'ported' 'Change what we ported'
note crates/b/other.rs 'other' 'Change what we do not keep'
note apps/pending/words.txt 'app words' 'App words'
up rm -q crates/a/pending/blend-wide.txt apps/pending/words.txt
note crates/a/src/lib.rs 'four' 'Release 1.3.0'
up checkout -q -b release v1.2.3
up merge -q --no-ff -m 'Merge main into release' "$main"
up tag v1.3.0
up config uploadpack.allowFilter true
up config uploadpack.allowAnySHA1InWant true
range() {
  set +e
  OUT="$(env RW_SOLIDCRAFT_GIT="file://$UP" "$ROOT/scripts/cad/fetch.sh" --range "$@" 2>&1)"
  STATUS=$?
  set -e
}
IN="$DIR/upstream/v1.2.3..v1.3.0"
cp "$DIR/PIN" "$TMP/pin-before"
range v1.2.3 v1.3.0
check "a range is fetched" ok
check "with the reason a release deleted, as it last was" test "$(cat "$IN/pending/crates/a/pending/blend-wide.txt")" = "blend: a wide round is built"
check "and no other" test "$(cd "$IN" && find pending still-pending -type f | sort | tr '\n' ' ')" = "pending/crates/a/pending/blend-wide.txt still-pending/crates/a/pending/late.txt "
check "and the commits to files we keep or ported" test "$(cut -d' ' -f3- "$IN/commits.txt" | sort | tr '\n' ',')" = "Blend wider,Change what we ported,Offset,Release 1.3.0,Say how,Say it better,"
check "and what they changed" grep -q '^+four' "$IN/diff.patch"
check "and not what we neither keep nor ported" test "$(cat "$IN/diff.patch" "$IN/files.txt" | grep -c 'crates/b/other\|apps/')" = 0
check "the source and the PIN stay" test "$(sed -n 2p "$SRC/crates/a/src/lib.rs")" = Zwei -a -z "$(diff "$DIR/PIN" "$TMP/pin-before")"
range v1.2.3 v1.3.0
check "the same range again" ok
range v1.3.0 v1.2.3
check "a range the wrong way round is refused" refused "does not come after"
range v1.2.3 v9.9.9
check "a tag that is not there is refused" refused "could not fetch"
range v1.2.3 main
check "a branch is refused" refused "is not like"
range v1.2.3
check "one tag is refused" refused "usage"
check "no staging folder is left after a range" clean
check "git ignores what a range writes" test "$(cd "$REPO" && git check-ignore third_party/solidcraft/upstream/git)" = third_party/solidcraft/upstream/git

[[ $fails -eq 0 ]] || { printf 'cad-fetch-test: %s failed\n' "$fails" >&2; exit 1; }
