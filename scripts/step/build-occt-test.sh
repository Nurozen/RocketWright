#!/usr/bin/env bash
# `make check-scripts`: scripts/build-occt.sh never replaces a folder it did
# not make, an install root with spaces works through make, and the STEP
# check scripts never delete from an out folder they did not make.
#
# Nothing here builds or downloads OpenCascade: git, curl and cmake are
# stubs that fail, and the free-disk floor stops a run that gets past the
# prefix check before it touches anything. Every folder is a fresh temp one.
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
# BUILD_OCCT: another copy of the script to test (default: this checkout's).
SCRIPT="${BUILD_OCCT:-$REPO/scripts/build-occt.sh}"
TMP="$(mktemp -d /tmp/rw-occt-test.XXXXXX)"
trap 'rm -rf "$TMP"' EXIT

fails=0
fail() { printf 'build-occt-test: FAIL %s\n' "$*" >&2; fails=$((fails + 1)); }
pass() { printf 'build-occt-test: ok   %s\n' "$*"; }

# Stubs first on PATH: should the guard ever let a run through, it fails here
# instead of fetching or building.
STUBS="$TMP/stubs"
mkdir -p "$STUBS"
for tool in git curl cmake; do
  printf '#!/bin/sh\necho "stub %s called" >&2\nexit 97\n' "$tool" >"$STUBS/$tool"
  chmod +x "$STUBS/$tool"
done

# run <root> <kind> [env...]: the script's exit status and output.
run() {
  local root="$1" kind="$2"
  shift 2
  set +e
  OUT="$(env PATH="$STUBS:$PATH" RW_OCCT_ROOT="$root" RW_OCCT_FETCH=git "$@" "$SCRIPT" "$kind" 2>&1)"
  STATUS=$?
  set -e
}

# 1. A folder the user made, where a prefix would go: refused, untouched.
root="$TMP/user root"
mkdir -p "$root/shared/notes"
printf 'mine\n' >"$root/shared/notes/keep.txt"
run "$root" shared RW_OCCT_MIN_FREE_GIB=0
if [[ $STATUS -ne 0 && -f "$root/shared/notes/keep.txt" && "$OUT" == *"refusing to replace"* && "$OUT" != *"stub "* ]]; then
  pass "a folder without our stamp is refused before anything runs"
else
  fail "a folder without our stamp (status $STATUS, keep.txt $([[ -f "$root/shared/notes/keep.txt" ]] && echo kept || echo GONE)): $OUT"
fi

# 2. A stamp that is not ours (any other text) is no stamp.
mkdir -p "$root/static"
printf 'built by hand\n' >"$root/static/.stamp"
printf 'x\n' >"$root/static/keep.txt"
run "$root" static RW_OCCT_MIN_FREE_GIB=0
if [[ $STATUS -ne 0 && -f "$root/static/keep.txt" && "$OUT" == *"refusing to replace"* ]]; then
  pass "a foreign .stamp is not ours"
else
  fail "a foreign .stamp (status $STATUS): $OUT"
fi

# 3. A link in the prefix's place is not a folder this script made.
mkdir -p "$TMP/elsewhere" "$TMP/linked"
printf 'x\n' >"$TMP/elsewhere/keep.txt"
ln -s "$TMP/elsewhere" "$TMP/linked/shared"
run "$TMP/linked" shared RW_OCCT_MIN_FREE_GIB=0
if [[ $STATUS -ne 0 && -f "$TMP/elsewhere/keep.txt" && -L "$TMP/linked/shared" && "$OUT" == *"refusing to replace"* ]]; then
  pass "a link in the prefix's place is refused"
else
  fail "a link in the prefix's place (status $STATUS): $OUT"
fi

# 4. Our own stale install, or an empty folder, passes the check: the run
#    stops at the free-disk floor, with the prefix as it was.
mkdir -p "$TMP/ours/static" "$TMP/ours/shared"
printf 'key=%064d\n' 0 >"$TMP/ours/static/.stamp"
printf 'old\n' >"$TMP/ours/static/BUILD_INFO"
for kind in static shared; do
  run "$TMP/ours" "$kind" RW_OCCT_MIN_FREE_GIB=999999
  if [[ $STATUS -ne 0 && "$OUT" == *"GiB free"* && "$OUT" != *"refusing"* ]]; then
    pass "$kind: our stamp, or an empty folder, may be replaced"
  else
    fail "$kind: our stamp or an empty folder (status $STATUS): $OUT"
  fi
