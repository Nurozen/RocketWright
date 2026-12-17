# shellcheck shell=bash
# Sourced by the STEP check scripts (check.sh, binary.sh, shared.sh): the
# output folder they are given is theirs before they delete anything in it.
#
#   claim_out_dir <dir> <owner> [<default>]
#
# The folder is resolved once, physically, as the file system names it
# (links followed where they stand, `..` taken after them), and every check
# and every later use is of that real path: a shell's logical `cd` would
# cancel `link/..` before following the link and land somewhere else.
#
# A folder is the script's when it does not exist yet (it is made), when it
# is empty, when it holds the stamp `.rw-step-out` naming <owner> (an
# earlier run of the same script), or when it is <default>: the script's own
# folder under the build's target/, which earlier runs made before the
# stamp existed, as long as it is a folder and not a link. Then the stamp
# is written and the folder's real path is printed; the caller uses only
# that path. Anything else (a folder with files the script did not make,
# one another script stamped, a file, a link) is refused with the reason on
# stderr and status 1, and nothing in it is touched. The scripts delete
# only their own fixed names inside a folder they claimed.

# The real path of an existing folder, or nothing. The system's pwd, not the
# shell's: bash's own keeps the letter case it was given, the system's
# reports the file system's.
real_dir() {
  (CDPATH='' cd -P -- "$1" 2>/dev/null && env pwd -P)
}

claim_out_dir() {
  local dir=$1 owner=$2 default=${3:-} stamp=.rw-step-out real real_default=""
  # A trailing slash would make a link look like the folder it points to.
  while [ "${#dir}" -gt 1 ] && [ "${dir%/}" != "$dir" ]; do dir=${dir%/}; done
  if [ -L "$dir" ]; then
    printf '%s: refusing to use %s: it is a link; give a folder\n' "$owner" "$dir" >&2
    return 1
  fi
  if [ -e "$dir" ] && [ ! -d "$dir" ]; then
    printf '%s: refusing to use %s: it is not a folder\n' "$owner" "$dir" >&2
    return 1
  fi
  # A folder that is not there yet is made empty, so it is the script's.
  if [ ! -e "$dir" ]; then
    mkdir -p -- "$dir" || return 1
  fi
  real=$(real_dir "$dir")
  if [ -z "$real" ]; then
    printf '%s: refusing to use %s: cannot resolve it\n' "$owner" "$dir" >&2
    return 1
  fi
  # The default is exempt only as the real folder at its own name: made a
  # link, it is anyone's folder, and gets no exemption.
  while [ "${#default}" -gt 1 ] && [ "${default%/}" != "$default" ]; do default=${default%/}; done
  if [ -n "$default" ] && [ -d "$default" ] && [ ! -L "$default" ]; then
    real_default=$(real_dir "$default")
  fi
  if [ "$real" != "$real_default" ] && [ -n "$(ls -A "$real")" ]; then
    if [ ! -f "$real/$stamp" ] || [ -L "$real/$stamp" ] || [ "$(cat "$real/$stamp")" != "$owner" ]; then
      printf '%s: refusing to use %s: it holds files this script did not make (no %s stamp naming %s); give a new or empty folder\n' \
        "$owner" "$dir" "$stamp" "$owner" >&2
      return 1
    fi
  fi
  # A stamp that is a link would carry the write somewhere else.
  if [ -L "$real/$stamp" ]; then rm -f -- "$real/$stamp" || return 1; fi
  printf '%s\n' "$owner" > "$real/$stamp" || return 1
  printf '%s\n' "$real"
}
