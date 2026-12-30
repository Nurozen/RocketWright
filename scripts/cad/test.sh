#!/bin/sh
# Runs cad/'s tests on the release build of the kernel (`make cad-test`).
#
# A program that contains the kernel has the kernel's code generated for it when
# it is linked, which is nearly all the time these tests take. rw-cad has one
# such test program, and this links it unoptimised: 8 minutes of processor time
# instead of 40 or more. The kernel in it is slower but the tests are short. The
# worker's own tests run the worker that ships, optimised.
#
# CARGO names the cargo to use, CARGO_TARGET_DIR another target folder.
set -eu
# rustup picks the kernel's compiler by the folder cargo runs in.
cd "$(dirname "$0")/../../cad"
cargo=${CARGO:-cargo}

built=$("$cargo" rustc --release --locked -p rw-cad --test parts \
  --message-format=json-render-diagnostics -- -C opt-level=0)
tests=$(printf '%s\n' "$built" | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -1)
status=0
(cd crates/rw-cad && "$tests") || status=$?
# A test that takes the whole program down leaves no name behind, because the
# tests run side by side. Run them again one at a time, under gdb where there
# is one, so the log names the test and shows where it died.
if [ "$status" -gt 128 ]; then
  echo "the test program died on signal $((status - 128)); its tests again, one at a time:" >&2
  if command -v gdb >/dev/null 2>&1; then
    (cd crates/rw-cad && gdb -batch -ex run -ex 'x/i $pc' -ex 'p $_siginfo._sifields._sigfault.si_addr' -ex 'p $sp' -ex 'bt 60' -ex 'bt -20' --args "$tests" --test-threads=1) || true
  else
    (cd crates/rw-cad && "$tests" --test-threads=1) || true
  fi
fi
[ "$status" -eq 0 ] || exit "$status"

"$cargo" test --release --locked -p rw-cad-worker
