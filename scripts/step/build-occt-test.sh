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

# 7. The folder that is checked is the folder that is used. `link/../out`
#    names sub/out to the file system (the link is followed before `..`)
#    but /work/out to a shell's logical `cd`; whichever folder the script
#    takes, the one beside the link with someone's files stays untouched,
#    and the folder it stamps is the folder it reports. Through a link to a
#    folder, in any letter case the file system accepts, the same holds.
for script in check binary shared; do
  w="$TMP/dots $script"
  mkdir -p "$w/sub/build" "$w/sub/out" "$w/out/run1" "$w/out/probe" "$w/out/reloc"
  ln -s "$w/sub/build" "$w/link"
  printf 'mine\n' >"$w/out/run1/notes"
  printf 'mine\n' >"$w/out/probe/notes"
  printf 'mine\n' >"$w/out/reloc/notes"
  printf 'my report\n' >"$w/out/report.md"
  set +e
  OUT="$(env PATH="$STUBS:$PATH" CARGO="$STUBS/cargo" "$REPO/scripts/step/$script.sh" "$w/link/../out" 2>&1)"
  set -e
  kept=$(find "$w/out" -type f | wc -l | tr -d ' ')
  if [[ $kept -eq 4 && "$(cat "$w/out/report.md")" == "my report" && ! -e "$w/out/.rw-step-out" ]]; then
    pass "step/$script.sh with link/../out leaves the folder beside the link alone"
  else
    fail "step/$script.sh with link/../out ($kept of 4 files kept, report: $(cat "$w/out/report.md")): $OUT"
  fi
  # The folder the file system meant was claimed, and only it.
  if [[ "$(cat "$w/sub/out/.rw-step-out" 2>/dev/null)" == "scripts/step/$script.sh" ]]; then
    pass "step/$script.sh stamps the folder the file system names"
  else
    fail "step/$script.sh did not stamp sub/out: $OUT"
  fi

  # A folder reached through a link in an earlier component, with someone's
  # files: refused, whatever the spelling.
  mkdir -p "$w/real/theirs"
  printf 'mine\n' >"$w/real/theirs/keep.txt"
  ln -s "$w/real" "$w/via"
  for given in "$w/via/theirs" "$w/via/theirs/" "$w/via/./theirs"; do
    set +e
    OUT="$(env PATH="$STUBS:$PATH" CARGO="$STUBS/cargo" "$REPO/scripts/step/$script.sh" "$given" 2>&1)"
    STATUS=$?
    set -e
    if [[ $STATUS -ne 0 && -f "$w/real/theirs/keep.txt" && ! -e "$w/real/theirs/.rw-step-out" && "$OUT" == *"refusing to use"* ]]; then
      pass "step/$script.sh refuses someone's folder given as $(basename "$given")"
    else
      fail "step/$script.sh with $given (status $STATUS): $OUT"
    fi
  done
  upper="$(printf '%s' "$w/real/theirs" | tr '[:lower:]' '[:upper:]')"
  if [[ -d "$upper" ]]; then
    set +e
    OUT="$(env PATH="$STUBS:$PATH" CARGO="$STUBS/cargo" "$REPO/scripts/step/$script.sh" "$upper" 2>&1)"
    STATUS=$?
    set -e
    if [[ $STATUS -ne 0 && -f "$w/real/theirs/keep.txt" && "$OUT" == *"refusing to use"* ]]; then
      pass "step/$script.sh refuses someone's folder in another letter case"
    else
      fail "step/$script.sh with $upper (status $STATUS): $OUT"
    fi
  fi
done

# 8. The script's own default folder is exempt from the stamp only as a real
#    folder. Made a link (to a folder with someone's files), it is refused
#    like any other link, and naming the link's target does not borrow the
#    default's exemption either.
d="$TMP/linked default"
mkdir -p "$d/target" "$d/cad/run1"
printf 'mine\n' >"$d/cad/run1/notes"
printf 'my report\n' >"$d/cad/report.md"
ln -s "$d/cad" "$d/target/step"
for given in "$d/cad" "$d/target/step" "$d/target/step/"; do
  set +e
  OUT="$(
    # shellcheck source=scripts/step/out-dir.sh
    . "$REPO/scripts/step/out-dir.sh"
    claim_out_dir "$given" scripts/step/check.sh "$d/target/step" 2>&1
  )"
  STATUS=$?
  set -e
  if [[ $STATUS -ne 0 && -f "$d/cad/run1/notes" && "$(cat "$d/cad/report.md")" == "my report" \
    && ! -e "$d/cad/.rw-step-out" && "$OUT" == *"refusing to use"* ]]; then
    pass "a linked default folder is refused, given as ${given#"$d/"}"
  else
    fail "linked default, given as $given (status $STATUS): $OUT"
  fi
done
# The real default folder, left by an earlier run without a stamp, stays the
# script's own.
rm "$d/target/step"
mkdir -p "$d/target/step/run1"
printf 'old\n' >"$d/target/step/run1/notes"
set +e
OUT="$(
  . "$REPO/scripts/step/out-dir.sh"
  claim_out_dir "$d/target/step" scripts/step/check.sh "$d/target/step" 2>&1
)"
STATUS=$?
set -e
if [[ $STATUS -eq 0 && "$(cat "$d/target/step/.rw-step-out")" == "scripts/step/check.sh" ]]; then
  pass "the real default folder is still the script's own"
else
  fail "real default folder (status $STATUS): $OUT"
fi

if [[ $fails -ne 0 ]]; then
  printf 'build-occt-test: %d failed\n' "$fails" >&2
  exit 1
fi
echo "build-occt-test: all passed"
