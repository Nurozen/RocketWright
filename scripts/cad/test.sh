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
(cd crates/rw-cad && "$tests")

"$cargo" test --release --locked -p rw-cad-worker
