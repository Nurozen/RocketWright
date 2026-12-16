#!/usr/bin/env bash
# Shared-mode OpenCascade beside a binary (R9.9, plan step 6.5, deviation 17):
# for each executable named, copies the OpenCascade shared libraries it loads,
# directly or through another of them, into the executable's own directory,
# and leaves its run path relative only, so the directory can move anywhere.
#
#   scripts/step/stage-shared.sh <OpenCascade lib dir> <executable>...
#
# Used by `make check-step-shared` (scripts/step/shared.sh), `make kit` and
# `make package` when RW_OCCT_LINK=shared. The executable must already sit
# where it ships; the libraries land beside it.
#
# 1. The libraries: every dependency that names a file in the lib dir, and
#    theirs, to the end (macOS: the `@rpath/` names `otool -L` lists; Linux:
#    the NEEDED entries `readelf -d` lists). Each is copied under the name the
#    loader asks for (libTKernel.8.0.dylib, libTKernel.so.8.0), as a real
#    file, not a link. The libraries already carry their own relative run
#    path (scripts/build-occt.sh).
# 2. The executable's run path: the build adds the install's absolute lib dir
#    after `@loader_path` or `$ORIGIN`, for runs from target/. It is removed
#    here, so nothing outside the directory is searched. macOS: each absolute
#    LC_RPATH goes (install_name_tool), then the file is signed again ad hoc,
#    which an arm64 binary needs to start. Linux: `patchelf --set-rpath
#    '$ORIGIN'` when patchelf is installed; without it the absolute entry
#    stays, searched second, and step 3 still proves the first one wins.
# 3. The proof: every OpenCascade library the executable and the staged
#    libraries name is in the directory (macOS: each `@rpath/` name, and no
#    run path left but `@loader_path` or `@executable_path`); on Linux `ldd`
#    resolves each one to the directory.
#
# Prints one line per executable: how many libraries it needed and where.
set -euo pipefail

die() { printf 'stage-shared: %s\n' "$*" >&2; exit 1; }

[ $# -ge 2 ] || die "usage: stage-shared.sh <OpenCascade lib dir> <executable>..."
libdir=$(cd "$1" 2> /dev/null && pwd -P) || die "no lib dir $1"
shift
os=$(uname -s)

# The run paths (LC_RPATH) of one Mach-O file, one per line, whole: `otool -l`
# prints `path <path> (offset <n>)`, and a path may hold spaces.
rpaths_of() {
  local out
  out=$(otool -l "$1")
  awk '/cmd LC_RPATH/ { getline; getline; sub(/^[ \t]*path /, ""); sub(/ \(offset [0-9]+\)$/, ""); print }' <<< "$out"
}

# The OpenCascade libraries one file names, one per line.
deps_of() {
  local out
  case "$os" in
    Darwin)
      out=$(otool -L "$1")
      sed -n 's|^[[:space:]]*@rpath/\([^ ]*\) .*|\1|p' <<< "$out" | while IFS= read -r n; do
        if [ -e "$libdir/$n" ]; then printf "%s\n" "$n"; fi
      done
      ;;
    *)
      out=$(readelf -d "$1")
      sed -n 's|.*(NEEDED).*\[\(.*\)\]$|\1|p' <<< "$out" | while IFS= read -r n; do
        if [ -e "$libdir/$n" ]; then printf "%s\n" "$n"; fi
      done
      ;;
  esac
  return 0
}

case "$os" in
  Darwin) for t in otool install_name_tool codesign; do command -v "$t" > /dev/null || die "needs $t (Xcode command line tools)"; done ;;
  *) command -v readelf > /dev/null || die "needs readelf (binutils)"; command -v ldd > /dev/null || die "needs ldd" ;;
esac

for exe in "$@"; do
  [ -f "$exe" ] || die "no executable $exe"
  dest=$(cd "$(dirname "$exe")" && pwd -P)
  [ "$dest" != "$libdir" ] || die "$exe is already in the OpenCascade lib dir"

  # 1. The closure, breadth first.
  queue=$(deps_of "$exe")
  [ -n "$queue" ] || die "$exe loads no OpenCascade library from $libdir: not a shared-mode build (RW_OCCT_LINK=shared)"
  seen=""
  while [ -n "$queue" ]; do
    next=""
    while IFS= read -r n; do
      [ -n "$n" ] || continue
      case " $seen " in *" $n "*) continue ;; esac
      seen="$seen $n"
      next="$next
$(deps_of "$libdir/$n")"
    done <<< "$queue"
    queue=$(printf '%s\n' "$next" | sed '/^$/d')
  done
  for n in $seen; do
    rm -f "$dest/$n"
    cp -L "$libdir/$n" "$dest/$n"
    chmod 755 "$dest/$n"
  done

  # 2. Relative run paths only.
  case "$os" in
    Darwin)
      rpaths=$(rpaths_of "$exe")
      changed=0
      while IFS= read -r p; do
        [ -n "$p" ] || continue
        case "$p" in
          @loader_path* | @executable_path*) ;;
          *) install_name_tool -delete_rpath "$p" "$exe" 2> /dev/null; changed=1 ;;
        esac
      done <<< "$rpaths"
      if ! rpaths_of "$exe" | grep -qx '@loader_path'; then
        install_name_tool -add_rpath @loader_path "$exe"
        changed=1
      fi
      if [ "$changed" = 1 ]; then codesign --force --sign - "$exe" 2> /dev/null; fi
      ;;
    *)
      if command -v patchelf > /dev/null; then
        # shellcheck disable=SC2016  # the literal text $ORIGIN, for ld.so
        patchelf --set-rpath '$ORIGIN' "$exe"
      else
        echo "stage-shared: patchelf not installed; $(basename "$exe") keeps the build's absolute run path after \$ORIGIN" >&2
      fi
      ;;
  esac

  # 3. The proof.
  case "$os" in
    Darwin)
      bad=$(rpaths_of "$exe" | grep -v -e '^@loader_path' -e '^@executable_path' || true)
      [ -z "$bad" ] || die "$exe still searches $(echo "$bad" | tr '\n' ' ')"
      # The library names hold no spaces; $dest may.
      files=("$exe")
      for n in $seen; do files+=("$dest/$n"); done
      for f in "${files[@]}"; do
        out=$(otool -L "$f")
        while IFS= read -r n; do
          [ -n "$n" ] || continue
          case "$n" in libTK*) [ -f "$dest/$n" ] || die "$(basename "$f") loads @rpath/$n, which is not beside $exe" ;; esac
        done < <(sed -n 's|^[[:space:]]*@rpath/\([^ ]*\) .*|\1|p' <<< "$out")
      done
      ;;
    *)
      out=$(ldd "$exe")
      for n in $seen; do
        line=$(grep -F "$n =>" <<< "$out" | head -n 1)
        case "$line" in
          *"=> $dest/$n "*) ;;
          *) die "$(basename "$exe"): $n resolves as '${line:-nothing}', not beside it in $dest" ;;
        esac
      done
      if grep -q 'not found' <<< "$out"; then die "$(basename "$exe"): $(grep 'not found' <<< "$out" | tr '\n' ' ')"; fi
      ;;
  esac
  count=$(wc -w <<< "$seen" | tr -d ' ')
  echo "stage-shared: $(basename "$exe"): $count OpenCascade libraries beside it in $dest"
done
