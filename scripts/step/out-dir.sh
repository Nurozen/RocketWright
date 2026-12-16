# shellcheck shell=bash
# Sourced by the STEP check scripts (check.sh, binary.sh, shared.sh): the
# output folder they are given is theirs before they delete anything in it.
#
#   claim_out_dir <dir> <owner> [<default>]
#
# A folder is the script's when it does not exist yet (it is made), when it
# is empty, when it holds the stamp `.rw-step-out` naming <owner> (an
# earlier run of the same script), or when it is <default>: the script's own
# folder under the build's target/, which earlier runs made before the
# stamp existed. Then the stamp is written and the
# folder's real path is printed. Anything else (a folder with files the
# script did not make, one another script stamped, a file, a link) is
# refused with the reason on stderr and status 1, and nothing in it is
# touched. The scripts delete only their own fixed names inside a folder
# they claimed.

claim_out_dir() {
  local dir=$1 owner=$2 default=${3:-} stamp=.rw-step-out
  if [ -L "$dir" ]; then
    printf '%s: refusing to use %s: it is a link; give a folder\n' "$owner" "$dir" >&2
    return 1
  fi
  if [ -e "$dir" ] && [ ! -d "$dir" ]; then
    printf '%s: refusing to use %s: it is not a folder\n' "$owner" "$dir" >&2
    return 1
  fi
  if [ "$dir" != "$default" ] && [ -d "$dir" ] && [ -n "$(ls -A "$dir")" ]; then
    if [ ! -f "$dir/$stamp" ] || [ "$(cat "$dir/$stamp")" != "$owner" ]; then
      printf '%s: refusing to use %s: it holds files this script did not make (no %s stamp naming %s); give a new or empty folder\n' \
        "$owner" "$dir" "$stamp" "$owner" >&2
      return 1
    fi
  fi
  mkdir -p "$dir" || return 1
  printf '%s\n' "$owner" > "$dir/$stamp" || return 1
  (cd "$dir" && pwd -P)
}