done
[[ -f "$TMP/ours/static/BUILD_INFO" ]] || fail "a refused run changed our own install"

# 5. Spaces in RW_OCCT_ROOT through make: one script call with the whole
#    root, and, when this checkout has an install, `make occt` finds it.
dry="$(make -s -n -C "$REPO" occt RW_OCCT_ROOT="$TMP/My CAD/occt" OCCT_KINDS=static)"
if [[ "$dry" == *"RW_OCCT_ROOT=\"$TMP/My CAD/occt\""*"scripts/build-occt.sh static"* ]]; then
  pass "make occt passes a root with spaces whole"
else
  fail "make occt with spaces: $dry"
fi
install="$REPO/third_party/occt/install"
if [[ -f "$install/static/.stamp" ]]; then
  mkdir -p "$TMP/My CAD"
  ln -s "$install" "$TMP/My CAD/occt"
  set +e
  out="$(env PATH="$STUBS:$PATH" make -s -C "$REPO" occt RW_OCCT_ROOT="$TMP/My CAD/occt" OCCT_KINDS=static 2>&1)"
  status=$?
  set -e
  if [[ $status -eq 0 && "$out" == *"static: current ($TMP/My CAD/occt/static)"* ]]; then
    pass "make occt finds the install through a root with spaces"
  else
    fail "make occt through a root with spaces (status $status): $out"
  fi
else
  pass "no OpenCascade install here; the live spaces case is skipped"
fi

# 6. The STEP check scripts never delete what they did not make: a
#    folder with files and no stamp of theirs is refused before cargo runs,
#    with every file kept; a new folder is made and stamped. Cargo is a stub
#    that fails, so nothing is built.
printf '#!/bin/sh\necho "stub cargo called" >&2\nexit 97\n' >"$STUBS/cargo"
chmod +x "$STUBS/cargo"
for script in check binary shared; do
  foreign="$TMP/out $script"
  mkdir -p "$foreign/run1" "$foreign/reloc"
  printf 'mine\n' >"$foreign/run1/keep.step"
  printf 'mine\n' >"$foreign/reloc/keep.txt"
  printf 'mine\n' >"$foreign/rocketwright-notes.txt"
  set +e
  OUT="$(env PATH="$STUBS:$PATH" CARGO="$STUBS/cargo" "$REPO/scripts/step/$script.sh" "$foreign" 2>&1)"
  STATUS=$?
  set -e
  kept=$(find "$foreign" -type f | wc -l | tr -d ' ')
  if [[ $STATUS -ne 0 && $kept -eq 3 && ! -e "$foreign/.rw-step-out" && "$OUT" == *"refusing to use"* && "$OUT" != *"stub cargo"* ]]; then
    pass "step/$script.sh refuses a folder it did not make, untouched"
  else
    fail "step/$script.sh with a foreign folder (status $STATUS, $kept of 3 files kept): $OUT"
  fi
  # Another script's stamp is not this one's.
  printf 'scripts/step/other.sh\n' >"$foreign/.rw-step-out"
  set +e
  OUT="$(env PATH="$STUBS:$PATH" CARGO="$STUBS/cargo" "$REPO/scripts/step/$script.sh" "$foreign" 2>&1)"
  STATUS=$?
  set -e
  if [[ $STATUS -ne 0 && "$OUT" == *"refusing to use"* && "$(cat "$foreign/.rw-step-out")" == "scripts/step/other.sh" ]]; then
    pass "step/$script.sh refuses a folder another script stamped"
  else
    fail "step/$script.sh with another script's stamp (status $STATUS): $OUT"
  fi
  fresh="$TMP/fresh $script/out"
  set +e
  OUT="$(env PATH="$STUBS:$PATH" CARGO="$STUBS/cargo" "$REPO/scripts/step/$script.sh" "$fresh" 2>&1)"
  set -e
  if [[ "$(cat "$fresh/.rw-step-out" 2>/dev/null)" == "scripts/step/$script.sh" && "$OUT" != *"refusing"* ]]; then
    pass "step/$script.sh makes and stamps a new folder"
  else
    fail "step/$script.sh with a new folder: $OUT"
  fi
done

if [[ $fails -ne 0 ]]; then
  printf 'build-occt-test: %d failed\n' "$fails" >&2
  exit 1
fi
echo "build-occt-test: all passed"
